//! Size-limited `serde` integration for [`Refined`] and `#[verin::model]`.
//!
//! Every [`DeserializeRule`] implementation **must** declare an explicit
//! `const CAP_POLICY: CapPolicy` with no default value. String rules check
//! borrowed input length before copying it, though the underlying parser may
//! already have buffered the string. Sequence and map rules abort streaming at
//! the first excess item or key (including duplicate map keys) without decoding
//! tail input.

use alloc::borrow::{Cow, ToOwned};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::fmt::{self, Formatter};
use core::marker::PhantomData;
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;

pub use ::serde;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::ser::{Serialize, Serializer};

pub use crate::boundary::field_label::FieldLabel;
use crate::boundary::field_label::strip_error_decoration;
use crate::boundary::float::{Finite, FloatCarrier, FloatInRange};
use crate::boundary::labeled_de::{
    bounded_str_prefix_with_cap, bounded_utf8_prefix_with_cap, deserialize_seed_capturing_key,
    deserialize_seed_deferring_label, deserialize_seed_prefixing_structural,
    deserialize_with_label, structural_body,
};
pub use crate::boundary::wire::{NonNullWire, WireInjective};
use crate::composition::{And, Or};
use crate::kernel::{Normalize, Predicate, Refined, Value};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::primitive::total_map::VerusClosedSet;
use crate::primitive::{
    AtLeast, AtMost, CLOSED_SET_ERROR_MAX_CHARS, CharPredicate, ClosedSet, ClosedSetError,
    Distinct, DistinctBy, DistinctChecker, DurationAtLeast, DurationAtMost, DurationInRange,
    EachChar, IndexBelow, IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, LenBytes,
    LenBytesEither, LenChars, LenEntries, LenError, LenItems, MapCarrier, NonEmpty,
    NormalRelativePath, Numeric, SeqCarrier, StrCarrier, StrRule, TotalMap, Within,
};

#[cfg(feature = "chrono")]
use crate::boundary::date::{
    DateAtLeast, DateAtMost, DateInRange, NAIVE_DATE_MAX_WIRE_LEN, parse_canonical_naive_date,
};
#[cfg(feature = "decimal")]
use crate::boundary::decimal::{DecimalInRange, DecimalMaxScale};
#[cfg(feature = "regex")]
use crate::boundary::pattern::{MatchesRegex, RegexPattern};
#[cfg(feature = "unicode")]
use crate::boundary::unicode::IsNfc;
#[cfg(feature = "url")]
use crate::boundary::url::{
    HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, check_parts as check_http_url_parts,
    is_valid_http_url_wire,
};
#[cfg(feature = "uuid")]
use uuid::Uuid;

#[cfg(feature = "uuid")]
use crate::boundary::uuid::{UUID_STR_LEN, UuidVersion, parse_uuid_version};

/// String-only wire-input size-limit policy declared by every [`StrCapPolicy`].
///
/// Keeping string caps distinct from sequence/map caps makes it impossible at
/// compile time to pass `SeqItems` or `MapEntries` to string deserialization or
/// string predicate combinators.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrCap {
    /// Explicitly unbounded string predicate.
    Uncapped,
    /// Pre-allocation UTF-8 byte cap (`<= max` bytes).
    Bytes(usize),
    /// Pre-allocation UTF-8 char cap (`<= max` chars, implying `<= 4 * max` bytes).
    Chars(usize),
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl StrCap {
    /// Combine two string caps under logical conjunction (`And`), keeping the
    /// tighter bound.
    #[must_use]
    pub const fn tightest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Uncapped, p) | (p, Self::Uncapped) => p,
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a <= b { a } else { b }),
            (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a <= b { a } else { b }),
            (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                if b <= c.saturating_mul(4) { Self::Bytes(b) } else { Self::Chars(c) }
            }
        }
    }

    /// Combine two string caps under logical disjunction (`Or`), keeping the
    /// wider bound so valid inputs matching either branch are never spuriously
    /// cut off.
    #[must_use]
    pub const fn widest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Uncapped, _) | (_, Self::Uncapped) => Self::Uncapped,
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a >= b { a } else { b }),
            (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a >= b { a } else { b }),
            (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                let char_bytes = c.saturating_mul(4);
                Self::Bytes(if b >= char_bytes { b } else { char_bytes })
            }
        }
    }

    /// Expand a string limit with bounded headroom for input normalizers
    /// (such as `trim`), rejecting excessively padded strings while allowing
    /// reasonable leading/trailing padding.
    ///
    /// The headroom is 64 bytes or characters. The raw input before the
    /// normalizer runs must fit within the cap plus this headroom, even if the
    /// normalized text would be valid.
    #[must_use]
    pub const fn with_normalization_slack(self) -> Self {
        match self {
            Self::Uncapped => Self::Uncapped,
            Self::Bytes(n) => Self::Bytes(n.saturating_add(crate::boundary::STR_NORM_SLACK)),
            Self::Chars(n) => Self::Chars(n.saturating_add(crate::boundary::STR_NORM_SLACK)),
        }
    }

    /// Lift this string cap into the general [`CapPolicy`] enum.
    #[must_use]
    pub const fn into_cap_policy(self) -> CapPolicy {
        match self {
            Self::Uncapped => CapPolicy::Uncapped,
            Self::Bytes(n) => CapPolicy::StrBytes(n),
            Self::Chars(n) => CapPolicy::StrChars(n),
        }
    }
}

/// Wire-input size-limit policy declared by every [`DeserializeRule`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapPolicy {
    /// Fixed-size scalar or explicitly unbounded predicate.
    Uncapped,
    /// Pre-allocation UTF-8 byte cap (`<= max` bytes).
    StrBytes(usize),
    /// Pre-allocation UTF-8 char cap (`<= max` chars, implying `<= 4 * max` bytes).
    StrChars(usize),
    /// Streaming sequence cap (aborts on item `max + 1`).
    SeqItems(usize),
    /// Streaming map cap (aborts on entry `max + 1`, rejecting duplicate keys).
    MapEntries(usize),
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl CapPolicy {
    /// Combine two policies under logical conjunction (`And`), keeping the
    /// tighter bound.
    #[must_use]
    pub const fn tightest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Uncapped, p) | (p, Self::Uncapped) => p,
            (Self::StrBytes(a), Self::StrBytes(b)) => {
                StrCap::Bytes(a).tightest(StrCap::Bytes(b)).into_cap_policy()
            }
            (Self::StrChars(a), Self::StrChars(b)) => {
                StrCap::Chars(a).tightest(StrCap::Chars(b)).into_cap_policy()
            }
            (Self::StrBytes(b), Self::StrChars(c)) | (Self::StrChars(c), Self::StrBytes(b)) => {
                StrCap::Bytes(b).tightest(StrCap::Chars(c)).into_cap_policy()
            }
            (Self::SeqItems(a), Self::SeqItems(b)) => Self::SeqItems(if a <= b { a } else { b }),
            (Self::MapEntries(a), Self::MapEntries(b)) => {
                Self::MapEntries(if a <= b { a } else { b })
            }
            (a, _) => a,
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
mod verus_cap_policy {
    use vstd::prelude::*;

    vstd::prelude::verus! {
        /// String-only wire-input size-limit policy declared by every [`super::StrCapPolicy`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum StrCap {
            /// Explicitly unbounded string predicate.
            Uncapped,
            /// Pre-allocation UTF-8 byte cap (`<= max` bytes).
            Bytes(usize),
            /// Pre-allocation UTF-8 char cap (`<= max` chars, implying `<= 4 * max` bytes).
            Chars(usize),
        }

        /// Wire-input size-limit policy declared by every [`super::DeserializeRule`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CapPolicy {
            /// Fixed-size scalar or explicitly unbounded predicate.
            Uncapped,
            /// Pre-allocation UTF-8 byte cap (`<= max` bytes).
            StrBytes(usize),
            /// Pre-allocation UTF-8 char cap (`<= max` chars, implying `<= 4 * max` bytes).
            StrChars(usize),
            /// Streaming sequence cap (aborts on item `max + 1`).
            SeqItems(usize),
            /// Streaming map cap (aborts on entry `max + 1`, rejecting duplicate keys).
            MapEntries(usize),
        }

        /// Mathematical admission predicate for a [`StrCap`] over a valid UTF-8 string
        /// with `nc` Unicode scalar values and `nb` UTF-8 bytes (`0 <= nc <= nb <= 4 * nc`).
        pub open spec fn spec_str_cap_admits(cap: StrCap, nc: int, nb: int) -> bool {
            match cap {
                StrCap::Uncapped => true,
                StrCap::Bytes(max) => nb <= max as int,
                StrCap::Chars(max) => nc <= max as int && nb <= (max as int) * 4,
            }
        }

        /// Exact saturating multiplication by 4 in `usize`.
        pub open spec fn spec_sat_mul4(c: usize) -> usize {
            if (c as int) * 4 <= (usize::MAX as int) {
                ((c as int) * 4) as usize
            } else {
                usize::MAX
            }
        }

        /// Exact saturating addition of 64 in `usize`.
        pub open spec fn spec_sat_add64(n: usize) -> usize {
            if (n as int) + 64 <= (usize::MAX as int) {
                ((n as int) + 64) as usize
            } else {
                usize::MAX
            }
        }

        impl StrCap {
            /// Combine two string caps under logical conjunction (`And`), keeping the
            /// tighter bound (verified sound and commutative).
            #[must_use]
            pub const fn tightest(self, other: Self) -> (out: Self)
                ensures
                    out == match (self, other) {
                        (Self::Uncapped, p) | (p, Self::Uncapped) => p,
                        (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a <= b { a } else { b }),
                        (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a <= b { a } else { b }),
                        (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                            if b <= spec_sat_mul4(c) { Self::Bytes(b) } else { Self::Chars(c) }
                        }
                    },
                    forall|nc: int, nb: int|
                        0 <= nc && nc <= nb && nb <= nc * 4
                        && #[trigger] spec_str_cap_admits(self, nc, nb)
                        && spec_str_cap_admits(other, nc, nb)
                        ==> spec_str_cap_admits(out, nc, nb),
            {
                match (self, other) {
                    (Self::Uncapped, p) | (p, Self::Uncapped) => p,
                    (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a <= b { a } else { b }),
                    (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a <= b { a } else { b }),
                    (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                        if b <= c.saturating_mul(4) { Self::Bytes(b) } else { Self::Chars(c) }
                    }
                }
            }

            /// Combine two string caps under logical disjunction (`Or`), keeping the
            /// wider bound (verified sound: never rejects a string admitted by either branch).
            #[must_use]
            pub const fn widest(self, other: Self) -> (out: Self)
                ensures
                    out == match (self, other) {
                        (Self::Uncapped, _) | (_, Self::Uncapped) => Self::Uncapped,
                        (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a >= b { a } else { b }),
                        (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a >= b { a } else { b }),
                        (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                            let cb = spec_sat_mul4(c);
                            Self::Bytes(if b >= cb { b } else { cb })
                        }
                    },
                    forall|nc: int, nb: int|
                        0 <= nc && nc <= nb && nb <= nc * 4 && nb <= (usize::MAX as int)
                        && (#[trigger] spec_str_cap_admits(self, nc, nb)
                            || spec_str_cap_admits(other, nc, nb))
                        ==> spec_str_cap_admits(out, nc, nb),
            {
                match (self, other) {
                    (Self::Uncapped, _) | (_, Self::Uncapped) => Self::Uncapped,
                    (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(if a >= b { a } else { b }),
                    (Self::Chars(a), Self::Chars(b)) => Self::Chars(if a >= b { a } else { b }),
                    (Self::Bytes(b), Self::Chars(c)) | (Self::Chars(c), Self::Bytes(b)) => {
                        let char_bytes = c.saturating_mul(4);
                        Self::Bytes(if b >= char_bytes { b } else { char_bytes })
                    }
                }
            }

            /// Expand a string cap with 64-unit saturating headroom for normalizers
            /// (verified monotone). The raw input before normalization must fit
            /// within the cap plus this headroom, even if the normalized text would
            /// be valid.
            #[must_use]
            pub const fn with_normalization_slack(self) -> (out: Self)
                ensures
                    out == match self {
                        Self::Uncapped => Self::Uncapped,
                        Self::Bytes(n) => Self::Bytes(spec_sat_add64(n)),
                        Self::Chars(n) => Self::Chars(spec_sat_add64(n)),
                    },
                    forall|nc: int, nb: int|
                        0 <= nc && nc <= nb && nb <= nc * 4
                        && #[trigger] spec_str_cap_admits(self, nc, nb)
                        ==> spec_str_cap_admits(out, nc, nb),
            {
                match self {
                    Self::Uncapped => Self::Uncapped,
                    Self::Bytes(n) => {
                        Self::Bytes(n.saturating_add(crate::boundary::STR_NORM_SLACK))
                    }
                    Self::Chars(n) => {
                        Self::Chars(n.saturating_add(crate::boundary::STR_NORM_SLACK))
                    }
                }
            }

            /// Lift this string cap into the general [`CapPolicy`] enum.
            #[must_use]
            pub const fn into_cap_policy(self) -> (out: CapPolicy)
                ensures
                    out == match self {
                        Self::Uncapped => CapPolicy::Uncapped,
                        Self::Bytes(n) => CapPolicy::StrBytes(n),
                        Self::Chars(n) => CapPolicy::StrChars(n),
                    },
            {
                match self {
                    Self::Uncapped => CapPolicy::Uncapped,
                    Self::Bytes(n) => CapPolicy::StrBytes(n),
                    Self::Chars(n) => CapPolicy::StrChars(n),
                }
            }
        }

        impl CapPolicy {
            /// Combine two policies under logical conjunction (`And`), keeping the
            /// tighter bound.
            #[must_use]
            pub const fn tightest(self, other: Self) -> (out: Self)
                ensures
                    out == match (self, other) {
                        (Self::Uncapped, p) | (p, Self::Uncapped) => p,
                        (Self::StrBytes(a), Self::StrBytes(b)) => {
                            Self::StrBytes(if a <= b { a } else { b })
                        }
                        (Self::StrChars(a), Self::StrChars(b)) => {
                            Self::StrChars(if a <= b { a } else { b })
                        }
                        (Self::StrBytes(b), Self::StrChars(c))
                        | (Self::StrChars(c), Self::StrBytes(b)) => {
                            if b <= spec_sat_mul4(c) { Self::StrBytes(b) } else { Self::StrChars(c) }
                        }
                        (Self::SeqItems(a), Self::SeqItems(b)) => {
                            Self::SeqItems(if a <= b { a } else { b })
                        }
                        (Self::MapEntries(a), Self::MapEntries(b)) => {
                            Self::MapEntries(if a <= b { a } else { b })
                        }
                        (a, _) => a,
                    },
            {
                match (self, other) {
                    (Self::Uncapped, p) | (p, Self::Uncapped) => p,
                    (Self::StrBytes(a), Self::StrBytes(b)) => {
                        StrCap::Bytes(a).tightest(StrCap::Bytes(b)).into_cap_policy()
                    }
                    (Self::StrChars(a), Self::StrChars(b)) => {
                        StrCap::Chars(a).tightest(StrCap::Chars(b)).into_cap_policy()
                    }
                    (Self::StrBytes(b), Self::StrChars(c))
                    | (Self::StrChars(c), Self::StrBytes(b)) => {
                        StrCap::Bytes(b).tightest(StrCap::Chars(c)).into_cap_policy()
                    }
                    (Self::SeqItems(a), Self::SeqItems(b)) => {
                        Self::SeqItems(if a <= b { a } else { b })
                    }
                    (Self::MapEntries(a), Self::MapEntries(b)) => {
                        Self::MapEntries(if a <= b { a } else { b })
                    }
                    (a, _) => a,
                }
            }
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use verus_cap_policy::{CapPolicy, StrCap, spec_sat_add64, spec_sat_mul4, spec_str_cap_admits};

fn check_str_cap(policy: StrCap, s: &str) -> Result<(), &'static str> {
    match policy {
        StrCap::Uncapped => Ok(()),
        StrCap::Bytes(max) => {
            if s.len() > max {
                Err("string byte length exceeds ingress cap")
            } else {
                Ok(())
            }
        }
        StrCap::Chars(max) => {
            if s.len() > max.saturating_mul(4) || s.chars().count() > max {
                Err("string character count exceeds ingress cap")
            } else {
                Ok(())
            }
        }
    }
}

/// Attach `label` to a structural Serde data error (`invalid type`,
/// `invalid value`, `invalid length`, `unknown variant`) while preserving
/// native syntax, EOF, I/O, and already-labeled errors untouched.
#[doc(hidden)]
#[inline]
pub fn prefix_structural_err<T, E: de::Error>(
    res: Result<T, E>,
    label: FieldLabel<'_>,
) -> Result<T, E> {
    match res {
        Ok(value) => Ok(value),
        Err(err) => {
            if matches!(label, FieldLabel::None) {
                return Err(err);
            }
            let msg = alloc::format!("{err}");
            if let Some(body) = structural_body(strip_error_decoration::<E>(&msg)) {
                Err(label.format_err(body))
            } else {
                Err(err)
            }
        }
    }
}

/// Deserialize a raw string enforcing `policy` ([`StrCap::Bytes`] or
/// [`StrCap::Chars`]) before heap-allocating borrowed slices, attaching `label`
/// to decode-limit errors while preserving native underlying Serde errors.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is neither a string nor UTF-8
/// bytes, or exceeds the configured byte/char cap.
#[doc(hidden)]
pub fn deserialize_capped_string_with_label<'de, D>(
    deserializer: D,
    policy: StrCap,
    label: FieldLabel<'_>,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct CappedStringVisitor<'a> {
        policy: StrCap,
        label: FieldLabel<'a>,
    }

    impl CappedStringVisitor<'_> {
        fn check_len<E: de::Error>(&self, s: &str) -> Result<(), E> {
            check_str_cap(self.policy, s).map_err(|msg| self.label.format_err(msg))
        }
    }

    impl Visitor<'_> for CappedStringVisitor<'_> {
        type Value = String;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded UTF-8 string")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            self.check_len(v)?;
            Ok(String::from(v))
        }

        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            self.check_len(&v)?;
            Ok(v)
        }

        // Readers such as CSV headers pass string keys/values as UTF-8 bytes.
        fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
            match core::str::from_utf8(v) {
                Ok(text) => self.visit_str(text),
                Err(_) => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
            }
        }
    }

    impl<'de> DeserializeSeed<'de> for CappedStringVisitor<'_> {
        type Value = String;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
            deserializer.deserialize_string(self)
        }
    }

    deserialize_seed_prefixing_structural(
        deserializer,
        CappedStringVisitor { policy, label },
        label,
    )
}

/// Deserialize a raw string enforcing `policy` ([`StrCap::Bytes`] or
/// [`StrCap::Chars`]) **before** heap-allocating borrowed slices.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is neither a string nor UTF-8
/// bytes, or exceeds the configured byte/char cap.
pub fn deserialize_capped_string<'de, D>(
    deserializer: D,
    policy: StrCap,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_capped_string_with_label(deserializer, policy, FieldLabel::None)
}

/// Deserialize a non-normalizing string domain enforcing `cap` plus bounded
/// diagnostic headroom ([`StrCap::with_normalization_slack`]) before calling
/// `parse_str` / `parse_string`.
///
/// Borrowed strings are validated via `parse_str` before allocating a `String`,
/// so inputs just past the domain maximum report the domain's own error in
/// `try_new` predicate order while gigantic inputs reject in `O(1)` at the
/// decode limit.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not valid UTF-8 text, exceeds
/// the bounded decode limit, or violates the domain invariant.
#[doc(hidden)]
pub fn deserialize_str_domain_with_label<'de, T, E, D>(
    deserializer: D,
    cap: StrCap,
    label: FieldLabel<'_>,
    parse_str: fn(&str) -> Result<T, E>,
    parse_string: fn(String) -> Result<T, E>,
) -> Result<T, D::Error>
where
    E: fmt::Display,
    D: Deserializer<'de>,
{
    struct StrDomainVisitor<'a, T, E> {
        cap: StrCap,
        label: FieldLabel<'a>,
        parse_str: fn(&str) -> Result<T, E>,
        parse_string: fn(String) -> Result<T, E>,
    }

    impl<T, E: fmt::Display> Visitor<'_> for StrDomainVisitor<'_, T, E> {
        type Value = T;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded UTF-8 string")
        }

        fn visit_str<De: de::Error>(self, v: &str) -> Result<Self::Value, De> {
            check_str_cap(self.cap.with_normalization_slack(), v)
                .map_err(|msg| self.label.format_err(msg))?;
            let cap_err = check_str_cap(self.cap, v).err();
            let parsed = (self.parse_str)(v).map_err(|err| self.label.format_err(err))?;
            if let Some(msg) = cap_err {
                return Err(self.label.format_err(msg));
            }
            Ok(parsed)
        }

        fn visit_string<De: de::Error>(self, v: String) -> Result<Self::Value, De> {
            check_str_cap(self.cap.with_normalization_slack(), &v)
                .map_err(|msg| self.label.format_err(msg))?;
            let cap_err = check_str_cap(self.cap, &v).err();
            let parsed = (self.parse_string)(v).map_err(|err| self.label.format_err(err))?;
            if let Some(msg) = cap_err {
                return Err(self.label.format_err(msg));
            }
            Ok(parsed)
        }

        fn visit_bytes<De: de::Error>(self, v: &[u8]) -> Result<Self::Value, De> {
            match core::str::from_utf8(v) {
                Ok(text) => self.visit_str(text),
                Err(_) => Err(De::invalid_value(de::Unexpected::Bytes(v), &self)),
            }
        }
    }

    impl<'de, T, E: fmt::Display> DeserializeSeed<'de> for StrDomainVisitor<'_, T, E> {
        type Value = T;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<T, D::Error> {
            deserializer.deserialize_string(self)
        }
    }

    deserialize_seed_prefixing_structural(
        deserializer,
        StrDomainVisitor { cap, label, parse_str, parse_string },
        label,
    )
}

/// Byte cap passed to `bounded_utf8_prefix_with_cap` when diagnosing oversized
/// raw-byte closed-set inputs: `prefix_cap = 64 * 4 + 4 = 260` bytes, so any
/// valid UTF-8 prefix has `>= 257` bytes (`>= 65` scalars > 64) and triggers
/// `ClosedSetError`'s bounded truncation in `O(1)` time and memory.
const CLOSED_SET_BYTES_CAP: usize = CLOSED_SET_ERROR_MAX_CHARS * 4 + 7;

/// Deserialize a [`ClosedSet`] directly from a borrowed UTF-8 wire string or
/// byte slice without allocating a `String`, reporting a bounded
/// [`ClosedSetError`] (truncated at [`CLOSED_SET_ERROR_MAX_CHARS`] characters)
/// for any unrecognized wire value.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is neither a string nor valid
/// UTF-8 bytes, or does not match any variant of `K`.
#[doc(hidden)]
pub fn deserialize_closed_set_with_label<'de, K, D>(
    deserializer: D,
    max_wire_bytes: usize,
    label: FieldLabel<'_>,
) -> Result<K, D::Error>
where
    K: ClosedSet,
    D: Deserializer<'de>,
{
    struct ClosedSetVisitor<'a, K> {
        max_wire_bytes: usize,
        label: FieldLabel<'a>,
        _key: PhantomData<fn() -> K>,
    }

    impl<K: ClosedSet> Visitor<'_> for ClosedSetVisitor<'_, K> {
        type Value = K;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded UTF-8 string")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            if v.len() > self.max_wire_bytes {
                return Err(self.label.format_err(ClosedSetError::<K>::new(v)));
            }
            K::parse(v).map_err(|err| self.label.format_err(err))
        }

        fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
            if v.len() <= self.max_wire_bytes {
                return match core::str::from_utf8(v) {
                    Ok(text) => self.visit_str(text),
                    Err(_) => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
                };
            }
            match bounded_utf8_prefix_with_cap(v, CLOSED_SET_BYTES_CAP) {
                Some((text, _)) => Err(self.label.format_err(ClosedSetError::<K>::new(text))),
                None => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
            }
        }
    }

    impl<'de, K: ClosedSet> DeserializeSeed<'de> for ClosedSetVisitor<'_, K> {
        type Value = K;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<K, D::Error> {
            deserializer.deserialize_string(self)
        }
    }

    deserialize_seed_prefixing_structural(
        deserializer,
        ClosedSetVisitor { max_wire_bytes, label, _key: PhantomData },
        label,
    )
}

fn unknown_field_preview<E: de::Error>(
    label: FieldLabel<'_>,
    text: &str,
    truncated: bool,
    fields: &'static [&'static str],
) -> E {
    if truncated {
        let mut preview = String::with_capacity(text.len() + 3);
        preview.push_str(text);
        preview.push_str("...");
        label.unknown_field(&preview, fields)
    } else {
        label.unknown_field(text, fields)
    }
}

/// [`DeserializeSeed`] for `#[verin::model]` map keys that resolves known field
/// names directly without allocating a `String` and reports bounded
/// `unknown_field` errors (truncating keys longer than `max_key_bytes` so
/// unbounded inputs are never copied or echoed).
#[doc(hidden)]
pub struct ModelFieldKeySeed<'a> {
    label: FieldLabel<'a>,
    fields: &'static [&'static str],
    max_key_bytes: usize,
}

impl<'a> ModelFieldKeySeed<'a> {
    /// Construct a field-key seed for a generated `#[verin::model]`.
    #[must_use]
    #[inline]
    pub const fn new(
        label: FieldLabel<'a>,
        fields: &'static [&'static str],
        max_key_bytes: usize,
    ) -> Self {
        Self { label, fields, max_key_bytes }
    }
}

impl Visitor<'_> for ModelFieldKeySeed<'_> {
    type Value = usize;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded UTF-8 string")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        if let Some(idx) = self.fields.iter().position(|&field| field == v) {
            return Ok(idx);
        }
        let (text, truncated) = bounded_str_prefix_with_cap(v, self.max_key_bytes);
        Err(unknown_field_preview(self.label, text, truncated, self.fields))
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if let Some(idx) = self.fields.iter().position(|&field| field.as_bytes() == v) {
            return Ok(idx);
        }
        match bounded_utf8_prefix_with_cap(v, self.max_key_bytes) {
            Some((text, truncated)) => {
                Err(unknown_field_preview(self.label, text, truncated, self.fields))
            }
            None => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
        }
    }
}

impl<'de> DeserializeSeed<'de> for ModelFieldKeySeed<'_> {
    type Value = usize;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<usize, D::Error> {
        struct Inner<'a>(ModelFieldKeySeed<'a>);

        impl<'de> DeserializeSeed<'de> for Inner<'_> {
            type Value = usize;

            #[inline]
            fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<usize, D::Error> {
                deserializer.deserialize_string(self.0)
            }
        }

        let label = self.label;
        deserialize_seed_prefixing_structural(deserializer, Inner(self), label)
    }
}

/// Seed for the item or key immediately past a decode limit. Rejects immediately
/// with the cap error without calling any `Deserializer` method, so non-self-describing
/// formats like bincode never hit `deserialize_ignored_any`.
struct PastCap<'a, E> {
    label: FieldLabel<'a>,
    error: E,
}

impl<'de, E: fmt::Display> DeserializeSeed<'de> for PastCap<'_, E> {
    type Value = Infallible;

    fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Self::Value, D::Error> {
        Err(self.label.format_err(self.error))
    }
}

/// Copyable element seed that can deserialize at an element-specific
/// [`FieldLabel`] (such as an indexed sequence slot).
#[doc(hidden)]
pub trait LabeledSeed<'de>: Copy {
    /// Deserialized item type.
    type Value;

    /// Deserialize one item with `label` attached to domain, cap, and carrier
    /// type errors.
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if decoding fails or violates an invariant.
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error>;
}

/// Adapter binding a [`LabeledSeed`] to a concrete [`FieldLabel`] so it
/// implements `serde::de::DeserializeSeed`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedAt<'a, S>(pub S, pub FieldLabel<'a>);

impl<'de, S: LabeledSeed<'de>> DeserializeSeed<'de> for SeedAt<'_, S> {
    type Value = S::Value;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.0.deserialize_at(deserializer, self.1)
    }
}

fn deserialize_capped_vec_with_overflow<'de, S, E, D>(
    deserializer: D,
    max: usize,
    label: FieldLabel<'_>,
    seed: S,
    overflow_err: E,
) -> Result<Vec<S::Value>, D::Error>
where
    S: LabeledSeed<'de>,
    E: fmt::Display,
    D: Deserializer<'de>,
{
    struct CappedVecVisitor<'a, S, E> {
        max: usize,
        label: FieldLabel<'a>,
        seed: S,
        overflow_err: E,
    }

    impl<'de, S: LabeledSeed<'de>, E: fmt::Display> Visitor<'de> for CappedVecVisitor<'_, S, E> {
        type Value = Vec<S::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let cap = seq.size_hint().unwrap_or(0).min(self.max).min(64);
            let mut out = Vec::with_capacity(cap);
            while out.len() < self.max {
                match seq.next_element_seed(SeedAt(self.seed, self.label.index(out.len())))? {
                    Some(item) => out.push(item),
                    None => return Ok(out),
                }
            }
            seq.next_element_seed(PastCap { label: self.label, error: self.overflow_err })
                .map(|_| out)
        }
    }

    impl<'de, S: LabeledSeed<'de>, E: fmt::Display> DeserializeSeed<'de>
        for CappedVecVisitor<'_, S, E>
    {
        type Value = Vec<S::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Vec<S::Value>, D::Error> {
            deserializer.deserialize_seq(self)
        }
    }

    deserialize_seed_prefixing_structural(
        deserializer,
        CappedVecVisitor { max, label, seed, overflow_err },
        label,
    )
}

/// Stream-deserialize a `Vec<S::Value>` using item seed `seed`, aborting on
/// item `max + 1` without decoding tail elements and capping speculative
/// pre-allocation.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a sequence, contains an
/// invalid item, or has more than `max` items.
#[doc(hidden)]
pub fn deserialize_capped_vec_with_seed<'de, S, D>(
    deserializer: D,
    max: usize,
    label: FieldLabel<'_>,
    seed: S,
) -> Result<Vec<S::Value>, D::Error>
where
    S: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    deserialize_capped_vec_with_overflow(
        deserializer,
        max,
        label,
        seed,
        "sequence item count exceeds ingress cap",
    )
}

/// Stream-deserialize an uncapped `Vec<S::Value>` using item seed `seed`.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a sequence or contains an
/// invalid item.
#[doc(hidden)]
pub fn deserialize_vec_with_seed<'de, S, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    seed: S,
) -> Result<Vec<S::Value>, D::Error>
where
    S: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    struct VecSeedVisitor<'a, S>(FieldLabel<'a>, S);

    impl<'de, S: LabeledSeed<'de>> Visitor<'de> for VecSeedVisitor<'_, S> {
        type Value = Vec<S::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let cap = seq.size_hint().unwrap_or(0).min(64);
            let mut out = Vec::with_capacity(cap);
            while let Some(item) = seq.next_element_seed(SeedAt(self.1, self.0.index(out.len())))? {
                out.push(item);
            }
            Ok(out)
        }
    }

    impl<'de, S: LabeledSeed<'de>> DeserializeSeed<'de> for VecSeedVisitor<'_, S> {
        type Value = Vec<S::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Vec<S::Value>, D::Error> {
            deserializer.deserialize_seq(self)
        }
    }

    deserialize_seed_prefixing_structural(deserializer, VecSeedVisitor(label, seed), label)
}

/// Stream-deserialize a `Vec<S::Value>` according to `policy` (`SeqItems(max)`
/// vs uncapped), forwarding `seed` to every element.
///
/// # Errors
///
/// Returns a `serde` error if decoding fails or exceeds the decode limit.
#[doc(hidden)]
pub fn deserialize_vec_with_policy_and_seed<'de, S, D>(
    deserializer: D,
    policy: CapPolicy,
    label: FieldLabel<'_>,
    seed: S,
) -> Result<Vec<S::Value>, D::Error>
where
    S: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    match policy {
        CapPolicy::SeqItems(max) => deserialize_capped_vec_with_overflow(
            deserializer,
            max,
            label,
            seed,
            LenError { actual: max.saturating_add(1) },
        ),
        _ => deserialize_vec_with_seed(deserializer, label, seed),
    }
}

fn deserialize_capped_vec_with_label<'de, T, D>(
    deserializer: D,
    max: usize,
    label: FieldLabel<'_>,
) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    deserialize_capped_vec_with_seed(
        deserializer,
        max,
        label,
        LabeledItemSeed::<T, Plain>::new(label),
    )
}

/// Stream-deserialize a `Vec<T>`, aborting on item `max + 1` without decoding
/// tail elements and capping speculative pre-allocation.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a sequence, contains an
/// invalid item, or has more than `max` items.
pub fn deserialize_capped_vec<'de, T, D>(deserializer: D, max: usize) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    deserialize_capped_vec_with_label(deserializer, max, FieldLabel::None)
}

#[inline]
fn entry_value_label<'k>(label: &'k FieldLabel<'k>, key: Option<&'k str>) -> FieldLabel<'k> {
    match key {
        Some(key) => label.key(key),
        None => *label,
    }
}

struct KeyCaptureSeed<'a, KS> {
    seed: KS,
    captured: &'a mut Option<String>,
}

impl<'de, KS: DeserializeSeed<'de>> DeserializeSeed<'de> for KeyCaptureSeed<'_, KS> {
    type Value = KS::Value;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserialize_seed_capturing_key(deserializer, self.seed, self.captured)
    }
}

/// Stream-deserialize a `BTreeMap<KS::Value, VS::Value>` using key/value seeds,
/// aborting on entry `max + 1` without decoding tail entries and rejecting
/// duplicate keys immediately.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a map, contains a duplicate
/// key, or has more than `max` entries.
#[doc(hidden)]
pub fn deserialize_capped_map_with_seeds<'de, KS, VS, D>(
    deserializer: D,
    max: usize,
    label: FieldLabel<'_>,
    key_seed: KS,
    val_seed: VS,
) -> Result<BTreeMap<KS::Value, VS::Value>, D::Error>
where
    KS: Copy + DeserializeSeed<'de>,
    KS::Value: Ord,
    VS: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    struct CappedMapVisitor<'a, KS, VS> {
        max: usize,
        label: FieldLabel<'a>,
        key_seed: KS,
        val_seed: VS,
    }

    impl<'de, KS, VS> Visitor<'de> for CappedMapVisitor<'_, KS, VS>
    where
        KS: Copy + DeserializeSeed<'de>,
        KS::Value: Ord,
        VS: LabeledSeed<'de>,
    {
        type Value = BTreeMap<KS::Value, VS::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded map with unique keys")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            use alloc::collections::btree_map::Entry;
            let mut out = BTreeMap::new();
            let mut seen = 0usize;
            while seen < self.max {
                let mut captured = None;
                match map.next_key_seed(KeyCaptureSeed {
                    seed: self.key_seed,
                    captured: &mut captured,
                })? {
                    Some(k) => match out.entry(k) {
                        Entry::Occupied(_) => {
                            return Err(self.label.format_err("duplicate map key"));
                        }
                        Entry::Vacant(slot) => {
                            let val_label = entry_value_label(&self.label, captured.as_deref());
                            let v = map.next_value_seed(SeedAt(self.val_seed, val_label))?;
                            slot.insert(v);
                            seen += 1;
                        }
                    },
                    None => return Ok(out),
                }
            }
            let error = "map entry count exceeds ingress cap";
            map.next_key_seed(PastCap { label: self.label, error }).map(|_| out)
        }
    }

    impl<'de, KS, VS> DeserializeSeed<'de> for CappedMapVisitor<'_, KS, VS>
    where
        KS: Copy + DeserializeSeed<'de>,
        KS::Value: Ord,
        VS: LabeledSeed<'de>,
    {
        type Value = BTreeMap<KS::Value, VS::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_map(self)
        }
    }

    deserialize_seed_prefixing_structural(
        deserializer,
        CappedMapVisitor { max, label, key_seed, val_seed },
        label,
    )
}

/// Stream-deserialize a `BTreeMap<KS::Value, VS::Value>` according to `policy`
/// (`MapEntries(max)` vs uncapped), forwarding `key_seed` and `val_seed` to
/// every entry.
///
/// # Errors
///
/// Returns a `serde` error if decoding fails or exceeds the decode limit.
#[doc(hidden)]
pub fn deserialize_map_with_policy_and_seeds<'de, KS, VS, D>(
    deserializer: D,
    policy: CapPolicy,
    label: FieldLabel<'_>,
    key_seed: KS,
    val_seed: VS,
) -> Result<BTreeMap<KS::Value, VS::Value>, D::Error>
where
    KS: Copy + DeserializeSeed<'de>,
    KS::Value: Ord,
    VS: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    if let CapPolicy::MapEntries(max) = policy {
        deserialize_capped_map_with_seeds(deserializer, max, label, key_seed, val_seed)
    } else {
        struct MapSeedVisitor<'a, KS, VS>(FieldLabel<'a>, KS, VS);

        impl<'de, KS, VS> Visitor<'de> for MapSeedVisitor<'_, KS, VS>
        where
            KS: Copy + DeserializeSeed<'de>,
            KS::Value: Ord,
            VS: LabeledSeed<'de>,
        {
            type Value = BTreeMap<KS::Value, VS::Value>;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("a map")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = BTreeMap::new();
                loop {
                    let mut captured = None;
                    let Some(k) = map
                        .next_key_seed(KeyCaptureSeed { seed: self.1, captured: &mut captured })?
                    else {
                        return Ok(out);
                    };
                    let val_label = entry_value_label(&self.0, captured.as_deref());
                    let v = map.next_value_seed(SeedAt(self.2, val_label))?;
                    out.insert(k, v);
                }
            }
        }

        impl<'de, KS, VS> DeserializeSeed<'de> for MapSeedVisitor<'_, KS, VS>
        where
            KS: Copy + DeserializeSeed<'de>,
            KS::Value: Ord,
            VS: LabeledSeed<'de>,
        {
            type Value = BTreeMap<KS::Value, VS::Value>;

            #[inline]
            fn deserialize<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                deserializer.deserialize_map(self)
            }
        }

        deserialize_seed_prefixing_structural(
            deserializer,
            MapSeedVisitor(label, key_seed, val_seed),
            label,
        )
    }
}

fn deserialize_capped_map_with_label<'de, K, V, D>(
    deserializer: D,
    max: usize,
    label: FieldLabel<'_>,
) -> Result<BTreeMap<K, V>, D::Error>
where
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
    D: Deserializer<'de>,
{
    deserialize_capped_map_with_seeds(
        deserializer,
        max,
        label,
        LabeledItemSeed::<K, Plain>::new(label),
        LabeledItemSeed::<V, Plain>::new(label),
    )
}

/// Stream-deserialize a `BTreeMap<K, V>`, aborting on entry `max + 1` without
/// decoding tail entries and rejecting duplicate keys immediately.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a map, contains a duplicate
/// key, or has more than `max` entries.
pub fn deserialize_capped_map<'de, K, V, D>(
    deserializer: D,
    max: usize,
) -> Result<BTreeMap<K, V>, D::Error>
where
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
    D: Deserializer<'de>,
{
    deserialize_capped_map_with_label(deserializer, max, FieldLabel::None)
}

/// Explicit size-limited deserialization rule for a carried predicate.
///
/// `CAP_POLICY` has **no default**: every rule author must make an explicit
/// boundedness decision.
///
/// # Field labels
///
/// Verin passes a field's label wherever it can, including to the rule of an
/// item inside a collection. A reader may use the label only in error text:
/// for the same input, [`Self::deserialize_raw`],
/// [`Self::deserialize_raw_labeled`], and [`Self::deserialize_raw_field_label`]
/// must either succeed with the same value or all fail.
///
/// # Preserving identity
///
/// [`Refined<T, P>`] inherits [`WireInjective`] from `T`. When `T` carries
/// that marker, decoding the serialization of any value accepted by `P` must
/// either fail or return an equal value (for example, a trimming reader must
/// reject padded strings in its predicate).
///
/// # Joining string readers
///
/// [`And`] normally delegates decoding to whichever side declares the tighter
/// cap. The hidden constant `STR_READER` allows a string rule to expose a plain
/// capped reader that `And` may join with another rule's reader so the enforced
/// cap matches the intersected length set. [`StrRule`] sets it; custom rules
/// may omit it. A rule that sets `STR_READER` guarantees that:
///
/// - The reader's length set includes every value accepted by [`Predicate::check`].
/// - Within the cap, the reader accepts the same inputs and returns the same
///   values as [`Self::deserialize_raw`], [`Self::deserialize_raw_labeled`],
///   and [`Self::deserialize_raw_field_label`].
///
/// Beside a rule without `STR_READER`, `And` falls back to comparing and
/// enforcing each side's declared cap.
pub trait DeserializeRule<'de, T: Value>: Predicate<T> {
    /// Wire-input size limit enforced prior to or during deserialization.
    const CAP_POLICY: CapPolicy;

    /// Optional plain capped string reader that [`And`] may join with another
    /// rule's reader. See the trait documentation for the soundness contract.
    #[doc(hidden)]
    const STR_READER: Option<StrReader<T>> = None;

    /// Deserialize the raw carrier `T` while enforcing [`Self::CAP_POLICY`].
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if wire decoding fails or violates the cap.
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error>;

    /// Deserialize `T` attaching an optional field label to decode-limit errors
    /// while preserving native underlying `serde` syntax and EOF error categories.
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if wire decoding fails or violates the cap.
    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        _label: Option<&'static str>,
    ) -> Result<T, D::Error> {
        Self::deserialize_raw(deserializer)
    }

    /// Field-path-aware reader used by [`RefinedFieldSeed`] and
    /// [`DeserializeLabeled`] so nested model labels survive through delegated
    /// and custom rules while honoring custom `deserialize_raw_labeled`
    /// overrides by default.
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if wire decoding fails or violates the cap.
    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error> {
        Self::deserialize_raw_labeled(deserializer, label.leaf())
    }

    /// Optional capped string reader used only by checked deserialization paths
    /// to diagnose near-cap inputs with the predicate error while still
    /// rejecting every input exceeding the exact cap.
    #[doc(hidden)]
    #[must_use]
    #[inline]
    fn checked_str_reader() -> Option<StrReader<T>> {
        Self::STR_READER
    }
}

/// Plain capped string reader exposed by [`StrRule`] and joined by [`And`].
///
/// Joining two `StrReader`s intersects their length summaries so the wire cap
/// enforced during deserialization matches the reported `CAP_POLICY`.
#[doc(hidden)]
pub struct StrReader<T> {
    lens: StrLenCap,
    declared: StrCap,
    cap: StrCap,
    finish: fn(String) -> T,
}

impl<T> StrReader<T> {
    const fn and(self, other: &Self) -> Self {
        let lens = self.lens.intersect(other.lens);
        let declared = self.declared.tightest(other.declared);
        let cap = declared.tightest(lens.into_str_cap());
        Self { lens, declared, cap, finish: self.finish }
    }

    const fn at_declared_cap(self) -> Self {
        Self { cap: self.declared, ..self }
    }

    #[inline]
    fn read<'de, D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error> {
        deserialize_capped_string_with_label(deserializer, self.cap, label).map(self.finish)
    }
}

/// Sound compile-time length-set summary carried by [`StrCapPolicy`] so
/// conjunctions (`And`) eliminate infeasible byte-length alternatives (such as
/// `{1, 128} ∩ {130, 1} = {1}` or `([1..=2] ∪ [8..=9]) ∩ {1, 7} = {1}`) before
/// projecting to [`StrCap`].
///
/// Up to 4 disjoint byte-length intervals are preserved exactly; unions with
/// more than 4 disjoint byte intervals or disjoint character intervals
/// conservatively merge gaps so caps always remain sound upper bounds.
///
/// Conjunctions retain both byte and character constraints together so
/// grouping of single byte intervals, byte pairs, and character intervals does
/// not affect the resulting cap. Disjunctions reduce to a single unit while
/// remaining sound upper bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrLenCap {
    /// Explicitly unbounded string predicate.
    Uncapped,
    /// Contiguous UTF-8 byte interval `min..=max` (empty when `min > max`).
    BytesRange {
        /// Minimum admitted UTF-8 byte length.
        min: usize,
        /// Maximum admitted UTF-8 byte length.
        max: usize,
    },
    /// Exact two-element UTF-8 byte length set `{a, b}` (`a < b`).
    BytesPair(usize, usize),
    /// Sorted, disjoint, non-adjacent UTF-8 byte-length intervals (`2..=4`),
    /// retained across disjunctions so later conjunctions can prune eliminated
    /// gaps when at most 4 byte intervals remain.
    BytesIntervals {
        /// Number of active intervals in `ranges[..count as usize]`.
        count: u8,
        /// Active inclusive `(min, max)` byte-length intervals sorted ascending.
        ranges: [(usize, usize); 4],
    },
    /// Contiguous Unicode scalar count interval `min..=max` (empty when `min > max`).
    CharsRange {
        /// Minimum admitted Unicode scalar count.
        min: usize,
        /// Maximum admitted Unicode scalar count.
        max: usize,
    },
    /// Joint byte-length intervals and Unicode scalar count interval that must
    /// both hold simultaneously.
    BytesAndChars {
        /// Number of active intervals in `ranges[..count as usize]`.
        count: u8,
        /// Active inclusive `(min, max)` byte-length intervals sorted ascending.
        ranges: [(usize, usize); 4],
        /// Minimum admitted Unicode scalar count.
        min_chars: usize,
        /// Maximum admitted Unicode scalar count.
        max_chars: usize,
    },
}

const EMPTY_STR_LEN_CAP: StrLenCap = StrLenCap::BytesRange { min: 1, max: 0 };

const fn filter_byte_pair(a: usize, b: usize, min: usize, max: usize) -> StrLenCap {
    let keep_a = a >= min && a <= max;
    let keep_b = b >= min && b <= max;
    match (keep_a, keep_b) {
        (true, true) => StrLenCap::bytes_pair(a, b),
        (true, false) => StrLenCap::BytesRange { min: a, max: a },
        (false, true) => StrLenCap::BytesRange { min: b, max: b },
        (false, false) => EMPTY_STR_LEN_CAP,
    }
}

#[derive(Clone, Copy)]
enum BoundedLenCap {
    BytesRange { min: usize, max: usize },
    BytesPair(usize, usize),
    BytesIntervals { count: u8, ranges: [(usize, usize); 4] },
    CharsRange { min: usize, max: usize },
}

const fn clamp_interval_count(count: u8) -> usize {
    if count > 4 { 4 } else { count as usize }
}

const fn to_byte_ranges(cap: BoundedLenCap) -> ([(usize, usize); 4], usize) {
    match cap {
        BoundedLenCap::BytesRange { min, max } => {
            if min > max {
                ([(0, 0); 4], 0)
            } else {
                ([(min, max), (0, 0), (0, 0), (0, 0)], 1)
            }
        }
        BoundedLenCap::BytesPair(a, b) => {
            if a == b {
                ([(a, a), (0, 0), (0, 0), (0, 0)], 1)
            } else if a < b {
                ([(a, a), (b, b), (0, 0), (0, 0)], 2)
            } else {
                ([(b, b), (a, a), (0, 0), (0, 0)], 2)
            }
        }
        BoundedLenCap::BytesIntervals { count, ranges } => (ranges, clamp_interval_count(count)),
        BoundedLenCap::CharsRange { min, max } => {
            if min > max {
                ([(0, 0); 4], 0)
            } else {
                ([(min, max.saturating_mul(4)), (0, 0), (0, 0), (0, 0)], 1)
            }
        }
    }
}

const fn merge_byte_ranges(mut raw: [(usize, usize); 8], raw_len: usize) -> StrLenCap {
    let mut valid_len = 0_usize;
    let mut scan = 0_usize;
    while scan < raw_len {
        let cur = raw[scan];
        if cur.0 <= cur.1 {
            let mut pos = valid_len;
            while pos > 0 && raw[pos - 1].0 > cur.0 {
                raw[pos] = raw[pos - 1];
                pos -= 1;
            }
            raw[pos] = cur;
            valid_len += 1;
        }
        scan += 1;
    }
    if valid_len == 0 {
        return EMPTY_STR_LEN_CAP;
    }
    let mut merged = [(0_usize, 0_usize); 8];
    merged[0] = raw[0];
    let mut merged_len = 1_usize;
    let mut read_idx = 1_usize;
    while read_idx < valid_len {
        let next = raw[read_idx];
        if next.0 <= merged[merged_len - 1].1.saturating_add(1) {
            if next.1 > merged[merged_len - 1].1 {
                merged[merged_len - 1].1 = next.1;
            }
        } else {
            merged[merged_len] = next;
            merged_len += 1;
        }
        read_idx += 1;
    }
    while merged_len > 4 {
        let mut best_idx = 0_usize;
        let mut best_gap = merged[1].0 - merged[0].1;
        let mut gap_idx = 1_usize;
        while gap_idx + 1 < merged_len {
            let gap = merged[gap_idx + 1].0 - merged[gap_idx].1;
            if gap < best_gap {
                best_gap = gap;
                best_idx = gap_idx;
            }
            gap_idx += 1;
        }
        merged[best_idx].1 = merged[best_idx + 1].1;
        let mut shift_idx = best_idx + 1;
        while shift_idx + 1 < merged_len {
            merged[shift_idx] = merged[shift_idx + 1];
            shift_idx += 1;
        }
        merged_len -= 1;
    }
    #[allow(clippy::cast_possible_truncation)]
    from_byte_ranges([merged[0], merged[1], merged[2], merged[3]], merged_len as u8)
}

const fn from_byte_ranges(ranges: [(usize, usize); 4], count: u8) -> StrLenCap {
    if count == 1 {
        StrLenCap::BytesRange { min: ranges[0].0, max: ranges[0].1 }
    } else if count == 2 && ranges[0].0 == ranges[0].1 && ranges[1].0 == ranges[1].1 {
        StrLenCap::BytesPair(ranges[0].0, ranges[1].0)
    } else {
        StrLenCap::BytesIntervals { count, ranges }
    }
}

const fn union_byte_ranges(
    a: [(usize, usize); 4],
    na: usize,
    b: [(usize, usize); 4],
    nb: usize,
) -> StrLenCap {
    let mut raw = [(0_usize, 0_usize); 8];
    let mut i = 0_usize;
    while i < na {
        raw[i] = a[i];
        i += 1;
    }
    let mut j = 0_usize;
    while j < nb {
        raw[na + j] = b[j];
        j += 1;
    }
    merge_byte_ranges(raw, na + nb)
}

const fn intersect_byte_ranges(
    a: [(usize, usize); 4],
    na: usize,
    b: [(usize, usize); 4],
    nb: usize,
) -> StrLenCap {
    let mut out = [(0_usize, 0_usize); 8];
    let mut len = 0_usize;
    let mut i = 0_usize;
    let mut j = 0_usize;
    while i < na && j < nb {
        let lo = if a[i].0 >= b[j].0 { a[i].0 } else { b[j].0 };
        let hi = if a[i].1 <= b[j].1 { a[i].1 } else { b[j].1 };
        if lo <= hi {
            out[len] = (lo, hi);
            len += 1;
        }
        if a[i].1 < b[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    merge_byte_ranges(out, len)
}

impl StrLenCap {
    const fn into_bounded(self) -> Option<BoundedLenCap> {
        match self {
            Self::Uncapped => None,
            Self::BytesRange { min, max } => Some(BoundedLenCap::BytesRange { min, max }),
            Self::BytesPair(a, b) => Some(BoundedLenCap::BytesPair(a, b)),
            Self::BytesIntervals { count, ranges } => {
                Some(BoundedLenCap::BytesIntervals { count, ranges })
            }
            Self::CharsRange { min, max } => Some(BoundedLenCap::CharsRange { min, max }),
            Self::BytesAndChars { .. } => self.in_one_unit().into_bounded(),
        }
    }

    const fn units(self) -> (Self, Self) {
        match self {
            Self::CharsRange { .. } => (Self::Uncapped, self),
            Self::BytesAndChars { count, ranges, min_chars, max_chars } => (
                from_byte_ranges(ranges, count),
                Self::CharsRange { min: min_chars, max: max_chars },
            ),
            bytes => (bytes, Self::Uncapped),
        }
    }

    const fn in_one_unit(self) -> Self {
        let (bytes, chars) = self.units();
        chars.intersect_in_one_unit(bytes)
    }
    /// Construct a normalized two-element byte-length set `{a, b}`.
    #[must_use]
    pub const fn bytes_pair(a: usize, b: usize) -> Self {
        if a < b {
            Self::BytesPair(a, b)
        } else if b < a {
            Self::BytesPair(b, a)
        } else {
            Self::BytesRange { min: a, max: a }
        }
    }

    /// Lift a coarse [`StrCap`] upper bound into a [`StrLenCap`].
    #[must_use]
    pub const fn from_str_cap(cap: StrCap) -> Self {
        match cap {
            StrCap::Uncapped => Self::Uncapped,
            StrCap::Bytes(max) => Self::BytesRange { min: 0, max },
            StrCap::Chars(max) => Self::CharsRange { min: 0, max },
        }
    }

    /// Project this length-set summary into a wire-ingress [`StrCap`].
    #[must_use]
    pub const fn into_str_cap(self) -> StrCap {
        match self {
            Self::Uncapped => StrCap::Uncapped,
            Self::BytesRange { min, max } => {
                if min > max {
                    StrCap::Bytes(0)
                } else {
                    StrCap::Bytes(max)
                }
            }
            Self::BytesPair(a, b) => StrCap::Bytes(if a >= b { a } else { b }),
            Self::BytesIntervals { count, ranges } => {
                let n = clamp_interval_count(count);
                let mut best = 0_usize;
                let mut i = 0_usize;
                while i < n {
                    if ranges[i].0 <= ranges[i].1 {
                        best += ranges[i].1.saturating_sub(best);
                    }
                    i += 1;
                }
                StrCap::Bytes(best)
            }
            Self::CharsRange { min, max } => {
                if min > max {
                    StrCap::Bytes(0)
                } else {
                    StrCap::Chars(max)
                }
            }
            Self::BytesAndChars { .. } => self.in_one_unit().into_str_cap(),
        }
    }

    /// Intersect two length-set summaries under logical conjunction (`And`).
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        let (left_bytes, left_chars) = self.units();
        let (right_bytes, right_chars) = other.units();
        let bytes = left_bytes.intersect_in_one_unit(right_bytes);
        let chars = left_chars.intersect_in_one_unit(right_chars);
        let joined = bytes.intersect_in_one_unit(chars);
        let Self::CharsRange { min: min_chars, max: max_chars } = chars else {
            return joined;
        };
        let kept = if matches!(joined, Self::CharsRange { .. }) { bytes } else { joined };
        let Some(kept) = kept.into_bounded() else {
            return joined;
        };
        let (ranges, len) = to_byte_ranges(kept);
        if len == 0 {
            return EMPTY_STR_LEN_CAP;
        }
        #[allow(clippy::cast_possible_truncation)]
        Self::BytesAndChars { count: len as u8, ranges, min_chars, max_chars }
    }

    const fn intersect_in_one_unit(self, other: Self) -> Self {
        let Some(l) = self.into_bounded() else {
            return other;
        };
        let Some(r) = other.into_bounded() else {
            return self;
        };
        match (l, r) {
            (
                BoundedLenCap::BytesRange { min: a1, max: b1 },
                BoundedLenCap::BytesRange { min: a2, max: b2 },
            ) => Self::BytesRange {
                min: if a1 >= a2 { a1 } else { a2 },
                max: if b1 <= b2 { b1 } else { b2 },
            },
            (
                BoundedLenCap::CharsRange { min: a1, max: b1 },
                BoundedLenCap::CharsRange { min: a2, max: b2 },
            ) => Self::CharsRange {
                min: if a1 >= a2 { a1 } else { a2 },
                max: if b1 <= b2 { b1 } else { b2 },
            },
            (BoundedLenCap::BytesPair(a1, b1), BoundedLenCap::BytesPair(a2, b2)) => {
                let keep_a = a1 == a2 || a1 == b2;
                let keep_b = b1 == a2 || b1 == b2;
                match (keep_a, keep_b) {
                    (true, true) => Self::bytes_pair(a1, b1),
                    (true, false) => Self::BytesRange { min: a1, max: a1 },
                    (false, true) => Self::BytesRange { min: b1, max: b1 },
                    (false, false) => EMPTY_STR_LEN_CAP,
                }
            }
            (BoundedLenCap::BytesPair(a, b), BoundedLenCap::BytesRange { min, max })
            | (BoundedLenCap::BytesRange { min, max }, BoundedLenCap::BytesPair(a, b)) => {
                filter_byte_pair(a, b, min, max)
            }
            (BoundedLenCap::BytesPair(a, b), BoundedLenCap::CharsRange { min, max })
            | (BoundedLenCap::CharsRange { min, max }, BoundedLenCap::BytesPair(a, b)) => {
                if min > max {
                    EMPTY_STR_LEN_CAP
                } else {
                    filter_byte_pair(a, b, min, max.saturating_mul(4))
                }
            }
            (
                BoundedLenCap::BytesRange { min: bmin, max: bmax },
                BoundedLenCap::CharsRange { min: cmin, max: cmax },
            )
            | (
                BoundedLenCap::CharsRange { min: cmin, max: cmax },
                BoundedLenCap::BytesRange { min: bmin, max: bmax },
            ) => {
                if bmin > bmax || cmin > cmax {
                    return EMPTY_STR_LEN_CAP;
                }
                let c_bmax = cmax.saturating_mul(4);
                let eff_min = if bmin >= cmin { bmin } else { cmin };
                let eff_max = if bmax <= c_bmax { bmax } else { c_bmax };
                if eff_min > eff_max {
                    EMPTY_STR_LEN_CAP
                } else if bmax <= c_bmax {
                    Self::BytesRange { min: eff_min, max: bmax }
                } else {
                    let min_chars_from_bytes = eff_min.div_ceil(4);
                    Self::CharsRange {
                        min: if cmin >= min_chars_from_bytes { cmin } else { min_chars_from_bytes },
                        max: cmax,
                    }
                }
            }
            (left, right) => {
                let (la, nl) = to_byte_ranges(left);
                let (ra, nr) = to_byte_ranges(right);
                intersect_byte_ranges(la, nl, ra, nr)
            }
        }
    }

    /// Combine two length-set summaries under logical disjunction (`Or`).
    ///
    /// Preserves up to 4 disjoint byte-length intervals exactly; unions with
    /// more than 4 disjoint byte intervals or disjoint character intervals
    /// conservatively merge gaps into a sound over-approximation (never
    /// tighter than the true admitted length set).
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        let (Some(left), Some(right)) = (self.into_bounded(), other.into_bounded()) else {
            return Self::Uncapped;
        };
        match (left, right) {
            (BoundedLenCap::BytesRange { min, max }, _) if min > max => other.in_one_unit(),
            (_, BoundedLenCap::BytesRange { min, max }) if min > max => self.in_one_unit(),
            (BoundedLenCap::CharsRange { min, max }, _) if min > max => other.in_one_unit(),
            (_, BoundedLenCap::CharsRange { min, max }) if min > max => self.in_one_unit(),
            (
                BoundedLenCap::CharsRange { min: a1, max: b1 },
                BoundedLenCap::CharsRange { min: a2, max: b2 },
            ) => Self::CharsRange {
                min: if a1 <= a2 { a1 } else { a2 },
                max: if b1 >= b2 { b1 } else { b2 },
            },
            (l, r) => {
                let (la, nl) = to_byte_ranges(l);
                let (ra, nr) = to_byte_ranges(r);
                union_byte_ranges(la, nl, ra, nr)
            }
        }
    }
}

/// Explicit size-limit policy declaration for borrowed string predicates
/// (`Predicate<str>`).
pub trait StrCapPolicy: Predicate<str> {
    /// Wire-input decode limit enforced when deserializing owned `String` values.
    const CAP_POLICY: StrCap;

    /// Sound compile-time length-set summary used to tighten conjunctions
    /// without dropping valid lengths (exact for single intervals, byte pairs,
    /// and up to 4 disjoint byte intervals; conservatively merges gaps beyond
    /// 4 byte intervals or across disjoint character intervals).
    const LEN_CAP: StrLenCap = StrLenCap::from_str_cap(Self::CAP_POLICY);
}

impl<const MIN: usize, const MAX: usize> StrCapPolicy for LenBytes<MIN, MAX> {
    const CAP_POLICY: StrCap = StrCap::Bytes(MAX);
    const LEN_CAP: StrLenCap = StrLenCap::BytesRange { min: MIN, max: MAX };
}

impl<const A: usize, const B: usize> StrCapPolicy for LenBytesEither<A, B> {
    const CAP_POLICY: StrCap = StrCap::Bytes(if A >= B { A } else { B });
    const LEN_CAP: StrLenCap = StrLenCap::bytes_pair(A, B);
}

impl<const MIN: usize, const MAX: usize> StrCapPolicy for LenChars<MIN, MAX> {
    const CAP_POLICY: StrCap = StrCap::Chars(MAX);
    const LEN_CAP: StrLenCap = StrLenCap::CharsRange { min: MIN, max: MAX };
}

impl StrCapPolicy for NonEmpty {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl<C: CharPredicate> StrCapPolicy for EachChar<C> {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl StrCapPolicy for NormalRelativePath {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl StrCapPolicy for IsTrimmed {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl StrCapPolicy for IsAsciiTrimmed {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl StrCapPolicy for IsAsciiUppercase {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl StrCapPolicy for IsAsciiLowercase {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

#[cfg(feature = "regex")]
impl<P: RegexPattern> StrCapPolicy for MatchesRegex<P> {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

#[cfg(feature = "unicode")]
impl StrCapPolicy for IsNfc {
    const CAP_POLICY: StrCap = StrCap::Uncapped;
}

impl<L: StrCapPolicy, R: StrCapPolicy> StrCapPolicy for And<L, R> {
    const LEN_CAP: StrLenCap = L::LEN_CAP.intersect(R::LEN_CAP);
    const CAP_POLICY: StrCap = Self::LEN_CAP.into_str_cap();
}

impl<L: StrCapPolicy, R: StrCapPolicy> StrCapPolicy for Or<L, R> {
    const LEN_CAP: StrLenCap = L::LEN_CAP.union(R::LEN_CAP);
    const CAP_POLICY: StrCap = Self::LEN_CAP.into_str_cap();
}

impl<'de, P: StrCapPolicy> DeserializeRule<'de, String> for StrRule<P> {
    const CAP_POLICY: CapPolicy = P::CAP_POLICY.into_cap_policy();
    const STR_READER: Option<StrReader<String>> = Some(StrReader {
        lens: P::LEN_CAP,
        declared: P::CAP_POLICY,
        cap: P::CAP_POLICY,
        finish: core::convert::identity,
    });

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        deserialize_capped_string(deserializer, P::CAP_POLICY)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<String, D::Error> {
        deserialize_capped_string_with_label(
            deserializer,
            P::CAP_POLICY,
            FieldLabel::from_opt(label),
        )
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<String, D::Error> {
        deserialize_capped_string_with_label(deserializer, P::CAP_POLICY, label)
    }
}

/// Deserialize a normalized `Refined<String, StrRule<P>>` applying bounded
/// pre-allocation capping (with normalization slack) before running `N` and `P`.
///
/// The text before `N` runs can be at most 64 bytes or characters longer than
/// the cap of `P`. This function rejects longer input even if
/// [`Refined::try_new_normalized`] accepts it — both excessive padding and
/// dense combining-mark sequences can hit this limit (for example, 100 copies
/// of `"e\u{301}"` normalize to 100 NFC characters, which `LenChars<1, 100>`
/// allows, but take 200 characters before NFC against a 164-character ingress
/// cap). Normalize such text before serializing it.
///
/// # Errors
///
/// Returns a `serde` error on cap violation or domain validation failure.
pub fn deserialize_normalized_str<'de, N, P, D>(
    deserializer: D,
) -> Result<Refined<String, StrRule<P>>, D::Error>
where
    N: Normalize<String>,
    P: StrCapPolicy,
    P::Error: fmt::Display,
    D: Deserializer<'de>,
{
    let raw = deserialize_capped_string(deserializer, P::CAP_POLICY.with_normalization_slack())?;
    Refined::<String, StrRule<P>>::try_new_normalized::<N>(raw).map_err(de::Error::custom)
}

impl<'de, T, const MIN: i128, const MAX: i128> DeserializeRule<'de, T> for Within<MIN, MAX>
where
    T: Value + Numeric + Deserialize<'de>,
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        T::deserialize(deserializer)
    }
}

impl<'de, T, const MIN: i128> DeserializeRule<'de, T> for AtLeast<MIN>
where
    T: Value + Numeric + Deserialize<'de>,
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        T::deserialize(deserializer)
    }
}

impl<'de, T, const MAX: i128> DeserializeRule<'de, T> for AtMost<MAX>
where
    T: Value + Numeric + Deserialize<'de>,
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        T::deserialize(deserializer)
    }
}

impl<'de, const N: usize> DeserializeRule<'de, usize> for IndexBelow<N> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<usize, D::Error> {
        usize::deserialize(deserializer)
    }
}

fn deserialize_canonical_duration<'de, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<Duration, D::Error> {
    enum DurationField {
        Secs,
        Nanos,
    }

    struct DurationFieldVisitor;

    impl Visitor<'_> for DurationFieldVisitor {
        type Value = DurationField;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("`secs` or `nanos`")
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
            match value {
                "secs" => Ok(DurationField::Secs),
                "nanos" => Ok(DurationField::Nanos),
                other => Err(de::Error::unknown_field(other, &["secs", "nanos"])),
            }
        }
    }

    impl<'de> Deserialize<'de> for DurationField {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer.deserialize_identifier(DurationFieldVisitor)
        }
    }

    struct CanonicalDurationVisitor {
        human_readable: bool,
    }

    impl<'de> Visitor<'de> for CanonicalDurationVisitor {
        type Value = Duration;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a canonical duration object with `secs` and `nanos` (< 1_000_000_000)")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            if self.human_readable {
                return Err(de::Error::invalid_type(de::Unexpected::Seq, &self));
            }
            let secs: u64 =
                seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
            let nanos: u32 =
                seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
            if seq.next_element::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::invalid_length(3, &self));
            }
            if nanos >= 1_000_000_000 {
                return Err(de::Error::custom("duration nanos must be < 1_000_000_000"));
            }
            Ok(Duration::new(secs, nanos))
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut secs: Option<u64> = None;
            let mut nanos: Option<u32> = None;
            while let Some(key) = map.next_key::<DurationField>()? {
                match key {
                    DurationField::Secs => {
                        if secs.is_some() {
                            return Err(de::Error::duplicate_field("secs"));
                        }
                        secs = Some(map.next_value()?);
                    }
                    DurationField::Nanos => {
                        if nanos.is_some() {
                            return Err(de::Error::duplicate_field("nanos"));
                        }
                        let n: u32 = map.next_value()?;
                        if n >= 1_000_000_000 {
                            return Err(de::Error::custom(
                                "duration nanos must be < 1_000_000_000",
                            ));
                        }
                        nanos = Some(n);
                    }
                }
            }
            let secs = secs.ok_or_else(|| de::Error::missing_field("secs"))?;
            let nanos = nanos.ok_or_else(|| de::Error::missing_field("nanos"))?;
            Ok(Duration::new(secs, nanos))
        }
    }

    struct CanonicalDuration(Duration);

    impl<'de> Deserialize<'de> for CanonicalDuration {
        #[inline]
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let human_readable = deserializer.is_human_readable();
            deserializer
                .deserialize_struct(
                    "Duration",
                    &["secs", "nanos"],
                    CanonicalDurationVisitor { human_readable },
                )
                .map(Self)
        }
    }

    deserialize_with_label::<CanonicalDuration, D>(deserializer, label).map(|d| d.0)
}

impl<'de, const MIN_NANOS: u128, const MAX_NANOS: u128> DeserializeRule<'de, Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Duration, D::Error> {
        deserialize_canonical_duration(deserializer, label)
    }
}

impl<'de, const MIN_NANOS: u128> DeserializeRule<'de, Duration> for DurationAtLeast<MIN_NANOS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Duration, D::Error> {
        deserialize_canonical_duration(deserializer, label)
    }
}

impl<'de, const MAX_NANOS: u128> DeserializeRule<'de, Duration> for DurationAtMost<MAX_NANOS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Duration, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Duration, D::Error> {
        deserialize_canonical_duration(deserializer, label)
    }
}

impl<'de, T: Value + FloatCarrier + Deserialize<'de>> DeserializeRule<'de, T> for Finite {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        T::deserialize(deserializer)
    }
}

impl<
    'de,
    T: Value + FloatCarrier + Deserialize<'de>,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> DeserializeRule<'de, T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        T::deserialize(deserializer)
    }
}

#[cfg(feature = "chrono")]
fn deserialize_canonical_naive_date<'de, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<chrono::NaiveDate, D::Error> {
    struct CanonicalNaiveDateVisitor<'a>(FieldLabel<'a>);

    impl Visitor<'_> for CanonicalNaiveDateVisitor<'_> {
        type Value = chrono::NaiveDate;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a canonical ISO-8601 date string")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            check_str_cap(StrCap::Bytes(NAIVE_DATE_MAX_WIRE_LEN), v)
                .map_err(|msg| self.0.format_err(msg))?;
            parse_canonical_naive_date(v).map_err(|err| self.0.format_err(err))
        }
    }

    impl<'de> DeserializeSeed<'de> for CanonicalNaiveDateVisitor<'_> {
        type Value = chrono::NaiveDate;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<chrono::NaiveDate, D::Error> {
            deserializer.deserialize_str(self)
        }
    }

    deserialize_seed_prefixing_structural(deserializer, CanonicalNaiveDateVisitor(label), label)
}

#[cfg(feature = "chrono")]
impl<'de, const MIN_DAYS: i32, const MAX_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate>
    for DateInRange<MIN_DAYS, MAX_DAYS>
{
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        deserialize_canonical_naive_date(deserializer, label)
    }
}

#[cfg(feature = "chrono")]
impl<'de, const MIN_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate> for DateAtLeast<MIN_DAYS> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        deserialize_canonical_naive_date(deserializer, label)
    }
}

#[cfg(feature = "chrono")]
impl<'de, const MAX_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate> for DateAtMost<MAX_DAYS> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<chrono::NaiveDate, D::Error> {
        deserialize_canonical_naive_date(deserializer, label)
    }
}

#[cfg(feature = "decimal")]
struct NegSignStrVisitor<'a, V> {
    inner: V,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, V: Visitor<'de>> Visitor<'de> for NegSignStrVisitor<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.inner.expecting(f)
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        if v.starts_with('-') {
            *self.saw_neg_input = true;
        }
        self.inner.visit_str(v)
    }
}

#[cfg(feature = "decimal")]
struct NegSignStrDeserializer<'a, D> {
    inner: D,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, D: Deserializer<'de>> Deserializer<'de> for NegSignStrDeserializer<'_, D> {
    type Error = D::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_any(NegSignStrVisitor {
            inner: visitor,
            saw_neg_input: self.saw_neg_input,
        })
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_str(NegSignStrVisitor {
            inner: visitor,
            saw_neg_input: self.saw_neg_input,
        })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[cfg(feature = "decimal")]
struct NegSignValueSeed<'a, T> {
    seed: T,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, T: DeserializeSeed<'de>> DeserializeSeed<'de> for NegSignValueSeed<'_, T> {
    type Value = T::Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.seed.deserialize(NegSignStrDeserializer {
            inner: deserializer,
            saw_neg_input: self.saw_neg_input,
        })
    }
}

#[cfg(feature = "decimal")]
struct ArbitraryPrecisionMapAccess<'a, A> {
    inner: A,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, A: MapAccess<'de>> MapAccess<'de> for ArbitraryPrecisionMapAccess<'_, A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        self.inner.next_key_seed(seed)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        self.inner.next_value_seed(NegSignValueSeed { seed, saw_neg_input: self.saw_neg_input })
    }
}

#[cfg(feature = "decimal")]
struct CanonicalDecimalVisitorGuard<'a, V> {
    inner: V,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, V: Visitor<'de>> Visitor<'de> for CanonicalDecimalVisitorGuard<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.inner.expecting(f)
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        if !crate::boundary::decimal::is_canonical_decimal_str(v) {
            return Err(E::custom("invalid canonical decimal text"));
        }
        if v.starts_with('-') {
            *self.saw_neg_input = true;
        }
        self.inner.visit_str(v)
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        self.inner.visit_i64(v)
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        self.inner.visit_u64(v)
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        if v.is_sign_negative() {
            *self.saw_neg_input = true;
        }
        self.inner.visit_f64(v)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_map(ArbitraryPrecisionMapAccess {
            inner: map,
            saw_neg_input: self.saw_neg_input,
        })
    }
}

#[cfg(feature = "decimal")]
struct CanonicalDecimalDeserializer<'a, D> {
    inner: D,
    saw_neg_input: &'a mut bool,
}

#[cfg(feature = "decimal")]
impl<'de, D: Deserializer<'de>> Deserializer<'de> for CanonicalDecimalDeserializer<'_, D> {
    type Error = D::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_any(CanonicalDecimalVisitorGuard {
            inner: visitor,
            saw_neg_input: self.saw_neg_input,
        })
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_str(CanonicalDecimalVisitorGuard {
            inner: visitor,
            saw_neg_input: self.saw_neg_input,
        })
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_f64(CanonicalDecimalVisitorGuard {
            inner: visitor,
            saw_neg_input: self.saw_neg_input,
        })
    }

    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 char string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[cfg(feature = "decimal")]
fn deserialize_canonical_decimal<'de, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<rust_decimal::Decimal, D::Error> {
    struct CanonicalDecimal(rust_decimal::Decimal);

    impl<'de> Deserialize<'de> for CanonicalDecimal {
        #[inline]
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let mut saw_neg_input = false;
            let parsed = <rust_decimal::Decimal as Deserialize>::deserialize(
                CanonicalDecimalDeserializer {
                    inner: deserializer,
                    saw_neg_input: &mut saw_neg_input,
                },
            )?;
            if parsed.is_zero() && saw_neg_input {
                return Err(de::Error::custom(
                    crate::boundary::decimal::DecimalRangeError::IsNegZero,
                ));
            }
            Ok(Self(parsed))
        }
    }

    deserialize_with_label::<CanonicalDecimal, D>(deserializer, label).map(|d| d.0)
}

#[cfg(feature = "decimal")]
impl<'de, const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    DeserializeRule<'de, rust_decimal::Decimal>
    for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        deserialize_canonical_decimal(deserializer, label)
    }
}

#[cfg(feature = "decimal")]
impl<'de, const MAX_SCALE: u32> DeserializeRule<'de, rust_decimal::Decimal>
    for DecimalMaxScale<MAX_SCALE>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        deserialize_canonical_decimal(deserializer, label)
    }
}

/// Enforces the 2,048-byte URL cap and raw-wire lexical canonicality when
/// `HttpUrl`'s own `DeserializeRule` is selected (in a composed `And<L, R>`,
/// the tighter declared cap wins, equal caps select the left reader, and only
/// the selected reader performs raw decoding).
#[cfg(feature = "url")]
impl<'de> DeserializeRule<'de, url::Url> for HttpUrl {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(HTTP_URL_MAX_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<url::Url, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<url::Url, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<url::Url, D::Error> {
        let raw = deserialize_capped_string_with_label(
            deserializer,
            StrCap::Bytes(HTTP_URL_MAX_LEN),
            label,
        )?;
        let parsed =
            url::Url::parse(&raw).map_err(|_| label.format_err(HttpUrlError::InvalidUrl))?;
        check_http_url_parts(&parsed).map_err(|err| label.format_err(err))?;
        if !is_valid_http_url_wire(&raw) {
            return Err(label.format_err(HttpUrlError::NotCanonical));
        }
        Ok(parsed)
    }
}

#[cfg(feature = "uuid")]
impl<'de, const V: u8> DeserializeRule<'de, Uuid> for UuidVersion<V> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(UUID_STR_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Uuid, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Uuid, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Uuid, D::Error> {
        struct UuidBytesVisitor<'a>(FieldLabel<'a>);

        impl Visitor<'_> for UuidBytesVisitor<'_> {
            type Value = Uuid;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("a 16-byte RFC 9562 UUID")
            }

            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                let bytes: [u8; 16] = v.try_into().map_err(|_| {
                    self.0.format_err(format_args!(
                        "invalid length {}, expected a 16-byte RFC 9562 UUID",
                        v.len()
                    ))
                })?;
                Ok(Uuid::from_bytes(bytes))
            }
        }

        // Serde's content buffer (used by untagged, internally/adjacently tagged,
        // and flattened containers) always reports human-readable even when
        // replaying binary bytes, so accept either hyphenated text or 16 bytes
        // in human-readable mode while keeping direct binary reads byte-only.
        struct UuidReadableVisitor<'a, const V: u8>(FieldLabel<'a>);

        impl<const V: u8> Visitor<'_> for UuidReadableVisitor<'_, V> {
            type Value = Uuid;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("a hyphenated UUID string or 16 bytes")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                parse_uuid_version::<V>(v)
                    .map(Refined::into_inner)
                    .map_err(|err| self.0.format_err(err))
            }

            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                if v.len() == UUID_STR_LEN
                    && let Ok(text) = core::str::from_utf8(v)
                {
                    return self.visit_str(text);
                }
                UuidBytesVisitor(self.0).visit_bytes(v)
            }
        }

        if deserializer.is_human_readable() {
            deserializer.deserialize_string(UuidReadableVisitor::<V>(label))
        } else {
            deserializer.deserialize_bytes(UuidBytesVisitor(label))
        }
    }
}

impl<'de, T: Value + Deserialize<'de>, const MIN: usize, const MAX: usize>
    DeserializeRule<'de, Vec<T>> for LenItems<MIN, MAX>
{
    const CAP_POLICY: CapPolicy = CapPolicy::SeqItems(MAX);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::None)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Vec<T>, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Vec<T>, D::Error> {
        deserialize_capped_vec_with_overflow(
            deserializer,
            MAX,
            label,
            LabeledItemSeed::<T, Plain>::new(label),
            LenError { actual: MAX.saturating_add(1) },
        )
    }
}

/// Marker trait certifying that a [`DistinctChecker<T>`] projects a key whose
/// equality relation is preserved across `T`'s `serde` wire round-trip.
///
/// Opaque Rust projections (`distinct_by(key_fn)`) can inspect allocator
/// capacity (`Vec::capacity()`, `String::capacity()`), `#[serde(skip)]` fields,
/// or lossy wire representations (`Option<()>`, `Option<Option<T>>`,
/// non-finite floats). Keep uncertified `distinct_by` checks in memory, or opt
/// into `serde` only when key distinctness is guaranteed to survive the wire
/// format (via `distinct_by(key_fn, wire_key_preserving)` or a manual
/// `WireKeyPreserving` implementation on a custom `DistinctChecker`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not certify wire-preserved key distinctness (`verin::WireKeyPreserving<{T}>`)",
    label = "projected distinctness (`distinct_by`) `serde` requires key equality and distinctness to survive encode/decode",
    note = "opaque projections can inspect `Vec::capacity()`, `String::capacity()`, or `#[serde(skip)]` fields; keep `distinct_by` in memory, pass `wire_key_preserving` inside `distinct_by(...)`, or use `distinct` on a `WireInjective` element type"
)]
pub trait WireKeyPreserving<T: Value>: DistinctChecker<T> {}

/// Predicate-level contract gating [`Serialize`] on [`Refined<T, P>`] so
/// predicates with wire-injectivity requirements (such as [`Distinct`]) cannot
/// emit lossy wire representations that fail to round-trip back through
/// [`Deserialize`].
pub trait SerializeRule<T>: Predicate<T> {}

impl<S: StrCarrier, P: Predicate<str>> SerializeRule<S> for StrRule<P> {}
impl<T: Numeric, const MIN: i128, const MAX: i128> SerializeRule<T> for Within<MIN, MAX> {}
impl<T: Numeric, const MIN: i128> SerializeRule<T> for AtLeast<MIN> {}
impl<T: Numeric, const MAX: i128> SerializeRule<T> for AtMost<MAX> {}
impl<const N: usize> SerializeRule<usize> for IndexBelow<N> {}
impl<const MIN_NANOS: u128, const MAX_NANOS: u128> SerializeRule<Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
}
impl<const MIN_NANOS: u128> SerializeRule<Duration> for DurationAtLeast<MIN_NANOS> {}
impl<const MAX_NANOS: u128> SerializeRule<Duration> for DurationAtMost<MAX_NANOS> {}
impl<T: Value + FloatCarrier> SerializeRule<T> for Finite {}
impl<
    T: Value + FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> SerializeRule<T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
}
#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> SerializeRule<chrono::NaiveDate>
    for DateInRange<MIN_DAYS, MAX_DAYS>
{
}
#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32> SerializeRule<chrono::NaiveDate> for DateAtLeast<MIN_DAYS> {}
#[cfg(feature = "chrono")]
impl<const MAX_DAYS: i32> SerializeRule<chrono::NaiveDate> for DateAtMost<MAX_DAYS> {}
#[cfg(feature = "decimal")]
impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    SerializeRule<rust_decimal::Decimal>
    for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
}
#[cfg(feature = "decimal")]
impl<const MAX_SCALE: u32> SerializeRule<rust_decimal::Decimal> for DecimalMaxScale<MAX_SCALE> {}
#[cfg(feature = "url")]
impl SerializeRule<url::Url> for HttpUrl {}
#[cfg(feature = "uuid")]
impl<const V: u8> SerializeRule<Uuid> for UuidVersion<V> {}
impl<T: Value, const MIN: usize, const MAX: usize> SerializeRule<Vec<T>> for LenItems<MIN, MAX> {}
impl<T: Value + Ord + WireInjective> SerializeRule<Vec<T>> for Distinct {}
impl<T: Value, C: WireKeyPreserving<T>> SerializeRule<Vec<T>> for DistinctBy<C> {}
impl<K: Value + Ord, V: Value, const MIN: usize, const MAX: usize> SerializeRule<BTreeMap<K, V>>
    for LenEntries<MIN, MAX>
{
}
impl<T: Value, L: SerializeRule<T>, R: SerializeRule<T>> SerializeRule<T> for And<L, R> {}
impl<T: Value, L: SerializeRule<T>, R: SerializeRule<T>> SerializeRule<T> for Or<L, R> {}

impl<'de, T: Value + Ord + WireInjective + Deserialize<'de>> DeserializeRule<'de, Vec<T>>
    for Distinct
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        Vec::<T>::deserialize(deserializer)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Vec<T>, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Vec<T>, D::Error> {
        deserialize_vec_with_seed(deserializer, label, LabeledItemSeed::<T, Plain>::new(label))
    }
}

impl<'de, T: Value + Deserialize<'de>, C: WireKeyPreserving<T>> DeserializeRule<'de, Vec<T>>
    for DistinctBy<C>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        Vec::<T>::deserialize(deserializer)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<Vec<T>, D::Error> {
        Self::deserialize_raw_field_label(deserializer, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Vec<T>, D::Error> {
        deserialize_vec_with_seed(deserializer, label, LabeledItemSeed::<T, Plain>::new(label))
    }
}

impl<
    'de,
    K: Value + Ord + Deserialize<'de>,
    V: Value + Deserialize<'de>,
    const MIN: usize,
    const MAX: usize,
> DeserializeRule<'de, BTreeMap<K, V>> for LenEntries<MIN, MAX>
{
    const CAP_POLICY: CapPolicy = CapPolicy::MapEntries(MAX);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error> {
        deserialize_capped_map(deserializer, MAX)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<BTreeMap<K, V>, D::Error> {
        deserialize_capped_map_with_label(deserializer, MAX, FieldLabel::from_opt(label))
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<BTreeMap<K, V>, D::Error> {
        deserialize_capped_map_with_label(deserializer, MAX, label)
    }
}

#[inline]
fn choose_rule_fn<F>(use_left: bool, left: F, right: F) -> F {
    if use_left { left } else { right }
}

const fn declared_policy<'de, T: Value, P: DeserializeRule<'de, T>>() -> CapPolicy {
    declared_or(P::STR_READER.as_ref(), P::CAP_POLICY)
}

const fn declared_or<T>(reader: Option<&StrReader<T>>, custom: CapPolicy) -> CapPolicy {
    match reader {
        Some(reader) => reader.declared.into_cap_policy(),
        None => custom,
    }
}

fn reads_left<'de, T, L, R>() -> bool
where
    T: Value,
    L: DeserializeRule<'de, T>,
    R: DeserializeRule<'de, T>,
{
    let left = declared_policy::<T, L>();
    left.tightest(declared_policy::<T, R>()) == left
}

fn and_reader<'de, T, L, R>() -> Option<StrReader<T>>
where
    T: Value,
    L: DeserializeRule<'de, T>,
    R: DeserializeRule<'de, T>,
{
    <And<L, R> as DeserializeRule<'de, T>>::STR_READER.or_else(|| {
        choose_rule_fn(reads_left::<T, L, R>(), L::STR_READER, R::STR_READER)
            .map(StrReader::at_declared_cap)
    })
}

fn read_or<'de, T, D: Deserializer<'de>>(
    reader: Option<StrReader<T>>,
    deserializer: D,
    label: FieldLabel<'_>,
    custom: &dyn Fn(D) -> Result<T, D::Error>,
) -> Result<T, D::Error> {
    match reader {
        Some(reader) => reader.read(deserializer, label),
        None => custom(deserializer),
    }
}

fn read_with_slack_or<'de, T, D: Deserializer<'de>>(
    reader: Option<StrReader<T>>,
    deserializer: D,
    label: FieldLabel<'_>,
    custom: &dyn Fn(D) -> Result<T, D::Error>,
) -> Result<(T, Option<&'static str>), D::Error> {
    match reader {
        Some(reader) => {
            let raw = deserialize_capped_string_with_label(
                deserializer,
                reader.cap.with_normalization_slack(),
                label,
            )?;
            let cap_err = check_str_cap(reader.cap, &raw).err();
            Ok(((reader.finish)(raw), cap_err))
        }
        None => Ok((custom(deserializer)?, None)),
    }
}

impl<'de, T, L, R> DeserializeRule<'de, T> for And<L, R>
where
    T: Value,
    L: DeserializeRule<'de, T>,
    R: DeserializeRule<'de, T>,
{
    const CAP_POLICY: CapPolicy = match Self::STR_READER {
        Some(reader) => reader.cap.into_cap_policy(),
        None => declared_policy::<T, L>().tightest(declared_policy::<T, R>()),
    };
    const STR_READER: Option<StrReader<T>> = match (L::STR_READER, R::STR_READER) {
        (Some(left), Some(right)) => Some(left.and(&right)),
        _ => None,
    };

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        let decode: fn(D) -> Result<T, D::Error> =
            choose_rule_fn(reads_left::<T, L, R>(), L::deserialize_raw, R::deserialize_raw);
        read_or(and_reader::<T, L, R>(), deserializer, FieldLabel::None, &decode)
    }

    #[inline]
    fn deserialize_raw_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: Option<&'static str>,
    ) -> Result<T, D::Error> {
        let decode: fn(D, Option<&'static str>) -> Result<T, D::Error> = choose_rule_fn(
            reads_left::<T, L, R>(),
            L::deserialize_raw_labeled,
            R::deserialize_raw_labeled,
        );
        read_or(and_reader::<T, L, R>(), deserializer, FieldLabel::from_opt(label), &|de| {
            decode(de, label)
        })
    }

    #[inline]
    fn deserialize_raw_field_label<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error> {
        let decode: fn(D, FieldLabel<'_>) -> Result<T, D::Error> = choose_rule_fn(
            reads_left::<T, L, R>(),
            L::deserialize_raw_field_label,
            R::deserialize_raw_field_label,
        );
        read_or(and_reader::<T, L, R>(), deserializer, label, &|de| decode(de, label))
    }

    #[inline]
    fn checked_str_reader() -> Option<StrReader<T>> {
        Self::STR_READER.or_else(|| {
            choose_rule_fn(
                reads_left::<T, L, R>(),
                L::checked_str_reader(),
                R::checked_str_reader(),
            )
            .map(StrReader::at_declared_cap)
        })
    }
}

impl<T: Value + Serialize, P: SerializeRule<T>> Serialize for Refined<T, P> {
    #[inline]
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_inner().serialize(serializer)
    }
}

impl<'de, T, P> Deserialize<'de> for Refined<T, P>
where
    T: Value,
    P: DeserializeRule<'de, T>,
    P::Error: fmt::Display,
{
    #[inline]
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::deserialize_labeled(deserializer, FieldLabel::None)
    }
}

/// Internal trait implemented by Verin's generated domains, closed sets,
/// models, [`Refined`], and standard containers so enclosing `#[verin::model]`
/// readers carry field identity into delegated readers without altering native
/// Serde syntax/EOF error categories.
#[doc(hidden)]
pub trait DeserializeLabeled<'de>: Sized {
    /// Deserialize `Self`, prefixing domain and ingress-cap errors with `label`.
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if decoding fails or violates a domain invariant.
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error>;
}

impl<'de, T, P> DeserializeLabeled<'de> for Refined<T, P>
where
    T: Value,
    P: DeserializeRule<'de, T>,
    P::Error: fmt::Display,
{
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        struct RawRuleSeed<'a, T, P>(FieldLabel<'a>, PhantomData<fn() -> (T, P)>);

        impl<'de, T: Value, P: DeserializeRule<'de, T>> DeserializeSeed<'de> for RawRuleSeed<'_, T, P> {
            type Value = (T, Option<&'static str>);

            #[inline]
            fn deserialize<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                read_with_slack_or(P::checked_str_reader(), deserializer, self.0, &|de| {
                    P::deserialize_raw_field_label(de, self.0)
                })
            }
        }

        let (raw, cap_err) = deserialize_seed_prefixing_structural(
            deserializer,
            RawRuleSeed::<T, P>(label, PhantomData),
            label,
        )?;
        let refined = Self::try_new(raw).map_err(|err| label.format_err(err))?;
        if let Some(msg) = cap_err {
            return Err(label.format_err(msg));
        }
        Ok(refined)
    }
}

/// Marker selecting [`DeserializeLabeled`] for a field reader.
#[doc(hidden)]
pub struct Labeled;

/// Marker selecting general [`Deserialize`] wrapped with [`FieldLabel`] propagation.
#[doc(hidden)]
pub struct Plain;

/// Seed carrying [`FieldLabel`] and a type-level read `Mode` across map levels
/// and wrapper containers.
#[doc(hidden)]
pub struct LabeledItemSeed<'a, T, Mode = Labeled> {
    label: FieldLabel<'a>,
    _marker: PhantomData<fn() -> (T, Mode)>,
}

impl<T, Mode> Clone for LabeledItemSeed<'_, T, Mode> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, Mode> Copy for LabeledItemSeed<'_, T, Mode> {}

impl<'a, T, Mode> LabeledItemSeed<'a, T, Mode> {
    #[inline]
    const fn new(label: FieldLabel<'a>) -> Self {
        Self { label, _marker: PhantomData }
    }
}

impl<'de, T: DeserializeLabeled<'de>> DeserializeSeed<'de> for LabeledItemSeed<'_, T> {
    type Value = T;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        T::deserialize_labeled(deserializer, self.label)
    }
}

impl<'de, T: DeserializeLabeled<'de>> LabeledSeed<'de> for LabeledItemSeed<'_, T> {
    type Value = T;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        T::deserialize_labeled(deserializer, label)
    }
}

macro_rules! impl_deserialize_labeled_leaf {
    ($($ty:ty),* $(,)?) => {
        $(
            impl<'de> DeserializeLabeled<'de> for $ty {
                #[inline]
                fn deserialize_labeled<D: Deserializer<'de>>(
                    deserializer: D,
                    label: FieldLabel<'_>,
                ) -> Result<Self, D::Error> {
                    deserialize_seed_prefixing_structural(deserializer, PhantomData::<Self>, label)
                }
            }
        )*
    };
}

#[cfg(any(feature = "url", feature = "uuid", feature = "chrono"))]
macro_rules! impl_deserialize_labeled_wrapped {
    ($($ty:ty),* $(,)?) => {
        $(
            impl<'de> DeserializeLabeled<'de> for $ty {
                #[inline]
                fn deserialize_labeled<D: Deserializer<'de>>(
                    deserializer: D,
                    label: FieldLabel<'_>,
                ) -> Result<Self, D::Error> {
                    deserialize_with_label(deserializer, label)
                }
            }
        )*
    };
}

impl_deserialize_labeled_leaf!(
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64,
    (),
    Box<str>,
    String,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
);

impl<'de> DeserializeLabeled<'de> for Duration {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_canonical_duration(deserializer, label)
    }
}

impl<'de, T: ?Sized> DeserializeLabeled<'de> for PhantomData<T> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_seed_prefixing_structural(deserializer, PhantomData::<Self>, label)
    }
}

#[cfg(feature = "decimal")]
impl<'de> DeserializeLabeled<'de> for rust_decimal::Decimal {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_canonical_decimal(deserializer, label)
    }
}
#[cfg(feature = "url")]
impl_deserialize_labeled_wrapped!(url::Url);
#[cfg(feature = "uuid")]
impl_deserialize_labeled_wrapped!(Uuid);
#[cfg(feature = "chrono")]
impl_deserialize_labeled_wrapped!(chrono::NaiveDate);

struct OptionVisitor<S>(S);

impl<'de, S: DeserializeSeed<'de>> Visitor<'de> for OptionVisitor<S> {
    type Value = Option<S::Value>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("option")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.0.deserialize(deserializer).map(Some)
    }
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for OptionVisitor<S> {
    type Value = Option<S::Value>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de, T: DeserializeLabeled<'de>> DeserializeLabeled<'de> for Option<T> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_seed_prefixing_structural(
            deserializer,
            OptionVisitor(LabeledItemSeed::<T>::new(label)),
            label,
        )
    }
}

impl<'de, T: DeserializeLabeled<'de>> DeserializeLabeled<'de> for Box<T> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        T::deserialize_labeled(deserializer, label).map(Self::new)
    }
}

impl<'de, T: DeserializeLabeled<'de>> DeserializeLabeled<'de> for Box<[T]> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        Vec::<T>::deserialize_labeled(deserializer, label).map(Vec::into_boxed_slice)
    }
}

impl<'de, T: ?Sized + ToOwned> DeserializeLabeled<'de> for Cow<'_, T>
where
    T::Owned: DeserializeLabeled<'de>,
{
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        T::Owned::deserialize_labeled(deserializer, label).map(Cow::Owned)
    }
}

impl<'de, T: DeserializeLabeled<'de>> DeserializeLabeled<'de> for Vec<T> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_vec_with_seed(deserializer, label, LabeledItemSeed::<T>::new(label))
    }
}

fn deserialize_set_with_seed<'de, S, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    seed: S,
) -> Result<BTreeSet<S::Value>, D::Error>
where
    S: LabeledSeed<'de>,
    S::Value: Ord,
    D: Deserializer<'de>,
{
    struct SetVisitor<'a, S>(FieldLabel<'a>, S);

    impl<'de, S> Visitor<'de> for SetVisitor<'_, S>
    where
        S: LabeledSeed<'de>,
        S::Value: Ord,
    {
        type Value = BTreeSet<S::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence of unique elements")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeSet::new();
            let mut idx = 0usize;
            while let Some(item) = seq.next_element_seed(SeedAt(self.1, self.0.index(idx)))? {
                if !out.insert(item) {
                    return Err(self
                        .0
                        .format_err(format_args!("duplicate set element at index {idx}")));
                }
                idx += 1;
            }
            Ok(out)
        }
    }

    impl<'de, S: LabeledSeed<'de>> DeserializeSeed<'de> for SetVisitor<'_, S>
    where
        S::Value: Ord,
    {
        type Value = BTreeSet<S::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<BTreeSet<S::Value>, D::Error> {
            deserializer.deserialize_seq(self)
        }
    }

    deserialize_seed_prefixing_structural(deserializer, SetVisitor(label, seed), label)
}

impl<'de, T: DeserializeLabeled<'de> + Ord> DeserializeLabeled<'de> for BTreeSet<T> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_set_with_seed(deserializer, label, LabeledItemSeed::<T>::new(label))
    }
}

struct ClosedSetKeySeed<'a, K> {
    max_bytes: usize,
    label: FieldLabel<'a>,
    _key: PhantomData<fn() -> K>,
}

impl<'a, K> ClosedSetKeySeed<'a, K> {
    const fn new(max_bytes: usize, label: FieldLabel<'a>) -> Self {
        Self { max_bytes, label, _key: PhantomData }
    }
}

impl<'de, K: ClosedSet> DeserializeSeed<'de> for ClosedSetKeySeed<'_, K> {
    type Value = K;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserialize_closed_set_with_label(deserializer, self.max_bytes, self.label)
    }
}

fn max_closed_set_key_bytes<K: ClosedSet>() -> usize {
    K::members().iter().map(|m| m.as_str().len()).fold(0, usize::max)
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: Serialize> Serialize for TotalMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(K::COUNT))?;
        for &member in K::members() {
            map.serialize_entry(member.as_str(), self.get(member))?;
        }
        map.end()
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
fn deserialize_total_map_with_seed<'de, K, VS, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    val_seed: VS,
) -> Result<TotalMap<K, VS::Value>, D::Error>
where
    K: ClosedSet,
    VS: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    struct TotalMapVisitor<'a, K, VS> {
        label: FieldLabel<'a>,
        val_seed: VS,
        _key: PhantomData<fn() -> K>,
    }

    impl<'de, K: ClosedSet, VS: LabeledSeed<'de>> Visitor<'de> for TotalMapVisitor<'_, K, VS> {
        type Value = TotalMap<K, VS::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a map containing every closed-set key exactly once")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let max_key_bytes = max_closed_set_key_bytes::<K>();
            let mut slots: Vec<Option<VS::Value>> = (0..K::COUNT).map(|_| None).collect();
            while let Some(key) =
                map.next_key_seed(ClosedSetKeySeed::<K>::new(max_key_bytes, self.label))?
            {
                let idx = key.index();
                if slots[idx].is_some() {
                    return Err(self.label.duplicate_field(key.as_str()));
                }
                let value =
                    map.next_value_seed(SeedAt(self.val_seed, self.label.key(key.as_str())))?;
                slots[idx] = Some(value);
            }
            let mut values = Vec::with_capacity(K::COUNT);
            for (&member, slot) in K::members().iter().zip(slots) {
                match slot {
                    Some(value) => values.push(value),
                    None => return Err(self.label.missing_field(member.as_str())),
                }
            }
            Ok(TotalMap::from_ordered_values(values))
        }
    }

    impl<'de, K: ClosedSet, VS: LabeledSeed<'de>> DeserializeSeed<'de> for TotalMapVisitor<'_, K, VS> {
        type Value = TotalMap<K, VS::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_map(self)
        }
    }

    deserialize_seed_deferring_label(
        deserializer,
        label,
        TotalMapVisitor { label: FieldLabel::None, val_seed, _key: PhantomData },
        TotalMapVisitor { label, val_seed, _key: PhantomData },
    )
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<'de, K: ClosedSet, V: DeserializeLabeled<'de>> DeserializeLabeled<'de> for TotalMap<K, V> {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_total_map_with_seed(deserializer, label, LabeledItemSeed::<V>::new(label))
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<'de, K: ClosedSet, V: Deserialize<'de>> Deserialize<'de> for TotalMap<K, V> {
    #[inline]
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_total_map_with_seed(
            deserializer,
            FieldLabel::None,
            LabeledItemSeed::<V, Plain>::new(FieldLabel::None),
        )
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: ClosedSet + VerusClosedSet, V: Serialize> Serialize for TotalMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(K::COUNT))?;
        for &member in K::members() {
            map.serialize_entry(member.as_str(), self.get(member))?;
        }
        map.end()
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
fn deserialize_total_map_with_seed<'de, K, VS, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    val_seed: VS,
) -> Result<TotalMap<K, VS::Value>, D::Error>
where
    K: ClosedSet + VerusClosedSet,
    VS: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    struct TotalMapVisitor<'a, K, VS> {
        label: FieldLabel<'a>,
        val_seed: VS,
        _key: PhantomData<fn() -> K>,
    }

    impl<'de, K: ClosedSet + VerusClosedSet, VS: LabeledSeed<'de>> Visitor<'de>
        for TotalMapVisitor<'_, K, VS>
    {
        type Value = TotalMap<K, VS::Value>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a map containing every closed-set key exactly once")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let max_key_bytes = max_closed_set_key_bytes::<K>();
            let mut seen = alloc::vec![false; K::COUNT];
            let mut pairs = Vec::with_capacity(K::COUNT);
            while let Some(key) =
                map.next_key_seed(ClosedSetKeySeed::<K>::new(max_key_bytes, self.label))?
            {
                let idx = key.index();
                if seen[idx] {
                    return Err(self.label.duplicate_field(key.as_str()));
                }
                let value =
                    map.next_value_seed(SeedAt(self.val_seed, self.label.key(key.as_str())))?;
                seen[idx] = true;
                pairs.push((key, value));
            }
            for &member in K::members() {
                if !seen[member.index()] {
                    return Err(self.label.missing_field(member.as_str()));
                }
            }
            TotalMap::verus_try_from_pairs(pairs).map_err(|err| self.label.format_err(err))
        }
    }

    impl<'de, K: ClosedSet + VerusClosedSet, VS: LabeledSeed<'de>> DeserializeSeed<'de>
        for TotalMapVisitor<'_, K, VS>
    {
        type Value = TotalMap<K, VS::Value>;

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_map(self)
        }
    }

    deserialize_seed_deferring_label(
        deserializer,
        label,
        TotalMapVisitor { label: FieldLabel::None, val_seed, _key: PhantomData },
        TotalMapVisitor { label, val_seed, _key: PhantomData },
    )
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<'de, K: ClosedSet + VerusClosedSet, V: DeserializeLabeled<'de>> DeserializeLabeled<'de>
    for TotalMap<K, V>
{
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_total_map_with_seed(deserializer, label, LabeledItemSeed::<V>::new(label))
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<'de, K: ClosedSet + VerusClosedSet, V: Deserialize<'de>> Deserialize<'de> for TotalMap<K, V> {
    #[inline]
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_total_map_with_seed(
            deserializer,
            FieldLabel::None,
            LabeledItemSeed::<V, Plain>::new(FieldLabel::None),
        )
    }
}

impl<'de, K: DeserializeLabeled<'de> + Ord, V: DeserializeLabeled<'de>> DeserializeLabeled<'de>
    for BTreeMap<K, V>
{
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_map_with_policy_and_seeds(
            deserializer,
            CapPolicy::Uncapped,
            label,
            LabeledItemSeed::<K>::new(label),
            LabeledItemSeed::<V>::new(label),
        )
    }
}

fn deserialize_array_with_seed<'de, S, D, const N: usize>(
    deserializer: D,
    label: FieldLabel<'_>,
    seed: S,
) -> Result<[S::Value; N], D::Error>
where
    S: LabeledSeed<'de>,
    D: Deserializer<'de>,
{
    struct ArrayVisitor<'a, S, const N: usize>(FieldLabel<'a>, S);

    impl<'de, S: LabeledSeed<'de>, const N: usize> Visitor<'de> for ArrayVisitor<'_, S, N> {
        type Value = [S::Value; N];

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "an array of length {N}")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            // Select the reader at compile time so large arrays never need
            // a stack frame for the temporary slots.
            let read: fn(Self, A) -> _ = const {
                if core::mem::size_of::<Option<S::Value>>().saturating_mul(N) <= 256 {
                    Self::read_inline::<A>
                } else {
                    Self::read_vec::<A>
                }
            };
            read(self, seq)
        }
    }

    impl<S, const N: usize> ArrayVisitor<'_, S, N> {
        fn read_inline<'de, A: SeqAccess<'de>>(self, mut seq: A) -> Result<[S::Value; N], A::Error>
        where
            S: LabeledSeed<'de>,
        {
            let mut items = [const { None }; N];
            for (i, slot) in items.iter_mut().enumerate() {
                let Some(item) = seq.next_element_seed(SeedAt(self.1, self.0.index(i)))? else {
                    return Err(de::Error::invalid_length(i, &self));
                };
                *slot = Some(item);
            }
            // Every slot was filled, or we returned the first error.
            Ok(items.map(Option::unwrap))
        }

        fn read_vec<'de, A: SeqAccess<'de>>(self, mut seq: A) -> Result<[S::Value; N], A::Error>
        where
            S: LabeledSeed<'de>,
        {
            #[cfg(test)]
            ARRAY_BUFFERS.with(|n| n.set(n.get() + 1));
            let mut out = Vec::with_capacity(N.min(64));
            while out.len() < N {
                match seq.next_element_seed(SeedAt(self.1, self.0.index(out.len())))? {
                    Some(item) => out.push(item),
                    None => break,
                }
            }
            out.try_into().map_err(|v: Vec<S::Value>| de::Error::invalid_length(v.len(), &self))
        }
    }

    impl<'de, S: LabeledSeed<'de>, const N: usize> DeserializeSeed<'de> for ArrayVisitor<'_, S, N> {
        type Value = [S::Value; N];

        #[inline]
        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<[S::Value; N], D::Error> {
            deserializer.deserialize_tuple(N, self)
        }
    }

    deserialize_seed_prefixing_structural(deserializer, ArrayVisitor::<S, N>(label, seed), label)
}

impl<'de, T: DeserializeLabeled<'de>, const N: usize> DeserializeLabeled<'de> for [T; N] {
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_array_with_seed(deserializer, label, LabeledItemSeed::<T>::new(label))
    }
}

/// Reads a tuple using one `DeserializeSeed` per position so each element can
/// select the reader its own type supports.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TupleSeeds<S>(pub S);

/// Extracts the element type at `POS` from a tuple supported by `Value`.
/// Generated model readers name each element through the field's type alias so
/// macro-hidden caller types never resolve to generated Serde identifiers.
#[doc(hidden)]
pub trait TupleElem<const POS: usize> {
    /// Element type at `POS`.
    type Elem;
}

macro_rules! impl_tuple_elem {
    (@one ($($all:ident),+) $idx:tt $ty:ident) => {
        impl<$($all),+> TupleElem<$idx> for ($($all,)+) {
            type Elem = $ty;
        }
    };
    ($all:tt => $($idx:tt: $ty:ident),+) => {
        $(impl_tuple_elem!(@one $all $idx $ty);)+
    };
}

macro_rules! impl_tuple_readers {
    ($len:expr => $($idx:tt : $ty:ident),+ $(,)?) => {
        impl_tuple_elem!(($($ty),+) => $($idx: $ty),+);

        impl<'de, $($ty: DeserializeSeed<'de> + Copy),+> Visitor<'de> for TupleSeeds<($($ty,)+)> {
            type Value = ($($ty::Value,)+);

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "a tuple of size {}", $len)
            }

            fn visit_seq<SeqA: SeqAccess<'de>>(
                self,
                mut seq: SeqA,
            ) -> Result<Self::Value, SeqA::Error> {
                Ok((
                    $(
                        match seq.next_element_seed(self.0.$idx)? {
                            Some(v) => v,
                            None => return Err(de::Error::invalid_length($idx, &self)),
                        },
                    )+
                ))
            }
        }

        impl<'de, $($ty: DeserializeSeed<'de> + Copy),+> DeserializeSeed<'de>
            for TupleSeeds<($($ty,)+)>
        {
            type Value = ($($ty::Value,)+);

            #[inline]
            fn deserialize<De: Deserializer<'de>>(
                self,
                deserializer: De,
            ) -> Result<Self::Value, De::Error> {
                deserializer.deserialize_tuple($len, self)
            }
        }

        impl<'de, $($ty: DeserializeLabeled<'de>),+> DeserializeLabeled<'de> for ($($ty,)+) {
            #[inline]
            fn deserialize_labeled<De: Deserializer<'de>>(
                deserializer: De,
                label: FieldLabel<'_>,
            ) -> Result<Self, De::Error> {
                deserialize_seed_prefixing_structural(
                    deserializer,
                    TupleSeeds(($(LabeledItemSeed::<$ty>::new(label.index($idx)),)+)),
                    label,
                )
            }
        }
    };
}

// Match every tuple width supported by `Value`.
impl_tuple_readers!(1 => 0: T0);
impl_tuple_readers!(2 => 0: T0, 1: T1);
impl_tuple_readers!(3 => 0: T0, 1: T1, 2: T2);
impl_tuple_readers!(4 => 0: T0, 1: T1, 2: T2, 3: T3);
impl_tuple_readers!(5 => 0: T0, 1: T1, 2: T2, 3: T3, 4: T4);
impl_tuple_readers!(6 => 0: T0, 1: T1, 2: T2, 3: T3, 4: T4, 5: T5);
impl_tuple_readers!(7 => 0: T0, 1: T1, 2: T2, 3: T3, 4: T4, 5: T5, 6: T6);
impl_tuple_readers!(8 => 0: T0, 1: T1, 2: T2, 3: T3, 4: T4, 5: T5, 6: T6, 7: T7);

enum ResultVariant {
    Ok,
    Err,
}

impl<'de> Deserialize<'de> for ResultVariant {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct VariantVisitor;

        impl Visitor<'_> for VariantVisitor {
            type Value = ResultVariant;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("`Ok` or `Err`")
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                match v {
                    0 => Ok(ResultVariant::Ok),
                    1 => Ok(ResultVariant::Err),
                    _ => Err(de::Error::invalid_value(
                        de::Unexpected::Unsigned(v),
                        &"variant index 0 <= i < 2",
                    )),
                }
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                match v {
                    "Ok" => Ok(ResultVariant::Ok),
                    "Err" => Ok(ResultVariant::Err),
                    _ => Err(de::Error::unknown_variant(v, &["Ok", "Err"])),
                }
            }

            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                match core::str::from_utf8(v) {
                    Ok(name) => self.visit_str(name),
                    Err(_) => Err(E::invalid_value(de::Unexpected::Bytes(v), &self)),
                }
            }
        }

        deserializer.deserialize_identifier(VariantVisitor)
    }
}

/// Reads whichever `Result` arm the tag selects using that arm's own seed.
struct ResultSeeds<T, E>(T, E);

impl<'de, T: DeserializeSeed<'de>, E: DeserializeSeed<'de>> Visitor<'de> for ResultSeeds<T, E> {
    type Value = Result<T::Value, E::Value>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("enum Result")
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        match data.variant()? {
            (ResultVariant::Ok, v) => v.newtype_variant_seed(self.0).map(Ok),
            (ResultVariant::Err, v) => v.newtype_variant_seed(self.1).map(Err),
        }
    }
}

impl<'de, T: DeserializeSeed<'de>, E: DeserializeSeed<'de>> DeserializeSeed<'de>
    for ResultSeeds<T, E>
{
    type Value = Result<T::Value, E::Value>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_enum("Result", &["Ok", "Err"], self)
    }
}

impl<'de, T: DeserializeLabeled<'de>, E: DeserializeLabeled<'de>> DeserializeLabeled<'de>
    for Result<T, E>
{
    #[inline]
    fn deserialize_labeled<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self, D::Error> {
        deserialize_seed_prefixing_structural(
            deserializer,
            ResultSeeds(LabeledItemSeed::<T>::new(label), LabeledItemSeed::<E>::new(label)),
            label,
        )
    }
}

/// Constructor selected by indexing [`SpecDispatch`] to build a seed reading
/// `T` in `Mode` with the enclosing field's label.
type NewSeed<T, Mode> = for<'a> fn(FieldLabel<'a>) -> LabeledItemSeed<'a, T, Mode>;

#[inline]
fn new_seed<T, Mode>(label: FieldLabel<'_>) -> LabeledItemSeed<'_, T, Mode> {
    LabeledItemSeed::new(label)
}

/// Terminal `Deref` fallback from [`SpecDispatch`] for third-party plain
/// `Deserialize` field types that do not implement [`DeserializeLabeled`].
#[doc(hidden)]
pub struct PlainDispatch<T>(PhantomData<fn() -> T>);

impl<T> core::ops::Index<()> for PlainDispatch<T> {
    type Output = NewSeed<T, Plain>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &(new_seed::<T, Plain> as NewSeed<T, Plain>)
    }
}

impl<'de, T: Deserialize<'de>> DeserializeSeed<'de> for LabeledItemSeed<'_, T, Plain> {
    type Value = T;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<T, D::Error> {
        deserialize_with_label(deserializer, self.label)
    }
}

impl<'de, T: Deserialize<'de>> LabeledSeed<'de> for LabeledItemSeed<'_, T, Plain> {
    type Value = T;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_with_label(deserializer, label)
    }
}

/// Mode tag selecting duplicate-rejecting [`BTreeSet`] decoding for sets whose
/// elements only implement `serde::Deserialize + Ord`.
#[doc(hidden)]
pub struct SetPlain;

impl<'de, T: Deserialize<'de> + Ord> DeserializeSeed<'de>
    for LabeledItemSeed<'_, BTreeSet<T>, SetPlain>
{
    type Value = BTreeSet<T>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserialize_set_with_seed(
            deserializer,
            self.label,
            LabeledItemSeed::<T, Plain>::new(self.label),
        )
    }
}

impl<'de, T: Deserialize<'de> + Ord> LabeledSeed<'de>
    for LabeledItemSeed<'_, BTreeSet<T>, SetPlain>
{
    type Value = BTreeSet<T>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_set_with_seed(deserializer, label, LabeledItemSeed::<T, Plain>::new(label))
    }
}

/// Composable [`LabeledSeed`] for `[S::Value; N]`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ArrayLabeledSeed<S, const N: usize>(S);

impl<'de, S: LabeledSeed<'de>, const N: usize> LabeledSeed<'de> for ArrayLabeledSeed<S, N> {
    type Value = [S::Value; N];

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_array_with_seed(deserializer, label, self.0)
    }
}

/// Composable [`LabeledSeed`] for `BTreeMap<KS::Value, VS::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct MapLabeledSeed<KS, VS>(KS, VS);

impl<'de, KS, VS> LabeledSeed<'de> for MapLabeledSeed<KS, VS>
where
    KS: LabeledSeed<'de>,
    KS::Value: Ord,
    VS: LabeledSeed<'de>,
{
    type Value = BTreeMap<KS::Value, VS::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_map_with_policy_and_seeds(
            deserializer,
            CapPolicy::Uncapped,
            label,
            SeedAt(self.0, label),
            self.1,
        )
    }
}

/// Composable [`LabeledSeed`] for `TotalMap<K, VS::Value>`.
#[doc(hidden)]
pub struct TotalMapLabeledSeed<K, VS>(VS, PhantomData<fn() -> K>);

impl<K, VS: Copy> Clone for TotalMapLabeledSeed<K, VS> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, VS: Copy> Copy for TotalMapLabeledSeed<K, VS> {}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<'de, K: ClosedSet, VS: LabeledSeed<'de>> LabeledSeed<'de> for TotalMapLabeledSeed<K, VS> {
    type Value = TotalMap<K, VS::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_total_map_with_seed(deserializer, label, self.0)
    }
}

/// Composable [`LabeledSeed`] for `Option<S::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct OptionLabeledSeed<S>(S);

impl<'de, S: LabeledSeed<'de>> LabeledSeed<'de> for OptionLabeledSeed<S> {
    type Value = Option<S::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_seed_prefixing_structural(
            deserializer,
            OptionVisitor(SeedAt(self.0, label)),
            label,
        )
    }
}

/// Composable [`LabeledSeed`] for `Refined<Vec<S::Value>, LenItems<MIN, MAX>>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct RefinedVecLabeledSeed<const MIN: usize, const MAX: usize, S>(S);

impl<'de, const MIN: usize, const MAX: usize, S> LabeledSeed<'de>
    for RefinedVecLabeledSeed<MIN, MAX, S>
where
    S: LabeledSeed<'de>,
    S::Value: Value,
{
    type Value = Refined<Vec<S::Value>, LenItems<MIN, MAX>>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        let raw = deserialize_vec_with_policy_and_seed(
            deserializer,
            CapPolicy::SeqItems(MAX),
            label,
            self.0,
        )?;
        Refined::try_new(raw).map_err(|err| label.format_err(err))
    }
}

/// Composable [`LabeledSeed`] for
/// `Refined<BTreeMap<KS::Value, VS::Value>, LenEntries<MIN, MAX>>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct RefinedMapLabeledSeed<const MIN: usize, const MAX: usize, KS, VS>(KS, VS);

impl<'de, const MIN: usize, const MAX: usize, KS, VS> LabeledSeed<'de>
    for RefinedMapLabeledSeed<MIN, MAX, KS, VS>
where
    KS: LabeledSeed<'de>,
    KS::Value: Value + Ord,
    VS: LabeledSeed<'de>,
    VS::Value: Value,
{
    type Value = Refined<BTreeMap<KS::Value, VS::Value>, LenEntries<MIN, MAX>>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        let raw = deserialize_map_with_policy_and_seeds(
            deserializer,
            CapPolicy::MapEntries(MAX),
            label,
            SeedAt(self.0, label),
            self.1,
        )?;
        Refined::try_new(raw).map_err(|err| label.format_err(err))
    }
}

/// Composable [`LabeledSeed`] for `Result<TS::Value, ES::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ResultLabeledSeed<TS, ES>(TS, ES);

impl<'de, TS: LabeledSeed<'de>, ES: LabeledSeed<'de>> LabeledSeed<'de>
    for ResultLabeledSeed<TS, ES>
{
    type Value = Result<TS::Value, ES::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_seed_prefixing_structural(
            deserializer,
            ResultSeeds(SeedAt(self.0, label), SeedAt(self.1, label)),
            label,
        )
    }
}

/// Composable duplicate-rejecting [`LabeledSeed`] for `BTreeSet<S::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SetLabeledSeed<S>(S);

impl<'de, S> LabeledSeed<'de> for SetLabeledSeed<S>
where
    S: LabeledSeed<'de>,
    S::Value: Ord,
{
    type Value = BTreeSet<S::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_set_with_seed(deserializer, label, self.0)
    }
}

/// Composable [`LabeledSeed`] for `Box<S::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct BoxLabeledSeed<S>(S);

impl<'de, S: LabeledSeed<'de>> LabeledSeed<'de> for BoxLabeledSeed<S> {
    type Value = Box<S::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        self.0.deserialize_at(deserializer, label).map(Box::new)
    }
}

/// Composable [`LabeledSeed`] for `Box<[S::Value]>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct BoxSliceLabeledSeed<S>(S);

impl<'de, S: LabeledSeed<'de>> LabeledSeed<'de> for BoxSliceLabeledSeed<S> {
    type Value = Box<[S::Value]>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_vec_with_seed(deserializer, label, self.0).map(Vec::into_boxed_slice)
    }
}

/// Composable [`LabeledSeed`] for `Cow<'a, B>`.
#[doc(hidden)]
pub struct CowLabeledSeed<'a, B: ?Sized + ToOwned, S>(S, PhantomData<fn() -> Cow<'a, B>>);

impl<B: ?Sized + ToOwned, S: Copy> Clone for CowLabeledSeed<'_, B, S> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: ?Sized + ToOwned, S: Copy> Copy for CowLabeledSeed<'_, B, S> {}

impl<'de, 'a, B, S> LabeledSeed<'de> for CowLabeledSeed<'a, B, S>
where
    B: ?Sized + ToOwned,
    S: LabeledSeed<'de, Value = B::Owned>,
{
    type Value = Cow<'a, B>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        self.0.deserialize_at(deserializer, label).map(Cow::Owned)
    }
}

/// Composable [`LabeledSeed`] for a tuple of child [`LabeledSeed`]s.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TupleLabeledSeed<S>(S);

macro_rules! impl_tuple_labeled_seed {
    ($($idx:tt: $ty:ident),+) => {
        impl<'de, $($ty: LabeledSeed<'de>),+> LabeledSeed<'de> for TupleLabeledSeed<($($ty,)+)> {
            type Value = ($($ty::Value,)+);

            #[inline]
            fn deserialize_at<D: Deserializer<'de>>(
                self,
                deserializer: D,
                label: FieldLabel<'_>,
            ) -> Result<Self::Value, D::Error> {
                deserialize_seed_prefixing_structural(
                    deserializer,
                    TupleSeeds(($(SeedAt(self.0.$idx, label.index($idx)),)+)),
                    label,
                )
            }
        }
    };
}

impl_tuple_labeled_seed!(0: S0, 1: S1);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2, 3: S3);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2, 3: S3, 4: S4);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2, 3: S3, 4: S4, 5: S5);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2, 3: S3, 4: S4, 5: S5, 6: S6);
impl_tuple_labeled_seed!(0: S0, 1: S1, 2: S2, 3: S3, 4: S4, 5: S5, 6: S6, 7: S7);

/// Composable [`LabeledSeed`] for `Vec<S::Value>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct VecLabeledSeed<S>(S);

impl<'de, S: LabeledSeed<'de>> LabeledSeed<'de> for VecLabeledSeed<S> {
    type Value = Vec<S::Value>;

    #[inline]
    fn deserialize_at<D: Deserializer<'de>>(
        self,
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Self::Value, D::Error> {
        deserialize_vec_with_seed(deserializer, label, self.0)
    }
}

type MapReader<'de, T, Mode> = fn(&'de ()) -> (T, Mode);

/// Specialization link in the `Deref` chain between [`SpecDispatch`] and
/// [`PlainDispatch`], selecting [`DeserializeLabeled`] and duplicate-rejecting
/// plain `BTreeSet` decoding before falling back to [`PlainDispatch`].
#[doc(hidden)]
pub struct MapDispatch<'de, T, Mode, Next>(Next, PhantomData<MapReader<'de, T, Mode>>);

impl<T, Mode, Next> core::ops::Deref for MapDispatch<'_, T, Mode, Next> {
    type Target = Next;

    #[inline]
    fn deref(&self) -> &Next {
        &self.0
    }
}

type FieldDispatch<'de, T> =
    MapDispatch<'de, T, Labeled, MapDispatch<'de, T, SetPlain, PlainDispatch<T>>>;

impl<'de, T, Mode, Next> core::ops::Index<()> for MapDispatch<'de, T, Mode, Next>
where
    for<'a> LabeledItemSeed<'a, T, Mode>: DeserializeSeed<'de, Value = T>,
{
    type Output = NewSeed<T, Mode>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &(new_seed::<T, Mode> as NewSeed<T, Mode>)
    }
}

/// Marker trait for 1-closure container seed tags.
#[doc(hidden)]
pub trait SeedTag: Copy {
    /// Dead argument passed to the closure when a tag does not match.
    type Fallback<'de>;
}

/// Marker trait for 2-closure container seed tags (`BTreeMap`, `Result`,
/// `Refined<BTreeMap, LenEntries>`).
#[doc(hidden)]
pub trait SeedTag2: Copy {}

/// Leaf index tag selecting the terminal [`LabeledSeed`] for a field or child.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedLeaf;

/// Selection trait executed by [`seed_on`] to pair a carrier with a tag without
/// method calls.
#[doc(hidden)]
pub trait SeedSelect<'de, Tag> {
    /// Resulting type-checked matcher (indexed via `[()]`).
    type Selected;

    /// Pair `self` with `tag`.
    fn select(&self, tag: Tag) -> Self::Selected;
}

/// Pair a dispatch carrier with `tag` without calling any method on the carrier.
#[doc(hidden)]
#[inline]
pub fn seed_on<'de, C: SeedSelect<'de, Tag>, Tag>(carrier: &C, tag: Tag) -> C::Selected {
    C::select(carrier, tag)
}

/// Dispatch trait executed by [`seed_run`] on a witness returned by
/// `seed_on(&carrier, tag)[()]`.
#[doc(hidden)]
pub trait SeedRun1<'de, F> {
    /// Resulting seed (or `()` inside an unmatched dead branch).
    type Out;

    /// Build the seed from `f`.
    fn run(&self, f: F) -> Self::Out;
}

/// Dispatch trait executed by [`seed_run2`] on a witness returned by
/// `seed_on(&carrier, tag)[()]`.
#[doc(hidden)]
pub trait SeedRun2<'de, F0, F1> {
    /// Resulting seed (or `()` inside an unmatched dead branch).
    type Out;

    /// Build the seed from `f0` and `f1`.
    fn run2(&self, f0: F0, f1: F1) -> Self::Out;
}

/// Dispatch trait executed by [`seed_leaf`] on a witness returned by
/// `seed_on(&carrier, SeedLeaf)[()]`.
#[doc(hidden)]
pub trait SeedLeafRun<'de> {
    /// Resulting leaf seed (or `()` inside an unmatched dead branch).
    type Out;

    /// Build the terminal leaf seed.
    fn leaf(&self) -> Self::Out;
}

/// Run a 1-closure seed builder against a type-checked witness without calling
/// any method on the carrier.
#[doc(hidden)]
#[inline]
pub fn seed_run<'de, W: SeedRun1<'de, F>, F>(witness: &W, f: F) -> W::Out {
    W::run(witness, f)
}

/// Run a 2-closure seed builder against a type-checked witness without calling
/// any method on the carrier.
#[doc(hidden)]
#[inline]
pub fn seed_run2<'de, W: SeedRun2<'de, F0, F1>, F0, F1>(witness: &W, f0: F0, f1: F1) -> W::Out {
    W::run2(witness, f0, f1)
}

/// Resolve a terminal leaf seed against a witness without calling any method on
/// the carrier.
#[doc(hidden)]
#[inline]
pub fn seed_leaf<'de, W: SeedLeafRun<'de>>(witness: &W) -> W::Out {
    W::leaf(witness)
}

type SeedWitnessMarker<'de, Tag, T> = fn(&'de ()) -> (Tag, T);

/// Placeholder child passed into dead closures when a container tag misses.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct NoMatchSeed<'de>(PhantomData<fn(&'de ())>);

/// Zero-sized witness produced by [`seed_on`] on [`NoMatchSeed`].
#[doc(hidden)]
pub struct NoMatchWitness<'de, Tag>(PhantomData<fn(&'de ()) -> Tag>);

impl<'de, Tag> SeedSelect<'de, Tag> for NoMatchSeed<'de> {
    type Selected = NoMatchWitness<'de, Tag>;

    #[inline]
    fn select(&self, _: Tag) -> Self::Selected {
        NoMatchWitness(PhantomData)
    }
}

impl<Tag> core::ops::Index<()> for NoMatchWitness<'_, Tag> {
    type Output = Self;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        self
    }
}

impl<'de, Tag: SeedTag, R, F: FnOnce(Tag::Fallback<'de>) -> R> SeedRun1<'de, F>
    for NoMatchWitness<'de, Tag>
{
    type Out = ();

    #[inline]
    fn run(&self, _f: F) {}
}

impl<
    'de,
    Tag: SeedTag2,
    R0,
    R1,
    F0: FnOnce(NoMatchSeed<'de>) -> R0,
    F1: FnOnce(NoMatchSeed<'de>) -> R1,
> SeedRun2<'de, F0, F1> for NoMatchWitness<'de, Tag>
{
    type Out = ();

    #[inline]
    fn run2(&self, _f0: F0, _f1: F1) {}
}

impl<'de> SeedLeafRun<'de> for NoMatchWitness<'de, SeedLeaf> {
    type Out = ();

    #[inline]
    fn leaf(&self) {}
}

/// Fallback witness selecting plain labeled `serde::Deserialize`.
#[doc(hidden)]
pub struct FallbackPlainSeed<'de, Tag, T>(PhantomData<SeedWitnessMarker<'de, Tag, T>>);

impl<Tag, T> FallbackPlainSeed<'_, Tag, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, Tag: SeedTag, T: Deserialize<'de>, R, F: FnOnce(Tag::Fallback<'de>) -> R> SeedRun1<'de, F>
    for FallbackPlainSeed<'de, Tag, T>
{
    type Out = LabeledItemSeed<'static, T, Plain>;

    #[inline]
    fn run(&self, _f: F) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<
    'de,
    Tag: SeedTag2,
    T: Deserialize<'de>,
    R0,
    R1,
    F0: FnOnce(NoMatchSeed<'de>) -> R0,
    F1: FnOnce(NoMatchSeed<'de>) -> R1,
> SeedRun2<'de, F0, F1> for FallbackPlainSeed<'de, Tag, T>
{
    type Out = LabeledItemSeed<'static, T, Plain>;

    #[inline]
    fn run2(&self, _f0: F0, _f1: F1) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<'de, T: Deserialize<'de>> SeedLeafRun<'de> for FallbackPlainSeed<'de, SeedLeaf, T> {
    type Out = LabeledItemSeed<'static, T, Plain>;

    #[inline]
    fn leaf(&self) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

/// Terminal fallback tier for unmatched container tags when `T` only implements
/// `serde::Deserialize`.
#[doc(hidden)]
pub struct PlainSeedFallback<'de, Tag, T>(PhantomData<SeedWitnessMarker<'de, Tag, T>>);

impl<'de, Tag, T: Deserialize<'de>> core::ops::Index<()> for PlainSeedFallback<'de, Tag, T> {
    type Output = FallbackPlainSeed<'de, Tag, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &FallbackPlainSeed::INSTANCE
    }
}

/// Fallback witness selecting duplicate-rejecting `SetPlain` decoding.
#[doc(hidden)]
pub struct FallbackSetPlainSeed<'de, Tag, T>(PhantomData<SeedWitnessMarker<'de, Tag, T>>);

impl<Tag, T> FallbackSetPlainSeed<'_, Tag, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, Tag: SeedTag, E: Deserialize<'de> + Ord, R, F: FnOnce(Tag::Fallback<'de>) -> R>
    SeedRun1<'de, F> for FallbackSetPlainSeed<'de, Tag, BTreeSet<E>>
{
    type Out = LabeledItemSeed<'static, BTreeSet<E>, SetPlain>;

    #[inline]
    fn run(&self, _f: F) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<
    'de,
    Tag: SeedTag2,
    E: Deserialize<'de> + Ord,
    R0,
    R1,
    F0: FnOnce(NoMatchSeed<'de>) -> R0,
    F1: FnOnce(NoMatchSeed<'de>) -> R1,
> SeedRun2<'de, F0, F1> for FallbackSetPlainSeed<'de, Tag, BTreeSet<E>>
{
    type Out = LabeledItemSeed<'static, BTreeSet<E>, SetPlain>;

    #[inline]
    fn run2(&self, _f0: F0, _f1: F1) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<'de, E: Deserialize<'de> + Ord> SeedLeafRun<'de>
    for FallbackSetPlainSeed<'de, SeedLeaf, BTreeSet<E>>
{
    type Out = LabeledItemSeed<'static, BTreeSet<E>, SetPlain>;

    #[inline]
    fn leaf(&self) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

/// Middle fallback tier for unmatched container tags when `T` is a plain `BTreeSet`.
#[doc(hidden)]
pub struct SetPlainSeedFallback<'de, Tag, T>(PlainSeedFallback<'de, Tag, T>);

impl<'de, Tag, T> core::ops::Deref for SetPlainSeedFallback<'de, Tag, T> {
    type Target = PlainSeedFallback<'de, Tag, T>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'de, Tag, E: Deserialize<'de> + Ord> core::ops::Index<()>
    for SetPlainSeedFallback<'de, Tag, BTreeSet<E>>
{
    type Output = FallbackSetPlainSeed<'de, Tag, BTreeSet<E>>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &FallbackSetPlainSeed::INSTANCE
    }
}

/// Fallback witness selecting [`DeserializeLabeled`].
#[doc(hidden)]
pub struct FallbackLabeledSeed<'de, Tag, T>(PhantomData<SeedWitnessMarker<'de, Tag, T>>);

impl<Tag, T> FallbackLabeledSeed<'_, Tag, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, Tag: SeedTag, T: DeserializeLabeled<'de>, R, F: FnOnce(Tag::Fallback<'de>) -> R>
    SeedRun1<'de, F> for FallbackLabeledSeed<'de, Tag, T>
{
    type Out = LabeledItemSeed<'static, T, Labeled>;

    #[inline]
    fn run(&self, _f: F) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<
    'de,
    Tag: SeedTag2,
    T: DeserializeLabeled<'de>,
    R0,
    R1,
    F0: FnOnce(NoMatchSeed<'de>) -> R0,
    F1: FnOnce(NoMatchSeed<'de>) -> R1,
> SeedRun2<'de, F0, F1> for FallbackLabeledSeed<'de, Tag, T>
{
    type Out = LabeledItemSeed<'static, T, Labeled>;

    #[inline]
    fn run2(&self, _f0: F0, _f1: F1) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

impl<'de, T: DeserializeLabeled<'de>> SeedLeafRun<'de> for FallbackLabeledSeed<'de, SeedLeaf, T> {
    type Out = LabeledItemSeed<'static, T, Labeled>;

    #[inline]
    fn leaf(&self) -> Self::Out {
        LabeledItemSeed::new(FieldLabel::None)
    }
}

/// Highest fallback tier for unmatched container tags when `T: DeserializeLabeled`.
#[doc(hidden)]
pub struct LabeledSeedFallback<'de, Tag, T>(SetPlainSeedFallback<'de, Tag, T>);

impl<'de, Tag, T> core::ops::Deref for LabeledSeedFallback<'de, Tag, T> {
    type Target = SetPlainSeedFallback<'de, Tag, T>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'de, Tag, T: DeserializeLabeled<'de>> core::ops::Index<()>
    for LabeledSeedFallback<'de, Tag, T>
{
    type Output = FallbackLabeledSeed<'de, Tag, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &FallbackLabeledSeed::INSTANCE
    }
}

/// Type-checked container seed matcher produced by [`seed_on`].
///
/// Indexing `[()]` resolves through `core::ops::Index` and `core::ops::Deref`
/// lang items: concrete container matchers match first, while shadowed names,
/// unsized `Box<str>`, and custom rules deref cleanly to fallback tiers without
/// calling any methods on the carrier.
#[doc(hidden)]
pub struct MatchSeed<'de, Tag, T>(LabeledSeedFallback<'de, Tag, T>);

impl<'de, Tag, T> core::ops::Deref for MatchSeed<'de, Tag, T> {
    type Target = LabeledSeedFallback<'de, Tag, T>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Zero-sized carrier used by `#[verin::model]` and collection macros to
/// compose duplicate-rejecting [`LabeledSeed`]s via [`seed_on`] and `[()]` with
/// zero method calls.
#[doc(hidden)]
pub struct ComposedSeedDispatch<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> ComposedSeedDispatch<'_, T> {
    /// Zero-sized dispatch carrier for `T`.
    pub const SELECT: Self = Self(PhantomData);

    /// Construct a composable seed dispatch carrier for the field borrowed by
    /// `_field`, inferring its concrete type without repeating user type names.
    #[must_use]
    #[inline]
    pub const fn of_field<M>(_field: fn(&M) -> &T) -> Self {
        Self::SELECT
    }

    /// Convert a [`SpecDispatch`] projection into a [`ComposedSeedDispatch`]
    /// for the same field or element type.
    #[must_use]
    #[inline]
    pub const fn from_spec(_: &SpecDispatch<'_, T>) -> Self {
        Self::SELECT
    }
}

impl<'de, Tag, T> SeedSelect<'de, Tag> for ComposedSeedDispatch<'de, T> {
    type Selected = MatchSeed<'de, Tag, T>;

    #[inline]
    fn select(&self, _: Tag) -> Self::Selected {
        MatchSeed(LabeledSeedFallback(SetPlainSeedFallback(PlainSeedFallback(PhantomData))))
    }
}

/// Tag matching `[T; N]`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagArr;

impl SeedTag for SeedTagArr {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagArr, [T; N]>[()]`.
#[doc(hidden)]
pub struct MatchArrSeed<'de, T, const N: usize>(PhantomData<fn(&'de ()) -> [T; N]>);

impl<T, const N: usize> MatchArrSeed<'_, T, N> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T, const N: usize> core::ops::Index<()> for MatchSeed<'de, SeedTagArr, [T; N]> {
    type Output = MatchArrSeed<'de, T, N>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchArrSeed::INSTANCE
    }
}

impl<'de, T, const N: usize, S, F> SeedRun1<'de, F> for MatchArrSeed<'de, T, N>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = ArrayLabeledSeed<S, N>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        ArrayLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `BTreeMap<K, V>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagMap;

impl SeedTag2 for SeedTagMap {}

/// Type-checked witness returned by `MatchSeed<SeedTagMap, BTreeMap<K, V>>[()]`.
#[doc(hidden)]
pub struct MatchMapSeed<'de, K, V>(PhantomData<SeedWitnessMarker<'de, K, V>>);

impl<K, V> MatchMapSeed<'_, K, V> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, K: Ord, V> core::ops::Index<()> for MatchSeed<'de, SeedTagMap, BTreeMap<K, V>> {
    type Output = MatchMapSeed<'de, K, V>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchMapSeed::INSTANCE
    }
}

impl<'de, K: Ord, V, KS, VS, FK, FV> SeedRun2<'de, FK, FV> for MatchMapSeed<'de, K, V>
where
    KS: LabeledSeed<'de, Value = K>,
    VS: LabeledSeed<'de, Value = V>,
    FK: FnOnce(ComposedSeedDispatch<'de, K>) -> KS,
    FV: FnOnce(ComposedSeedDispatch<'de, V>) -> VS,
{
    type Out = MapLabeledSeed<KS, VS>;

    #[inline]
    fn run2(&self, fk: FK, fv: FV) -> Self::Out {
        MapLabeledSeed(fk(ComposedSeedDispatch::SELECT), fv(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `TotalMap<K, V>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagTotalMap;

impl SeedTag for SeedTagTotalMap {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagTotalMap, TotalMap<K, V>>[()]`.
#[doc(hidden)]
pub struct MatchTotalMapSeed<'de, K, V>(PhantomData<SeedWitnessMarker<'de, K, V>>);

impl<K, V> MatchTotalMapSeed<'_, K, V> {
    const INSTANCE: Self = Self(PhantomData);
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<'de, K: ClosedSet, V> core::ops::Index<()>
    for MatchSeed<'de, SeedTagTotalMap, TotalMap<K, V>>
{
    type Output = MatchTotalMapSeed<'de, K, V>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchTotalMapSeed::INSTANCE
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<'de, K: ClosedSet, V, VS, F> SeedRun1<'de, F> for MatchTotalMapSeed<'de, K, V>
where
    VS: LabeledSeed<'de, Value = V>,
    F: FnOnce(ComposedSeedDispatch<'de, V>) -> VS,
{
    type Out = TotalMapLabeledSeed<K, VS>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        TotalMapLabeledSeed(f(ComposedSeedDispatch::SELECT), PhantomData)
    }
}

/// Tag matching `Option<T>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagOpt;

impl SeedTag for SeedTagOpt {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagOpt, Option<T>>[()]`.
#[doc(hidden)]
pub struct MatchOptSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchOptSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T> core::ops::Index<()> for MatchSeed<'de, SeedTagOpt, Option<T>> {
    type Output = MatchOptSeed<'de, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchOptSeed::INSTANCE
    }
}

impl<'de, T, S, F> SeedRun1<'de, F> for MatchOptSeed<'de, T>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = OptionLabeledSeed<S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        OptionLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Refined<Vec<T>, LenItems<MIN, MAX>>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagRefinedVec;

impl SeedTag for SeedTagRefinedVec {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by
/// `MatchSeed<SeedTagRefinedVec, Refined<Vec<T>, LenItems<MIN, MAX>>>[()]`.
#[doc(hidden)]
pub struct MatchRefinedVecSeed<'de, T, const MIN: usize, const MAX: usize>(
    PhantomData<fn(&'de ()) -> T>,
);

impl<T, const MIN: usize, const MAX: usize> MatchRefinedVecSeed<'_, T, MIN, MAX> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T: Value, const MIN: usize, const MAX: usize> core::ops::Index<()>
    for MatchSeed<'de, SeedTagRefinedVec, Refined<Vec<T>, LenItems<MIN, MAX>>>
{
    type Output = MatchRefinedVecSeed<'de, T, MIN, MAX>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchRefinedVecSeed::INSTANCE
    }
}

impl<'de, T: Value, const MIN: usize, const MAX: usize, S, F> SeedRun1<'de, F>
    for MatchRefinedVecSeed<'de, T, MIN, MAX>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = RefinedVecLabeledSeed<MIN, MAX, S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        RefinedVecLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Refined<BTreeMap<K, V>, LenEntries<MIN, MAX>>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagRefinedMap;

impl SeedTag2 for SeedTagRefinedMap {}

/// Type-checked witness returned by
/// `MatchSeed<SeedTagRefinedMap, Refined<BTreeMap<K, V>, LenEntries<MIN, MAX>>>[()]`.
#[doc(hidden)]
pub struct MatchRefinedMapSeed<'de, K, V, const MIN: usize, const MAX: usize>(
    PhantomData<SeedWitnessMarker<'de, K, V>>,
);

impl<K, V, const MIN: usize, const MAX: usize> MatchRefinedMapSeed<'_, K, V, MIN, MAX> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, K: Value + Ord, V: Value, const MIN: usize, const MAX: usize> core::ops::Index<()>
    for MatchSeed<'de, SeedTagRefinedMap, Refined<BTreeMap<K, V>, LenEntries<MIN, MAX>>>
{
    type Output = MatchRefinedMapSeed<'de, K, V, MIN, MAX>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchRefinedMapSeed::INSTANCE
    }
}

impl<'de, K: Value + Ord, V: Value, const MIN: usize, const MAX: usize, KS, VS, FK, FV>
    SeedRun2<'de, FK, FV> for MatchRefinedMapSeed<'de, K, V, MIN, MAX>
where
    KS: LabeledSeed<'de, Value = K>,
    VS: LabeledSeed<'de, Value = V>,
    FK: FnOnce(ComposedSeedDispatch<'de, K>) -> KS,
    FV: FnOnce(ComposedSeedDispatch<'de, V>) -> VS,
{
    type Out = RefinedMapLabeledSeed<MIN, MAX, KS, VS>;

    #[inline]
    fn run2(&self, fk: FK, fv: FV) -> Self::Out {
        RefinedMapLabeledSeed(fk(ComposedSeedDispatch::SELECT), fv(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Result<T, E>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagRes;

impl SeedTag2 for SeedTagRes {}

/// Type-checked witness returned by `MatchSeed<SeedTagRes, Result<T, E>>[()]`.
#[doc(hidden)]
pub struct MatchResSeed<'de, T, E>(PhantomData<SeedWitnessMarker<'de, T, E>>);

impl<T, E> MatchResSeed<'_, T, E> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T, E> core::ops::Index<()> for MatchSeed<'de, SeedTagRes, Result<T, E>> {
    type Output = MatchResSeed<'de, T, E>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchResSeed::INSTANCE
    }
}

impl<'de, T, E, TS, ES, FT, FE> SeedRun2<'de, FT, FE> for MatchResSeed<'de, T, E>
where
    TS: LabeledSeed<'de, Value = T>,
    ES: LabeledSeed<'de, Value = E>,
    FT: FnOnce(ComposedSeedDispatch<'de, T>) -> TS,
    FE: FnOnce(ComposedSeedDispatch<'de, E>) -> ES,
{
    type Out = ResultLabeledSeed<TS, ES>;

    #[inline]
    fn run2(&self, ft: FT, fe: FE) -> Self::Out {
        ResultLabeledSeed(ft(ComposedSeedDispatch::SELECT), fe(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `BTreeSet<T>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagSet;

impl SeedTag for SeedTagSet {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagSet, BTreeSet<T>>[()]`.
#[doc(hidden)]
pub struct MatchSetSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchSetSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T: Ord> core::ops::Index<()> for MatchSeed<'de, SeedTagSet, BTreeSet<T>> {
    type Output = MatchSetSeed<'de, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchSetSeed::INSTANCE
    }
}

impl<'de, T: Ord, S, F> SeedRun1<'de, F> for MatchSetSeed<'de, T>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = SetLabeledSeed<S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        SetLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Box<T>` (`T: Sized`).
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagBox;

impl SeedTag for SeedTagBox {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagBox, Box<T>>[()]`.
#[doc(hidden)]
pub struct MatchBoxSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchBoxSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T> core::ops::Index<()> for MatchSeed<'de, SeedTagBox, Box<T>> {
    type Output = MatchBoxSeed<'de, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchBoxSeed::INSTANCE
    }
}

impl<'de, T, S, F> SeedRun1<'de, F> for MatchBoxSeed<'de, T>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = BoxLabeledSeed<S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        BoxLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Box<[T]>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagBoxSlice;

impl SeedTag for SeedTagBoxSlice {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagBoxSlice, Box<[T]>>[()]`.
#[doc(hidden)]
pub struct MatchBoxSliceSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchBoxSliceSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T> core::ops::Index<()> for MatchSeed<'de, SeedTagBoxSlice, Box<[T]>> {
    type Output = MatchBoxSliceSeed<'de, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchBoxSliceSeed::INSTANCE
    }
}

impl<'de, T, S, F> SeedRun1<'de, F> for MatchBoxSliceSeed<'de, T>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = BoxSliceLabeledSeed<S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        BoxSliceLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Tag matching `Cow<'static, B>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagCow;

impl SeedTag for SeedTagCow {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagCow, Cow<'static, B>>[()]`.
#[doc(hidden)]
pub struct MatchCowSeed<'de, B: ?Sized + ToOwned + 'static>(
    PhantomData<fn(&'de ()) -> Cow<'static, B>>,
);

impl<B: ?Sized + ToOwned + 'static> MatchCowSeed<'_, B> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, B: ?Sized + ToOwned + 'static> core::ops::Index<()>
    for MatchSeed<'de, SeedTagCow, Cow<'static, B>>
{
    type Output = MatchCowSeed<'de, B>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchCowSeed::INSTANCE
    }
}

impl<'de, B: ?Sized + ToOwned + 'static, S, F> SeedRun1<'de, F> for MatchCowSeed<'de, B>
where
    S: LabeledSeed<'de, Value = B::Owned>,
    F: FnOnce(ComposedSeedDispatch<'de, B::Owned>) -> S,
{
    type Out = CowLabeledSeed<'static, B, S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        CowLabeledSeed(f(ComposedSeedDispatch::SELECT), PhantomData)
    }
}

/// Type-checked witness returned by `MatchSeed<SeedTagTupN, (T0, ...)>[()]`.
#[doc(hidden)]
pub struct MatchTupSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchTupSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

macro_rules! impl_seed_tag_tuple {
    ($tag:ident, $(($ty:ident, $seed:ident)),+) => {
        /// Tag matching a fixed-width tuple.
        #[doc(hidden)]
        #[derive(Clone, Copy)]
        pub struct $tag;

        impl SeedTag for $tag {
            type Fallback<'de> = ($(impl_seed_tag_tuple!(@nomatch $ty),)+);
        }

        impl<'de, $($ty),+> core::ops::Index<()> for MatchSeed<'de, $tag, ($($ty,)+)> {
            type Output = MatchTupSeed<'de, ($($ty,)+)>;

            #[inline]
            fn index(&self, (): ()) -> &Self::Output {
                &MatchTupSeed::INSTANCE
            }
        }

        impl<'de, $($ty, $seed: LabeledSeed<'de, Value = $ty>),+, F> SeedRun1<'de, F>
            for MatchTupSeed<'de, ($($ty,)+)>
        where
            F: FnOnce(($(ComposedSeedDispatch<'de, $ty>,)+)) -> ($($seed,)+),
        {
            type Out = TupleLabeledSeed<($($seed,)+)>;

            #[inline]
            fn run(&self, f: F) -> Self::Out {
                TupleLabeledSeed(f(($(ComposedSeedDispatch::<'de, $ty>::SELECT,)+)))
            }
        }
    };
    (@nomatch $ty:ident) => {
        NoMatchSeed<'de>
    };
}

impl_seed_tag_tuple!(SeedTagTup2, (T0, S0), (T1, S1));
impl_seed_tag_tuple!(SeedTagTup3, (T0, S0), (T1, S1), (T2, S2));
impl_seed_tag_tuple!(SeedTagTup4, (T0, S0), (T1, S1), (T2, S2), (T3, S3));
impl_seed_tag_tuple!(SeedTagTup5, (T0, S0), (T1, S1), (T2, S2), (T3, S3), (T4, S4));
impl_seed_tag_tuple!(SeedTagTup6, (T0, S0), (T1, S1), (T2, S2), (T3, S3), (T4, S4), (T5, S5));
impl_seed_tag_tuple!(
    SeedTagTup7,
    (T0, S0),
    (T1, S1),
    (T2, S2),
    (T3, S3),
    (T4, S4),
    (T5, S5),
    (T6, S6)
);
impl_seed_tag_tuple!(
    SeedTagTup8,
    (T0, S0),
    (T1, S1),
    (T2, S2),
    (T3, S3),
    (T4, S4),
    (T5, S5),
    (T6, S6),
    (T7, S7)
);

/// Tag matching `Vec<T>`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SeedTagVec;

impl SeedTag for SeedTagVec {
    type Fallback<'de> = NoMatchSeed<'de>;
}

/// Type-checked witness returned by `MatchSeed<SeedTagVec, Vec<T>>[()]`.
#[doc(hidden)]
pub struct MatchVecSeed<'de, T>(PhantomData<fn(&'de ()) -> T>);

impl<T> MatchVecSeed<'_, T> {
    const INSTANCE: Self = Self(PhantomData);
}

impl<'de, T> core::ops::Index<()> for MatchSeed<'de, SeedTagVec, Vec<T>> {
    type Output = MatchVecSeed<'de, T>;

    #[inline]
    fn index(&self, (): ()) -> &Self::Output {
        &MatchVecSeed::INSTANCE
    }
}

impl<'de, T, S, F> SeedRun1<'de, F> for MatchVecSeed<'de, T>
where
    S: LabeledSeed<'de, Value = T>,
    F: FnOnce(ComposedSeedDispatch<'de, T>) -> S,
{
    type Out = VecLabeledSeed<S>;

    #[inline]
    fn run(&self, f: F) -> Self::Out {
        VecLabeledSeed(f(ComposedSeedDispatch::SELECT))
    }
}

/// Zero-sized carrier indexed by `#[verin::model]` and collection macros to
/// select how to deserialize `T`.
///
/// Indexing `carrier[()]` resolves through the `Index` and `Deref` lang items
/// rather than method lookup, so traits imported in caller scope cannot hijack
/// or shadow specialization steps. The chain tries [`DeserializeLabeled`],
/// duplicate-rejecting `BTreeSet` decoding for plain `Deserialize + Ord`
/// elements, then plain `serde::Deserialize`.
#[doc(hidden)]
pub struct SpecDispatch<'de, T>(FieldDispatch<'de, T>);

trait DispatchChain {
    const NEW: Self;
}

impl<T> DispatchChain for PlainDispatch<T> {
    const NEW: Self = Self(PhantomData);
}

impl<T, Mode, Next: DispatchChain> DispatchChain for MapDispatch<'_, T, Mode, Next> {
    const NEW: Self = Self(Next::NEW, PhantomData);
}

impl<T> SpecDispatch<'_, T> {
    /// Construct a dispatch carrier for field type `T`.
    #[must_use]
    #[inline]
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(FieldDispatch::NEW)
    }

    /// Construct a dispatch carrier for the field borrowed by `_field`,
    /// inferring its type so generated readers avoid repeating written field
    /// types in scopes that introduce generated names.
    #[must_use]
    #[inline]
    pub const fn of_field<M>(_field: fn(&M) -> &T) -> Self {
        Self::new()
    }
}

impl<'de, T> SpecDispatch<'de, T> {
    /// Dispatch carrier for the element type of a sequence carrier.
    #[must_use]
    #[inline]
    pub const fn elem(&self) -> SpecDispatch<'de, T::Elem>
    where
        T: SeqCarrier,
    {
        SpecDispatch::new()
    }

    /// Dispatch carrier for the key type of a map carrier.
    #[must_use]
    #[inline]
    pub const fn key(&self) -> SpecDispatch<'de, T::Key>
    where
        T: MapCarrier,
    {
        SpecDispatch::new()
    }

    /// Dispatch carrier for the value type of a map carrier.
    #[must_use]
    #[inline]
    pub const fn value(&self) -> SpecDispatch<'de, T::Value>
    where
        T: MapCarrier,
    {
        SpecDispatch::new()
    }

    /// Dispatch carrier for position `POS` of a tuple field.
    #[must_use]
    #[inline]
    pub const fn tuple_elem<const POS: usize>(&self) -> SpecDispatch<'de, T::Elem>
    where
        T: TupleElem<POS>,
    {
        SpecDispatch::new()
    }
}

impl<'de, T> core::ops::Deref for SpecDispatch<'de, T> {
    type Target = FieldDispatch<'de, T>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// [`DeserializeSeed`] helper used by `#[verin::model]` to stream-deserialize
/// a constrained field directly through its [`DeserializeRule`] cap, attaching
/// an optional field label only to domain validation failures so underlying
/// Serde EOF, syntax, and I/O error categories propagate untouched.
pub struct RefinedFieldSeed<T, P> {
    label: Option<&'static str>,
    _marker: PhantomData<fn() -> (T, P)>,
}

impl<T, P> RefinedFieldSeed<T, P> {
    /// Construct a field seed that prefixes domain validation failures with
    /// ``field `<label>`: ...`` while preserving native underlying Serde errors.
    #[must_use]
    #[inline]
    pub fn with_label(label: &'static str) -> Self {
        Self { label: Some(label), _marker: PhantomData }
    }
}

impl<T, P> Default for RefinedFieldSeed<T, P> {
    #[inline]
    fn default() -> Self {
        Self { label: None, _marker: PhantomData }
    }
}

impl<'de, T, P> DeserializeSeed<'de> for RefinedFieldSeed<T, P>
where
    T: Value,
    P: DeserializeRule<'de, T>,
    P::Error: fmt::Display,
{
    type Value = T;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        Refined::<T, P>::deserialize_labeled(deserializer, FieldLabel::from_opt(self.label))
            .map(Refined::into_inner)
    }
}

/// Reads a model field of type `T` constrained by `Self`.
///
/// Implemented automatically for every `DeserializeRule<'de, T>`, plus for
/// `StrRule<P>` on `Box<str>` and `Cow<'a, str>` so `StrRule::<P>::CAP_POLICY`
/// remains unambiguous for `String`.
pub trait FieldRule<'de, T: Value>: Predicate<T> {
    /// Deserialize the raw field within the rule's decode limit without checking
    /// the predicate yet.
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if decoding fails or exceeds the decode limit.
    fn read_field<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error>;

    /// Optional capped string reader used only by checked field seeds to
    /// diagnose near-cap inputs with the predicate error while still rejecting
    /// every input exceeding the exact cap.
    #[doc(hidden)]
    #[must_use]
    #[inline]
    fn field_str_reader() -> Option<StrReader<T>> {
        None
    }
}

impl<'de, T: Value, P: DeserializeRule<'de, T>> FieldRule<'de, T> for P {
    #[inline]
    fn read_field<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error> {
        P::deserialize_raw_field_label(deserializer, label)
    }

    #[inline]
    fn field_str_reader() -> Option<StrReader<T>> {
        P::checked_str_reader()
    }
}

impl<'de, P: StrCapPolicy> FieldRule<'de, Box<str>> for StrRule<P> {
    #[inline]
    fn read_field<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Box<str>, D::Error> {
        deserialize_capped_string_with_label(deserializer, P::CAP_POLICY, label)
            .map(String::into_boxed_str)
    }

    #[inline]
    fn field_str_reader() -> Option<StrReader<Box<str>>> {
        Some(StrReader {
            lens: P::LEN_CAP,
            declared: P::CAP_POLICY,
            cap: P::CAP_POLICY,
            finish: String::into_boxed_str,
        })
    }
}

impl<'de, 'a, P: StrCapPolicy> FieldRule<'de, Cow<'a, str>> for StrRule<P> {
    #[inline]
    fn read_field<D: Deserializer<'de>>(
        deserializer: D,
        label: FieldLabel<'_>,
    ) -> Result<Cow<'a, str>, D::Error> {
        deserialize_capped_string_with_label(deserializer, P::CAP_POLICY, label).map(Cow::Owned)
    }

    #[inline]
    fn field_str_reader() -> Option<StrReader<Cow<'a, str>>> {
        Some(StrReader {
            lens: P::LEN_CAP,
            declared: P::CAP_POLICY,
            cap: P::CAP_POLICY,
            finish: Cow::Owned,
        })
    }
}

/// Nested-field-label variant of [`RefinedFieldSeed`] used by `#[verin::model]`
/// so inline constrained fields inherit enclosing model field paths.
#[doc(hidden)]
pub struct LabeledRefinedFieldSeed<'a, T, P> {
    label: FieldLabel<'a>,
    _marker: PhantomData<fn() -> (T, P)>,
}

impl<'a, T, P> LabeledRefinedFieldSeed<'a, T, P> {
    /// Construct a field seed carrying a potentially nested [`FieldLabel`].
    #[must_use]
    #[inline]
    pub const fn with_field_label(label: FieldLabel<'a>) -> Self {
        Self { label, _marker: PhantomData }
    }
}

impl<'de, T, P> DeserializeSeed<'de> for LabeledRefinedFieldSeed<'_, T, P>
where
    T: Value,
    P: FieldRule<'de, T>,
    P::Error: fmt::Display,
{
    type Value = T;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct FieldRuleSeed<'a, T, P>(FieldLabel<'a>, PhantomData<fn() -> (T, P)>);

        impl<'de, T: Value, P: FieldRule<'de, T>> DeserializeSeed<'de> for FieldRuleSeed<'_, T, P> {
            type Value = (T, Option<&'static str>);

            #[inline]
            fn deserialize<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                read_with_slack_or(P::field_str_reader(), deserializer, self.0, &|de| {
                    P::read_field(de, self.0)
                })
            }
        }

        let (raw, cap_err) = deserialize_seed_prefixing_structural(
            deserializer,
            FieldRuleSeed::<T, P>(self.label, PhantomData),
            self.label,
        )?;
        let checked = check_field::<_, P, _>(raw, self.label)?.into_inner();
        if let Some(msg) = cap_err {
            return Err(self.label.format_err(msg));
        }
        Ok(checked)
    }
}

/// [`DeserializeSeed`] for a constrained sequence model field: decodes elements
/// via `item`, enforces `P::CAP_POLICY` during ingress, and validates `P`.
#[doc(hidden)]
pub struct RefinedSeqSeed<'a, P, S> {
    label: FieldLabel<'a>,
    item: S,
    _marker: PhantomData<fn() -> P>,
}

impl<'a, P, S> RefinedSeqSeed<'a, P, S> {
    /// Construct a sequence field seed from its field label and element seed.
    #[must_use]
    #[inline]
    pub const fn new(label: FieldLabel<'a>, item: S) -> Self {
        Self { label, item, _marker: PhantomData }
    }
}

impl<'de, P, S> DeserializeSeed<'de> for RefinedSeqSeed<'_, P, S>
where
    S: LabeledSeed<'de>,
    Vec<S::Value>: Value,
    P: DeserializeRule<'de, Vec<S::Value>>,
    P::Error: fmt::Display,
{
    type Value = Vec<S::Value>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        let raw = deserialize_vec_with_policy_and_seed(
            deserializer,
            P::CAP_POLICY,
            self.label,
            self.item,
        )?;
        check_field::<_, P, _>(raw, self.label).map(Refined::into_inner)
    }
}

/// [`DeserializeSeed`] for a constrained map model field: decodes entries via
/// `key` and `value`, enforces `P::CAP_POLICY` during ingress, and validates `P`.
#[doc(hidden)]
pub struct RefinedMapSeed<'a, P, K, V> {
    label: FieldLabel<'a>,
    key: K,
    value: V,
    _marker: PhantomData<fn() -> P>,
}

impl<'a, P, K, V> RefinedMapSeed<'a, P, K, V> {
    /// Construct a map field seed from its field label, key seed, and value seed.
    #[must_use]
    #[inline]
    pub const fn new(label: FieldLabel<'a>, key: K, value: V) -> Self {
        Self { label, key, value, _marker: PhantomData }
    }
}

impl<'de, P, K, V> DeserializeSeed<'de> for RefinedMapSeed<'_, P, K, V>
where
    K: Copy + DeserializeSeed<'de>,
    K::Value: Ord,
    V: LabeledSeed<'de>,
    BTreeMap<K::Value, V::Value>: Value,
    P: DeserializeRule<'de, BTreeMap<K::Value, V::Value>>,
    P::Error: fmt::Display,
{
    type Value = BTreeMap<K::Value, V::Value>;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        let raw = deserialize_map_with_policy_and_seeds(
            deserializer,
            P::CAP_POLICY,
            self.label,
            self.key,
            self.value,
        )?;
        check_field::<_, P, _>(raw, self.label).map(Refined::into_inner)
    }
}

fn check_field<T, P, E>(raw: T, label: FieldLabel<'_>) -> Result<Refined<T, P>, E>
where
    T: Value,
    P: Predicate<T>,
    P::Error: fmt::Display,
    E: de::Error,
{
    Refined::<T, P>::try_new(raw).map_err(|err| label.format_err(err))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(super) mod test_support {
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::fmt::{self, Display, Formatter};
    use core::sync::atomic::{AtomicUsize, Ordering};

    use serde::de::{
        self, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor,
    };

    use super::{
        CapPolicy, DeserializeRule, FieldLabel, StrCap, StrCapPolicy, StrLenCap, StrReader,
    };
    use crate::composition::{And, Or};
    use crate::kernel::Predicate;
    use crate::primitive::{
        DistinctChecker, DuplicateError, LenBytes, LenBytesEither, LenChars, NonEmpty, StrRule,
        check_distinct_by,
    };

    #[cfg(feature = "url")]
    pub mod url_wire {
        use alloc::collections::{BTreeMap, BTreeSet};
        use alloc::vec;
        use alloc::vec::Vec;
        use core::any::type_name;
        use core::fmt::Debug;
        use core::marker::PhantomData;

        use serde::Serialize;
        use serde::de::DeserializeOwned;
        use url::Url;

        use crate::boundary::serde::WireInjective;
        use crate::boundary::url::{HttpUrl, HttpUrlError};
        use crate::composition::And;
        use crate::kernel::Refined;
        use crate::primitive::{Distinct, DuplicateError, LenItems};

        pub type Web = Refined<Url, HttpUrl>;

        struct Probe<T>(PhantomData<T>);

        impl<T: WireInjective> Probe<T> {
            fn marked() -> bool {
                true
            }
        }

        trait Unmarked {
            fn marked() -> bool {
                false
            }
        }

        impl<T> Unmarked for Probe<T> {}

        macro_rules! marks {
            ($($ty:ty),+ $(,)?) => {
                [$((type_name::<$ty>(), Probe::<$ty>::marked())),+]
            };
        }

        fn paired_with<'a>(
            marks: &'a [(&'static str, bool)],
            marked: bool,
        ) -> Vec<&'a (&'static str, bool)> {
            marks.iter().filter(|mark| mark.1 == marked).collect()
        }

        pub fn web_without_host(path: &str) -> Url {
            let mut url = Url::parse(&alloc::format!("file://server{path}")).unwrap();
            url.set_host(None).unwrap();
            url.set_scheme("http").unwrap();
            url
        }

        #[cfg(unix)]
        pub fn web_from_path(path: &str) -> Url {
            let mut url = Url::from_file_path(path).unwrap();
            url.set_host(Some("example.org")).unwrap();
            url.set_scheme("http").unwrap();
            url
        }

        fn check_json<T>(value: &T, text: &str, read: &T, again: &str)
        where
            T: Serialize + DeserializeOwned + PartialEq + Debug,
        {
            assert_eq!(serde_json::to_string(value).unwrap(), text);
            let back: T = serde_json::from_str(text).unwrap();
            assert_eq!(&back, read);
            assert_eq!(serde_json::to_string(&back).unwrap(), again);
        }

        pub fn check_raw_pair(url: &Url, other: &Url, read: &Url) {
            assert_ne!(url, other);
            let merges = read == url;
            let list = |urls: [&Url; 2]| alloc::format!("[\"{}\",\"{}\"]", urls[0], urls[1]);
            for (pair, back) in [([url, other], [url, read]), ([other, url], [read, url])] {
                let (text, again) = (list(pair), list(back));
                let (pair, back) = (pair.map(Url::clone), back.map(Url::clone));
                check_json(&pair, &text, &back, &again);
                check_json(&Vec::from(pair.clone()), &text, &Vec::from(back.clone()), &again);
                check_json(&pair.clone().map(Some), &text, &back.clone().map(Some), &again);
                check_json(&<(Url, Url)>::from(pair.clone()), &text, &back.clone().into(), &again);

                assert!(Refined::<_, Distinct>::try_new(Vec::from(pair)).is_ok());
                assert_eq!(
                    Refined::<_, Distinct>::try_new(Vec::from(back)).err(),
                    merges.then_some(DuplicateError { index: 1 })
                );
            }

            let (low, high) = if url < other { (url, other) } else { (other, url) };
            let kept = if merges { vec![url] } else { vec![low, high] };
            let set = |urls: &[&Url]| urls.iter().copied().cloned().collect::<BTreeSet<Url>>();
            let set_text = |urls: &[&Url]| {
                let quoted: Vec<_> = urls.iter().map(|url| alloc::format!("\"{url}\"")).collect();
                alloc::format!("[{}]", quoted.join(","))
            };
            assert_eq!(set(&kept).len(), if merges { 1 } else { 2 });
            check_json(&set(&[low, high]), &list([low, high]), &set(&kept), &set_text(&kept));

            for (first, last) in [(1_u8, 2_u8), (2, 1)] {
                let map = BTreeMap::from([(low.clone(), first), (high.clone(), last)]);
                assert_eq!(map.len(), 2);
                let text = alloc::format!("{{\"{low}\":{first},\"{high}\":{last}}}");
                let (left, again) = if merges {
                    let left = BTreeMap::from([(url.clone(), last)]);
                    (left, alloc::format!("{{\"{url}\":{last}}}"))
                } else {
                    (map.clone(), text.clone())
                };
                check_json(&map, &text, &left, &again);
                check_json(
                    &vec![map, BTreeMap::new()],
                    &alloc::format!("[{text},{{}}]"),
                    &vec![left, BTreeMap::new()],
                    &alloc::format!("[{again},{{}}]"),
                );
            }
        }

        pub fn check_raw_unmarked() {
            let marks = marks!(
                Option<()>,
                Url,
                &Url,
                Option<Url>,
                Vec<Url>,
                Vec<Option<Url>>,
                [Url; 2],
                (Url, Url),
                BTreeSet<Url>,
                BTreeMap<Url, u8>,
                BTreeMap<u8, Url>,
                Vec<BTreeMap<Url, u8>>,
                Refined<Url, ()>,
                Refined<Vec<Url>, LenItems<0, 2>>,
            );
            assert_eq!(paired_with(&marks, true), Vec::<&(&str, bool)>::new());
        }

        fn check_kept<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
            let text = serde_json::to_string(value).unwrap();
            check_json(value, &text, value, &text);
        }

        pub fn check_web_values(urls: &[Url]) {
            let mut webs: Vec<Web> =
                urls.iter().map(|url| Web::try_new(url.clone()).unwrap()).collect();
            for _ in 0..2 {
                webs.reverse();
                let maps = vec![webs.iter().cloned().zip(0_u8..).collect(), BTreeMap::new()];
                assert_eq!(maps[0].len(), urls.len());
                let options: Vec<_> = webs.iter().cloned().map(Some).chain([None]).collect();
                check_kept(&Refined::<_, Distinct>::try_new(webs.clone()).unwrap());
                check_kept(
                    &Refined::<_, And<LenItems<0, 8>, Distinct>>::try_new(webs.clone()).unwrap(),
                );
                check_kept(&Refined::<_, Distinct>::try_new(options).unwrap());
                check_kept(&Refined::<_, Distinct>::try_new(maps).unwrap());
            }
            let marks = marks!(
                Web,
                Option<Web>,
                Vec<Web>,
                BTreeSet<Web>,
                BTreeMap<Web, u8>,
                Vec<BTreeMap<Web, u8>>,
            );
            assert_eq!(paired_with(&marks, false), Vec::<&(&str, bool)>::new());
        }

        pub fn check_changing(url: &Url, read: &Url) {
            check_raw_pair(read, url, read);
            assert_eq!(Web::try_new(url.clone()), Err(HttpUrlError::NotCanonical));
            check_web_values(core::slice::from_ref(read));
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TestErr(pub String);

    impl Display for TestErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl core::error::Error for TestErr {}

    impl de::Error for TestErr {
        fn custom<T: Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    #[cfg(not(feature = "schemars"))]
    impl serde::ser::Error for TestErr {
        fn custom<M: Display>(msg: M) -> Self {
            Self(msg.to_string())
        }
    }

    pub struct SelfKey;
    impl DistinctChecker<u8> for SelfKey {
        fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
            check_distinct_by(items, |x| x)
        }
    }
    impl super::WireKeyPreserving<u8> for SelfKey {}

    pub const fn both<const N: usize>(
        ranges: [(usize, usize); N],
        min_chars: usize,
        max_chars: usize,
    ) -> StrLenCap {
        let mut all = [(0, 0); 4];
        let mut count = 0_u8;
        while (count as usize) < N {
            all[count as usize] = ranges[count as usize];
            count += 1;
        }
        StrLenCap::BytesAndChars { count, ranges: all, min_chars, max_chars }
    }

    macro_rules! custom_rule {
        ($name:ident, $cap:expr, |$text:ident| $valid:expr $(, $map:expr)?) => {
            pub struct $name;

            impl Predicate<String> for $name {
                type Error = TestErr;

                fn check($text: &String) -> Result<(), Self::Error> {
                    $valid.then_some(()).ok_or(TestErr(String::new()))
                }
            }

            impl<'de> DeserializeRule<'de, String> for $name {
                const CAP_POLICY: CapPolicy = $cap.into_cap_policy();

                fn deserialize_raw<D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
                    super::deserialize_capped_string(de, $cap)$(.map($map))?
                }
            }
        };
    }

    custom_rule!(FourBytes, StrCap::Bytes(4), |text| text.len() <= 4);
    custom_rule!(
        TrimFour,
        StrCap::Bytes(4),
        |text| text.len() <= 4 && text.trim() == text,
        |raw| raw.trim().into()
    );
    custom_rule!(Open, StrCap::Uncapped, |_text| true);

    type OneOrFour = StrRule<LenBytesEither<1, 4>>;

    pub struct Borrowed;

    impl Predicate<String> for Borrowed {
        type Error = <OneOrFour as Predicate<String>>::Error;

        fn check(text: &String) -> Result<(), Self::Error> {
            OneOrFour::check(text)
        }
    }

    impl<'de> DeserializeRule<'de, String> for Borrowed {
        const CAP_POLICY: CapPolicy = <OneOrFour as DeserializeRule<'de, String>>::CAP_POLICY;
        const STR_READER: Option<StrReader<String>> =
            <OneOrFour as DeserializeRule<'de, String>>::STR_READER;

        fn deserialize_raw<D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
            OneOrFour::deserialize_raw(de)
        }
    }

    fn has_length(text: &str, min: usize, max: usize) -> Result<(), TestErr> {
        if (min..=max).contains(&text.len()) { Ok(()) } else { Err(TestErr("length".into())) }
    }

    macro_rules! str_policy {
        ($name:ident, $longest:literal, $cap:expr, $lens:expr) => {
            pub struct $name;

            impl Predicate<str> for $name {
                type Error = TestErr;

                fn check(text: &str) -> Result<(), Self::Error> {
                    has_length(text, 1, $longest)
                }
            }

            impl StrCapPolicy for $name {
                const CAP_POLICY: StrCap = $cap;
                const LEN_CAP: StrLenCap = $lens;
            }
        };
    }

    str_policy!(OneByte, 1, StrCap::Uncapped, StrLenCap::BytesRange { min: 1, max: 1 });
    str_policy!(Short, 4, StrCap::Bytes(4), StrLenCap::BytesRange { min: 1, max: 9 });

    pub trait EntryPoint {
        fn read<P: for<'de> DeserializeRule<'de, String>>(text: &str) -> Result<String, TestErr>;
    }
    pub struct Raw;
    pub struct Labeled;
    pub struct FieldLabeled;

    impl EntryPoint for Raw {
        fn read<P: for<'de> DeserializeRule<'de, String>>(text: &str) -> Result<String, TestErr> {
            P::deserialize_raw(IntoDeserializer::<TestErr>::into_deserializer(text))
        }
    }
    impl EntryPoint for Labeled {
        fn read<P: for<'de> DeserializeRule<'de, String>>(text: &str) -> Result<String, TestErr> {
            P::deserialize_raw_labeled(
                IntoDeserializer::<TestErr>::into_deserializer(text),
                Some("s"),
            )
        }
    }
    impl EntryPoint for FieldLabeled {
        fn read<P: for<'de> DeserializeRule<'de, String>>(text: &str) -> Result<String, TestErr> {
            P::deserialize_raw_field_label(
                IntoDeserializer::<TestErr>::into_deserializer(text),
                FieldLabel::Single("s"),
            )
        }
    }

    pub type Split = And<StrRule<LenBytesEither<1, 4096>>, StrRule<LenBytesEither<1, 8192>>>;
    type Low = StrRule<LenBytesEither<6, 20>>;
    type High = StrRule<LenBytesEither<6, 24>>;
    type Few = StrRule<LenChars<2, 4>>;
    type OneChar = StrRule<LenChars<1, 1>>;
    type Nine = StrRule<LenBytes<1, 9>>;

    pub struct Outcome {
        pub reported: CapPolicy,
        pub expected: CapPolicy,
        pub read: bool,
        pub accepted: bool,
        pub holds: bool,
    }

    pub fn and_combinations<E: EntryPoint>(text: &str) -> Vec<Outcome> {
        fn holds<P: Predicate<String>>(text: &str) -> bool {
            P::check(&text.into()).is_ok()
        }
        fn one<E: EntryPoint, P: for<'de> DeserializeRule<'de, String>>(
            text: &str,
            expected: CapPolicy,
            holds: bool,
        ) -> Outcome {
            let raw = E::read::<P>(text);
            Outcome {
                reported: P::CAP_POLICY,
                expected,
                read: raw.is_ok(),
                accepted: raw.is_ok_and(|raw| P::check(&raw).is_ok()),
                holds,
            }
        }
        fn case<E, L, R>(text: &str, expected: CapPolicy) -> Outcome
        where
            E: EntryPoint,
            L: for<'de> DeserializeRule<'de, String>,
            R: for<'de> DeserializeRule<'de, String>,
        {
            one::<E, And<L, R>>(text, expected, holds::<L>(text) & holds::<R>(text))
        }
        type OneOrTwo = StrRule<LenBytesEither<1, 2>>;
        type OneOrNine = StrRule<LenBytesEither<1, 9>>;

        let bytes = CapPolicy::StrBytes;
        let free = CapPolicy::Uncapped;
        alloc::vec![
            case::<E, Low, High>(text, bytes(6)),
            case::<E, High, Low>(text, bytes(6)),
            case::<E, Few, Low>(text, bytes(6)),
            case::<E, And<Low, Few>, High>(text, bytes(6)),
            case::<E, High, And<Few, Low>>(text, bytes(6)),
            case::<E, And<Few, Low>, StrRule<NonEmpty>>(text, bytes(6)),
            case::<E, StrRule<NonEmpty>, And<Low, Few>>(text, bytes(6)),
            case::<E, StrRule<OneByte>, StrRule<NonEmpty>>(text, bytes(1)),
            case::<E, StrRule<Short>, Nine>(text, bytes(4)),
            case::<E, Nine, StrRule<Short>>(text, bytes(4)),
            case::<E, OneChar, Nine>(text, CapPolicy::StrChars(1)),
            case::<E, Nine, OneChar>(text, CapPolicy::StrChars(1)),
            case::<E, FourBytes, Low>(text, bytes(4)),
            case::<E, Low, FourBytes>(text, bytes(4)),
            case::<E, FourBytes, And<Low, High>>(text, bytes(4)),
            case::<E, And<Low, High>, FourBytes>(text, bytes(4)),
            case::<E, And<FourBytes, Low>, High>(text, bytes(4)),
            case::<E, FourBytes, OneOrTwo>(text, bytes(2)),
            case::<E, OneOrTwo, FourBytes>(text, bytes(2)),
            case::<E, Open, And<Low, High>>(text, bytes(20)),
            case::<E, And<Low, High>, Open>(text, bytes(20)),
            case::<E, Open, StrRule<OneByte>>(text, free),
            case::<E, StrRule<OneByte>, Open>(text, free),
            case::<E, And<Open, And<Low, High>>, FourBytes>(text, bytes(4)),
            one::<E, Borrowed>(text, bytes(4), holds::<Borrowed>(text)),
            case::<E, Borrowed, OneOrNine>(text, bytes(1)),
            case::<E, OneOrNine, Borrowed>(text, bytes(1)),
            case::<E, Borrowed, StrRule<LenBytesEither<2, 9>>>(text, bytes(0)),
            case::<E, Borrowed, Open>(text, bytes(4)),
        ]
    }

    pub fn check_and_reader<E: EntryPoint>(label: &str) {
        type Four = StrRule<LenBytes<1, 4>>;
        type One = StrRule<LenBytes<1, 1>>;
        type Clauses = And<And<LenBytes<1, 4096>, LenChars<1024, 1024>>, LenChars<2048, 2048>>;
        type OnlyOne = StrRule<Or<Clauses, LenBytes<1, 1>>>;

        let over = alloc::format!("{label}string byte length exceeds ingress cap");
        assert_eq!(E::read::<Split>("a").unwrap(), "a");
        assert_eq!(E::read::<Split>("ab").unwrap_err().0, over);
        let many = alloc::format!("{label}string character count exceeds ingress cap");
        assert_eq!(E::read::<And<OneChar, Nine>>("🍋").unwrap(), "🍋");
        assert_eq!(E::read::<And<Nine, OneChar>>("🍋").unwrap(), "🍋");
        assert_eq!(E::read::<And<OneChar, Nine>>("ab").unwrap_err().0, many);
        assert_eq!(E::read::<And<Nine, OneChar>>("ab").unwrap_err().0, many);
        assert_eq!(E::read::<And<TrimFour, Split>>(" q").unwrap(), "q");
        assert_eq!(E::read::<And<Split, TrimFour>>(" q").unwrap(), "q");
        assert_eq!(E::read::<And<And<Open, Split>, TrimFour>>(" q").unwrap(), "q");
        assert_eq!(E::read::<And<TrimFour, One>>(" q").unwrap_err().0, over);
        assert_eq!(E::read::<And<One, TrimFour>>(" q").unwrap_err().0, over);
        assert_eq!(E::read::<And<TrimFour, OnlyOne>>(" q").unwrap_err().0, over);
        assert_eq!(E::read::<And<OnlyOne, TrimFour>>(" q").unwrap_err().0, over);
        assert_eq!(E::read::<And<TrimFour, Four>>(" abc").unwrap(), "abc");
        assert_eq!(E::read::<And<Four, TrimFour>>(" abc").unwrap(), " abc");
        assert!(E::read::<And<TrimFour, Four>>(" abcd").is_err());
        assert_eq!(E::read::<And<Four, TrimFour>>(" abcd").unwrap_err().0, over);
        assert!(E::read::<TrimFour>("🍋 ").is_err());
        assert_eq!(E::read::<TrimFour>("🍋").unwrap(), "🍋");
        assert!(TrimFour::check(&" q".into()).is_err());
        assert!(TrimFour::check(&"q".into()).is_ok());
        assert!(TrimFour::check(&"abcde".into()).is_err());
        assert_eq!(E::read::<And<Open, Split>>("ab").unwrap(), "ab");
        assert_eq!(E::read::<And<Split, Open>>(&"a".repeat(4097)).unwrap_err().0, over);

        for text in ["", "a", "ab", "abcd", "abcde", "abcdef", "abcdefg", "🍋", "🍋🍋🍋🍋🍋🍋"]
        {
            for outcome in and_combinations::<E>(text) {
                assert_eq!(outcome.reported, outcome.expected);
                assert_eq!(outcome.read, outcome.reported.admits(text));
                assert_eq!(outcome.accepted, outcome.holds);
            }
        }
    }

    impl CapPolicy {
        #[must_use]
        pub(super) fn admits(self, text: &str) -> bool {
            match self {
                Self::StrBytes(max) => text.len() <= max,
                Self::StrChars(max) => text.chars().count() <= max,
                other => other == Self::Uncapped,
            }
        }
    }

    pub struct OwnedStringDe(pub String);

    impl<'de> Deserializer<'de> for OwnedStringDe {
        type Error = TestErr;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_string(self.0)
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    #[cfg(feature = "uuid")]
    pub struct UuidWireDe<'a>(pub bool, pub &'a str, pub Option<&'a [u8]>);

    #[cfg(feature = "uuid")]
    impl<'de> Deserializer<'de> for UuidWireDe<'de> {
        type Error = TestErr;

        fn is_human_readable(&self) -> bool {
            self.0
        }

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self.2 {
                Some(bytes) => visitor.visit_bytes(bytes),
                None => visitor.visit_bool(true),
            }
        }

        fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self.2 {
                Some(bytes) => visitor.visit_bytes(bytes),
                None => visitor.visit_str(self.1),
            }
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    pub struct CountingSeqDe<'a> {
        pub total: usize,
        pub size_hint: Option<usize>,
        pub fail_at: Option<usize>,
        pub pulled: &'a AtomicUsize,
    }

    struct CountingSeqAccess<'a> {
        remaining: usize,
        size_hint: Option<usize>,
        fail_at: Option<usize>,
        pulled: &'a AtomicUsize,
    }

    impl<'de> SeqAccess<'de> for CountingSeqAccess<'_> {
        type Error = TestErr;

        fn size_hint(&self) -> Option<usize> {
            self.size_hint
        }

        fn next_element_seed<T: DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Self::Error> {
            if self.remaining == 0 {
                return Ok(None);
            }
            self.remaining -= 1;
            let idx = self.pulled.fetch_add(1, Ordering::SeqCst);
            if self.fail_at == Some(idx) {
                return Err(de::Error::custom("injected seq element error"));
            }
            seed.deserialize(idx.into_deserializer()).map(Some)
        }
    }

    impl<'de> Deserializer<'de> for CountingSeqDe<'_> {
        type Error = TestErr;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(CountingSeqAccess {
                remaining: self.total,
                size_hint: self.size_hint,
                fail_at: self.fail_at,
                pulled: self.pulled,
            })
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    /// A byte deserializer that only supports `deserialize_u8`, modeling
    /// non-self-describing formats like bincode that cannot skip values.
    #[derive(Clone, Copy)]
    pub struct UnskippableByte(pub u8);

    impl<'de> Deserializer<'de> for UnskippableByte {
        type Error = TestErr;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("the type of the value is not known"))
        }

        fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u8(self.0)
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    impl IntoDeserializer<'_, TestErr> for UnskippableByte {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self {
            self
        }
    }

    pub struct U8SeqDe(pub Vec<u8>);

    /// Identity borrow function used to feed `SpecDispatch::of_field` in tests.
    pub(super) fn own<T>() -> fn(&T) -> &T {
        <T as core::borrow::Borrow<T>>::borrow
    }

    /// Deserialize a JSON value through `seed`, returning its error text on failure.
    pub(super) fn read_json<S: DeserializeSeed<'static>>(
        seed: S,
        json: serde_json::Value,
    ) -> Result<S::Value, String> {
        seed.deserialize(json).map_err(|err| err.to_string())
    }

    struct U8SeqAccess {
        iter: alloc::vec::IntoIter<u8>,
    }

    impl<'de> SeqAccess<'de> for U8SeqAccess {
        type Error = TestErr;

        fn next_element_seed<T: DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Self::Error> {
            match self.iter.next() {
                Some(v) => seed.deserialize(v.into_deserializer()).map(Some),
                None => Ok(None),
            }
        }
    }

    impl<'de> Deserializer<'de> for U8SeqDe {
        type Error = TestErr;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(U8SeqAccess { iter: self.0.into_iter() })
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    #[derive(Clone, Copy)]
    pub enum MapFailAt {
        Key(usize),
        Value(usize),
    }

    pub struct CountingMapDe<'a> {
        pub total: usize,
        pub duplicate_key: bool,
        pub fail_at: Option<MapFailAt>,
        pub pulled: &'a AtomicUsize,
    }

    struct CountingMapAccess<'a> {
        remaining: usize,
        duplicate_key: bool,
        fail_at: Option<MapFailAt>,
        last_idx: usize,
        pulled: &'a AtomicUsize,
    }

    impl<'de> MapAccess<'de> for CountingMapAccess<'_> {
        type Error = TestErr;

        fn next_key_seed<K: DeserializeSeed<'de>>(
            &mut self,
            seed: K,
        ) -> Result<Option<K::Value>, Self::Error> {
            if self.remaining == 0 {
                return Ok(None);
            }
            self.remaining -= 1;
            let idx = self.pulled.fetch_add(1, Ordering::SeqCst);
            self.last_idx = idx;
            if matches!(self.fail_at, Some(MapFailAt::Key(i)) if i == idx) {
                return Err(de::Error::custom("injected map entry error"));
            }
            let key = idx * usize::from(!self.duplicate_key);
            seed.deserialize(key.into_deserializer()).map(Some)
        }

        fn next_value_seed<V: DeserializeSeed<'de>>(
            &mut self,
            seed: V,
        ) -> Result<V::Value, Self::Error> {
            if matches!(self.fail_at, Some(MapFailAt::Value(i)) if i == self.last_idx) {
                return Err(de::Error::custom("injected map value error"));
            }
            seed.deserialize(1_u8.into_deserializer())
        }
    }

    impl<'de> Deserializer<'de> for CountingMapDe<'_> {
        type Error = TestErr;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_map(CountingMapAccess {
                remaining: self.total,
                duplicate_key: self.duplicate_key,
                fail_at: self.fail_at,
                last_idx: 0,
                pulled: self.pulled,
            })
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    pub fn duration_de(
        secs: u64,
        nanos: u32,
    ) -> serde::de::value::MapDeserializer<
        'static,
        core::array::IntoIter<(&'static str, u64), 2>,
        TestErr,
    > {
        serde::de::value::MapDeserializer::new(
            [("secs", secs), ("nanos", u64::from(nanos))].into_iter(),
        )
    }

    #[cfg(feature = "schemars")]
    pub fn serialize_to_string<T: serde::Serialize>(val: &T) -> String {
        serde_json::to_string(val).unwrap()
    }

    #[cfg(not(feature = "schemars"))]
    pub fn serialize_to_string<T: serde::Serialize>(val: &T) -> String {
        use alloc::format;
        use serde::ser::{self, Impossible, Serializer};

        struct MinimalU8Ser;
        impl Serializer for MinimalU8Ser {
            type Ok = String;
            type Error = TestErr;
            type SerializeSeq = Impossible<String, TestErr>;
            type SerializeTuple = Impossible<String, TestErr>;
            type SerializeTupleStruct = Impossible<String, TestErr>;
            type SerializeTupleVariant = Impossible<String, TestErr>;
            type SerializeMap = Impossible<String, TestErr>;
            type SerializeStruct = Impossible<String, TestErr>;
            type SerializeStructVariant = Impossible<String, TestErr>;

            fn serialize_bool(self, _v: bool) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_i8(self, _v: i8) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_i16(self, _v: i16) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_i32(self, _v: i32) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_i64(self, _v: i64) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
                Ok(format!("{v}"))
            }
            fn serialize_u16(self, _v: u16) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_u32(self, _v: u32) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_u64(self, _v: u64) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_f32(self, _v: f32) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_f64(self, _v: f64) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_char(self, _v: char) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
                Ok(format!("{v:?}"))
            }
            fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_some<U: ?Sized + serde::Serialize>(
                self,
                _v: &U,
            ) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_unit_struct(self, _n: &'static str) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_unit_variant(
                self,
                _n: &'static str,
                _i: u32,
                _v: &'static str,
            ) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_newtype_struct<U: ?Sized + serde::Serialize>(
                self,
                _n: &'static str,
                _v: &U,
            ) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_newtype_variant<U: ?Sized + serde::Serialize>(
                self,
                _n: &'static str,
                _i: u32,
                _v: &'static str,
                _val: &U,
            ) -> Result<Self::Ok, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_tuple_struct(
                self,
                _n: &'static str,
                _len: usize,
            ) -> Result<Self::SerializeTupleStruct, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_tuple_variant(
                self,
                _n: &'static str,
                _i: u32,
                _v: &'static str,
                _len: usize,
            ) -> Result<Self::SerializeTupleVariant, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_struct(
                self,
                _n: &'static str,
                _len: usize,
            ) -> Result<Self::SerializeStruct, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
            fn serialize_struct_variant(
                self,
                _n: &'static str,
                _i: u32,
                _v: &'static str,
                _len: usize,
            ) -> Result<Self::SerializeStructVariant, Self::Error> {
                Err(ser::Error::custom("unsupported"))
            }
        }

        val.serialize(MinimalU8Ser).unwrap()
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
std::thread_local! {
    static ARRAY_BUFFERS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn check_array_buffers(rows: [[u8; 4]; 8]) {
    use serde::de::value::SeqDeserializer;
    use test_support::TestErr;

    let label = FieldLabel::Single("rows");
    let nested = rows.into_iter().map(|r| SeqDeserializer::<_, TestErr>::new(r.into_iter()));
    ARRAY_BUFFERS.with(|n| n.set(0));
    let got =
        <[[u8; 4]; 8]>::deserialize_labeled(SeqDeserializer::<_, TestErr>::new(nested), label)
            .unwrap();
    assert_eq!(got, rows);
    assert_eq!(ARRAY_BUFFERS.with(core::cell::Cell::get), 0);

    let read = |range: core::ops::Range<u16>| SeqDeserializer::<_, TestErr>::new(range);
    // No bytes in the array, but too many slots for an inline buffer.
    let huge = <[(); usize::MAX]>::deserialize_labeled(read(0..0), label);
    assert!(huge.unwrap_err().0.contains("length 0"));
    assert_eq!(<[u8; 0]>::deserialize_labeled(read(0..0), label).unwrap(), [0u8; 0]);
    assert!(<[u8; 0]>::deserialize_labeled(read(0..1), label).is_err());
    assert!(<[u8; 4]>::deserialize_labeled(read(0..3), label).unwrap_err().0.contains("length 3"));
    assert!(<[u8; 4]>::deserialize_labeled(read(0..5), label).is_err());

    let invalid = SeqDeserializer::<_, TestErr>::new([1u8, 0].into_iter());
    let error = <[Refined<u8, AtLeast<1>>; 2]>::deserialize_labeled(invalid, label).unwrap_err();
    assert!(error.0.contains("field `rows`"));
    assert_eq!(<[u8; 129]>::deserialize_labeled(read(0..129), label).unwrap()[128], 128);
    assert!(<[u8; 129]>::deserialize_labeled(read(0..128), label).is_err());
    assert!(<[u8; 4]>::deserialize_labeled(read(253..257), label).is_err());
    assert!(<[u8; 129]>::deserialize_labeled(read(128..257), label).is_err());
    assert_eq!(ARRAY_BUFFERS.with(core::cell::Cell::get), 4);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod deserialize_labeled {
        #[test]
        fn avoids_nested_array_buffers() {
            super::super::check_array_buffers([[1, 2, 3, 4]; 8]);
        }
    }

    mod str_cap {
        pub mod tightest {
            use super::super::super::StrCap;

            #[test]
            fn selects_tighter_cap_across_all_variant_combinations() {
                assert_eq!(StrCap::Uncapped.tightest(StrCap::Bytes(8)), StrCap::Bytes(8));
                assert_eq!(StrCap::Bytes(8).tightest(StrCap::Uncapped), StrCap::Bytes(8));
                assert_eq!(StrCap::Bytes(4).tightest(StrCap::Bytes(8)), StrCap::Bytes(4));
                assert_eq!(StrCap::Bytes(8).tightest(StrCap::Bytes(4)), StrCap::Bytes(4));
                assert_eq!(StrCap::Chars(4).tightest(StrCap::Chars(8)), StrCap::Chars(4));
                assert_eq!(StrCap::Chars(8).tightest(StrCap::Chars(4)), StrCap::Chars(4));
                assert_eq!(StrCap::Bytes(4).tightest(StrCap::Chars(8)), StrCap::Bytes(4));
                assert_eq!(StrCap::Bytes(40).tightest(StrCap::Chars(4)), StrCap::Chars(4));
                assert_eq!(StrCap::Chars(4).tightest(StrCap::Bytes(10)), StrCap::Bytes(10));
                assert_eq!(StrCap::Chars(4).tightest(StrCap::Bytes(40)), StrCap::Chars(4));
            }
        }

        pub mod widest {
            use super::super::super::StrCap;

            #[test]
            fn selects_wider_cap_across_all_variant_combinations() {
                assert_eq!(StrCap::Bytes(4).widest(StrCap::Bytes(8)), StrCap::Bytes(8));
                assert_eq!(StrCap::Bytes(8).widest(StrCap::Bytes(4)), StrCap::Bytes(8));
                assert_eq!(StrCap::Chars(4).widest(StrCap::Chars(8)), StrCap::Chars(8));
                assert_eq!(StrCap::Chars(8).widest(StrCap::Chars(4)), StrCap::Chars(8));
                assert_eq!(StrCap::Bytes(40).widest(StrCap::Chars(4)), StrCap::Bytes(40));
                assert_eq!(StrCap::Bytes(4).widest(StrCap::Chars(8)), StrCap::Bytes(32));
                assert_eq!(StrCap::Chars(4).widest(StrCap::Bytes(10)), StrCap::Bytes(16));
                assert_eq!(StrCap::Chars(4).widest(StrCap::Bytes(40)), StrCap::Bytes(40));
                assert_eq!(StrCap::Bytes(4).widest(StrCap::Uncapped), StrCap::Uncapped);
                assert_eq!(StrCap::Uncapped.widest(StrCap::Chars(4)), StrCap::Uncapped);
            }
        }

        pub mod with_normalization_slack {
            use super::super::super::StrCap;

            #[test]
            fn adds_bounded_slack_saturating_on_overflow() {
                assert_eq!(StrCap::Bytes(4).with_normalization_slack(), StrCap::Bytes(68));
                assert_eq!(
                    StrCap::Bytes(usize::MAX).with_normalization_slack(),
                    StrCap::Bytes(usize::MAX)
                );
                assert_eq!(StrCap::Chars(4).with_normalization_slack(), StrCap::Chars(68));
                assert_eq!(
                    StrCap::Chars(usize::MAX).with_normalization_slack(),
                    StrCap::Chars(usize::MAX)
                );
                assert_eq!(StrCap::Uncapped.with_normalization_slack(), StrCap::Uncapped);
            }
        }

        pub mod into_cap_policy {
            use super::super::super::{CapPolicy, StrCap};

            #[test]
            fn maps_all_three_string_caps_to_cap_policy() {
                assert_eq!(StrCap::Uncapped.into_cap_policy(), CapPolicy::Uncapped);
                assert_eq!(StrCap::Bytes(12).into_cap_policy(), CapPolicy::StrBytes(12));
                assert_eq!(StrCap::Chars(6).into_cap_policy(), CapPolicy::StrChars(6));
            }
        }
    }

    mod cap_policy {
        pub mod tightest {
            use super::super::super::CapPolicy;

            #[test]
            fn selects_tighter_cap_across_all_variant_combinations() {
                assert_eq!(
                    CapPolicy::Uncapped.tightest(CapPolicy::StrBytes(8)),
                    CapPolicy::StrBytes(8)
                );
                assert_eq!(
                    CapPolicy::StrBytes(8).tightest(CapPolicy::Uncapped),
                    CapPolicy::StrBytes(8)
                );
                assert_eq!(
                    CapPolicy::StrBytes(4).tightest(CapPolicy::StrBytes(8)),
                    CapPolicy::StrBytes(4)
                );
                assert_eq!(
                    CapPolicy::StrBytes(8).tightest(CapPolicy::StrBytes(4)),
                    CapPolicy::StrBytes(4)
                );
                assert_eq!(
                    CapPolicy::StrChars(4).tightest(CapPolicy::StrChars(8)),
                    CapPolicy::StrChars(4)
                );
                assert_eq!(
                    CapPolicy::StrChars(8).tightest(CapPolicy::StrChars(4)),
                    CapPolicy::StrChars(4)
                );
                assert_eq!(
                    CapPolicy::StrBytes(4).tightest(CapPolicy::StrChars(8)),
                    CapPolicy::StrBytes(4)
                );
                assert_eq!(
                    CapPolicy::StrBytes(40).tightest(CapPolicy::StrChars(4)),
                    CapPolicy::StrChars(4)
                );
                assert_eq!(
                    CapPolicy::StrChars(4).tightest(CapPolicy::StrBytes(10)),
                    CapPolicy::StrBytes(10)
                );
                assert_eq!(
                    CapPolicy::StrChars(4).tightest(CapPolicy::StrBytes(40)),
                    CapPolicy::StrChars(4)
                );
                assert_eq!(
                    CapPolicy::SeqItems(2).tightest(CapPolicy::SeqItems(5)),
                    CapPolicy::SeqItems(2)
                );
                assert_eq!(
                    CapPolicy::SeqItems(5).tightest(CapPolicy::SeqItems(2)),
                    CapPolicy::SeqItems(2)
                );
                assert_eq!(
                    CapPolicy::MapEntries(2).tightest(CapPolicy::MapEntries(5)),
                    CapPolicy::MapEntries(2)
                );
                assert_eq!(
                    CapPolicy::MapEntries(5).tightest(CapPolicy::MapEntries(2)),
                    CapPolicy::MapEntries(2)
                );
                assert_eq!(
                    CapPolicy::SeqItems(2).tightest(CapPolicy::StrBytes(5)),
                    CapPolicy::SeqItems(2)
                );
            }
        }
    }

    mod deserialize_capped_string {
        use alloc::string::String;

        use serde::de::IntoDeserializer;
        use serde::de::value::BytesDeserializer;

        use super::super::test_support::{OwnedStringDe, TestErr};
        use super::super::{StrCap, deserialize_capped_string};

        #[test]
        fn enforces_byte_char_uncapped_borrowed_owned_and_wrong_type() {
            // Borrowed visit_str path (under, exact max, max+1, max+2):
            let de_ok = IntoDeserializer::<TestErr>::into_deserializer("ok");
            assert_eq!(deserialize_capped_string(de_ok, StrCap::Bytes(4)).unwrap(), "ok");
            let de_exact = IntoDeserializer::<TestErr>::into_deserializer("1234");
            assert_eq!(deserialize_capped_string(de_exact, StrCap::Bytes(4)).unwrap(), "1234");
            let de_over = IntoDeserializer::<TestErr>::into_deserializer("12345");
            assert!(deserialize_capped_string(de_over, StrCap::Bytes(4)).is_err());
            let de_way_over = IntoDeserializer::<TestErr>::into_deserializer("123456");
            assert!(deserialize_capped_string(de_way_over, StrCap::Bytes(4)).is_err());

            // Exact 4-byte-UTF-8 char ceiling (`s.len() == max * 4`, `chars == max`) + `max + 2`:
            assert_eq!(
                deserialize_capped_string(
                    OwnedStringDe(alloc::string::String::from("😀😀")),
                    StrCap::Chars(2),
                )
                .unwrap(),
                "😀😀"
            );
            assert!(
                deserialize_capped_string(
                    OwnedStringDe(alloc::string::String::from("abcd")),
                    StrCap::Chars(2),
                )
                .is_err()
            );

            // Owned visit_string path + UTF-8 char ceiling:
            assert_eq!(
                deserialize_capped_string(OwnedStringDe(String::from("éé")), StrCap::Chars(2))
                    .unwrap(),
                "éé"
            );
            assert!(
                deserialize_capped_string(OwnedStringDe(String::from("abc")), StrCap::Chars(2))
                    .is_err()
            );
            assert!(
                deserialize_capped_string(
                    OwnedStringDe(String::from("123456789")),
                    StrCap::Chars(2)
                )
                .is_err()
            );

            // Uncapped:
            let de_uncapped = IntoDeserializer::<TestErr>::into_deserializer("unlimited");
            assert_eq!(
                deserialize_capped_string(de_uncapped, StrCap::Uncapped).unwrap(),
                "unlimited"
            );

            // Wrong wire type exercises Visitor::expecting:
            let de_int = IntoDeserializer::<TestErr>::into_deserializer(123_u32);
            let err = deserialize_capped_string(de_int, StrCap::Bytes(4)).unwrap_err();
            assert!(alloc::format!("{err}").contains("a bounded UTF-8 string"));
        }

        #[test]
        fn reads_utf8_bytes_under_the_same_caps_as_text() {
            let read = |bytes, cap| {
                deserialize_capped_string(BytesDeserializer::<TestErr>::new(bytes), cap)
                    .map_err(|err| err.0)
            };
            let over = |unit| Err(alloc::format!("string {unit} exceeds ingress cap"));

            assert_eq!(read("éé".as_bytes(), StrCap::Bytes(4)), Ok(String::from("éé")));
            assert_eq!(read("éé".as_bytes(), StrCap::Chars(2)), Ok(String::from("éé")));
            assert_eq!(read(b"", StrCap::Bytes(0)), Ok(String::new()));
            assert_eq!(read(b"abcde", StrCap::Bytes(4)), over("byte length"));
            assert_eq!(read(b"abc", StrCap::Chars(2)), over("character count"));
            assert_eq!(
                read(b"a\xff", StrCap::Bytes(4)),
                Err(String::from("invalid value: byte array, expected a bounded UTF-8 string"))
            );
        }
    }

    mod deserialize_str_domain_with_label {
        use alloc::string::String;

        use serde::de::IntoDeserializer;
        use serde::de::value::{BytesDeserializer, StringDeserializer};

        use super::super::test_support::TestErr;
        use super::super::{FieldLabel, StrCap, deserialize_str_domain_with_label};
        use crate::kernel::Refined;
        use crate::primitive::{CharLenError, LenChars, StrRule};

        type ShortChars = Refined<String, StrRule<LenChars<1, 3>>>;

        fn parse_str(s: &str) -> Result<ShortChars, CharLenError> {
            ShortChars::try_from_str(s)
        }

        fn parse_string(s: String) -> Result<ShortChars, CharLenError> {
            ShortChars::try_new(s)
        }

        #[test]
        fn reports_domain_errors_near_cap_and_ingress_cap_on_oversized_inputs() {
            let read_str = |s: &str, label| {
                deserialize_str_domain_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer(s),
                    StrCap::Chars(3),
                    label,
                    parse_str,
                    parse_string,
                )
                .map(Refined::into_inner)
                .map_err(|err| err.0)
            };
            let read_string = |s: String, label| {
                deserialize_str_domain_with_label(
                    StringDeserializer::<TestErr>::new(s),
                    StrCap::Chars(3),
                    label,
                    parse_str,
                    parse_string,
                )
                .map(Refined::into_inner)
                .map_err(|err| err.0)
            };
            let read_bytes = |b: &[u8], label| {
                deserialize_str_domain_with_label(
                    BytesDeserializer::<TestErr>::new(b),
                    StrCap::Chars(3),
                    label,
                    parse_str,
                    parse_string,
                )
                .map(Refined::into_inner)
                .map_err(|err| err.0)
            };

            assert_eq!(read_str("abc", FieldLabel::None), Ok(String::from("abc")));
            assert_eq!(read_string(String::from("abc"), FieldLabel::None), Ok(String::from("abc")));
            assert_eq!(read_bytes(b"abc", FieldLabel::None), Ok(String::from("abc")));

            // Just past max reports domain CharLenError across str, String, and bytes paths.
            let domain_err = String::from("character count 4 is out of allowed range");
            assert_eq!(read_str("abcd", FieldLabel::None), Err(domain_err.clone()));
            assert_eq!(
                read_string(String::from("abcd"), FieldLabel::None),
                Err(domain_err.clone())
            );
            assert_eq!(read_bytes(b"abcd", FieldLabel::None), Err(domain_err));
            assert_eq!(
                read_str("abcd", FieldLabel::Single("name")),
                Err(String::from("field `name`: character count 4 is out of allowed range"))
            );

            // Far past max (exceeding max + STR_NORM_SLACK) rejects at the O(1) decode limit.
            let huge = "a".repeat(200);
            let cap_err = String::from("string character count exceeds ingress cap");
            assert_eq!(read_str(&huge, FieldLabel::None), Err(cap_err.clone()));
            assert_eq!(read_string(huge.clone(), FieldLabel::None), Err(cap_err.clone()));
            assert_eq!(read_bytes(huge.as_bytes(), FieldLabel::None), Err(cap_err));

            // Invalid UTF-8 bytes and wrong wire types preserve structural diagnostics.
            assert_eq!(
                read_bytes(b"\xff", FieldLabel::None),
                Err(String::from("invalid value: byte array, expected a bounded UTF-8 string"))
            );
            let wrong = deserialize_str_domain_with_label(
                IntoDeserializer::<TestErr>::into_deserializer(7_u8),
                StrCap::Chars(3),
                FieldLabel::Single("name"),
                parse_str,
                parse_string,
            )
            .unwrap_err();
            assert!(wrong.0.starts_with("field `name`: invalid type:"), "{}", wrong.0);
            assert!(wrong.0.contains("a bounded UTF-8 string"), "{}", wrong.0);
        }

        #[test]
        fn deserialize_str_domain_enforces_exact_cap_after_permissive_parse() {
            let ok_str: fn(&str) -> Result<String, &'static str> =
                |s| if s.is_empty() { Err("empty") } else { Ok(String::from(s)) };
            let ok_string: fn(String) -> Result<String, &'static str> =
                |s| if s.is_empty() { Err("empty") } else { Ok(s) };
            let cap_msg = String::from("string byte length exceeds ingress cap");
            let huge = "a".repeat(100);
            for (raw, want) in [
                ("abcd", Ok(String::from("abcd"))),
                ("", Err(String::from("empty"))),
                ("abcde", Err(cap_msg.clone())),
                (huge.as_str(), Err(cap_msg.clone())),
            ] {
                assert_eq!(
                    deserialize_str_domain_with_label(
                        IntoDeserializer::<TestErr>::into_deserializer(raw),
                        StrCap::Bytes(4),
                        FieldLabel::None,
                        ok_str,
                        ok_string,
                    )
                    .map_err(|err| err.0),
                    want
                );
                assert_eq!(
                    deserialize_str_domain_with_label(
                        StringDeserializer::<TestErr>::new(String::from(raw)),
                        StrCap::Bytes(4),
                        FieldLabel::None,
                        ok_str,
                        ok_string,
                    )
                    .map_err(|err| err.0),
                    want
                );
            }
        }

        #[test]
        fn never_admits_over_cap_values_for_permissive_predicates() {
            use alloc::borrow::Cow;
            use alloc::boxed::Box;

            use serde::de::Deserialize;

            use super::super::{FieldRule, StrCapPolicy, StrLenCap};
            use crate::kernel::Predicate;

            // Custom StrCapPolicy tighter than its predicate (cap 4 bytes, predicate accepts <= 10).
            struct TightCapWidePred;
            impl Predicate<str> for TightCapWidePred {
                type Error = &'static str;

                fn check(value: &str) -> Result<(), Self::Error> {
                    if value.len() <= 10 { Ok(()) } else { Err("too wide") }
                }
            }
            impl StrCapPolicy for TightCapWidePred {
                const LEN_CAP: StrLenCap = StrLenCap::BytesRange { min: 0, max: 4 };
                const CAP_POLICY: StrCap = StrCap::Bytes(4);
            }
            type TightRefined = Refined<String, StrRule<TightCapWidePred>>;

            let cap_msg = String::from("string byte length exceeds ingress cap");

            // Raw FieldRule::read_field enforces the exact cap for String, Box<str>, and Cow<str>.
            for over in ["abcde", &"a".repeat(68)] {
                let de = || IntoDeserializer::<TestErr>::into_deserializer(over);
                assert_eq!(
                    <StrRule<TightCapWidePred> as FieldRule<String>>::read_field(
                        de(),
                        FieldLabel::None,
                    )
                    .map_err(|err| err.0),
                    Err(cap_msg.clone())
                );
                assert_eq!(
                    <StrRule<TightCapWidePred> as FieldRule<Box<str>>>::read_field(
                        de(),
                        FieldLabel::None,
                    )
                    .map_err(|err| err.0),
                    Err(cap_msg.clone())
                );
                assert_eq!(
                    <StrRule<TightCapWidePred> as FieldRule<Cow<'static, str>>>::read_field(
                        de(),
                        FieldLabel::None,
                    )
                    .map_err(|err| err.0),
                    Err(cap_msg.clone())
                );
            }

            assert_eq!(
                TightRefined::deserialize(IntoDeserializer::<TestErr>::into_deserializer("abcd"))
                    .unwrap()
                    .into_inner(),
                "abcd"
            );
            for (raw, want) in [
                ("abcde", cap_msg.as_str()),
                ("a".repeat(11).as_str(), "too wide"),
                ("a".repeat(68).as_str(), "too wide"),
                ("a".repeat(69).as_str(), cap_msg.as_str()),
            ] {
                assert_eq!(
                    TightRefined::deserialize(IntoDeserializer::<TestErr>::into_deserializer(raw))
                        .unwrap_err()
                        .0,
                    want
                );
            }
            // Exercise all LabeledRefinedFieldSeed outcomes (ok, domain err, cap err, raw cap err) in one instantiation.
            let seed = || {
                super::super::LabeledRefinedFieldSeed::<String, StrRule<TightCapWidePred>>::with_field_label(
                    FieldLabel::Single("s"),
                )
            };
            assert_eq!(
                serde::de::DeserializeSeed::deserialize(
                    seed(),
                    IntoDeserializer::<TestErr>::into_deserializer("abcd")
                )
                .unwrap(),
                "abcd"
            );
            for (raw, want) in [
                ("abcde", "field `s`: string byte length exceeds ingress cap"),
                ("a".repeat(11).as_str(), "field `s`: too wide"),
                ("a".repeat(69).as_str(), "field `s`: string byte length exceeds ingress cap"),
            ] {
                assert_eq!(
                    serde::de::DeserializeSeed::deserialize(
                        seed(),
                        IntoDeserializer::<TestErr>::into_deserializer(raw)
                    )
                    .unwrap_err()
                    .0,
                    want
                );
            }
        }

        #[test]
        fn rejects_over_cap_all_accepting_predicates_across_string_carriers() {
            use alloc::borrow::Cow;
            use alloc::boxed::Box;
            use core::convert::Infallible;

            use serde::de::DeserializeSeed;

            use super::super::{LabeledRefinedFieldSeed, StrCapPolicy, StrLenCap};
            use crate::kernel::Predicate;

            struct TightCapAllPred;
            impl Predicate<str> for TightCapAllPred {
                type Error = Infallible;

                fn check(_value: &str) -> Result<(), Self::Error> {
                    Ok(())
                }
            }
            impl StrCapPolicy for TightCapAllPred {
                const LEN_CAP: StrLenCap = StrLenCap::BytesRange { min: 0, max: 4 };
                const CAP_POLICY: StrCap = StrCap::Bytes(4);
            }

            fn de(s: &str) -> serde::de::value::StrDeserializer<'_, TestErr> {
                IntoDeserializer::<TestErr>::into_deserializer(s)
            }
            let label = FieldLabel::Single("s");
            let labeled_cap = String::from("field `s`: string byte length exceeds ingress cap");
            assert_eq!(
                LabeledRefinedFieldSeed::<String, StrRule<TightCapAllPred>>::with_field_label(
                    label
                )
                .deserialize(de("abcd"))
                .unwrap(),
                "abcd"
            );
            assert_eq!(
                LabeledRefinedFieldSeed::<Box<str>, StrRule<TightCapAllPred>>::with_field_label(
                    label
                )
                .deserialize(de("abcd"))
                .unwrap()
                .as_ref(),
                "abcd"
            );
            assert_eq!(
                LabeledRefinedFieldSeed::<Cow<'static, str>, StrRule<TightCapAllPred>>::with_field_label(
                    label
                )
                .deserialize(de("abcd"))
                .unwrap()
                .as_ref(),
                "abcd"
            );
            for over in ["abcde", &"a".repeat(68), &"a".repeat(69)] {
                assert_eq!(
                    LabeledRefinedFieldSeed::<String, StrRule<TightCapAllPred>>::with_field_label(
                        label
                    )
                    .deserialize(de(over))
                    .map_err(|err| err.0),
                    Err(labeled_cap.clone())
                );
                assert_eq!(
                    LabeledRefinedFieldSeed::<Box<str>, StrRule<TightCapAllPred>>::with_field_label(
                        label
                    )
                    .deserialize(de(over))
                    .map_err(|err| err.0),
                    Err(labeled_cap.clone())
                );
                assert_eq!(
                    LabeledRefinedFieldSeed::<Cow<'static, str>, StrRule<TightCapAllPred>>::with_field_label(
                        label
                    )
                    .deserialize(de(over))
                    .map_err(|err| err.0),
                    Err(labeled_cap.clone())
                );
            }
        }

        #[test]
        fn reports_domain_errors_for_mixed_string_conjunctions() {
            use core::convert::Infallible;

            use serde::de::Deserialize;

            use super::super::{CapPolicy, DeserializeRule, StrCapPolicy, StrLenCap};
            use crate::composition::And;
            use crate::kernel::Predicate;
            use crate::primitive::LenBytes;

            struct Open;
            impl Predicate<String> for Open {
                type Error = Infallible;

                fn check(_value: &String) -> Result<(), Self::Error> {
                    Ok(())
                }
            }
            impl<'de> DeserializeRule<'de, String> for Open {
                const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

                fn deserialize_raw<D: serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> Result<String, D::Error> {
                    String::deserialize(deserializer)
                }
            }

            struct TightAll;
            impl Predicate<str> for TightAll {
                type Error = Infallible;

                fn check(_value: &str) -> Result<(), Self::Error> {
                    Ok(())
                }
            }
            impl StrCapPolicy for TightAll {
                const LEN_CAP: StrLenCap = StrLenCap::BytesRange { min: 0, max: 4 };
                const CAP_POLICY: StrCap = StrCap::Bytes(4);
            }

            type LeftMixed = Refined<String, And<StrRule<LenBytes<1, 3>>, Open>>;
            type RightMixed = Refined<String, And<Open, StrRule<LenBytes<1, 3>>>>;
            type NestedMixed = Refined<String, And<And<StrRule<LenBytes<1, 3>>, Open>, Open>>;
            type TightMixed = Refined<String, And<StrRule<TightAll>, Open>>;

            fn de(s: &str) -> serde::de::value::StrDeserializer<'_, TestErr> {
                IntoDeserializer::<TestErr>::into_deserializer(s)
            }
            let cap_msg = String::from("string byte length exceeds ingress cap");
            assert_eq!(Open::deserialize_raw(de("ok")).unwrap(), "ok");
            assert_eq!(LeftMixed::deserialize(de("abc")).unwrap().into_inner(), "abc");
            // Exercise both Some (ok/err) and None (ok/err) arms of read_with_slack_or on one (String, Deserializer) type.
            assert_eq!(
                serde_json::from_str::<Refined<String, Open>>(r#""ok""#).unwrap().into_inner(),
                "ok"
            );
            assert!(serde_json::from_str::<Refined<String, Open>>("123").is_err());
            assert_eq!(serde_json::from_str::<LeftMixed>(r#""abc""#).unwrap().into_inner(), "abc");
            assert!(
                serde_json::from_str::<LeftMixed>(&alloc::format!(r#""{}""#, "a".repeat(68)))
                    .is_err()
            );
            let want_len4 = String::from("byte length 4 is out of allowed range");
            assert_eq!(
                LeftMixed::deserialize(de("abcd")).map_err(|err| err.0),
                Err(want_len4.clone())
            );
            assert_eq!(
                RightMixed::deserialize(de("abcd")).map_err(|err| err.0),
                Err(want_len4.clone())
            );
            assert_eq!(NestedMixed::deserialize(de("abcd")).map_err(|err| err.0), Err(want_len4));
            assert_eq!(
                LeftMixed::deserialize(de("a".repeat(68).as_str())).map_err(|err| err.0),
                Err(cap_msg.clone())
            );
            assert_eq!(TightMixed::deserialize(de("abcde")).map_err(|err| err.0), Err(cap_msg));
        }

        #[test]
        fn plain_field_rule_uses_default_field_str_reader() {
            use serde::de::{Deserialize, DeserializeSeed};

            use super::super::{FieldRule, LabeledRefinedFieldSeed};
            use crate::kernel::Predicate;

            struct PlainFieldRule;
            impl Predicate<u8> for PlainFieldRule {
                type Error = &'static str;

                fn check(value: &u8) -> Result<(), Self::Error> {
                    if *value > 0 { Ok(()) } else { Err("must be nonzero") }
                }
            }
            impl<'de> FieldRule<'de, u8> for PlainFieldRule {
                fn read_field<D: serde::Deserializer<'de>>(
                    deserializer: D,
                    _label: FieldLabel<'_>,
                ) -> Result<u8, D::Error> {
                    u8::deserialize(deserializer)
                }
            }

            assert_eq!(
                LabeledRefinedFieldSeed::<u8, PlainFieldRule>::with_field_label(
                    FieldLabel::Single("n")
                )
                .deserialize(IntoDeserializer::<TestErr>::into_deserializer(3_u8))
                .unwrap(),
                3
            );
            assert_eq!(
                LabeledRefinedFieldSeed::<u8, PlainFieldRule>::with_field_label(
                    FieldLabel::Single("n")
                )
                .deserialize(IntoDeserializer::<TestErr>::into_deserializer(0_u8))
                .map_err(|err| err.0),
                Err(String::from("field `n`: must be nonzero"))
            );
        }
    }

    mod deserialize_closed_set_with_label {
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;

        use serde::de::IntoDeserializer;
        use serde::de::value::{BytesDeserializer, StringDeserializer};

        use super::super::test_support::TestErr;
        use super::super::{FieldLabel, deserialize_closed_set_with_label};
        use crate::kernel::Value;
        use crate::primitive::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSet};

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Tier {
            A,
            B,
            C,
        }

        impl crate::kernel::ValueSeal for Tier {}
        impl Value for Tier {}
        impl ClosedSet for Tier {
            const COUNT: usize = 3;

            fn index(self) -> usize {
                match self {
                    Self::A => 0,
                    Self::B => 1,
                    Self::C => 2,
                }
            }

            fn as_str(self) -> &'static str {
                match self {
                    Self::A => "a",
                    Self::B => "b",
                    Self::C => "c",
                }
            }

            fn members() -> &'static [Self] {
                &[Self::A, Self::B, Self::C]
            }
        }

        #[test]
        fn parses_members_and_reports_bounded_unrecognized_wire_errors() {
            let read_str = |s: &str, label| {
                deserialize_closed_set_with_label::<Tier, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(s),
                    1,
                    label,
                )
                .map_err(|err| err.0)
            };
            let read_bytes = |b: &[u8], label| {
                deserialize_closed_set_with_label::<Tier, _>(
                    BytesDeserializer::<TestErr>::new(b),
                    1,
                    label,
                )
                .map_err(|err| err.0)
            };

            assert_eq!(read_str("a", FieldLabel::None), Ok(Tier::A));
            assert_eq!(
                deserialize_closed_set_with_label::<Tier, _>(
                    StringDeserializer::<TestErr>::new(String::from("b")),
                    1,
                    FieldLabel::None,
                ),
                Ok(Tier::B)
            );
            assert_eq!(read_bytes(b"c", FieldLabel::None), Ok(Tier::C));
            assert_eq!([Tier::A.index(), Tier::B.index(), Tier::C.index()], [0, 1, 2]);

            // Short and slightly longer unrecognized wire values report ClosedSetError.
            assert_eq!(
                read_str("d", FieldLabel::None),
                Err(String::from("unrecognized closed-set wire value \"d\""))
            );
            assert_eq!(
                read_str("zz", FieldLabel::Single("tier")),
                Err(String::from("field `tier`: unrecognized closed-set wire value \"zz\""))
            );
            assert_eq!(
                read_bytes(b"zz", FieldLabel::None),
                Err(String::from("unrecognized closed-set wire value \"zz\""))
            );

            // Huge text and byte inputs truncate cleanly at CLOSED_SET_ERROR_MAX_CHARS.
            let huge = "x".repeat(10_000);
            let want_trunc = format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "x".repeat(CLOSED_SET_ERROR_MAX_CHARS)
            );
            assert_eq!(read_str(&huge, FieldLabel::None), Err(want_trunc.clone()));
            assert_eq!(read_bytes(huge.as_bytes(), FieldLabel::None), Err(want_trunc));

            // Multibyte UTF-8 straddling the 260-byte prefix cap truncates cleanly.
            let mut straddle = Vec::from([b'a'; 259]);
            straddle.extend_from_slice("é".as_bytes());
            straddle.extend_from_slice(&[b'a'; 16]);
            let want_a = format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "a".repeat(CLOSED_SET_ERROR_MAX_CHARS)
            );
            assert_eq!(read_bytes(&straddle, FieldLabel::None), Err(want_a));

            // Invalid UTF-8 within max_wire_bytes and past max_wire_bytes both reject as bytes.
            for bad in [&[0xff_u8][..], &[0xff_u8; 2][..], &[0xff_u8; 300][..]] {
                assert_eq!(
                    read_bytes(bad, FieldLabel::None),
                    Err(String::from("invalid value: byte array, expected a bounded UTF-8 string"))
                );
            }

            // Wrong wire type reports expecting message with field label.
            let wrong = deserialize_closed_set_with_label::<Tier, _>(
                IntoDeserializer::<TestErr>::into_deserializer(123_u32),
                1,
                FieldLabel::Single("tier"),
            )
            .unwrap_err();
            assert!(wrong.0.starts_with("field `tier`: invalid type:"), "{}", wrong.0);
            assert!(wrong.0.contains("a bounded UTF-8 string"), "{}", wrong.0);
        }

        #[test]
        fn skips_closed_set_parse_when_wire_exceeds_max_bytes() {
            use core::sync::atomic::{AtomicUsize, Ordering};

            static PARSE_CALLS: AtomicUsize = AtomicUsize::new(0);

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Guarded {
                A,
            }

            impl crate::kernel::ValueSeal for Guarded {}
            impl Value for Guarded {}
            impl ClosedSet for Guarded {
                const COUNT: usize = 1;

                fn index(self) -> usize {
                    0
                }

                fn as_str(self) -> &'static str {
                    "a"
                }

                fn members() -> &'static [Self] {
                    &[Self::A]
                }

                fn parse(raw: &str) -> Result<Self, crate::primitive::ClosedSetError<Self>> {
                    PARSE_CALLS.fetch_add(1, Ordering::SeqCst);
                    if raw == "a" {
                        Ok(Self::A)
                    } else {
                        Err(crate::primitive::ClosedSetError::new(raw))
                    }
                }
            }

            assert_eq!(
                (Guarded::A.index(), Guarded::A.as_str(), Guarded::members()),
                (0, "a", &[Guarded::A][..])
            );
            let read = |s: &str| {
                deserialize_closed_set_with_label::<Guarded, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(s),
                    1,
                    FieldLabel::None,
                )
                .map_err(|err| err.0)
            };

            let before = PARSE_CALLS.load(Ordering::SeqCst);
            assert_eq!(read("a"), Ok(Guarded::A));
            assert_eq!(PARSE_CALLS.load(Ordering::SeqCst), before + 1);

            assert_eq!(read("b"), Err(String::from("unrecognized closed-set wire value \"b\"")));
            assert_eq!(PARSE_CALLS.load(Ordering::SeqCst), before + 2);

            // Over max_wire_bytes must short-circuit without invoking ClosedSet::parse.
            assert_eq!(read("zz"), Err(String::from("unrecognized closed-set wire value \"zz\"")));
            assert_eq!(PARSE_CALLS.load(Ordering::SeqCst), before + 2);

            let huge = "x".repeat(10_000);
            let want_trunc = format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "x".repeat(CLOSED_SET_ERROR_MAX_CHARS)
            );
            assert_eq!(read(&huge), Err(want_trunc));
            assert_eq!(PARSE_CALLS.load(Ordering::SeqCst), before + 2);
        }
    }

    mod model_field_key_seed {
        use alloc::format;
        use alloc::string::String;

        use serde::de::value::{BytesDeserializer, StringDeserializer};
        use serde::de::{DeserializeSeed, IntoDeserializer};

        use super::super::test_support::TestErr;
        use super::super::{FieldLabel, ModelFieldKeySeed};

        #[test]
        fn resolves_known_fields_and_reports_bounded_unknown_field_errors() {
            const FIELDS: &[&str] = &["alpha", "beta"];

            let read_str = |s: &str, max_bytes: usize, label| {
                ModelFieldKeySeed::new(label, FIELDS, max_bytes)
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(s))
                    .map_err(|err| err.0)
            };
            let read_bytes = |b: &[u8], max_bytes: usize, label| {
                ModelFieldKeySeed::new(label, FIELDS, max_bytes)
                    .deserialize(BytesDeserializer::<TestErr>::new(b))
                    .map_err(|err| err.0)
            };

            assert_eq!(read_str("alpha", 64, FieldLabel::None), Ok(0));
            assert_eq!(
                ModelFieldKeySeed::new(FieldLabel::None, FIELDS, 64)
                    .deserialize(StringDeserializer::<TestErr>::new(String::from("beta"))),
                Ok(1)
            );
            assert_eq!(read_bytes(b"beta", 64, FieldLabel::None), Ok(1));

            assert_eq!(
                read_str("gamma", 64, FieldLabel::None),
                Err(String::from("unknown field `gamma`, expected `alpha` or `beta`"))
            );
            assert_eq!(
                read_bytes(b"gamma", 64, FieldLabel::Single("inner")),
                Err(String::from(
                    "field `inner`: unknown field `gamma`, expected `alpha` or `beta`"
                ))
            );

            // Oversized unknown keys truncate to <= max_bytes with "..." on a UTF-8 boundary.
            let over = "z".repeat(5000);
            let want_trunc =
                format!("unknown field `{}...`, expected `alpha` or `beta`", "z".repeat(61));
            assert_eq!(read_str(&over, 64, FieldLabel::None), Err(want_trunc.clone()));
            assert_eq!(read_bytes(over.as_bytes(), 64, FieldLabel::None), Err(want_trunc));

            let utf8_over = "é".repeat(40);
            let want_utf8 = format!(
                "field `inner`: unknown field `{}...`, expected `alpha` or `beta`",
                "é".repeat(30)
            );
            assert_eq!(
                read_bytes(utf8_over.as_bytes(), 64, FieldLabel::Single("inner")),
                Err(want_utf8)
            );

            // Invalid UTF-8 bytes reject as invalid byte array.
            for bad in [&[0xff_u8][..], &[0xff_u8; 80][..]] {
                assert_eq!(
                    read_bytes(bad, 64, FieldLabel::None),
                    Err(String::from("invalid value: byte array, expected a bounded UTF-8 string"))
                );
            }

            // Wrong wire type keeps expecting text and field label.
            let wrong = ModelFieldKeySeed::new(FieldLabel::Single("inner"), FIELDS, 64)
                .deserialize(IntoDeserializer::<TestErr>::into_deserializer(42_u8))
                .unwrap_err();
            assert!(wrong.0.starts_with("field `inner`: invalid type:"), "{}", wrong.0);
            assert!(wrong.0.contains("a bounded UTF-8 string"), "{}", wrong.0);
        }
    }

    mod deserialize_capped_vec {
        use alloc::vec;
        use core::sync::atomic::{AtomicUsize, Ordering};

        use serde::de::IntoDeserializer;

        use super::super::deserialize_capped_vec;
        use super::super::test_support::{CountingSeqDe, TestErr};

        #[test]
        fn enforces_streaming_cap_size_hint_and_error_paths() {
            // Under cap with None size_hint:
            let pulled = AtomicUsize::new(0);
            let small: alloc::vec::Vec<usize> = deserialize_capped_vec(
                CountingSeqDe { total: 1, size_hint: None, fail_at: None, pulled: &pulled },
                3,
            )
            .unwrap();
            assert_eq!(small, vec![0]);

            // Exact limit with a Some(usize::MAX) size_hint that overstates the input:
            let pulled_exact = AtomicUsize::new(0);
            let exact: alloc::vec::Vec<usize> = deserialize_capped_vec(
                CountingSeqDe {
                    total: 3,
                    size_hint: Some(usize::MAX),
                    fail_at: None,
                    pulled: &pulled_exact,
                },
                3,
            )
            .unwrap();
            assert_eq!(exact, vec![0, 1, 2]);
            assert_eq!(pulled_exact.load(Ordering::SeqCst), 3);

            // Exceeds cap -> aborts at MAX + 1:
            let pulled_over = AtomicUsize::new(0);
            assert!(
                deserialize_capped_vec::<usize, _>(
                    CountingSeqDe {
                        total: 1000,
                        size_hint: Some(usize::MAX),
                        fail_at: None,
                        pulled: &pulled_over,
                    },
                    3
                )
                .is_err()
            );
            assert_eq!(pulled_over.load(Ordering::SeqCst), 4);

            // Element decode error inside loop:
            let pulled_elem_err = AtomicUsize::new(0);
            assert!(
                deserialize_capped_vec::<usize, _>(
                    CountingSeqDe {
                        total: 3,
                        size_hint: None,
                        fail_at: Some(1),
                        pulled: &pulled_elem_err,
                    },
                    3
                )
                .is_err()
            );

            // Post-cap syntax error on MAX + 1 probe:
            let pulled_tail_err = AtomicUsize::new(0);
            assert!(
                deserialize_capped_vec::<usize, _>(
                    CountingSeqDe {
                        total: 4,
                        size_hint: None,
                        fail_at: Some(3),
                        pulled: &pulled_tail_err,
                    },
                    3
                )
                .is_err()
            );

            // Wrong wire type exercises Visitor::expecting:
            let de_int = IntoDeserializer::<TestErr>::into_deserializer(123_u32);
            let err = deserialize_capped_vec::<usize, _>(de_int, 3).unwrap_err();
            assert!(alloc::format!("{err}").contains("a bounded sequence"));
        }
    }

    mod deserialize_capped_map {
        use core::sync::atomic::{AtomicUsize, Ordering};

        use serde::de::IntoDeserializer;

        use super::super::deserialize_capped_map;
        use super::super::test_support::{CountingMapDe, MapFailAt, TestErr};

        #[test]
        fn enforces_streaming_cap_duplicate_rejection_and_error_paths() {
            // Under cap:
            let p_small = AtomicUsize::new(0);
            let small = deserialize_capped_map::<usize, u8, _>(
                CountingMapDe { total: 1, duplicate_key: false, fail_at: None, pulled: &p_small },
                3,
            )
            .unwrap();
            assert_eq!(small.len(), 1);

            // Exact cap:
            let p_exact = AtomicUsize::new(0);
            let exact = deserialize_capped_map::<usize, u8, _>(
                CountingMapDe { total: 3, duplicate_key: false, fail_at: None, pulled: &p_exact },
                3,
            )
            .unwrap();
            assert_eq!(exact.len(), 3);

            // Exceeds cap -> aborts at MAX + 1:
            let p_over = AtomicUsize::new(0);
            assert!(
                deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: 1000,
                        duplicate_key: false,
                        fail_at: None,
                        pulled: &p_over,
                    },
                    3
                )
                .is_err()
            );
            assert_eq!(p_over.load(Ordering::SeqCst), 4);

            // Duplicate key rejected immediately on 2nd entry before decoding 2nd value:
            let p_dup = AtomicUsize::new(0);
            let dup_err = deserialize_capped_map::<usize, u8, _>(
                CountingMapDe {
                    total: 100,
                    duplicate_key: true,
                    fail_at: Some(MapFailAt::Value(1)),
                    pulled: &p_dup,
                },
                3,
            )
            .unwrap_err();
            assert!(alloc::format!("{dup_err}").contains("duplicate map key"));
            assert_eq!(p_dup.load(Ordering::SeqCst), 2);

            // Key decode error inside loop:
            let p_entry_err = AtomicUsize::new(0);
            assert!(
                deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: 3,
                        duplicate_key: false,
                        fail_at: Some(MapFailAt::Key(0)),
                        pulled: &p_entry_err,
                    },
                    3
                )
                .is_err()
            );

            // Value decode error inside loop:
            let p_val_err = AtomicUsize::new(0);
            let val_err = deserialize_capped_map::<usize, u8, _>(
                CountingMapDe {
                    total: 3,
                    duplicate_key: false,
                    fail_at: Some(MapFailAt::Value(0)),
                    pulled: &p_val_err,
                },
                3,
            )
            .unwrap_err();
            assert!(alloc::format!("{val_err}").contains("injected map value error"));

            // Post-cap error on MAX + 1 probe:
            let p_tail_err = AtomicUsize::new(0);
            assert!(
                deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: 4,
                        duplicate_key: false,
                        fail_at: Some(MapFailAt::Key(3)),
                        pulled: &p_tail_err,
                    },
                    3
                )
                .is_err()
            );

            // Wrong wire type exercises Visitor::expecting:
            let de_int = IntoDeserializer::<TestErr>::into_deserializer(123_u32);
            let err = deserialize_capped_map::<usize, u8, _>(de_int, 3).unwrap_err();
            assert!(alloc::format!("{err}").contains("a bounded map with unique keys"));
        }
    }

    mod past_cap {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        use serde::Deserialize as _;
        use serde::de::IgnoredAny;
        use serde::de::value::{MapDeserializer, SeqDeserializer};

        use super::super::test_support::UnskippableByte;
        use super::super::{
            FieldLabel, deserialize_capped_map_with_label, deserialize_capped_vec_with_label,
        };

        fn read_vec(items: &[u8], max: usize, label: FieldLabel<'_>) -> Result<Vec<u8>, String> {
            let items = SeqDeserializer::new(items.iter().copied().map(UnskippableByte));
            deserialize_capped_vec_with_label(items, max, label).map_err(|err| err.0)
        }

        fn read_map(
            keys: &[u8],
            max: usize,
            label: FieldLabel<'_>,
        ) -> Result<BTreeMap<u8, u8>, String> {
            let entries = keys.iter().map(|&key| (UnskippableByte(key), UnskippableByte(key)));
            deserialize_capped_map_with_label(MapDeserializer::new(entries), max, label)
                .map_err(|err| err.0)
        }

        #[test]
        fn the_byte_cannot_be_skipped() {
            assert_eq!(
                IgnoredAny::deserialize(UnskippableByte(1)).map_err(|err| err.0),
                Err(String::from("the type of the value is not known"))
            );
        }

        #[test]
        fn reports_the_cap_for_an_item_that_cannot_be_skipped() {
            let field = FieldLabel::Single("items");

            assert_eq!(read_vec(&[1, 2], 2, field), Ok(Vec::from([1, 2])));
            for (label, prefix) in [(FieldLabel::None, ""), (field, "field `items`: ")] {
                for items in [&[1, 2, 3][..], &[1, 2, 3, 4]] {
                    assert_eq!(
                        read_vec(items, 2, label),
                        Err(alloc::format!("{prefix}sequence item count exceeds ingress cap"))
                    );
                }
            }
        }

        #[test]
        fn reports_the_cap_for_a_key_that_cannot_be_skipped() {
            let field = FieldLabel::Single("items");

            assert_eq!(read_map(&[1, 2], 2, field), Ok(BTreeMap::from([(1, 1), (2, 2)])));
            for (label, prefix) in [(FieldLabel::None, ""), (field, "field `items`: ")] {
                for keys in [&[1, 2, 3][..], &[1, 2, 3, 4]] {
                    assert_eq!(
                        read_map(keys, 2, label),
                        Err(alloc::format!("{prefix}map entry count exceeds ingress cap"))
                    );
                }
            }
        }
    }

    mod str_len_cap {
        mod bytes_pair {
            use super::super::super::StrLenCap;

            #[test]
            fn normalizes_equal_and_ordered_byte_pairs() {
                assert_eq!(StrLenCap::bytes_pair(4, 4), StrLenCap::BytesRange { min: 4, max: 4 });
                assert_eq!(StrLenCap::bytes_pair(1, 128), StrLenCap::BytesPair(1, 128));
                assert_eq!(StrLenCap::bytes_pair(130, 1), StrLenCap::BytesPair(1, 130));
            }
        }

        mod from_str_cap {
            use super::super::super::{StrCap, StrLenCap};

            #[test]
            fn lifts_every_str_cap_variant() {
                assert_eq!(StrLenCap::from_str_cap(StrCap::Uncapped), StrLenCap::Uncapped);
                assert_eq!(
                    StrLenCap::from_str_cap(StrCap::Bytes(16)),
                    StrLenCap::BytesRange { min: 0, max: 16 }
                );
                assert_eq!(
                    StrLenCap::from_str_cap(StrCap::Chars(8)),
                    StrLenCap::CharsRange { min: 0, max: 8 }
                );
            }
        }

        mod into_str_cap {
            use super::super::super::test_support::both;
            use super::super::super::{StrCap, StrLenCap};

            #[test]
            fn projects_nonempty_empty_and_pair_summaries() {
                assert_eq!(StrLenCap::Uncapped.into_str_cap(), StrCap::Uncapped);
                assert_eq!(
                    StrLenCap::BytesRange { min: 2, max: 10 }.into_str_cap(),
                    StrCap::Bytes(10)
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 5, max: 5 }.into_str_cap(),
                    StrCap::Bytes(5)
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 5, max: 2 }.into_str_cap(),
                    StrCap::Bytes(0)
                );
                assert_eq!(StrLenCap::BytesPair(1, 128).into_str_cap(), StrCap::Bytes(128));
                assert_eq!(StrLenCap::BytesPair(128, 1).into_str_cap(), StrCap::Bytes(128));
                assert_eq!(
                    StrLenCap::BytesIntervals {
                        count: 2,
                        ranges: [(1, 2), (8, 9), (0, 0), (0, 0)],
                    }
                    .into_str_cap(),
                    StrCap::Bytes(9)
                );
                assert_eq!(
                    StrLenCap::BytesIntervals {
                        count: 6,
                        ranges: [(5, 2), (3, 7), (2, 4), (1, 1)],
                    }
                    .into_str_cap(),
                    StrCap::Bytes(7)
                );
                assert_eq!(
                    StrLenCap::BytesIntervals { count: 0, ranges: [(0, 0); 4] }.into_str_cap(),
                    StrCap::Bytes(0)
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 1, max: 6 }.into_str_cap(),
                    StrCap::Chars(6)
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 5, max: 5 }.into_str_cap(),
                    StrCap::Chars(5)
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 6, max: 1 }.into_str_cap(),
                    StrCap::Bytes(0)
                );
            }

            #[test]
            fn projects_tighter_unit_over_reachable_intervals() {
                assert_eq!(both([(1, 1), (128, 128)], 1, 4).into_str_cap(), StrCap::Bytes(1));
                assert_eq!(both([(1, 2), (8, 9)], 3, 3).into_str_cap(), StrCap::Bytes(9));
                assert_eq!(both([(1, 2)], 3, 3).into_str_cap(), StrCap::Bytes(0));
                assert_eq!(both([(1, 16)], 1, 4).into_str_cap(), StrCap::Bytes(16));
                assert_eq!(both([(1, 17)], 1, 4).into_str_cap(), StrCap::Chars(4));
                assert_eq!(both([(16, 17)], 1, 4).into_str_cap(), StrCap::Chars(4));
            }
        }

        mod intersect {
            use alloc::format;
            use alloc::string::String;

            use super::super::super::test_support::both;
            use super::super::super::{DeserializeRule, StrCap, StrCapPolicy, StrLenCap};
            use crate::composition::{And, Or};
            use crate::kernel::Refined;
            use crate::primitive::{LenBytes, LenBytesEither, LenChars, StrRule};

            #[test]
            #[allow(clippy::too_many_lines)]
            fn eliminates_infeasible_byte_alternatives_and_intersects_ranges() {
                let empty = StrLenCap::BytesRange { min: 1, max: 0 };
                let br = StrLenCap::BytesRange { min: 2, max: 10 };
                let cr = StrLenCap::CharsRange { min: 1, max: 4 };
                assert_eq!(StrLenCap::Uncapped.intersect(br), br);
                assert_eq!(br.intersect(StrLenCap::Uncapped), br);
                assert_eq!(
                    br.intersect(StrLenCap::BytesRange { min: 5, max: 8 }),
                    StrLenCap::BytesRange { min: 5, max: 8 }
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 5, max: 8 }.intersect(br),
                    StrLenCap::BytesRange { min: 5, max: 8 }
                );
                assert_eq!(
                    cr.intersect(StrLenCap::CharsRange { min: 2, max: 3 }),
                    StrLenCap::CharsRange { min: 2, max: 3 }
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 2, max: 3 }.intersect(cr),
                    StrLenCap::CharsRange { min: 2, max: 3 }
                );
                // {1, 128} ∩ {130, 1} = {1}
                let p1 = StrLenCap::bytes_pair(1, 128);
                let p2 = StrLenCap::bytes_pair(130, 1);
                assert_eq!(p1.intersect(p2), StrLenCap::BytesRange { min: 1, max: 1 });
                assert_eq!(p1.intersect(p2).into_str_cap(), StrCap::Bytes(1));
                assert_eq!(p1.intersect(p1), StrLenCap::BytesPair(1, 128));
                assert_eq!(
                    StrLenCap::bytes_pair(5, 9).intersect(StrLenCap::bytes_pair(1, 5)),
                    StrLenCap::BytesRange { min: 5, max: 5 }
                );
                assert_eq!(
                    StrLenCap::bytes_pair(1, 5).intersect(StrLenCap::bytes_pair(5, 9)),
                    StrLenCap::BytesRange { min: 5, max: 5 }
                );
                assert_eq!(
                    StrLenCap::bytes_pair(1, 5).intersect(StrLenCap::bytes_pair(2, 5)),
                    StrLenCap::BytesRange { min: 5, max: 5 }
                );
                assert_eq!(
                    StrLenCap::bytes_pair(1, 2).intersect(StrLenCap::bytes_pair(3, 4)),
                    empty
                );
                // Pair vs BytesRange
                assert_eq!(StrLenCap::bytes_pair(2, 8).intersect(br), StrLenCap::BytesPair(2, 8));
                assert_eq!(
                    StrLenCap::bytes_pair(2, 20).intersect(br),
                    StrLenCap::BytesRange { min: 2, max: 2 }
                );
                assert_eq!(
                    br.intersect(StrLenCap::bytes_pair(0, 8)),
                    StrLenCap::BytesRange { min: 8, max: 8 }
                );
                assert_eq!(StrLenCap::bytes_pair(11, 20).intersect(br), empty);
                // Pair vs CharsRange (including singleton and empty CharsRange)
                assert_eq!(
                    StrLenCap::bytes_pair(2, 16).intersect(cr),
                    both([(2, 2), (16, 16)], 1, 4)
                );
                assert_eq!(
                    StrLenCap::bytes_pair(2, 6).intersect(StrLenCap::CharsRange { min: 2, max: 2 }),
                    both([(2, 2), (6, 6)], 2, 2)
                );
                assert_eq!(cr.intersect(StrLenCap::bytes_pair(1, 128)), both([(1, 1)], 1, 4));
                assert_eq!(
                    StrLenCap::bytes_pair(1, 128)
                        .intersect(StrLenCap::CharsRange { min: 5, max: 2 }),
                    empty
                );
                // BytesRange vs CharsRange (including singletons, exact boundary eff_min==eff_max, and empty inputs)
                assert_eq!(br.intersect(cr), both([(2, 10)], 1, 4));
                assert_eq!(cr.intersect(br), both([(2, 10)], 1, 4));
                assert_eq!(
                    br.intersect(StrLenCap::CharsRange { min: 0, max: 2 }),
                    both([(2, 10)], 0, 2)
                );
                assert_eq!(
                    br.intersect(cr).intersect(StrLenCap::CharsRange { min: 3, max: 9 }),
                    both([(3, 10)], 3, 4)
                );
                assert_eq!(
                    br.intersect(cr).intersect(StrLenCap::CharsRange { min: 5, max: 9 }),
                    empty
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 1, max: 17 }.intersect(cr).into_str_cap(),
                    StrCap::Chars(4)
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 4, max: 4 }.intersect(cr),
                    both([(4, 4)], 1, 4)
                );
                assert_eq!(
                    br.intersect(StrLenCap::CharsRange { min: 2, max: 2 }),
                    both([(2, 10)], 2, 2)
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 4, max: 8 }
                        .intersect(StrLenCap::CharsRange { min: 1, max: 1 }),
                    both([(4, 8)], 1, 1)
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 9, max: 20 }.intersect(cr),
                    both([(9, 20)], 1, 4)
                );
                assert_eq!(
                    br.intersect(StrLenCap::CharsRange { min: 0, max: usize::MAX }),
                    both([(2, 10)], 0, usize::MAX)
                );
                assert_eq!(StrLenCap::BytesRange { min: 17, max: 20 }.intersect(cr), empty);
                assert_eq!(empty.intersect(cr), empty);
                assert_eq!(br.intersect(StrLenCap::CharsRange { min: 5, max: 2 }), empty);
                assert_eq!(
                    StrLenCap::BytesRange { min: 5, max: 2 }
                        .intersect(StrLenCap::CharsRange { min: 5, max: 2 }),
                    empty
                );
                // Multi-interval disjunctions prune eliminated gaps cleanly:
                let disjoint_u = StrLenCap::BytesRange { min: 1, max: 2 }
                    .union(StrLenCap::BytesRange { min: 8, max: 9 });
                assert_eq!(
                    disjoint_u,
                    StrLenCap::BytesIntervals {
                        count: 2,
                        ranges: [(1, 2), (8, 9), (0, 0), (0, 0)],
                    }
                );
                assert_eq!(
                    disjoint_u.intersect(StrLenCap::bytes_pair(1, 7)),
                    StrLenCap::BytesRange { min: 1, max: 1 }
                );
                assert_eq!(
                    StrLenCap::bytes_pair(1, 7).intersect(disjoint_u),
                    StrLenCap::BytesRange { min: 1, max: 1 }
                );
                assert_eq!(
                    disjoint_u.intersect(StrLenCap::BytesPair(1, 1)),
                    StrLenCap::BytesRange { min: 1, max: 1 }
                );
                assert_eq!(
                    disjoint_u.intersect(StrLenCap::BytesPair(8, 1)),
                    StrLenCap::BytesPair(1, 8)
                );
                assert_eq!(disjoint_u.intersect(empty), empty);
                assert_eq!(disjoint_u.intersect(StrLenCap::CharsRange { min: 5, max: 2 }), empty);
                assert_eq!(
                    disjoint_u.intersect(StrLenCap::CharsRange { min: 1, max: 2 }),
                    both([(1, 2), (8, 8)], 1, 2)
                );
                assert_eq!(
                    disjoint_u.intersect(StrLenCap::BytesRange { min: 2, max: 8 }),
                    StrLenCap::BytesPair(2, 8)
                );
            }

            #[test]
            fn drops_unreachable_bytes_before_merging_ranges() {
                let intervals = |count, ranges| StrLenCap::BytesIntervals { count, ranges };
                let left = intervals(3, [(1, 1), (4, 4), (7, 30), (0, 0)]);
                let right = intervals(4, [(1, 4), (7, 7), (9, 9), (20, 20)]);
                let two = StrLenCap::CharsRange { min: 1, max: 2 };
                for cap in [
                    left.intersect(two).intersect(right),
                    right.intersect(two.intersect(left)),
                    left.intersect(two).intersect(right.intersect(two)),
                ] {
                    assert_eq!(cap.into_str_cap(), StrCap::Bytes(7));
                }
            }

            #[test]
            fn merging_fifth_byte_range_remains_sound_upper_bound() {
                type X = And<LenBytes<9, 29>, LenChars<1, 7>>;
                type A = Or<LenBytesEither<3, 9>, LenBytes<15, 28>>;
                type B = Or<LenBytes<3, 15>, Or<LenBytes<19, 19>, LenBytes<25, 28>>>;
                type C = Or<LenBytes<9, 25>, LenBytes<28, 28>>;
                type Whole<P> = And<And<And<And<P, A>, B>, C>, LenBytesEither<9, 26>>;

                assert_eq!(<Whole<X> as StrCapPolicy>::CAP_POLICY, StrCap::Bytes(26));
                let text: Refined<String, StrRule<Whole<X>>> =
                    serde_json::from_str("\"🍋🍋a\"").unwrap();
                assert_eq!(text.as_inner(), "🍋🍋a");
                let long = "a".repeat(26);
                let raw: String =
                    <StrRule<Whole<X>> as DeserializeRule<'_, String>>::deserialize_raw(
                        serde_json::json!(long),
                    )
                    .unwrap();
                assert_eq!(raw, long);
                let checked: Result<Refined<String, StrRule<Whole<X>>>, _> =
                    serde_json::from_value(serde_json::json!(long));
                assert!(checked.is_err());
            }

            #[test]
            fn every_grouping_of_three_length_clauses_has_one_cap() {
                type B = LenBytes<1, 4096>;
                type X = LenChars<1024, 1024>;
                type Y = LenChars<2048, 2048>;
                type OrOne<P> = Or<P, LenBytes<1, 1>>;

                for cap in [
                    <OrOne<And<And<B, X>, Y>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<And<B, Y>, X>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<And<X, B>, Y>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<And<X, Y>, B>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<And<Y, B>, X>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<And<Y, X>, B>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<B, And<X, Y>>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<B, And<Y, X>>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<X, And<B, Y>>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<X, And<Y, B>>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<Y, And<B, X>>> as StrCapPolicy>::CAP_POLICY,
                    <OrOne<And<Y, And<X, B>>> as StrCapPolicy>::CAP_POLICY,
                ] {
                    assert_eq!(cap, StrCap::Bytes(1));
                }
            }

            #[test]
            fn one_byte_and_four_byte_scalars_still_decode() {
                type Clauses<Y> = And<And<LenBytes<1, 4096>, LenChars<1024, 1024>>, Y>;
                type OneByte = StrRule<Or<Clauses<LenChars<2048, 2048>>, LenBytes<1, 1>>>;
                type Live = StrRule<Or<Clauses<LenChars<1024, 1024>>, LenBytes<1, 1>>>;

                for json in [r#""a""#, r#""\u0061""#] {
                    let text: Refined<String, OneByte> = serde_json::from_str(json).unwrap();
                    assert_eq!(text.as_inner(), "a");
                }
                for scalar in ["🍋", r"\ud83c\udf4b"] {
                    let json = format!("\"{}\"", scalar.repeat(1024));
                    let text: Refined<String, Live> = serde_json::from_str(&json).unwrap();
                    assert_eq!(text.as_inner(), &"🍋".repeat(1024));
                }
            }
        }

        mod union {
            use alloc::format;
            use alloc::string::String;

            use serde::de::IntoDeserializer;

            use super::super::super::test_support::{TestErr, both};
            use super::super::super::{
                StrCap, StrCapPolicy, StrLenCap, deserialize_normalized_str,
            };
            use crate::composition::{And, Or};
            use crate::kernel::Refined;
            use crate::primitive::{LenBytes, LenBytesEither, LenChars, StrRule, Trim};

            #[test]
            #[allow(clippy::too_many_lines)]
            fn preserves_pairs_and_envelopes_disjunctions() {
                let empty_b = StrLenCap::BytesRange { min: 10, max: 5 };
                let empty_c = StrLenCap::CharsRange { min: 10, max: 5 };
                let b1 = StrLenCap::BytesRange { min: 1, max: 1 };
                let b128 = StrLenCap::BytesRange { min: 128, max: 128 };
                let c3 = StrLenCap::CharsRange { min: 3, max: 3 };
                let c6 = StrLenCap::CharsRange { min: 6, max: 6 };
                assert_eq!(StrLenCap::Uncapped.union(b1), StrLenCap::Uncapped);
                assert_eq!(b1.union(StrLenCap::Uncapped), StrLenCap::Uncapped);
                assert_eq!(empty_b.union(b1), b1);
                assert_eq!(b1.union(empty_b), b1);
                assert_eq!(empty_c.union(b1), b1);
                assert_eq!(b1.union(empty_c), b1);
                assert_eq!(empty_b.union(c3), c3);
                assert_eq!(c3.union(empty_b), c3);
                assert_eq!(empty_c.union(c3), c3);
                assert_eq!(c3.union(empty_c), c3);
                assert_eq!(c3.union(c6), StrLenCap::CharsRange { min: 3, max: 6 });
                assert_eq!(c6.union(c3), StrLenCap::CharsRange { min: 3, max: 6 });
                assert_eq!(b1.union(b128), StrLenCap::BytesPair(1, 128));
                assert_eq!(
                    b1.union(StrLenCap::BytesRange { min: 2, max: 5 }),
                    StrLenCap::BytesRange { min: 1, max: 5 }
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 1, max: 3 }
                        .union(StrLenCap::BytesRange { min: 5, max: 8 }),
                    StrLenCap::BytesIntervals {
                        count: 2,
                        ranges: [(1, 3), (5, 8), (0, 0), (0, 0)],
                    }
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 5, max: 8 }
                        .union(StrLenCap::BytesRange { min: 1, max: 3 }),
                    StrLenCap::BytesIntervals {
                        count: 2,
                        ranges: [(1, 3), (5, 8), (0, 0), (0, 0)],
                    }
                );
                // Six intervals need two merges; neither smallest gap is first.
                let four = StrLenCap::BytesIntervals {
                    count: 4,
                    ranges: [(1, 1), (10, 10), (12, 12), (20, 20)],
                };
                assert_eq!(
                    four.union(StrLenCap::BytesPair(30, 33)),
                    StrLenCap::BytesIntervals {
                        count: 4,
                        ranges: [(1, 1), (10, 12), (20, 20), (30, 33)],
                    }
                );
                // Exceeding 4 disjoint intervals soundly merges the smallest gap:
                let three = StrLenCap::BytesIntervals {
                    count: 3,
                    ranges: [(1, 2), (20, 21), (30, 31), (0, 0)],
                };
                let two = StrLenCap::BytesIntervals {
                    count: 2,
                    ranges: [(40, 41), (43, 44), (0, 0), (0, 0)],
                };
                assert_eq!(
                    three.union(two),
                    StrLenCap::BytesIntervals {
                        count: 4,
                        ranges: [(1, 2), (20, 21), (30, 31), (40, 44)],
                    }
                );
                let two_early = StrLenCap::BytesIntervals {
                    count: 2,
                    ranges: [(10, 11), (13, 14), (0, 0), (0, 0)],
                };
                let three_late = StrLenCap::BytesIntervals {
                    count: 3,
                    ranges: [(1, 2), (40, 41), (80, 81), (0, 0)],
                };
                assert_eq!(
                    two_early.union(three_late),
                    StrLenCap::BytesIntervals {
                        count: 4,
                        ranges: [(1, 2), (10, 14), (40, 41), (80, 81)],
                    }
                );
                assert_eq!(
                    StrLenCap::BytesRange { min: 1, max: 10 }
                        .union(StrLenCap::BytesRange { min: 3, max: 5 }),
                    StrLenCap::BytesRange { min: 1, max: 10 }
                );
                let empty_iv = StrLenCap::BytesIntervals {
                    count: 1,
                    ranges: [(5, 2), (0, 0), (0, 0), (0, 0)],
                };
                assert_eq!(empty_iv.union(empty_iv), StrLenCap::BytesRange { min: 1, max: 0 });
                assert_eq!(
                    StrLenCap::CharsRange { min: 2, max: 4 }
                        .union(StrLenCap::CharsRange { min: 1, max: 6 }),
                    StrLenCap::CharsRange { min: 1, max: 6 }
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 1, max: 6 }
                        .union(StrLenCap::CharsRange { min: 2, max: 4 }),
                    StrLenCap::CharsRange { min: 1, max: 6 }
                );
                assert_eq!(
                    StrLenCap::BytesPair(2, 10).union(StrLenCap::CharsRange { min: 1, max: 4 }),
                    StrLenCap::BytesRange { min: 1, max: 16 }
                );
                assert_eq!(
                    StrLenCap::CharsRange { min: 1, max: 4 }.union(StrLenCap::BytesPair(2, 10)),
                    StrLenCap::BytesRange { min: 1, max: 16 }
                );
                assert_eq!(
                    StrLenCap::BytesPair(10, 2).union(StrLenCap::BytesRange { min: 3, max: 5 }),
                    StrLenCap::BytesIntervals {
                        count: 2,
                        ranges: [(2, 5), (10, 10), (0, 0), (0, 0)],
                    }
                );
                assert_eq!(
                    StrLenCap::BytesPair(10, 2).union(StrLenCap::BytesPair(2, 2)),
                    StrLenCap::BytesPair(2, 10)
                );
            }

            #[test]
            fn joins_conjunction_in_tighter_unit() {
                let b40 = StrLenCap::BytesRange { min: 40, max: 40 };
                let c6 = StrLenCap::CharsRange { min: 6, max: 6 };
                let c9 = StrLenCap::CharsRange { min: 9, max: 9 };
                let bytes = |min, max| StrLenCap::BytesRange { min, max };
                let chars = |min, max| StrLenCap::CharsRange { min, max };
                for (conjunction, alone) in [
                    (both([(1, 16)], 2, 4), bytes(2, 16)),
                    (both([(1, 17)], 2, 4), chars(2, 4)),
                    (both([(13, 17)], 2, 4), chars(4, 4)),
                    (both([(4, 4), (5, 5)], 1, 1), bytes(4, 4)),
                    (both([(4, 4), (5, 5)], 1, 2), StrLenCap::BytesPair(4, 5)),
                    (both([(1, 2), (8, 9)], 1, 2), bytes(1, 2).union(bytes(8, 8))),
                ] {
                    for other in [c6, c9, b40, StrLenCap::BytesPair(1, 50)] {
                        assert_eq!(conjunction.union(other), alone.union(other));
                        assert_eq!(other.union(conjunction), other.union(alone));
                    }
                    for never in [bytes(1, 0), chars(2, 1), both([(20, 30)], 1, 2)] {
                        assert_eq!(never.union(conjunction), alone);
                        assert_eq!(conjunction.union(never), alone);
                    }
                }
            }

            #[test]
            fn five_byte_ranges_do_not_admit_longer_text() {
                type One = Or<And<LenBytes<4, 5>, LenChars<1, 1>>, LenBytes<1, 1>>;
                type Four = Or<Or<One, LenBytesEither<10, 12>>, LenBytes<20, 20>>;
                type Whole = And<Four, LenBytesEither<1, 11>>;

                assert_eq!(<Whole as StrCapPolicy>::CAP_POLICY, StrCap::Bytes(1));
                let text: Refined<String, StrRule<Whole>> = serde_json::from_str("\"q\"").unwrap();
                assert_eq!(text.as_inner(), "q");
            }

            #[test]
            fn later_clause_drops_byte_alternatives() {
                type FourOrFive = And<LenBytesEither<4, 5>, LenChars<1, 1>>;
                type Whole = And<Or<FourOrFive, LenChars<10, 10>>, LenBytes<1, 9>>;

                assert_eq!(<FourOrFive as StrCapPolicy>::CAP_POLICY, StrCap::Bytes(4));
                assert_eq!(<Whole as StrCapPolicy>::CAP_POLICY, StrCap::Bytes(4));
                let lemon: Refined<String, StrRule<Whole>> =
                    serde_json::from_str("\"🍋\"").unwrap();
                assert_eq!(lemon.as_inner(), "🍋");

                for (space, fits) in [(" ", true), ("\u{3000}", false)] {
                    let text = format!("{}🍋", space.repeat(64));
                    let read =
                        deserialize_normalized_str::<Trim, FourOrFive, _>(IntoDeserializer::<
                            TestErr,
                        >::into_deserializer(
                            text.as_str()
                        ));
                    assert_eq!(read.is_ok(), fits);
                }
            }
        }
    }

    mod deserialize_normalized_str {
        use serde::de::IntoDeserializer;

        use super::super::deserialize_normalized_str;
        use super::super::test_support::TestErr;
        use crate::composition::{And, Or};
        use crate::primitive::{LenBytes, LenBytesEither, LenChars, Trim};

        #[test]
        fn applies_normalization_slack_then_normalizes_and_validates() {
            type Tight = And<LenBytesEither<1, 128>, LenBytesEither<130, 1>>;

            let ok =
                deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer("  ab  "),
                )
                .unwrap();
            assert_eq!(ok.as_inner(), "ab");

            // Fails domain check after normalization (trims to empty):
            assert!(
                deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer("   ")
                )
                .is_err()
            );

            // Fails pre-allocation cap (exceeds 4 + 64 = 68 chars):
            let huge = "a".repeat(200);
            assert!(
                deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(huge.as_str())
                )
                .is_err()
            );

            // Disjunction `Or` compiles and formats errors via `OrError`:
            let or_ok = deserialize_normalized_str::<Trim, Or<LenBytes<1, 1>, LenBytes<3, 3>>, _>(
                IntoDeserializer::<TestErr>::into_deserializer("  abc  "),
            )
            .unwrap();
            assert_eq!(or_ok.as_inner(), "abc");
            assert!(
                deserialize_normalized_str::<Trim, Or<LenBytes<1, 1>, LenBytes<3, 3>>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(" ab ")
                )
                .is_err()
            );

            // Eliminated byte alternatives `{1, 128} ∩ {130, 1} = {1}` cap at 1 + 64 = 65 bytes:
            let pad_65 = alloc::format!("{}q", " ".repeat(64));
            assert_eq!(
                deserialize_normalized_str::<Trim, Tight, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(pad_65.as_str())
                )
                .unwrap()
                .as_inner(),
                "q"
            );
            let pad_66 = alloc::format!("{}q", " ".repeat(65));
            assert!(
                deserialize_normalized_str::<Trim, Tight, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(pad_66.as_str())
                )
                .is_err()
            );
        }

        #[cfg(feature = "unicode")]
        #[test]
        fn limits_the_length_before_nfc_to_the_cap_and_the_slack() {
            use crate::boundary::unicode::NormalizeNfc;
            use crate::kernel::Refined;
            use crate::primitive::StrRule;

            // Cap is 65 chars and slack is 64 chars, so pre-NFC ingress stops at 129 chars.
            for (letters, tail, chars, accepted) in
                [(64, "", 128, true), (64, "a", 129, true), (65, "", 130, false)]
            {
                let raw = alloc::format!("{}{tail}", "e\u{301}".repeat(letters));
                assert_eq!(raw.chars().count(), chars);

                let built = Refined::<_, StrRule<LenChars<1, 65>>>::try_new_normalized::<
                    NormalizeNfc,
                >(raw.clone());
                let read = deserialize_normalized_str::<NormalizeNfc, LenChars<1, 65>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(raw.as_str()),
                );

                let normalized = alloc::format!("{}{tail}", "é".repeat(letters));
                assert_eq!(built.unwrap().as_inner(), &normalized);
                assert_eq!(read.is_ok(), accepted);
            }
        }
    }

    mod str_rule {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod string {
                    use alloc::string::String;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::{LenBytes, LenBytesEither, NonEmpty, StrRule};

                    #[test]
                    fn accepts_all_six_disjoint_lengths_and_rejects_gaps() {
                        use crate::composition::Or;
                        use crate::kernel::Refined;

                        type Four = Or<LenBytesEither<1, 3>, LenBytesEither<5, 7>>;
                        type Six = Refined<String, StrRule<Or<Four, LenBytesEither<9, 11>>>>;
                        for len in 0..=12 {
                            let raw = "a".repeat(len);
                            let wire = serde_json::to_string(&raw).unwrap();
                            let result = serde_json::from_str::<Six>(&wire);
                            assert_eq!(result.is_ok(), len % 2 == 1);
                            if let Ok(value) = result {
                                assert_eq!(value.into_inner(), raw);
                            }
                        }
                    }

                    #[test]
                    fn delegates_to_capped_string_deserialization() {
                        assert_eq!(
                            <StrRule<LenBytes<1, 4>> as DeserializeRule<'_, String>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("ok")
                            )
                            .unwrap(),
                            "ok"
                        );
                        assert!(
                            <StrRule<LenBytesEither<2, 4>> as DeserializeRule<'_, String>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("12345")
                            )
                            .is_err()
                        );
                        assert_eq!(
                            <StrRule<NonEmpty> as DeserializeRule<'_, String>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("hello")
                            )
                            .unwrap(),
                            "hello"
                        );
                    }
                }
            }
        }
    }

    mod within {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::Within;

                    #[test]
                    fn deserializes_raw_numeric_carrier() {
                        assert_eq!(
                            <Within<1, 10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(5_u8)
                            )
                            .unwrap(),
                            5
                        );
                        assert!(
                            <Within<1, 10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::AtLeast;

                    #[test]
                    fn deserializes_raw_numeric_carrier() {
                        assert_eq!(
                            <AtLeast<2> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(7_u8)
                            )
                            .unwrap(),
                            7
                        );
                        assert!(
                            <AtLeast<2> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::AtMost;

                    #[test]
                    fn deserializes_raw_numeric_carrier() {
                        assert_eq!(
                            <AtMost<10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(4_u8)
                            )
                            .unwrap(),
                            4
                        );
                        assert!(
                            <AtMost<10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod index_below {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod usize {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::IndexBelow;

                    #[test]
                    fn deserializes_raw_usize_carrier() {
                        assert_eq!(
                            <IndexBelow<4> as DeserializeRule<'_, usize>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(2_usize)
                            )
                            .unwrap(),
                            2
                        );
                        assert!(
                            <IndexBelow<4> as DeserializeRule<'_, usize>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod duration_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{TestErr, duration_de};
                    use crate::primitive::DurationInRange;

                    #[test]
                    fn deserializes_raw_duration() {
                        type Rule = DurationInRange<1, 5_000_000_000>;

                        assert_eq!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(duration_de(
                                2, 0
                            ))
                            .unwrap(),
                            Duration::from_secs(2)
                        );
                        assert_eq!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(duration_de(
                                2,
                                999_999_999
                            ))
                            .unwrap(),
                            Duration::new(2, 999_999_999)
                        );
                        assert!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(duration_de(
                                0,
                                1_000_000_000
                            ))
                            .is_err()
                        );
                        assert!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                serde::de::value::SeqDeserializer::<_, TestErr>::new(
                                    [1_u64, 0_u64].into_iter()
                                )
                            )
                            .is_err()
                        );
                        for bad in [
                            [("secs", 0_u64), ("secs", 1_u64)],
                            [("nanos", 0_u64), ("nanos", 1_u64)],
                        ] {
                            assert!(
                                <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                    serde::de::value::MapDeserializer::<_, TestErr>::new(
                                        bad.into_iter()
                                    )
                                )
                                .is_err()
                            );
                        }
                        for bad in [[("secs", 0_u64)], [("nanos", 0_u64)], [("extra", 0_u64)]] {
                            assert!(
                                <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                    serde::de::value::MapDeserializer::<_, TestErr>::new(
                                        bad.into_iter()
                                    )
                                )
                                .is_err()
                            );
                        }
                        assert!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                serde::de::value::MapDeserializer::<_, TestErr>::new(
                                    [(1_u64, 0_u64)].into_iter()
                                )
                            )
                            .is_err()
                        );
                        assert_eq!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                &mut serde_json::Deserializer::from_str(r#"{"secs":1,"nanos":5}"#)
                            )
                            .unwrap(),
                            Duration::new(1, 5)
                        );
                        for bad in [
                            r#"{"secs":1,"secs":2,"nanos":0}"#,
                            r#"{"secs":1,"nanos":0,"nanos":1}"#,
                            r#"{"secs":0,"nanos":1000000000}"#,
                            r#"{"nanos":0}"#,
                            r#"{"secs":1}"#,
                            r#"{"secs":"bad","nanos":0}"#,
                            r#"{"secs":1,"nanos":"bad"}"#,
                            r#"{"extra":0}"#,
                        ] {
                            assert!(
                                <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                    &mut serde_json::Deserializer::from_str(bad)
                                )
                                .is_err()
                            );
                        }
                        assert!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }

                    #[test]
                    fn deserializes_compact_duration_sequences_only_when_non_human_readable() {
                        type Rule = DurationInRange<1, 5_000_000_000>;

                        struct NonHumanReadable<D>(D);

                        impl<'de, D: serde::Deserializer<'de>> serde::Deserializer<'de> for NonHumanReadable<D> {
                            type Error = D::Error;

                            fn is_human_readable(&self) -> bool {
                                false
                            }

                            serde::forward_to_deserialize_any! {
                                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str
                                string bytes byte_buf option unit unit_struct newtype_struct seq
                                tuple tuple_struct map struct enum identifier ignored_any
                            }

                            fn deserialize_any<V: serde::de::Visitor<'de>>(
                                self,
                                visitor: V,
                            ) -> Result<V::Value, Self::Error> {
                                self.0.deserialize_any(visitor)
                            }
                        }

                        assert!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                &mut serde_json::Deserializer::from_str("[1,0]")
                            )
                            .is_err()
                        );
                        assert_eq!(
                            <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                NonHumanReadable(&mut serde_json::Deserializer::from_str(
                                    "[1,999999999]"
                                ))
                            )
                            .unwrap(),
                            Duration::new(1, 999_999_999)
                        );
                        for bad in [
                            "[]",
                            r#"["bad",0]"#,
                            "[1]",
                            r#"[1,"bad"]"#,
                            "[1,0,2]",
                            "[1,0,",
                            "[0,1000000000]",
                        ] {
                            assert!(
                                <Rule as DeserializeRule<'_, Duration>>::deserialize_raw(
                                    NonHumanReadable(&mut serde_json::Deserializer::from_str(bad))
                                )
                                .is_err(),
                                "compact Duration accepted {bad}"
                            );
                        }
                    }
                }
            }

            pub mod deserialize_raw_labeled {
                pub mod duration {
                    use alloc::string::ToString;
                    use core::time::Duration;

                    use super::super::super::super::super::{DeserializeRule, FieldLabel};
                    use crate::primitive::DurationInRange;

                    #[test]
                    fn prefixes_duration_structural_field_errors() {
                        let ok = <DurationInRange<1, 5_000_000_000> as DeserializeRule<
                            '_,
                            Duration,
                        >>::deserialize_raw_labeled(
                            &mut serde_json::Deserializer::from_str(r#"{"secs":2,"nanos":0}"#),
                            Some("du"),
                        )
                        .unwrap();
                        assert_eq!(ok, Duration::from_secs(2));

                        let missing = <DurationInRange<1, 5_000_000_000> as DeserializeRule<
                            '_,
                            Duration,
                        >>::deserialize_raw_labeled(
                            &mut serde_json::Deserializer::from_str(r#"{"secs":1}"#),
                            Some("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(
                            missing.starts_with("field `du`: missing field `nanos`"),
                            "{missing}"
                        );

                        let dup = <DurationInRange<1, 5_000_000_000> as DeserializeRule<
                            '_,
                            Duration,
                        >>::deserialize_raw_field_label(
                            &mut serde_json::Deserializer::from_str(
                                r#"{"secs":1,"secs":2,"nanos":0}"#,
                            ),
                            FieldLabel::Single("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(dup.starts_with("field `du`: duplicate field `secs`"), "{dup}");
                    }
                }
            }
        }
    }

    mod duration_at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{TestErr, duration_de};
                    use crate::primitive::DurationAtLeast;

                    #[test]
                    fn deserializes_raw_duration() {
                        assert_eq!(
                            <DurationAtLeast<1> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                duration_de(3, 500)
                            )
                            .unwrap(),
                            Duration::new(3, 500)
                        );
                        assert!(
                            <DurationAtLeast<1> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }

            pub mod deserialize_raw_labeled {
                pub mod duration {
                    use alloc::string::ToString;
                    use core::time::Duration;

                    use super::super::super::super::super::{DeserializeRule, FieldLabel};
                    use crate::primitive::DurationAtLeast;

                    #[test]
                    fn prefixes_duration_structural_field_errors() {
                        let missing = <DurationAtLeast<1> as DeserializeRule<'_, Duration>>::deserialize_raw_labeled(
                            &mut serde_json::Deserializer::from_str(r#"{"secs":1}"#),
                            Some("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(
                            missing.starts_with("field `du`: missing field `nanos`"),
                            "{missing}"
                        );

                        let dup = <DurationAtLeast<1> as DeserializeRule<'_, Duration>>::deserialize_raw_field_label(
                            &mut serde_json::Deserializer::from_str(r#"{"secs":1,"secs":2,"nanos":0}"#),
                            FieldLabel::Single("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(dup.starts_with("field `du`: duplicate field `secs`"), "{dup}");
                    }
                }
            }
        }
    }

    mod duration_at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{TestErr, duration_de};
                    use crate::primitive::DurationAtMost;

                    #[test]
                    fn deserializes_raw_duration() {
                        assert_eq!(
                            <DurationAtMost<5_000_000_000> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                duration_de(1, 250)
                            )
                            .unwrap(),
                            Duration::new(1, 250)
                        );
                        assert!(
                            <DurationAtMost<5_000_000_000> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }

            pub mod deserialize_raw_labeled {
                pub mod duration {
                    use alloc::string::ToString;
                    use core::time::Duration;

                    use super::super::super::super::super::{DeserializeRule, FieldLabel};
                    use crate::primitive::DurationAtMost;

                    #[test]
                    fn prefixes_duration_structural_field_errors() {
                        let missing = <DurationAtMost<5_000_000_000> as DeserializeRule<
                            '_,
                            Duration,
                        >>::deserialize_raw_labeled(
                            &mut serde_json::Deserializer::from_str(r#"{"secs":1}"#),
                            Some("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(
                            missing.starts_with("field `du`: missing field `nanos`"),
                            "{missing}"
                        );

                        let dup = <DurationAtMost<5_000_000_000> as DeserializeRule<
                            '_,
                            Duration,
                        >>::deserialize_raw_field_label(
                            &mut serde_json::Deserializer::from_str(
                                r#"{"secs":1,"secs":2,"nanos":0}"#,
                            ),
                            FieldLabel::Single("du"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(dup.starts_with("field `du`: duplicate field `secs`"), "{dup}");
                    }
                }
            }
        }
    }

    mod finite {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::boundary::float::Finite;

                    #[test]
                    fn deserializes_raw_float_carrier() {
                        let v = <Finite as DeserializeRule<'_, f64>>::deserialize_raw(
                            IntoDeserializer::<TestErr>::into_deserializer(1.5_f64),
                        )
                        .unwrap();
                        assert!((v - 1.5).abs() < f64::EPSILON);
                        assert!(
                            <Finite as DeserializeRule<'_, f64>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod float_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::boundary::float::FloatInRange;

                    #[test]
                    fn deserializes_raw_float_carrier() {
                        let v = <FloatInRange<0, 1, 2, 1> as DeserializeRule<'_, f64>>::deserialize_raw(
                            IntoDeserializer::<TestErr>::into_deserializer(1.25_f64),
                        )
                        .unwrap();
                        assert!((v - 1.25).abs() < f64::EPSILON);
                        assert!(
                            <FloatInRange<0, 1, 2, 1> as DeserializeRule<'_, f64>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("bad")
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::test_support::TestErr;
                        use super::super::super::super::super::super::{
                            CapPolicy, DeserializeRule, FieldLabel,
                        };
                        use crate::boundary::date::{
                            DateInRange, DateParseError, NAIVE_DATE_MAX_WIRE_LEN, ymd_to_ce_days,
                        };

                        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
                        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                        #[test]
                        fn deserializes_raw_naive_date() {
                            assert_eq!(
                                <DateInRange<MIN, MAX> as DeserializeRule<'_, NaiveDate>>::CAP_POLICY,
                                CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN)
                            );
                            let d = <DateInRange<MIN, MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("2026-06-10"),
                            )
                            .unwrap();
                            assert_eq!(d, NaiveDate::from_ymd_opt(2026, 6, 10).unwrap());
                            let err = <DateInRange<MIN, MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("2026-6-10"),
                            )
                            .unwrap_err();
                            assert_eq!(err.0, alloc::format!("{DateParseError}"));
                            let labeled = <DateInRange<MIN, MAX> as DeserializeRule<
                                '_,
                                NaiveDate,
                            >>::deserialize_raw_labeled(
                                IntoDeserializer::<TestErr>::into_deserializer(" 2026-06-10"),
                                Some("day"),
                            )
                            .unwrap_err();
                            assert_eq!(labeled.0, alloc::format!("field `day`: {DateParseError}"));
                            let capped = <DateInRange<MIN, MAX> as DeserializeRule<
                                '_,
                                NaiveDate,
                            >>::deserialize_raw_field_label(
                                IntoDeserializer::<TestErr>::into_deserializer("2026-06-10T00:00"),
                                FieldLabel::from_opt(Some("day")),
                            )
                            .unwrap_err();
                            assert_eq!(
                                capped.0,
                                "field `day`: string byte length exceeds ingress cap"
                            );
                            let wrong_ty = <DateInRange<MIN, MAX> as DeserializeRule<
                                '_,
                                NaiveDate,
                            >>::deserialize_raw_field_label(
                                IntoDeserializer::<TestErr>::into_deserializer(42_u32),
                                FieldLabel::from_opt(Some("day")),
                            )
                            .unwrap_err();
                            assert_eq!(
                                wrong_ty.0,
                                "field `day`: invalid type: integer `42`, expected a canonical ISO-8601 date string"
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::test_support::TestErr;
                        use super::super::super::super::super::super::{
                            CapPolicy, DeserializeRule, FieldLabel,
                        };
                        use crate::boundary::date::{
                            DateAtLeast, DateParseError, NAIVE_DATE_MAX_WIRE_LEN, ymd_to_ce_days,
                        };

                        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();

                        #[test]
                        fn deserializes_raw_naive_date() {
                            assert_eq!(
                                <DateAtLeast<MIN> as DeserializeRule<'_, NaiveDate>>::CAP_POLICY,
                                CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN)
                            );
                            let d = <DateAtLeast<MIN> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("2026-06-10"),
                            )
                            .unwrap();
                            assert_eq!(d, NaiveDate::from_ymd_opt(2026, 6, 10).unwrap());
                            let err = <DateAtLeast<MIN> as DeserializeRule<'_, NaiveDate>>::deserialize_raw_labeled(
                                IntoDeserializer::<TestErr>::into_deserializer("+2026-06-10"),
                                Some("start"),
                            )
                            .unwrap_err();
                            assert_eq!(err.0, alloc::format!("field `start`: {DateParseError}"));
                            let ok_fl = <DateAtLeast<MIN> as DeserializeRule<'_, NaiveDate>>::deserialize_raw_field_label(
                                IntoDeserializer::<TestErr>::into_deserializer("+10000-01-01"),
                                FieldLabel::from_opt(Some("start")),
                            )
                            .unwrap();
                            assert_eq!(ok_fl, NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap());
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::test_support::TestErr;
                        use super::super::super::super::super::super::{
                            CapPolicy, DeserializeRule, FieldLabel,
                        };
                        use crate::boundary::date::{
                            DateAtMost, DateParseError, NAIVE_DATE_MAX_WIRE_LEN, ymd_to_ce_days,
                        };

                        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                        #[test]
                        fn deserializes_raw_naive_date() {
                            assert_eq!(
                                <DateAtMost<MAX> as DeserializeRule<'_, NaiveDate>>::CAP_POLICY,
                                CapPolicy::StrBytes(NAIVE_DATE_MAX_WIRE_LEN)
                            );
                            let d = <DateAtMost<MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("2026-06-10"),
                            )
                            .unwrap();
                            assert_eq!(d, NaiveDate::from_ymd_opt(2026, 6, 10).unwrap());
                            let err = <DateAtMost<MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw_labeled(
                                IntoDeserializer::<TestErr>::into_deserializer("2026- 06-10"),
                                Some("end"),
                            )
                            .unwrap_err();
                            assert_eq!(err.0, alloc::format!("field `end`: {DateParseError}"));
                            let ok_fl = <DateAtMost<MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw_field_label(
                                IntoDeserializer::<TestErr>::into_deserializer("-0001-12-31"),
                                FieldLabel::from_opt(Some("end")),
                            )
                            .unwrap();
                            assert_eq!(ok_fl, NaiveDate::from_ymd_opt(-1, 12, 31).unwrap());
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod rust_decimal {
                    pub mod decimal {
                        use ::rust_decimal::Decimal;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::decimal::DecimalInRange;

                        #[test]
                        fn deserializes_raw_decimal() {
                            type Rule = DecimalInRange<1, 2, 100, 0>;

                            for (input, expected) in [
                                ("12.34", Decimal::new(1234, 2)),
                                ("0.00", Decimal::ZERO),
                                ("-0.50", Decimal::new(-50, 2)),
                            ] {
                                assert_eq!(
                                    <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(input),
                                    )
                                    .unwrap(),
                                    expected
                                );
                            }
                            assert_eq!(
                                <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw_labeled(
                                    IntoDeserializer::<TestErr>::into_deserializer(-7_i64),
                                    Some("price"),
                                )
                                .unwrap(),
                                Decimal::from(-7)
                            );
                            assert_eq!(
                                <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(42_u64),
                                )
                                .unwrap(),
                                Decimal::from(42)
                            );
                            for (input, expected) in [
                                (1.25_f64, Decimal::new(125, 2)),
                                (0.0_f64, Decimal::ZERO),
                                (-0.5_f64, Decimal::new(-5, 1)),
                            ] {
                                assert_eq!(
                                    <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(input),
                                    )
                                    .unwrap(),
                                    expected
                                );
                            }
                            for bad in [
                                "bad-dec",
                                "00.5",
                                "+0.5",
                                ".5",
                                "5.",
                                "+00.50",
                                "5e-1",
                                "-0",
                                "-0.00",
                                "-0.00000000000000000000000000001",
                                "999999999999999999999999999999999",
                            ] {
                                assert!(
                                    <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(bad)
                                    )
                                    .is_err(),
                                    "expected {bad:?} to fail"
                                );
                            }
                            for bad in [-0.0_f64, -1e-29_f64, f64::INFINITY] {
                                assert!(
                                    <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(bad)
                                    )
                                    .is_err()
                                );
                            }
                            assert!(
                                <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(true)
                                )
                                .is_err()
                            );
                            assert!(
                                <Rule as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    &mut serde_json::Deserializer::from_str(r#"{"a":1}"#)
                                )
                                .is_err()
                            );
                        }

                        struct NonSelfDescribingStrDe<'a>(&'a str);

                        impl<'de> serde::Deserializer<'de> for NonSelfDescribingStrDe<'de> {
                            type Error = TestErr;

                            fn is_human_readable(&self) -> bool {
                                false
                            }

                            fn deserialize_any<V: serde::de::Visitor<'de>>(
                                self,
                                _visitor: V,
                            ) -> Result<V::Value, Self::Error> {
                                Err(serde::de::Error::custom(
                                    "bincode does not support deserialize_any",
                                ))
                            }

                            fn deserialize_str<V: serde::de::Visitor<'de>>(
                                self,
                                visitor: V,
                            ) -> Result<V::Value, Self::Error> {
                                visitor.visit_str(self.0)
                            }

                            serde::forward_to_deserialize_any! {
                                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char
                                string bytes byte_buf option unit unit_struct newtype_struct
                                seq tuple tuple_struct map struct enum identifier ignored_any
                            }
                        }

                        struct NonSelfDescribingF64De(f64);

                        impl<'de> serde::Deserializer<'de> for NonSelfDescribingF64De {
                            type Error = TestErr;

                            fn is_human_readable(&self) -> bool {
                                false
                            }

                            fn deserialize_any<V: serde::de::Visitor<'de>>(
                                self,
                                _visitor: V,
                            ) -> Result<V::Value, Self::Error> {
                                Err(serde::de::Error::custom(
                                    "bincode does not support deserialize_any",
                                ))
                            }

                            fn deserialize_f64<V: serde::de::Visitor<'de>>(
                                self,
                                visitor: V,
                            ) -> Result<V::Value, Self::Error> {
                                visitor.visit_f64(self.0)
                            }

                            serde::forward_to_deserialize_any! {
                                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 char str
                                string bytes byte_buf option unit unit_struct newtype_struct
                                seq tuple tuple_struct map struct enum identifier ignored_any
                            }
                        }

                        struct StrF64MapVisitor;

                        impl<'de> serde::de::Visitor<'de> for StrF64MapVisitor {
                            type Value = Decimal;

                            fn expecting(
                                &self,
                                f: &mut core::fmt::Formatter<'_>,
                            ) -> core::fmt::Result {
                                f.write_str("a decimal")
                            }

                            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Decimal, E> {
                                <Decimal as core::str::FromStr>::from_str(v).map_err(E::custom)
                            }

                            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Decimal, E> {
                                Decimal::try_from(v).map_err(E::custom)
                            }

                            fn visit_map<A: serde::de::MapAccess<'de>>(
                                self,
                                mut map: A,
                            ) -> Result<Decimal, A::Error> {
                                struct StrOnly(alloc::string::String);
                                impl<'de> serde::Deserialize<'de> for StrOnly {
                                    fn deserialize<D: serde::Deserializer<'de>>(
                                        d: D,
                                    ) -> Result<Self, D::Error>
                                    {
                                        struct V;
                                        impl serde::de::Visitor<'_> for V {
                                            type Value = alloc::string::String;
                                            fn expecting(
                                                &self,
                                                f: &mut core::fmt::Formatter<'_>,
                                            ) -> core::fmt::Result
                                            {
                                                f.write_str("a decimal number string")
                                            }
                                            fn visit_str<E: serde::de::Error>(
                                                self,
                                                v: &str,
                                            ) -> Result<alloc::string::String, E>
                                            {
                                                Ok(alloc::string::String::from(v))
                                            }
                                        }
                                        d.deserialize_str(V).map(Self)
                                    }
                                }
                                let _k: Option<alloc::string::String> = map.next_key()?;
                                let val: StrOnly = map.next_value()?;
                                <Decimal as core::str::FromStr>::from_str(&val.0)
                                    .map_err(serde::de::Error::custom)
                            }
                        }

                        #[test]
                        fn delegates_str_and_f64_without_deserialize_any() {
                            use serde::Deserializer as _;

                            use super::super::super::super::super::super::CanonicalDecimalDeserializer;

                            assert!(
                                NonSelfDescribingStrDe("0.5")
                                    .deserialize_any(StrF64MapVisitor)
                                    .is_err()
                            );
                            assert!(
                                NonSelfDescribingF64De(0.5)
                                    .deserialize_any(StrF64MapVisitor)
                                    .is_err()
                            );
                            assert!(
                                IntoDeserializer::<TestErr>::into_deserializer(true)
                                    .deserialize_any(StrF64MapVisitor)
                                    .is_err()
                            );

                            let mut saw_neg = false;
                            let de = CanonicalDecimalDeserializer {
                                inner: NonSelfDescribingStrDe("0.50"),
                                saw_neg_input: &mut saw_neg,
                            };
                            assert!(!de.is_human_readable());
                            assert_eq!(
                                de.deserialize_str(StrF64MapVisitor).unwrap(),
                                Decimal::new(50, 2)
                            );
                            assert!(!saw_neg);

                            let mut saw_neg = false;
                            assert_eq!(
                                CanonicalDecimalDeserializer {
                                    inner: NonSelfDescribingStrDe("-0.50"),
                                    saw_neg_input: &mut saw_neg,
                                }
                                .deserialize_str(StrF64MapVisitor)
                                .unwrap(),
                                Decimal::new(-50, 2)
                            );
                            assert!(saw_neg);

                            let mut saw_neg = false;
                            assert!(
                                CanonicalDecimalDeserializer {
                                    inner: NonSelfDescribingStrDe("00.5"),
                                    saw_neg_input: &mut saw_neg,
                                }
                                .deserialize_str(StrF64MapVisitor)
                                .is_err()
                            );

                            let mut saw_neg = false;
                            let fde = CanonicalDecimalDeserializer {
                                inner: NonSelfDescribingF64De(1.25),
                                saw_neg_input: &mut saw_neg,
                            };
                            assert!(!fde.is_human_readable());
                            assert_eq!(
                                fde.deserialize_f64(StrF64MapVisitor).unwrap(),
                                Decimal::new(125, 2)
                            );
                            assert!(!saw_neg);

                            let mut saw_neg = false;
                            assert_eq!(
                                CanonicalDecimalDeserializer {
                                    inner: NonSelfDescribingF64De(-0.0),
                                    saw_neg_input: &mut saw_neg,
                                }
                                .deserialize_f64(StrF64MapVisitor)
                                .unwrap(),
                                Decimal::ZERO
                            );
                            assert!(saw_neg);
                        }

                        #[test]
                        fn observes_negative_sign_in_arbitrary_precision_number_maps() {
                            use serde::Deserializer as _;

                            use super::super::super::super::super::super::{
                                CanonicalDecimalDeserializer, NegSignStrDeserializer,
                            };

                            let mut saw_neg = false;
                            let d = NegSignStrDeserializer {
                                inner: IntoDeserializer::<TestErr>::into_deserializer("-0.25"),
                                saw_neg_input: &mut saw_neg,
                            }
                            .deserialize_any(StrF64MapVisitor)
                            .unwrap();
                            assert_eq!(d, Decimal::new(-25, 2));
                            assert!(saw_neg);

                            let mut saw_neg = false;
                            let d = CanonicalDecimalDeserializer {
                                inner: &mut serde_json::Deserializer::from_str(
                                    r#"{"$serde_json::private::Number":"1.25"}"#,
                                ),
                                saw_neg_input: &mut saw_neg,
                            }
                            .deserialize_any(StrF64MapVisitor)
                            .unwrap();
                            assert_eq!(d, Decimal::new(125, 2));
                            assert!(!saw_neg);

                            let mut saw_neg = false;
                            let d = CanonicalDecimalDeserializer {
                                inner: &mut serde_json::Deserializer::from_str(
                                    r#"{"$serde_json::private::Number":"-0.00000000000000000000000000001"}"#,
                                ),
                                saw_neg_input: &mut saw_neg,
                            }
                            .deserialize_any(StrF64MapVisitor)
                            .unwrap();
                            assert!(d.is_zero());
                            assert!(saw_neg);

                            let mut saw_neg = false;
                            let d = CanonicalDecimalDeserializer {
                                inner: &mut serde_json::Deserializer::from_str(
                                    r#"{"$serde_json::private::Number":"-5e-1"}"#,
                                ),
                                saw_neg_input: &mut saw_neg,
                            }
                            .deserialize_any(StrF64MapVisitor)
                            .unwrap();
                            assert_eq!(d, Decimal::new(-5, 1));
                            assert!(saw_neg);

                            for bad in [r#"{"$serde_json::private::Number":123}"#, "{bad}"] {
                                let mut saw_neg = false;
                                assert!(
                                    CanonicalDecimalDeserializer {
                                        inner: &mut serde_json::Deserializer::from_str(bad),
                                        saw_neg_input: &mut saw_neg,
                                    }
                                    .deserialize_any(StrF64MapVisitor)
                                    .is_err()
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_max_scale {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod rust_decimal {
                    pub mod decimal {
                        use ::rust_decimal::Decimal;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::decimal::DecimalMaxScale;

                        #[test]
                        fn deserializes_raw_decimal() {
                            let d = <DecimalMaxScale<2> as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer("12.34"),
                            )
                            .unwrap();
                            assert_eq!(d, Decimal::new(1234, 2));
                            assert_eq!(
                                <DecimalMaxScale<2> as DeserializeRule<'_, Decimal>>::deserialize_raw_labeled(
                                    IntoDeserializer::<TestErr>::into_deserializer("0.50"),
                                    Some("amount"),
                                )
                                .unwrap(),
                                Decimal::new(50, 2)
                            );
                            assert!(
                                <DecimalMaxScale<2> as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer("00.5")
                                )
                                .is_err()
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod http_url {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod url {
                    #[allow(clippy::module_inception)]
                    pub mod url {
                        use ::url::Url;
                        use alloc::format;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::url::{HttpUrl, HttpUrlError};

                        #[test]
                        fn enforces_url_cap_and_http_scheme_validation() {
                            let u = <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(
                                    "https://example.com/hook",
                                ),
                            )
                            .unwrap();
                            assert_eq!(u.host_str(), Some("example.com"));

                            for (input, expected) in [
                                ("not a valid url", HttpUrlError::InvalidUrl),
                                ("ftp://example.com/file", HttpUrlError::UnsupportedScheme),
                                ("https://user:pass@example.com/", HttpUrlError::HasUserinfo),
                                ("https://example.com/#frag", HttpUrlError::HasFragment),
                            ] {
                                let err = <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(input),
                                )
                                .unwrap_err();
                                assert_eq!(
                                    err.0,
                                    format!("{expected}"),
                                    "unexpected error for {input:?}"
                                );
                            }

                            for non_canonical in [
                                "HTTP://A",
                                "Https://h/",
                                "http:h",
                                "http:/h",
                                "http:\\\\h",
                                "  http://h",
                                "\thttp://h",
                                "http://h  ",
                                "\u{1}http://h",
                                "http://a\tb/",
                                "http://a\nb/",
                                "http://example.com/a\x7fb",
                            ] {
                                let err = <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(non_canonical),
                                )
                                .unwrap_err();
                                assert_eq!(
                                    err.0,
                                    format!("{}", HttpUrlError::NotCanonical),
                                    "expected NotCanonical for {non_canonical:?}"
                                );
                            }

                            let huge = format!("https://example.com/{}", "a".repeat(2_100));
                            let err = <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(huge.as_str()),
                            )
                            .unwrap_err();
                            assert_eq!(err.0, "string byte length exceeds ingress cap");
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod uuid {
                    use ::uuid::Uuid;
                    use alloc::string::ToString;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::UuidWireDe;
                    use crate::boundary::uuid::UuidVersion;

                    #[test]
                    fn enforces_36_byte_cap_and_version_validation() {
                        let parsed =
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(true, "018f6b18-9c44-7e3a-8b11-123456789abc", None),
                            )
                            .unwrap();
                        assert_eq!(parsed.get_version_num(), 7);

                        for bad in [
                            "550e8400-e29b-41d4-a716-446655440000",
                            "00000000-0000-0000-0000-000000000000",
                            "{018f6b18-9c44-7e3a-8b11-123456789abc}",
                            "018f6b18-9c44-7e3a-8b11-123456789abcd",
                        ] {
                            assert!(
                                <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(true, bad, None),
                                )
                                .is_err()
                            );
                        }

                        // Non-human-readable (16-byte binary) path:
                        let bin_ok =
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", Some(parsed.as_bytes())),
                            )
                            .unwrap();
                        assert_eq!(bin_ok, parsed);

                        assert!(
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", Some(&[0_u8; 15])),
                            )
                            .is_err()
                        );
                        assert!(
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", Some(&[0_u8; 17])),
                            )
                            .is_err()
                        );
                        let nil_raw =
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", Some(Uuid::nil().as_bytes())),
                            )
                            .unwrap();
                        assert_eq!(nil_raw, Uuid::nil());
                        assert!(
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", None),
                            )
                            .unwrap_err()
                            .0
                            .contains("16-byte RFC 9562 UUID")
                        );
                    }

                    #[test]
                    fn human_readable_input_takes_text_or_sixteen_bytes() {
                        let bytes: [u8; 17] = core::array::from_fn(|i| match i {
                            6 => 0x7a,
                            8 => 0x8b,
                            _ => 0xe0,
                        });
                        let read = |wire| {
                            <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw_labeled(
                                wire,
                                Some("id"),
                            )
                        };
                        let uuid = read(UuidWireDe(true, "", Some(&bytes[..16]))).unwrap();
                        assert_eq!(uuid.as_bytes()[..], bytes[..16]);
                        let text = "e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0";
                        assert_eq!(read(UuidWireDe(true, text, None)), Ok(uuid));

                        for len in [0, 15, 17] {
                            assert_eq!(
                                read(UuidWireDe(true, text, Some(&bytes[..len]))).unwrap_err().0,
                                alloc::format!(
                                    "field `id`: invalid length {len}, \
                                     expected a 16-byte RFC 9562 UUID"
                                )
                            );
                        }
                        let huge = "a".repeat(10_000);
                        for bad in [
                            "bad",
                            "e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0x",
                            "{e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0}",
                            "urn:uuid:e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0",
                            " e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0 ",
                            huge.as_str(),
                        ] {
                            assert_eq!(
                                read(UuidWireDe(true, bad, None)).unwrap_err().0,
                                "field `id`: input is not a canonical 36-byte hyphenated UUID"
                            );
                        }
                    }

                    #[test]
                    fn human_readable_input_names_both_forms() {
                        let error = <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                            &mut serde_json::Deserializer::from_str("true"),
                        )
                        .unwrap_err()
                        .to_string();
                        assert!(
                            error.contains("expected a hyphenated UUID string or 16 bytes"),
                            "{error}"
                        );
                    }
                }
            }
        }
    }

    mod len_items {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec;
                    use alloc::vec::Vec;
                    use core::sync::atomic::AtomicUsize;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingSeqDe;
                    use crate::primitive::LenItems;

                    #[test]
                    fn delegates_to_capped_vec_deserialization() {
                        let p = AtomicUsize::new(0);
                        let ok =
                            <LenItems<1, 2> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe {
                                    total: 2,
                                    size_hint: None,
                                    fail_at: None,
                                    pulled: &p,
                                },
                            )
                            .unwrap();
                        assert_eq!(ok, vec![0, 1]);

                        let p_over = AtomicUsize::new(0);
                        assert!(
                            <LenItems<1, 2> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe {
                                    total: 5,
                                    size_hint: None,
                                    fail_at: None,
                                    pulled: &p_over,
                                }
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod distinct {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec;
                    use alloc::vec::Vec;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{TestErr, U8SeqDe};
                    use crate::primitive::Distinct;

                    #[test]
                    fn deserializes_raw_vec() {
                        assert_eq!(
                            <Distinct as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(U8SeqDe(
                                vec![1, 2, 3]
                            ))
                            .unwrap(),
                            vec![1, 2, 3]
                        );
                        assert!(
                            <Distinct as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(123_u32)
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod distinct_by {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec;
                    use alloc::vec::Vec;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{
                        SelfKey, TestErr, U8SeqDe,
                    };
                    use crate::primitive::{DistinctBy, DistinctChecker};

                    #[test]
                    fn deserializes_raw_vec() {
                        assert_eq!(
                            <DistinctBy<SelfKey> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                                U8SeqDe(vec![4, 5])
                            )
                            .unwrap(),
                            vec![4, 5]
                        );
                        assert!(SelfKey::check_distinct(&[4, 5]).is_ok());
                        assert!(
                            <DistinctBy<SelfKey> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(123_u32)
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod len_entries {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod b_tree_map {
                    use alloc::collections::BTreeMap;
                    use core::sync::atomic::AtomicUsize;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingMapDe;
                    use crate::primitive::LenEntries;

                    #[test]
                    fn delegates_to_capped_map_deserialization() {
                        let p = AtomicUsize::new(0);
                        let ok = <LenEntries<0, 2> as DeserializeRule<'_, BTreeMap<usize, u8>>>::deserialize_raw(
                            CountingMapDe {
                                total: 2,
                                duplicate_key: false,
                                fail_at: None,
                                pulled: &p,
                            },
                        )
                        .unwrap();
                        assert_eq!(ok.len(), 2);

                        let p_over = AtomicUsize::new(0);
                        assert!(
                            <LenEntries<0, 2> as DeserializeRule<'_, BTreeMap<usize, u8>>>::deserialize_raw(
                                CountingMapDe {
                                    total: 5,
                                    duplicate_key: false,
                                    fail_at: None,
                                    pulled: &p_over,
                                }
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    mod and {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use alloc::vec::Vec;
                    use core::sync::atomic::{AtomicUsize, Ordering};

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingSeqDe;
                    use crate::composition::And;
                    use crate::primitive::{Distinct, LenItems};

                    #[test]
                    fn chooses_tighter_rule_from_either_left_or_right() {
                        let p_l = AtomicUsize::new(0);
                        let left = <And<LenItems<1, 2>, Distinct> as DeserializeRule<
                            '_,
                            Vec<usize>,
                        >>::deserialize_raw(CountingSeqDe {
                            total: 2,
                            size_hint: None,
                            fail_at: None,
                            pulled: &p_l,
                        })
                        .unwrap();
                        assert_eq!(left.len(), 2);

                        let p_r = AtomicUsize::new(0);
                        let right = <And<Distinct, LenItems<1, 2>> as DeserializeRule<
                            '_,
                            Vec<usize>,
                        >>::deserialize_raw(CountingSeqDe {
                            total: 2,
                            size_hint: None,
                            fail_at: None,
                            pulled: &p_r,
                        })
                        .unwrap();
                        assert_eq!(right.len(), 2);

                        let p_over = AtomicUsize::new(0);
                        assert!(
                            <And<Distinct, LenItems<1, 2>> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe {
                                    total: 10,
                                    size_hint: None,
                                    fail_at: None,
                                    pulled: &p_over,
                                }
                            )
                            .is_err()
                        );
                        assert_eq!(p_over.load(Ordering::SeqCst), 3);
                    }
                }

                pub mod string {
                    use alloc::string::String;

                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::test_support::{
                        Borrowed, FourBytes, OneByte, Open, Raw, TestErr, TrimFour,
                        check_and_reader,
                    };
                    use super::super::super::super::super::{
                        DeserializeRule, FieldLabel, StrCap, StrReader,
                    };
                    use crate::composition::And;
                    use crate::kernel::Refined;
                    use crate::primitive::{LenBytesEither, StrRule};

                    #[test]
                    fn reads_up_to_shared_cap_and_keeps_custom_readers() {
                        check_and_reader::<Raw>("");
                    }

                    #[test]
                    fn readers_joined_at_runtime_share_lengths() {
                        fn reader<P: DeserializeRule<'static, String>>() -> StrReader<String> {
                            P::STR_READER.unwrap()
                        }
                        let read = |text: &str| {
                            let joined = reader::<StrRule<LenBytesEither<6, 20>>>()
                                .and(&reader::<StrRule<LenBytesEither<6, 24>>>());
                            assert_eq!(joined.cap, StrCap::Bytes(6));
                            joined.read(
                                IntoDeserializer::<TestErr>::into_deserializer(text),
                                FieldLabel::None,
                            )
                        };
                        assert_eq!(read("abcdef").unwrap(), "abcdef");
                        assert_eq!(
                            read("abcdefg").unwrap_err().0,
                            "string byte length exceeds ingress cap"
                        );
                    }

                    #[test]
                    fn nested_custom_rules_decode_checked_value() {
                        type Custom = And<And<Open, FourBytes>, And<Borrowed, TrimFour>>;

                        let one: Refined<String, And<StrRule<OneByte>, Custom>> =
                            serde_json::from_str("\"a\"").unwrap();
                        assert_eq!(one.as_inner(), "a");
                    }
                }
            }

            pub mod deserialize_raw_labeled {
                pub mod string {
                    use super::super::super::super::super::test_support::{
                        Labeled, check_and_reader,
                    };

                    #[test]
                    fn reads_up_to_shared_cap_and_keeps_custom_readers() {
                        check_and_reader::<Labeled>("field `s`: ");
                    }
                }
            }

            pub mod deserialize_raw_field_label {
                pub mod string {
                    use super::super::super::super::super::test_support::{
                        FieldLabeled, check_and_reader,
                    };

                    #[test]
                    fn reads_up_to_shared_cap_and_keeps_custom_readers() {
                        check_and_reader::<FieldLabeled>("field `s`: ");
                    }
                }
            }
        }
    }

    mod refined {
        pub mod serialize {
            use alloc::borrow::Cow;
            use alloc::boxed::Box;
            use alloc::string::String;

            use super::super::super::test_support::serialize_to_string;
            use crate::kernel::Refined;
            use crate::primitive::{NonEmpty, StrRule, Within};

            #[test]
            fn serializes_inner_value_transparently() {
                let val = Refined::<u8, Within<1, 10>>::try_new(7).unwrap();
                assert_eq!(serialize_to_string(&val), "7");

                let owned =
                    Refined::<String, StrRule<NonEmpty>>::try_new(String::from("hi")).unwrap();
                let view = owned.as_str_refined();
                let borrowed = Refined::<&str, StrRule<NonEmpty>>::try_new("hi").unwrap();
                let boxed =
                    Refined::<Box<str>, StrRule<NonEmpty>>::try_new(Box::from("hi")).unwrap();
                let cow = Refined::<Cow<'_, str>, StrRule<NonEmpty>>::try_new(Cow::Borrowed("hi"))
                    .unwrap();
                assert_eq!(serialize_to_string(&owned), "\"hi\"");
                assert_eq!(serialize_to_string(&view), "\"hi\"");
                assert_eq!(serialize_to_string(&borrowed), "\"hi\"");
                assert_eq!(serialize_to_string(&boxed), "\"hi\"");
                assert_eq!(serialize_to_string(&cow), "\"hi\"");
            }

            #[cfg(feature = "url")]
            #[test]
            fn distinct_urls_stay_distinct_after_json() {
                use alloc::vec;

                use url::Url;

                #[cfg(unix)]
                use super::super::super::test_support::url_wire::web_from_path;
                use super::super::super::test_support::url_wire::{
                    check_changing, check_raw_pair, check_raw_unmarked, check_web_values,
                    web_without_host,
                };

                let file = Url::parse("file:///a").unwrap();
                let urn = Url::parse("urn:a").unwrap();
                let (mut local, mut server) = (file.clone(), file.clone());
                local.set_host(Some("localhost")).unwrap();
                server.set_host(Some("server")).unwrap();
                check_raw_pair(&file, &local, &file);
                check_raw_pair(&file, &server, &server);

                let (mut spaced, mut escaped) = (urn.clone(), urn.clone());
                spaced.set_path("a ");
                escaped.set_path("a%20");
                check_raw_pair(&urn, &spaced, &urn);
                check_raw_pair(&urn, &escaped, &escaped);
                check_raw_unmarked();

                let read = Url::parse("http://example.org/b").unwrap();
                check_changing(&web_without_host("/example.org/b"), &read);
                #[cfg(unix)]
                check_changing(&web_from_path("/a/../b"), &read);

                let mut webs = vec![Url::parse("http://localhost/a").unwrap()];
                for (host, path) in [("localhost", "a "), ("localhost", "a%20%20"), ("server", "a")]
                {
                    let mut web = webs[0].clone();
                    web.set_host(Some(host)).unwrap();
                    web.set_path(path);
                    webs.push(web);
                }
                check_web_values(&webs);
            }
        }

        pub mod deserialize {
            use alloc::string::String;

            use serde::Deserialize;
            use serde::de::IntoDeserializer;

            use super::super::super::test_support::TestErr;
            use crate::kernel::Refined;
            use crate::primitive::{LenBytes, StrRule};

            #[test]
            fn deserializes_valid_and_rejects_wire_and_domain_errors() {
                type Tag = Refined<String, StrRule<LenBytes<1, 4>>>;

                let ok =
                    Tag::deserialize(IntoDeserializer::<TestErr>::into_deserializer("ok")).unwrap();
                assert_eq!(ok.as_inner(), "ok");

                // Wire cap failure (aborts in `P::deserialize_raw?`):
                assert!(
                    Tag::deserialize(IntoDeserializer::<TestErr>::into_deserializer("12345"))
                        .is_err()
                );

                // Domain invariant failure (fails `Self::try_new` after decode):
                assert!(
                    Tag::deserialize(IntoDeserializer::<TestErr>::into_deserializer("")).is_err()
                );
            }
        }
    }

    mod refined_field_seed {
        mod with_label {
            use alloc::string::String;

            use serde::de::{DeserializeSeed, IntoDeserializer};

            use super::super::super::RefinedFieldSeed;
            use super::super::super::test_support::TestErr;
            use crate::primitive::{LenBytes, StrRule};

            #[test]
            fn prefixes_domain_validation_errors_with_field_label() {
                type Seed = RefinedFieldSeed<String, StrRule<LenBytes<1, 4>>>;
                let ok = Seed::with_label("code")
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer("ok"))
                    .unwrap();
                assert_eq!(ok, "ok");

                let err = Seed::with_label("code")
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(""))
                    .unwrap_err();
                assert!(err.0.contains("field `code`: "));
            }
        }

        pub mod default {
            use alloc::string::String;

            use serde::de::{DeserializeSeed, IntoDeserializer};

            use super::super::super::RefinedFieldSeed;
            use super::super::super::test_support::TestErr;
            use crate::primitive::{LenBytes, StrRule};

            #[test]
            fn default_constructs_usable_field_seed() {
                let seed = RefinedFieldSeed::<String, StrRule<LenBytes<1, 4>>>::default();
                let val =
                    seed.deserialize(IntoDeserializer::<TestErr>::into_deserializer("ok")).unwrap();
                assert_eq!(val, "ok");
            }
        }

        pub mod deserialize_seed {
            pub mod deserialize {
                use alloc::string::String;

                use serde::de::{DeserializeSeed, IntoDeserializer};

                use super::super::super::super::RefinedFieldSeed;
                use super::super::super::super::test_support::TestErr;
                use crate::primitive::{LenBytes, StrRule};

                #[test]
                fn decodes_and_unwraps_valid_field_and_rejects_invalid() {
                    type Seed = RefinedFieldSeed<String, StrRule<LenBytes<1, 4>>>;

                    let ok = Seed::default()
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer("ok"))
                        .unwrap();
                    assert_eq!(ok, "ok");

                    assert!(
                        Seed::default()
                            .deserialize(IntoDeserializer::<TestErr>::into_deserializer("12345"))
                            .is_err()
                    );
                    let empty_err = Seed::default()
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(""))
                        .unwrap_err();
                    assert!(!empty_err.0.contains("field `"));
                    let labeled_err = Seed::with_label("code")
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(""))
                        .unwrap_err();
                    assert!(labeled_err.0.contains("field `code`: "));
                }
            }
        }
    }

    mod spec_dispatch {
        mod of_field {
            use alloc::collections::BTreeMap;
            use alloc::vec::Vec;
            use core::num::Wrapping;

            use serde_json::json;

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::AtLeast;

            type Port = Refined<u8, AtLeast<1>>;

            const LABEL: FieldLabel<'static> = FieldLabel::Single("ports");
            const BELOW: Option<&str> = Some("field `ports`: value 0 is below the allowed minimum");

            #[test]
            fn selects_reader_for_borrowed_field_type() {
                let labeled = SpecDispatch::of_field(own::<Port>())[()](LABEL);
                let plain = SpecDispatch::of_field(own::<Wrapping<u8>>())[()](LABEL);
                let map = SpecDispatch::of_field(own::<BTreeMap<Wrapping<u8>, Port>>())[()](LABEL);

                assert_eq!(read_json(labeled, json!(0)).err().as_deref(), BELOW);
                assert_eq!(read_json(plain, json!(0)), Ok(Wrapping(0)));
                assert_eq!(read_json(map, json!({"1": 0})).err().as_deref(), BELOW);
            }

            #[test]
            fn projects_sequence_map_and_tuple_components() {
                let item = SpecDispatch::of_field(own::<Vec<Port>>()).elem();
                let key = SpecDispatch::of_field(own::<BTreeMap<Port, u8>>()).key();
                let value = SpecDispatch::of_field(own::<BTreeMap<u8, Port>>()).value();
                let second = SpecDispatch::of_field(own::<(u8, Port)>()).tuple_elem::<1>();

                for seed in [item, key, value, second].map(|part| part[()](LABEL)) {
                    assert_eq!(read_json(seed, json!(0)).err().as_deref(), BELOW);
                }
            }
        }
    }

    mod refined_seq_seed {
        mod new {
            use serde_json::json;

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, RefinedSeqSeed, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::{AtLeast, LenItems};

            #[test]
            fn checks_items_cap_and_length_rule() {
                let label = FieldLabel::Single("ports");
                let item = SpecDispatch::of_field(own::<Refined<u8, AtLeast<1>>>());
                let item = item[()](label);
                let seed = || RefinedSeqSeed::<LenItems<2, 3>, _>::new(label, item);

                let error = |json| read_json(seed(), json).err();

                assert_eq!(error(json!([1, 2])), None);
                assert_eq!(
                    error(json!([1, 0])).as_deref(),
                    Some("field `ports`: index 1: value 0 is below the allowed minimum")
                );
                assert_eq!(
                    error(json!([1])).as_deref(),
                    Some("field `ports`: collection length 1 is out of allowed range")
                );
                let over_cap = error(json!([1, 2, 3, 4]));
                assert!(over_cap.is_some());
                assert_eq!(error(json!([1, 2, 3, 4, "rest"])), over_cap);
                assert!(error(json!(1)).is_some());
            }
        }
    }

    mod refined_map_seed {
        mod new {
            use serde_json::json;

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, RefinedMapSeed, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::{AtLeast, LenEntries};

            #[test]
            fn checks_entries_cap_and_length_rule() {
                let label = FieldLabel::Single("ports");
                let part = SpecDispatch::of_field(own::<Refined<u8, AtLeast<1>>>());
                let part = part[()](label);
                let seed = || RefinedMapSeed::<LenEntries<2, 3>, _, _>::new(label, part, part);

                let error = |json| read_json(seed(), json).err();

                assert_eq!(error(json!({"1": 1, "2": 2})), None);
                assert_eq!(
                    error(json!({"0": 1, "2": 2})).as_deref(),
                    Some("field `ports`: value 0 is below the allowed minimum")
                );
                assert_eq!(
                    error(json!({"1": 0, "2": 2})).as_deref(),
                    Some("field `ports`: key `1`: value 0 is below the allowed minimum")
                );
                assert_eq!(
                    error(json!({"1": 1})).as_deref(),
                    Some("field `ports`: collection length 1 is out of allowed range")
                );
                let over_cap = error(json!({"1": 1, "2": 2, "3": 3, "4": 4}));
                assert!(over_cap.is_some());
                let rest = json!({"1": 1, "2": 2, "3": 3, "4": 4, "5": "rest"});
                assert_eq!(error(rest), over_cap);
                assert!(error(json!(1)).is_some());
            }
        }
    }

    mod prefix_structural_err {
        use alloc::format;
        use alloc::string::String;
        use core::fmt::{self, Formatter};

        use serde::de;

        use super::super::{FieldLabel, prefix_structural_err};

        struct WrapErr(String);
        impl fmt::Debug for WrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({})", self.0)
            }
        }
        impl fmt::Display for WrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({})", self.0)
            }
        }
        impl core::error::Error for WrapErr {}
        impl de::Error for WrapErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
        }

        struct NewlineErr(String);
        impl fmt::Debug for NewlineErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                writeln!(f, "{}", self.0)
            }
        }
        impl fmt::Display for NewlineErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                writeln!(f, "{}", self.0)
            }
        }
        impl core::error::Error for NewlineErr {}
        impl de::Error for NewlineErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
        }

        struct DebugWrapErr(String);
        impl fmt::Debug for DebugWrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({:?})", self.0)
            }
        }
        impl fmt::Display for DebugWrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({:?})", self.0)
            }
        }
        impl core::error::Error for DebugWrapErr {}
        impl de::Error for DebugWrapErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
        }

        #[test]
        fn avoids_double_wrapping_decorated_format_errors() {
            let label = FieldLabel::Single("x");
            assert_eq!(format!("{:?}", WrapErr(String::from("dbg"))), "Wrap(dbg)");
            assert_eq!(format!("{:?}", NewlineErr(String::from("dbg"))), "dbg\n");

            assert_eq!(prefix_structural_err::<u8, WrapErr>(Ok(1), label).unwrap(), 1);
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, WrapErr>(
                        Err(WrapErr(String::from("invalid type: boolean `true`, expected u8"))),
                        FieldLabel::None,
                    )
                    .unwrap_err()
                ),
                "Wrap(invalid type: boolean `true`, expected u8)"
            );
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, WrapErr>(
                        Err(WrapErr(String::from("invalid type: boolean `true`, expected u8"))),
                        label,
                    )
                    .unwrap_err()
                ),
                "Wrap(field `x`: invalid type: boolean `true`, expected u8)"
            );
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, WrapErr>(
                        Err(WrapErr(String::from("Syntax(5)"))),
                        label,
                    )
                    .unwrap_err()
                ),
                "Wrap(Syntax(5))"
            );

            assert_eq!(prefix_structural_err::<u8, NewlineErr>(Ok(1), label).unwrap(), 1);
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, NewlineErr>(
                        Err(NewlineErr(String::from("invalid type: boolean `true`, expected u8"))),
                        FieldLabel::None,
                    )
                    .unwrap_err()
                ),
                "invalid type: boolean `true`, expected u8\n"
            );
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, NewlineErr>(
                        Err(NewlineErr(String::from("invalid type: boolean `true`, expected u8"))),
                        label,
                    )
                    .unwrap_err()
                ),
                "field `x`: invalid type: boolean `true`, expected u8\n"
            );
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, NewlineErr>(
                        Err(NewlineErr(String::from("domain bad"))),
                        label,
                    )
                    .unwrap_err()
                ),
                "domain bad\n"
            );

            // `{:?}`-escaping formats (such as `ciborium`) fail closed on decoration
            // stripping so quoted structural errors are never double-escaped.
            assert_eq!(format!("{:?}", DebugWrapErr(String::from("dbg"))), "Wrap(\"dbg\")");
            assert_eq!(
                format!(
                    "{}",
                    prefix_structural_err::<u8, DebugWrapErr>(
                        Err(DebugWrapErr(String::from(
                            "invalid type: string \"a\\\"b\", expected u8"
                        ))),
                        label,
                    )
                    .unwrap_err()
                ),
                "Wrap(\"invalid type: string \\\"a\\\\\\\"b\\\", expected u8\")"
            );
        }
    }

    mod deserialize_capped_string_with_label {
        use alloc::string::String;

        use serde::de::IntoDeserializer;

        use super::super::test_support::TestErr;
        use super::super::{FieldLabel, StrCap, deserialize_capped_string_with_label};

        #[test]
        fn enforces_cap_and_attaches_field_label_on_borrowed_and_owned() {
            assert_eq!(
                deserialize_capped_string_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer("ok"),
                    StrCap::Bytes(2),
                    FieldLabel::Single("name"),
                )
                .unwrap(),
                "ok"
            );
            assert_eq!(
                deserialize_capped_string_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer(String::from("ok")),
                    StrCap::Bytes(2),
                    FieldLabel::Single("name"),
                )
                .unwrap(),
                "ok"
            );
            let err = deserialize_capped_string_with_label(
                IntoDeserializer::<TestErr>::into_deserializer("abc"),
                StrCap::Bytes(2),
                FieldLabel::Single("name"),
            )
            .unwrap_err();
            assert!(err.0.contains("field `name`: "));
            let owned_err = deserialize_capped_string_with_label(
                IntoDeserializer::<TestErr>::into_deserializer(String::from("abc")),
                StrCap::Bytes(2),
                FieldLabel::Single("name"),
            )
            .unwrap_err();
            assert!(owned_err.0.contains("field `name`: "));
            let wrong_ty = deserialize_capped_string_with_label(
                IntoDeserializer::<TestErr>::into_deserializer(7u8),
                StrCap::Bytes(2),
                FieldLabel::Single("name"),
            )
            .unwrap_err();
            assert!(wrong_ty.0.contains("bounded UTF-8 string"));
        }
    }

    mod deserialize_labeled_impls {
        use alloc::borrow::Cow;
        use alloc::boxed::Box;
        use alloc::collections::{BTreeMap, BTreeSet};
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::marker::PhantomData;
        use core::num::{
            NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
            NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
        };
        use core::time::Duration;

        use serde::de::value::{MapDeserializer, SeqDeserializer};
        use serde::de::{DeserializeSeed, EnumAccess, IntoDeserializer, VariantAccess};

        use super::super::test_support::TestErr;
        use super::super::{
            CapPolicy, DeserializeLabeled, DeserializeRule, FieldLabel, LabeledItemSeed,
            LabeledRefinedFieldSeed, SpecDispatch, deserialize_map_with_policy_and_seeds,
            deserialize_vec_with_policy_and_seed,
        };
        use crate::kernel::Refined;
        use crate::primitive::{AtLeast, Distinct, LenBytes, LenEntries, LenItems, StrRule};

        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        struct PlainWrap(u8);
        impl<'de> serde::Deserialize<'de> for PlainWrap {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                u8::deserialize(d).map(Self)
            }
        }

        enum TagKind<'a> {
            U64(u64),
            Bytes(&'a [u8]),
            WrongType,
        }

        struct TagDe<'a>(TagKind<'a>);
        impl<'de> serde::Deserializer<'de> for TagDe<'_> {
            type Error = TestErr;
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                match self.0 {
                    TagKind::U64(n) => visitor.visit_u64(n),
                    TagKind::Bytes(b) => visitor.visit_bytes(b),
                    TagKind::WrongType => visitor.visit_bool(false),
                }
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }

        struct RawVariantAccess(u8);
        impl<'de> VariantAccess<'de> for RawVariantAccess {
            type Error = TestErr;
            fn unit_variant(self) -> Result<(), Self::Error> {
                Err(TestErr(String::from("unit")))
            }
            fn newtype_variant_seed<T: DeserializeSeed<'de>>(
                self,
                seed: T,
            ) -> Result<T::Value, Self::Error> {
                seed.deserialize(IntoDeserializer::<TestErr>::into_deserializer(self.0))
            }
            fn tuple_variant<V: serde::de::Visitor<'de>>(
                self,
                _len: usize,
                _visitor: V,
            ) -> Result<V::Value, Self::Error> {
                Err(TestErr(String::from("tuple")))
            }
            fn struct_variant<V: serde::de::Visitor<'de>>(
                self,
                _fields: &'static [&'static str],
                _visitor: V,
            ) -> Result<V::Value, Self::Error> {
                Err(TestErr(String::from("struct")))
            }
        }

        struct RawEnumDe<'a>(TagKind<'a>, u8);
        impl<'de> EnumAccess<'de> for RawEnumDe<'_> {
            type Error = TestErr;
            type Variant = RawVariantAccess;
            fn variant_seed<V: DeserializeSeed<'de>>(
                self,
                seed: V,
            ) -> Result<(V::Value, Self::Variant), Self::Error> {
                let tag = seed.deserialize(TagDe(self.0))?;
                Ok((tag, RawVariantAccess(self.1)))
            }
        }
        impl<'de> serde::Deserializer<'de> for RawEnumDe<'_> {
            type Error = TestErr;
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_enum(self)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }

        struct AnyNullDe;
        impl<'de> serde::Deserializer<'de> for AnyNullDe {
            type Error = TestErr;
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_unit()
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }

        #[test]
        fn mixed_maps_label_constrained_keys_values_and_nested_chains() {
            type Port = Refined<u8, AtLeast<1>>;
            type CustomValMap = BTreeMap<PlainWrap, Port>;
            type CustomKeyMap = BTreeMap<Port, PlainWrap>;
            type Wrapped = Option<Box<Vec<CustomValMap>>>;
            type DeepPlainToPort = BTreeMap<Port, BTreeMap<PlainWrap, CustomValMap>>;
            let label = FieldLabel::Single("routes");
            let expected = "field `routes`: value 0 is below the allowed minimum";

            // Single-level mixed maps: custom key + labeled value, and labeled key + custom value.
            let pair = || MapDeserializer::<_, TestErr>::new([(0u8, 0u8)].into_iter());
            assert_eq!(
                SpecDispatch::<CustomValMap>::new()[()](label).deserialize(pair()).unwrap_err().0,
                expected
            );
            assert_eq!(
                SpecDispatch::<CustomKeyMap>::new()[()](label).deserialize(pair()).unwrap_err().0,
                expected
            );

            // Wrappers (`Option`, `Box`, `Vec`) and outer maps preserve labels.
            let wrapped_err = SpecDispatch::<Wrapped>::new()[()](label)
                .deserialize(serde_json::json!([{"1": 0}]))
                .unwrap_err();
            assert_eq!(alloc::format!("{wrapped_err}"), expected);
            let nested_err = SpecDispatch::<BTreeMap<String, CustomValMap>>::new()[()](label)
                .deserialize(serde_json::json!({"x": {"1": 0}}))
                .unwrap_err();
            assert_eq!(alloc::format!("{nested_err}"), expected);
            let plain_outer_err =
                SpecDispatch::<BTreeMap<PlainWrap, CustomValMap>>::new()[()](label)
                    .deserialize(serde_json::json!({"2": {"1": 0}}))
                    .unwrap_err();
            assert_eq!(alloc::format!("{plain_outer_err}"), expected);

            // Multi-level chains (ViaValues, ViaKeys, ViaPlainKeys, OuterMap, PlainInner).
            let deep_err = SpecDispatch::<BTreeMap<u8, DeepPlainToPort>>::new()[()](label)
                .deserialize(serde_json::json!({"1": {"2": {"3": {"4": 0}}}}))
                .unwrap_err();
            assert_eq!(alloc::format!("{deep_err}"), expected);
            let deep_outer_key_err = SpecDispatch::<DeepPlainToPort>::new()[()](label)
                .deserialize(serde_json::json!({"0": {"3": {"4": 1}}}))
                .unwrap_err();
            assert_eq!(alloc::format!("{deep_outer_key_err}"), expected);

            // Constrained key beneath one or two custom keys.
            let under_two_plain = SpecDispatch::<
                BTreeMap<PlainWrap, BTreeMap<PlainWrap, CustomKeyMap>>,
            >::new()[()](label)
            .deserialize(serde_json::json!({"1": {"2": {"0": 9}}}))
            .unwrap_err();
            assert_eq!(alloc::format!("{under_two_plain}"), expected);

            // Primitive key chain to constrained key with custom value.
            let under_prim_keys =
                SpecDispatch::<BTreeMap<String, BTreeMap<u8, CustomKeyMap>>>::new()[()](label)
                    .deserialize(serde_json::json!({"a": {"1": {"0": 9}}}))
                    .unwrap_err();
            assert_eq!(alloc::format!("{under_prim_keys}"), expected);

            // `Box<str>` leaf key counts as labeled.
            let boxed_key_err = SpecDispatch::<Box<BTreeMap<Box<str>, Port>>>::new()[()](label)
                .deserialize(serde_json::json!({"k": 0}))
                .unwrap_err();
            assert_eq!(
                alloc::format!("{boxed_key_err}"),
                "field `routes`: key `k`: value 0 is below the allowed minimum"
            );
            let boxed_key_ok = SpecDispatch::<Box<BTreeMap<Box<str>, Port>>>::new()[()](label)
                .deserialize(serde_json::json!({"k": 5}))
                .unwrap();
            assert_eq!(*boxed_key_ok["k"].as_inner(), 5);
        }

        #[test]
        fn mixed_map_keys_keep_the_label_through_wrapped_maps() {
            type Port = Refined<u8, AtLeast<1>>;
            type Table = BTreeMap<Port, PlainWrap>;
            type Groups = BTreeMap<String, Option<Box<Vec<BTreeMap<u8, Table>>>>>;

            let err = SpecDispatch::<Groups>::new()[()](FieldLabel::Single("groups"))
                .deserialize(serde_json::json!({"a": [{"2": {"0": 3}}]}))
                .unwrap_err();

            assert_eq!(
                alloc::format!("{err}"),
                "field `groups`: value 0 is below the allowed minimum"
            );
        }

        #[test]
        fn deeply_nested_mixed_maps_preserve_field_label() {
            type Port = Refined<u8, AtLeast<1>>;
            type Leaf = BTreeMap<Port, PlainWrap>;
            type Groups = BTreeMap<String, BTreeMap<Port, Option<Box<Vec<Leaf>>>>>;
            type DeepAlternating =
                BTreeMap<PlainWrap, BTreeMap<Port, BTreeMap<PlainWrap, BTreeMap<Port, PlainWrap>>>>;
            struct KeyPass;
            impl crate::DistinctChecker<Port> for KeyPass {
                fn check_distinct(_items: &[Port]) -> Result<(), crate::DuplicateError> {
                    Ok(())
                }
            }
            impl crate::WireKeyPreserving<Port> for KeyPass {}

            let err = SpecDispatch::<Groups>::new()[()](FieldLabel::Single("groups"))
                .deserialize(serde_json::json!({"a": {"1": [{"0": 3}]}}))
                .unwrap_err();
            assert_eq!(
                alloc::format!("{err}"),
                "field `groups`: value 0 is below the allowed minimum"
            );

            let deep_err = SpecDispatch::<DeepAlternating>::new()[()](FieldLabel::Single("deep"))
                .deserialize(serde_json::json!({"1": {"2": {"3": {"0": 4}}}}))
                .unwrap_err();
            assert_eq!(
                alloc::format!("{deep_err}"),
                "field `deep`: value 0 is below the allowed minimum"
            );

            let type_err = SpecDispatch::<Groups>::new()[()](FieldLabel::Single("groups"))
                .deserialize(serde_json::json!({"a": {"1": [{"2": "not-a-u8"}]}}))
                .unwrap_err();
            assert!(
                alloc::format!("{type_err}").starts_with("field `groups`: invalid type:"),
                "carrier type error should carry field prefix: {type_err}"
            );

            // Uncapped `Distinct` and `DistinctBy` labeled raw readers also propagate field labels.
            let distinct_err =
                <crate::Distinct as DeserializeRule<'_, Vec<Port>>>::deserialize_raw_labeled(
                    serde_json::json!([0]),
                    Some("ports"),
                )
                .unwrap_err();
            assert_eq!(
                alloc::format!("{distinct_err}"),
                "field `ports`: index 0: value 0 is below the allowed minimum"
            );
            let by_err =
                <crate::DistinctBy<KeyPass> as DeserializeRule<'_, Vec<Port>>>::deserialize_raw_labeled(
                    serde_json::json!([0]),
                    Some("ports"),
                )
                .unwrap_err();
            assert_eq!(
                alloc::format!("{by_err}"),
                "field `ports`: index 0: value 0 is below the allowed minimum"
            );
            let by_field_err =
                <crate::DistinctBy<KeyPass> as DeserializeRule<'_, Vec<Port>>>::deserialize_raw_field_label(
                    serde_json::json!([0]),
                    FieldLabel::Single("ports"),
                )
                .unwrap_err();
            assert_eq!(
                alloc::format!("{by_field_err}"),
                "field `ports`: index 0: value 0 is below the allowed minimum"
            );
            assert!(<KeyPass as crate::DistinctChecker<Port>>::check_distinct(&[]).is_ok());
        }

        #[test]
        fn plain_outer_key_preserves_key_and_value_labels_inside() {
            type Port = Refined<u8, AtLeast<1>>;
            type Routes = BTreeMap<PlainWrap, BTreeMap<Port, Port>>;
            let reader = SpecDispatch::<Routes>::new();

            let errors = [serde_json::json!({"1": {"0": 1}}), serde_json::json!({"1": {"1": 0}})]
                .map(|input| {
                    let err = reader[()](FieldLabel::Single("routes")).deserialize(input);
                    alloc::format!("{}", err.unwrap_err())
                });

            assert_eq!(
                errors,
                ["field `routes`: value 0 is below the allowed minimum"; 2].map(String::from)
            );
        }

        #[test]
        fn wide_tuple_labels_last_element() {
            type Port = Refined<u8, AtLeast<1>>;
            let reader = SpecDispatch::<(u8, u8, u8, u8, Port)>::new();

            let err = reader[()](FieldLabel::Single("ports"))
                .deserialize(serde_json::json!([1, 1, 1, 1, 0]))
                .unwrap_err();

            assert_eq!(
                alloc::format!("{err}"),
                "field `ports`: index 4: value 0 is below the allowed minimum"
            );
        }

        #[test]
        fn every_tuple_width_reports_each_missing_element() {
            type Port = Refined<u8, AtLeast<1>>;
            fn lengths<T: for<'de> DeserializeLabeled<'de>>(width: usize) -> Vec<Option<String>> {
                (0..=width)
                    .map(|len| {
                        let input =
                            SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8; len].into_iter());
                        T::deserialize_labeled(input, FieldLabel::None).err().map(|err| err.0)
                    })
                    .collect()
            }
            let expected: Vec<Vec<Option<String>>> = (2..=8)
                .map(|width| {
                    (0..=width)
                        .map(|len| {
                            (len < width).then(|| {
                                alloc::format!(
                                    "invalid length {len}, expected a tuple of size {width}"
                                )
                            })
                        })
                        .collect()
                })
                .collect();

            let observed = [
                lengths::<(Port, Port)>(2),
                lengths::<(Port, Port, Port)>(3),
                lengths::<(Port, Port, Port, Port)>(4),
                lengths::<(Port, Port, Port, Port, Port)>(5),
                lengths::<(Port, Port, Port, Port, Port, Port)>(6),
                lengths::<(Port, Port, Port, Port, Port, Port, Port)>(7),
                lengths::<(Port, Port, Port, Port, Port, Port, Port, Port)>(8),
            ];

            assert_eq!(observed.as_slice(), expected.as_slice());
        }

        #[test]
        fn ordinary_result_arm_leaves_other_arm_labeled() {
            type Port = Refined<u8, AtLeast<1>>;
            let label = FieldLabel::Single("pick");

            let errors = [
                SpecDispatch::<Result<Port, PlainWrap>>::new()[()](label)
                    .deserialize(serde_json::json!({"Ok": 0}))
                    .unwrap_err(),
                SpecDispatch::<Result<PlainWrap, Port>>::new()[()](label)
                    .deserialize(serde_json::json!({"Err": 0}))
                    .unwrap_err(),
            ];

            assert_eq!(
                errors.map(|err| alloc::format!("{err}")),
                [
                    "field `pick`: value 0 is below the allowed minimum",
                    "field `pick`: value 0 is below the allowed minimum"
                ]
            );
        }

        #[test]
        fn ordinary_pair_element_leaves_other_labeled_through_wrappers() {
            type Port = Refined<u8, AtLeast<1>>;
            let label = FieldLabel::Single("pairs");

            let errors = [
                SpecDispatch::<Option<Vec<(PlainWrap, Port)>>>::new()[()](label)
                    .deserialize(serde_json::json!([[1, 0]]))
                    .unwrap_err(),
                SpecDispatch::<Option<Vec<(Port, PlainWrap)>>>::new()[()](label)
                    .deserialize(serde_json::json!([[0, 1]]))
                    .unwrap_err(),
            ];

            assert_eq!(
                errors.map(|err| alloc::format!("{err}")),
                [
                    "field `pairs`: value 0 is below the allowed minimum",
                    "field `pairs`: value 0 is below the allowed minimum"
                ]
            );
        }

        #[test]
        fn result_tags_distinguish_malformed_bytes_from_unknown_names() {
            use core::fmt;
            use serde::de::{Error, Expected, Unexpected, value::MapAccessDeserializer};

            #[derive(Debug)]
            struct RecordedTagErr {
                text: String,
                unexpected_bytes: Option<Vec<u8>>,
            }

            impl fmt::Display for RecordedTagErr {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str(&self.text)
                }
            }

            impl core::error::Error for RecordedTagErr {}

            impl Error for RecordedTagErr {
                fn custom<T: fmt::Display>(msg: T) -> Self {
                    Self { text: alloc::format!("{msg}"), unexpected_bytes: None }
                }

                fn invalid_value(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
                    let mut err =
                        Self::custom(format_args!("invalid value: {unexp}, expected {exp}"));
                    if let Unexpected::Bytes(raw) = unexp {
                        err.unexpected_bytes = Some(raw.to_vec());
                    }
                    err
                }
            }

            let decode_bytes_tag = |tag: &[u8]| {
                let map = MapDeserializer::<_, RecordedTagErr>::new([(tag, 1_u8)].into_iter());
                Result::<u8, u8>::deserialize_labeled(
                    MapAccessDeserializer::new(map),
                    FieldLabel::None,
                )
                .unwrap_err()
            };

            for malformed in [b"\xff".as_slice(), b"\xfe".as_slice()] {
                let err = decode_bytes_tag(malformed);
                assert_eq!(err.unexpected_bytes.as_deref(), Some(malformed));
            }
            assert_eq!(
                alloc::format!("{}", decode_bytes_tag(b"Bad")),
                "unknown variant `Bad`, expected `Ok` or `Err`"
            );

            // Non-byte invalid tag (out-of-range variant index) leaves unexpected_bytes empty.
            let idx_map = MapDeserializer::<_, RecordedTagErr>::new([(2_u64, 1_u8)].into_iter());
            let idx_err = Result::<u8, u8>::deserialize_labeled(
                MapAccessDeserializer::new(idx_map),
                FieldLabel::None,
            )
            .unwrap_err();
            assert_eq!(idx_err.unexpected_bytes, None);

            let decode_raw = |raw: &[u8]| {
                Result::<u8, u8>::deserialize_labeled(
                    RawEnumDe(TagKind::Bytes(raw), 1),
                    FieldLabel::None,
                )
                .unwrap_err()
                .0
            };
            assert_eq!(decode_raw(b"\xff"), "invalid value: byte array, expected `Ok` or `Err`");
            assert_eq!(
                decode_raw("\u{fffd}".as_bytes()),
                "unknown variant `\u{fffd}`, expected `Ok` or `Err`"
            );
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn threads_field_labels_across_containers_rules_and_dispatch() {
            type Pos = Refined<u8, AtLeast<1>>;
            let root = FieldLabel::Single("outer");
            let child = root.child("inner");

            // Default `DeserializeRule::__deserialize_raw_field_label` + `Refined::deserialize_labeled`.
            let ok = Pos::deserialize_labeled(
                IntoDeserializer::<TestErr>::into_deserializer(5u8),
                child,
            )
            .unwrap();
            assert_eq!(*ok.as_inner(), 5);
            let bad = Pos::deserialize_labeled(
                IntoDeserializer::<TestErr>::into_deserializer(0u8),
                child,
            )
            .unwrap_err();
            assert!(bad.0.contains("field `outer`: field `inner`: "));

            // `Option<T>`: unit (via `AnyNullDe`), None (unit / JSON `null`), Some(ok), Some(err), wrong type.
            assert_eq!(Option::<Pos>::deserialize_labeled(AnyNullDe, root).unwrap(), None);
            assert_eq!(
                Option::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(()),
                    root,
                )
                .unwrap(),
                None
            );
            assert_eq!(
                Option::<Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str("null"),
                    root,
                )
                .unwrap(),
                None
            );
            assert_eq!(
                Option::<Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str("3"),
                    root,
                )
                .unwrap()
                .map(Refined::into_inner),
                Some(3)
            );
            let opt_err = alloc::format!(
                "{}",
                Option::<Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str("0"),
                    root,
                )
                .unwrap_err()
            );
            assert!(opt_err.contains("field `outer`: "));
            let opt_bad_ty = Option::<Pos>::deserialize_labeled(
                IntoDeserializer::<TestErr>::into_deserializer("str"),
                root,
            )
            .unwrap_err();
            assert!(opt_bad_ty.0.contains("option"));

            // `Box<T>`: ok and labeled err.
            assert_eq!(
                *Box::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(4u8),
                    root,
                )
                .unwrap()
                .as_inner(),
                4
            );
            assert!(
                Box::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(0u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );

            // `Vec<T>`: ok, labeled err, wrong type.
            let vec_ok = Vec::<Pos>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                root,
            )
            .unwrap();
            assert_eq!(vec_ok.len(), 2);
            let vec_err = Vec::<Pos>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new([1u8, 0u8].into_iter()),
                root,
            )
            .unwrap_err();
            assert!(vec_err.0.contains("field `outer`: "));
            assert!(
                Vec::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("a sequence")
            );

            // `BTreeMap<K, V>`: ok, labeled value err, key err (same instantiation), wrong type.
            let map_ok = BTreeMap::<u8, Pos>::deserialize_labeled(
                &mut serde_json::Deserializer::from_str(r#"{"1":2}"#),
                root,
            )
            .unwrap();
            assert_eq!(map_ok.len(), 1);
            let map_err = alloc::format!(
                "{}",
                BTreeMap::<u8, Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"1":0}"#),
                    root,
                )
                .unwrap_err()
            );
            assert!(map_err.contains("field `outer`: "));
            assert!(
                BTreeMap::<u8, Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"bad":1}"#),
                    root,
                )
                .is_err()
            );
            assert!(
                BTreeMap::<u8, Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("a map")
            );

            // `SpecDispatch` primary (`Index` on labeled & primitive) + `Deref -> PlainDispatch` fallback.
            let d_pos = SpecDispatch::<Pos>::new();
            assert_eq!(
                *d_pos[()](root)
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(7u8))
                    .unwrap()
                    .as_inner(),
                7
            );
            let d_u8 = SpecDispatch::<u8>::new();
            assert_eq!(
                d_u8[()](root)
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(9u8))
                    .unwrap(),
                9
            );
            let d_plain = SpecDispatch::<PlainWrap>::new();
            assert_eq!(
                d_plain[()](root)
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(11u8))
                    .unwrap(),
                PlainWrap(11)
            );

            // Leaf `DeserializeLabeled` impls.
            assert!(
                bool::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(true),
                    root,
                )
                .unwrap()
            );
            assert_eq!(
                char::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer('a'),
                    root,
                )
                .unwrap(),
                'a'
            );
            macro_rules! check_leaf_int {
                ($ty:ty, $v:expr) => {
                    assert_eq!(
                        <$ty>::deserialize_labeled(
                            IntoDeserializer::<TestErr>::into_deserializer($v),
                            root,
                        )
                        .unwrap(),
                        $v
                    );
                };
            }
            check_leaf_int!(i8, -1_i8);
            check_leaf_int!(i16, -2_i16);
            check_leaf_int!(i32, -3_i32);
            check_leaf_int!(i64, -4_i64);
            check_leaf_int!(i128, -5_i128);
            check_leaf_int!(isize, -6_isize);
            check_leaf_int!(u8, 1_u8);
            check_leaf_int!(u16, 2_u16);
            check_leaf_int!(u32, 3_u32);
            check_leaf_int!(u64, 4_u64);
            check_leaf_int!(u128, 5_u128);
            check_leaf_int!(usize, 6_usize);
            assert_eq!(
                f32::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1.5_f32),
                    root,
                )
                .unwrap(),
                1.5_f32
            );
            assert_eq!(
                f64::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(2.5_f64),
                    root,
                )
                .unwrap(),
                2.5_f64
            );
            <()>::deserialize_labeled(IntoDeserializer::<TestErr>::into_deserializer(()), root)
                .unwrap();
            assert_eq!(
                String::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer("hi"),
                    root,
                )
                .unwrap(),
                "hi"
            );
            assert_eq!(
                Duration::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"secs":1,"nanos":0}"#),
                    root,
                )
                .unwrap(),
                Duration::from_secs(1)
            );
            macro_rules! check_leaf_nz {
                ($nz:ty, $v:expr) => {
                    assert_eq!(
                        <$nz>::deserialize_labeled(
                            IntoDeserializer::<TestErr>::into_deserializer($v),
                            root,
                        )
                        .unwrap()
                        .get(),
                        $v
                    );
                };
            }
            check_leaf_nz!(NonZeroI8, 1_i8);
            check_leaf_nz!(NonZeroI16, 1_i16);
            check_leaf_nz!(NonZeroI32, 1_i32);
            check_leaf_nz!(NonZeroI64, 1_i64);
            check_leaf_nz!(NonZeroI128, 1_i128);
            check_leaf_nz!(NonZeroIsize, 1_isize);
            check_leaf_nz!(NonZeroU8, 1_u8);
            check_leaf_nz!(NonZeroU16, 1_u16);
            check_leaf_nz!(NonZeroU32, 1_u32);
            check_leaf_nz!(NonZeroU64, 1_u64);
            check_leaf_nz!(NonZeroU128, 1_u128);
            check_leaf_nz!(NonZeroUsize, 1_usize);
            assert_eq!(
                PhantomData::<u8>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str("null"),
                    root,
                )
                .unwrap(),
                PhantomData
            );
            #[cfg(feature = "decimal")]
            assert_eq!(
                rust_decimal::Decimal::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#""1.25""#),
                    root,
                )
                .unwrap(),
                rust_decimal::Decimal::new(125, 2)
            );
            #[cfg(feature = "url")]
            assert_eq!(
                url::Url::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#""https://example.com/""#),
                    root,
                )
                .unwrap()
                .as_str(),
                "https://example.com/"
            );
            #[cfg(feature = "uuid")]
            assert_eq!(
                uuid::Uuid::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(
                        r#""550e8400-e29b-41d4-a716-446655440000""#,
                    ),
                    root,
                )
                .unwrap()
                .get_version_num(),
                4
            );
            #[cfg(feature = "chrono")]
            assert_eq!(
                chrono::NaiveDate::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#""2026-01-02""#),
                    root,
                )
                .unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()
            );

            // `BTreeMap` labeled keys, `BTreeSet`, `Box<[T]>`, `Cow`, `[T; N]`, tuples, `Result`.
            let key_map_err = BTreeMap::<Pos, u8>::deserialize_labeled(
                MapDeserializer::<_, TestErr>::new([(0u8, 1u8)].into_iter()),
                child,
            )
            .unwrap_err();
            assert!(key_map_err.0.contains("field `outer`: field `inner`: "));
            let set_ok = BTreeSet::<Pos>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8].into_iter()),
                root,
            )
            .unwrap();
            assert_eq!(set_ok.len(), 2);
            let set_dup = BTreeSet::<Pos>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8, 1u8].into_iter()),
                root,
            )
            .unwrap_err();
            assert_eq!(set_dup.0, "field `outer`: duplicate set element at index 2");
            let set_dup_unlabeled = BTreeSet::<Pos>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new(alloc::vec![2u8, 2u8].into_iter()),
                FieldLabel::None,
            )
            .unwrap_err();
            assert_eq!(set_dup_unlabeled.0, "duplicate set element at index 1");
            assert!(
                BTreeSet::<Pos>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![0u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );
            assert!(
                BTreeSet::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("a sequence of unique elements")
            );
            assert_eq!(
                Box::<[Pos]>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8].into_iter()),
                    root,
                )
                .unwrap()
                .len(),
                2
            );
            assert!(
                Box::<[Pos]>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![0u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );
            let cow_slice = Cow::<[Pos]>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new(alloc::vec![2u8].into_iter()),
                root,
            )
            .unwrap();
            assert_eq!(cow_slice.len(), 1);
            assert!(
                Cow::<[Pos]>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![0u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );
            let arr_ok = <[Pos; 2]>::deserialize_labeled(
                SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8].into_iter()),
                root,
            )
            .unwrap();
            assert_eq!(arr_ok.len(), 2);
            assert!(
                <[Pos; 2]>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("an array of length 2")
            );
            assert!(
                <[Pos; 2]>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 0u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );
            assert!(
                <[Pos; 2]>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("an array of length 2")
            );
            assert_eq!(
                <(Pos,)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8].into_iter()),
                    root,
                )
                .unwrap()
                .0
                .into_inner(),
                1
            );
            assert!(
                <(Pos,)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(Vec::<u8>::new().into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("a tuple of size 1")
            );
            assert!(
                <(Pos,)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![0u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: ")
            );
            assert_eq!(
                <(Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8].into_iter()),
                    root,
                )
                .unwrap()
                .1
                .into_inner(),
                2
            );
            assert!(
                <(Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8].into_iter()),
                    root,
                )
                .unwrap_err()
                .0
                .contains("a tuple of size 2")
            );
            assert!(
                <(Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![0u8, 1u8].into_iter()),
                    root,
                )
                .is_err()
            );
            assert!(
                <(Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 0u8].into_iter()),
                    root,
                )
                .is_err()
            );
            assert!(
                <(Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(Vec::<u8>::new().into_iter()),
                    root,
                )
                .is_err()
            );
            assert_eq!(
                <(Pos, Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8, 3u8].into_iter()),
                    root,
                )
                .unwrap()
                .2
                .into_inner(),
                3
            );
            for short in [
                alloc::vec![],
                alloc::vec![1u8],
                alloc::vec![1u8, 2u8],
                alloc::vec![0u8, 1u8, 2u8],
                alloc::vec![1u8, 0u8, 2u8],
                alloc::vec![1u8, 2u8, 0u8],
            ] {
                assert!(
                    <(Pos, Pos, Pos)>::deserialize_labeled(
                        SeqDeserializer::<_, TestErr>::new(short.into_iter()),
                        root,
                    )
                    .is_err()
                );
            }
            assert_eq!(
                <(Pos, Pos, Pos, Pos)>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8, 3u8, 4u8].into_iter()),
                    root,
                )
                .unwrap()
                .3
                .into_inner(),
                4
            );
            for short in [
                alloc::vec![],
                alloc::vec![1u8],
                alloc::vec![1u8, 2u8],
                alloc::vec![1u8, 2u8, 3u8],
                alloc::vec![0u8, 1u8, 2u8, 3u8],
                alloc::vec![1u8, 0u8, 2u8, 3u8],
                alloc::vec![1u8, 2u8, 0u8, 3u8],
                alloc::vec![1u8, 2u8, 3u8, 0u8],
            ] {
                assert!(
                    <(Pos, Pos, Pos, Pos)>::deserialize_labeled(
                        SeqDeserializer::<_, TestErr>::new(short.into_iter()),
                        root,
                    )
                    .is_err()
                );
            }

            // `Result<T, E>` across JSON string, binary u64, bytes, unknown, wrong type.
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"Ok":2}"#),
                    root,
                )
                .unwrap()
                .unwrap()
                .into_inner(),
                2
            );
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"Err":3}"#),
                    root,
                )
                .unwrap()
                .unwrap_err()
                .into_inner(),
                3
            );
            assert!(
                alloc::format!(
                    "{}",
                    Result::<Pos, Pos>::deserialize_labeled(
                        &mut serde_json::Deserializer::from_str(r#"{"Ok":0}"#),
                        root,
                    )
                    .unwrap_err()
                )
                .contains("field `outer`: ")
            );
            assert!(
                alloc::format!(
                    "{}",
                    Result::<Pos, Pos>::deserialize_labeled(
                        &mut serde_json::Deserializer::from_str(r#"{"Err":0}"#),
                        root,
                    )
                    .unwrap_err()
                )
                .contains("field `outer`: ")
            );
            assert!(
                Result::<Pos, Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(r#"{"Other":1}"#),
                    root,
                )
                .is_err()
            );
            assert!(
                Result::<Pos, Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(1u8),
                    root,
                )
                .unwrap_err()
                .0
                .contains("enum Result")
            );
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(RawEnumDe(TagKind::U64(0), 4), root)
                    .unwrap()
                    .unwrap()
                    .into_inner(),
                4
            );
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(RawEnumDe(TagKind::U64(1), 5), root)
                    .unwrap()
                    .unwrap_err()
                    .into_inner(),
                5
            );
            assert!(
                Result::<Pos, Pos>::deserialize_labeled(RawEnumDe(TagKind::U64(2), 1), root)
                    .is_err()
            );
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(RawEnumDe(TagKind::Bytes(b"Ok"), 6), root,)
                    .unwrap()
                    .unwrap()
                    .into_inner(),
                6
            );
            assert_eq!(
                Result::<Pos, Pos>::deserialize_labeled(
                    RawEnumDe(TagKind::Bytes(b"Err"), 7),
                    root,
                )
                .unwrap()
                .unwrap_err()
                .into_inner(),
                7
            );
            assert!(
                Result::<Pos, Pos>::deserialize_labeled(RawEnumDe(TagKind::WrongType, 1), root)
                    .unwrap_err()
                    .0
                    .contains("`Ok` or `Err`")
            );
            assert!(RawVariantAccess(0).unit_variant().is_err());
            assert!(RawVariantAccess(0).tuple_variant(0, serde::de::IgnoredAny).is_err());
            assert!(RawVariantAccess(0).struct_variant(&[], serde::de::IgnoredAny).is_err());
            let seed_copy = LabeledItemSeed::<Pos>::new(root);
            #[allow(clippy::clone_on_copy)]
            let _ = seed_copy.clone();

            // `deserialize_vec_with_policy_and_seed` + `deserialize_map_with_policy_and_seeds`.
            assert_eq!(
                deserialize_vec_with_policy_and_seed(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8].into_iter()),
                    CapPolicy::SeqItems(2),
                    root,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap(),
                alloc::vec![1u8]
            );
            assert_eq!(
                deserialize_vec_with_policy_and_seed(
                    SeqDeserializer::<_, TestErr>::new(alloc::vec![1u8, 2u8].into_iter()),
                    CapPolicy::Uncapped,
                    root,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap(),
                alloc::vec![1u8, 2u8]
            );
            assert_eq!(
                deserialize_map_with_policy_and_seeds(
                    MapDeserializer::<_, TestErr>::new([("a", 1u8)].into_iter()),
                    CapPolicy::MapEntries(2),
                    root,
                    PhantomData::<String>,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap()
                .len(),
                1
            );
            assert_eq!(
                deserialize_map_with_policy_and_seeds(
                    MapDeserializer::<_, TestErr>::new([((), 1u8)].into_iter()),
                    CapPolicy::MapEntries(2),
                    root,
                    PhantomData::<()>,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap()
                .len(),
                1
            );
            assert_eq!(
                deserialize_map_with_policy_and_seeds(
                    MapDeserializer::<_, TestErr>::new([("a", 1u8)].into_iter()),
                    CapPolicy::Uncapped,
                    root,
                    PhantomData::<String>,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap()
                .len(),
                1
            );
            assert_eq!(
                deserialize_map_with_policy_and_seeds(
                    MapDeserializer::<_, TestErr>::new([((), 1u8)].into_iter()),
                    CapPolicy::Uncapped,
                    root,
                    PhantomData::<()>,
                    LabeledItemSeed::<u8>::new(root),
                )
                .unwrap()
                .len(),
                1
            );

            // `LabeledRefinedFieldSeed` + `deserialize_raw_labeled` + `deserialize_raw_field_label`
            // on StrRule, LenItems, LenEntries, and And (exercise Ok, try_new Err, and cap Err
            // on the same instantiation).
            let str_seed =
                LabeledRefinedFieldSeed::<String, StrRule<LenBytes<1, 3>>>::with_field_label(child);
            assert_eq!(
                str_seed.deserialize(IntoDeserializer::<TestErr>::into_deserializer("ab")).unwrap(),
                "ab"
            );
            let str_seed_empty =
                LabeledRefinedFieldSeed::<String, StrRule<LenBytes<1, 3>>>::with_field_label(child);
            assert!(
                str_seed_empty
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(""))
                    .unwrap_err()
                    .0
                    .contains("field `outer`: field `inner`: ")
            );
            let str_seed_over =
                LabeledRefinedFieldSeed::<String, StrRule<LenBytes<1, 3>>>::with_field_label(child);
            assert_eq!(
                str_seed_over
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer("abcd"))
                    .unwrap_err()
                    .0,
                "field `outer`: field `inner`: byte length 4 is out of allowed range"
            );
            let str_seed_cap =
                LabeledRefinedFieldSeed::<String, StrRule<LenBytes<1, 3>>>::with_field_label(child);
            assert_eq!(
                str_seed_cap
                    .deserialize(IntoDeserializer::<TestErr>::into_deserializer(
                        "a".repeat(70).as_str()
                    ))
                    .unwrap_err()
                    .0,
                "field `outer`: field `inner`: string byte length exceeds ingress cap"
            );
            assert!(
                <StrRule<LenBytes<1, 3>> as DeserializeRule<'_, String>>::deserialize_raw_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer("abcd"),
                    Some("s"),
                )
                .unwrap_err()
                .0
                .contains("field `s`: ")
            );
            assert_eq!(
                <LenItems<0, 1> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw_labeled(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                    Some("v"),
                )
                .unwrap_err()
                .0,
                "field `v`: collection length 2 is out of allowed range"
            );
            assert_eq!(
                <LenItems<0, 1> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                )
                .unwrap_err()
                .0,
                "collection length 2 is out of allowed range"
            );
            assert!(
                <LenEntries<0, 1> as DeserializeRule<'_, BTreeMap<String, u8>>>::deserialize_raw_labeled(
                    MapDeserializer::<_, TestErr>::new([("a", 1u8), ("b", 2u8)].into_iter()),
                    Some("m"),
                )
                .unwrap_err()
                .0
                .contains("field `m`: ")
            );
            assert!(
                <crate::And<LenItems<0, 1>, Distinct> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw_labeled(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                    Some("a"),
                )
                .unwrap_err()
                .0
                .contains("field `a`: ")
            );
            assert!(
                <crate::And<Distinct, LenItems<0, 1>> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw_labeled(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                    Some("b"),
                )
                .unwrap_err()
                .0
                .contains("field `b`: ")
            );
            assert!(
                <LenItems<0, 1> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw_field_label(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                    child,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: field `inner`: ")
            );
            assert!(
                <LenEntries<0, 1> as DeserializeRule<'_, BTreeMap<String, u8>>>::deserialize_raw_field_label(
                    MapDeserializer::<_, TestErr>::new([("a", 1u8), ("b", 2u8)].into_iter()),
                    child,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: field `inner`: ")
            );
            assert!(
                <crate::And<LenItems<0, 1>, Distinct> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw_field_label(
                    SeqDeserializer::<_, TestErr>::new([1u8, 2u8].into_iter()),
                    child,
                )
                .unwrap_err()
                .0
                .contains("field `outer`: field `inner`: ")
            );

            #[cfg(feature = "url")]
            {
                use crate::boundary::url::HttpUrlError;

                let long_url = alloc::format!("https://example.com/{}", "a".repeat(2029));
                assert_eq!(
                    <crate::HttpUrl as DeserializeRule<'_, url::Url>>::deserialize_raw_labeled(
                        IntoDeserializer::<TestErr>::into_deserializer(long_url.as_str()),
                        Some("hook"),
                    )
                    .unwrap_err()
                    .0,
                    "field `hook`: string byte length exceeds ingress cap"
                );
                for (input, expected) in [
                    ("not a url", HttpUrlError::InvalidUrl),
                    ("ftp://example.com/file", HttpUrlError::UnsupportedScheme),
                    ("https://user@example.com/", HttpUrlError::HasUserinfo),
                    ("https://example.com/#frag", HttpUrlError::HasFragment),
                    ("HTTP://A", HttpUrlError::NotCanonical),
                ] {
                    let err =
                        <crate::HttpUrl as DeserializeRule<'_, url::Url>>::deserialize_raw_labeled(
                            IntoDeserializer::<TestErr>::into_deserializer(input),
                            Some("hook"),
                        )
                        .unwrap_err();
                    assert_eq!(err.0, alloc::format!("field `hook`: {expected}"));
                }
            }

            #[cfg(feature = "uuid")]
            {
                let long_uuid = "00000000-0000-4000-8000-000000000001x";
                assert!(
                    <crate::UuidVersion<4> as DeserializeRule<'_, uuid::Uuid>>::deserialize_raw_labeled(
                        IntoDeserializer::<TestErr>::into_deserializer(long_uuid),
                        Some("id"),
                    )
                    .unwrap_err()
                    .0
                    .contains("field `id`: ")
                );
                assert!(
                    <crate::UuidVersion<4> as DeserializeRule<'_, uuid::Uuid>>::deserialize_raw_labeled(
                        IntoDeserializer::<TestErr>::into_deserializer("bad"),
                        Some("id"),
                    )
                    .unwrap_err()
                    .0
                    .contains("field `id`: ")
                );
            }
        }

        #[test]
        fn set_plain_dispatch_rejects_duplicate_elements() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{FieldLabel, LabeledSeed, SpecDispatch};

            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
            struct PlainOrd(u8);

            impl crate::kernel::ValueSeal for PlainOrd {}
            impl crate::Value for PlainOrd {}

            impl<'de> serde::Deserialize<'de> for PlainOrd {
                fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    u8::deserialize(d).map(Self)
                }
            }

            fn dup_clone<T: Clone>(v: &T) -> T {
                v.clone()
            }

            let root = FieldLabel::Single("outer");
            let seed = SpecDispatch::<'_, BTreeSet<PlainOrd>>::new()[()](root);
            assert_eq!(dup_clone(&seed).deserialize(serde_json::json!([1, 2])).unwrap().len(), 2);
            assert_eq!(
                seed.deserialize(serde_json::json!([3, 3])).unwrap_err().to_string(),
                "field `outer`: duplicate set element at index 1"
            );
            assert_eq!(
                seed.deserialize_at(serde_json::json!([4, 4]), root).unwrap_err().to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct ComposableOrd(u8);

        impl crate::kernel::ValueSeal for ComposableOrd {}
        impl crate::Value for ComposableOrd {}

        impl<'de> serde::Deserialize<'de> for ComposableOrd {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                u8::deserialize(d).map(Self)
            }
        }

        fn dup_seed<T: Clone>(v: &T) -> T {
            v.clone()
        }

        #[test]
        fn seed_at_delegates_labeled_seed_deserialization() {
            use serde::de::DeserializeSeed;

            use super::super::{FieldLabel, LabeledItemSeed, Plain, SeedAt};

            let root = FieldLabel::Single("outer");
            let plain_ord = LabeledItemSeed::<ComposableOrd, Plain>::new(root);
            assert_eq!(
                dup_seed(&SeedAt(plain_ord, root)).deserialize(serde_json::json!(4)).unwrap(),
                ComposableOrd(4)
            );
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum ComposableSlot {
            A,
            B,
        }

        impl crate::kernel::ValueSeal for ComposableSlot {}
        impl crate::Value for ComposableSlot {}

        impl crate::primitive::ClosedSet for ComposableSlot {
            const COUNT: usize = 2;

            fn as_str(self) -> &'static str {
                match self {
                    Self::A => "a",
                    Self::B => "b",
                }
            }

            fn index(self) -> usize {
                match self {
                    Self::A => 0,
                    Self::B => 1,
                }
            }

            fn members() -> &'static [Self] {
                &[Self::A, Self::B]
            }
        }

        #[test]
        fn array_labeled_seed_rejects_nested_set_duplicates() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{ArrayLabeledSeed, FieldLabel, LabeledItemSeed, SeedAt, SetPlain};

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&ArrayLabeledSeed::<_, 2>(set_plain)), root)
                    .deserialize(serde_json::json!([[1], [2, 2]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 1: duplicate set element at index 1"
            );
        }

        #[test]
        fn map_and_total_map_labeled_seeds_reject_nested_set_duplicates() {
            use alloc::collections::BTreeSet;
            use alloc::string::{String, ToString};
            use core::marker::PhantomData;

            use serde::de::DeserializeSeed;

            use super::super::{
                FieldLabel, Labeled, LabeledItemSeed, MapLabeledSeed, SeedAt, SetPlain,
                TotalMapLabeledSeed,
            };

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            let str_seed = LabeledItemSeed::<String, Labeled>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&MapLabeledSeed(str_seed, set_plain)), root)
                    .deserialize(serde_json::json!({ "k": [1, 1] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `k`: duplicate set element at index 1"
            );

            let tm_seed =
                dup_seed(&TotalMapLabeledSeed::<ComposableSlot, _>(set_plain, PhantomData));
            assert_eq!(
                SeedAt(tm_seed, root)
                    .deserialize(serde_json::json!({ "a": [1], "b": [2, 2] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `b`: duplicate set element at index 1"
            );
        }

        #[test]
        fn option_labeled_seed_rejects_nested_set_duplicates() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{FieldLabel, LabeledItemSeed, OptionLabeledSeed, SeedAt, SetPlain};

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&OptionLabeledSeed(set_plain)), root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn refined_collection_labeled_seeds_enforce_bounds_and_reject_duplicates() {
            use alloc::collections::{BTreeMap, BTreeSet};
            use alloc::string::{String, ToString};
            use alloc::vec::Vec;

            use serde::de::DeserializeSeed;

            use super::super::{
                FieldLabel, Labeled, LabeledItemSeed, RefinedMapLabeledSeed, RefinedVecLabeledSeed,
                SeedAt, SetPlain,
            };

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            let str_seed = LabeledItemSeed::<String, Labeled>::new(root);

            let ref_vec = dup_seed(&RefinedVecLabeledSeed::<1, 2, _>(set_plain));
            let ok_vec: Vec<BTreeSet<ComposableOrd>> =
                SeedAt(ref_vec, root).deserialize(serde_json::json!([[1]])).unwrap().into_inner();
            assert_eq!(ok_vec.len(), 1);
            assert!(
                SeedAt(ref_vec, root)
                    .deserialize(serde_json::json!([]))
                    .unwrap_err()
                    .to_string()
                    .contains("field `outer`")
            );
            assert_eq!(
                SeedAt(ref_vec, root)
                    .deserialize(serde_json::json!([[1, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 0: duplicate set element at index 1"
            );
            assert!(
                SeedAt(ref_vec, root)
                    .deserialize(serde_json::json!([[1], [2], [3]]))
                    .unwrap_err()
                    .to_string()
                    .contains("field `outer`")
            );

            let ref_map = dup_seed(&RefinedMapLabeledSeed::<1, 2, _, _>(str_seed, set_plain));
            let ok_map: BTreeMap<String, BTreeSet<ComposableOrd>> = SeedAt(ref_map, root)
                .deserialize(serde_json::json!({ "a": [1] }))
                .unwrap()
                .into_inner();
            assert_eq!(ok_map.len(), 1);
            assert!(
                SeedAt(ref_map, root)
                    .deserialize(serde_json::json!({}))
                    .unwrap_err()
                    .to_string()
                    .contains("field `outer`")
            );
            assert_eq!(
                SeedAt(ref_map, root)
                    .deserialize(serde_json::json!({ "a": [1, 1] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `a`: duplicate set element at index 1"
            );
            assert!(
                SeedAt(ref_map, root)
                    .deserialize(serde_json::json!({ "a": [1], "b": [2], "c": [3] }))
                    .unwrap_err()
                    .to_string()
                    .contains("field `outer`")
            );
        }

        #[test]
        fn result_labeled_seed_rejects_nested_set_duplicates() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                FieldLabel, Labeled, LabeledItemSeed, ResultLabeledSeed, SeedAt, SetPlain,
            };

            let root = FieldLabel::Single("outer");
            let u8_seed = LabeledItemSeed::<u8, Labeled>::new(root);
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&ResultLabeledSeed(u8_seed, set_plain)), root)
                    .deserialize(serde_json::json!({ "Err": [3, 3] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn set_labeled_seed_rejects_nested_set_duplicates() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{FieldLabel, LabeledItemSeed, SeedAt, SetLabeledSeed, SetPlain};

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&SetLabeledSeed(set_plain)), root)
                    .deserialize(serde_json::json!([[1, 2], [2, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn smart_pointer_labeled_seeds_reject_nested_set_duplicates() {
            use alloc::borrow::Cow;
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;
            use core::marker::PhantomData;

            use serde::de::DeserializeSeed;

            use super::super::{
                BoxLabeledSeed, BoxSliceLabeledSeed, CowLabeledSeed, FieldLabel, LabeledItemSeed,
                SeedAt, SetPlain,
            };

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            assert_eq!(
                SeedAt(dup_seed(&BoxLabeledSeed(set_plain)), root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&BoxSliceLabeledSeed(set_plain)), root)
                    .deserialize(serde_json::json!([[1, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 0: duplicate set element at index 1"
            );
            let cow_seed = dup_seed(&CowLabeledSeed::<'static, BTreeSet<ComposableOrd>, _>(
                set_plain,
                PhantomData,
            ));
            let ok_cow: Cow<'static, BTreeSet<ComposableOrd>> =
                SeedAt(cow_seed, root).deserialize(serde_json::json!([1])).unwrap();
            assert_eq!(ok_cow.len(), 1);
            assert_eq!(
                SeedAt(cow_seed, root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn tuple_labeled_seeds_reject_nested_set_duplicates_across_arities() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                FieldLabel, Labeled, LabeledItemSeed, SeedAt, SetPlain, TupleLabeledSeed,
            };

            let root = FieldLabel::Single("outer");
            let u = LabeledItemSeed::<u8, Labeled>::new(root);
            let s = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);

            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, s))), root)
                    .deserialize(serde_json::json!([1, [2, 2]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 1: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, [3, 3]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 2: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, 3, [4, 4]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 3: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, 3, 4, [5, 5]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 4: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, u, u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, 3, 4, 5, [6, 6]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 5: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, u, u, u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, 3, 4, 5, 6, [7, 7]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 6: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(dup_seed(&TupleLabeledSeed((u, u, u, u, u, u, u, s))), root)
                    .deserialize(serde_json::json!([1, 2, 3, 4, 5, 6, 7, [8, 8]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 7: duplicate set element at index 1"
            );
        }

        #[test]
        fn vec_labeled_seed_rejects_nested_set_duplicates() {
            use alloc::borrow::Cow;
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;
            use alloc::vec::Vec;
            use core::marker::PhantomData;

            use serde::de::DeserializeSeed;

            use super::super::{
                CowLabeledSeed, FieldLabel, LabeledItemSeed, SeedAt, SetPlain, VecLabeledSeed,
            };

            let root = FieldLabel::Single("outer");
            let set_plain = LabeledItemSeed::<BTreeSet<ComposableOrd>, SetPlain>::new(root);
            let ok_vec: Vec<BTreeSet<ComposableOrd>> =
                SeedAt(dup_seed(&VecLabeledSeed(set_plain)), root)
                    .deserialize(serde_json::json!([[1]]))
                    .unwrap();
            assert_eq!(ok_vec.len(), 1);
            assert_eq!(
                SeedAt(VecLabeledSeed(set_plain), root)
                    .deserialize(serde_json::json!([[1], [2, 2]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 1: duplicate set element at index 1"
            );
            let cow_slice = CowLabeledSeed::<'static, [BTreeSet<ComposableOrd>], _>(
                VecLabeledSeed(set_plain),
                PhantomData,
            );
            let ok_cow: Cow<'static, [BTreeSet<ComposableOrd>]> =
                SeedAt(cow_slice, root).deserialize(serde_json::json!([[1]])).unwrap();
            assert_eq!(ok_cow.len(), 1);
        }

        #[test]
        fn index_seed_dispatch_fallbacks_cover_all_tiers_and_no_match() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;
            use core::marker::PhantomData;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, NoMatchSeed, SeedAt, SeedLeaf, SeedTag, SeedTag2,
                SpecDispatch, seed_leaf, seed_on, seed_run, seed_run2,
            };

            struct FieldHolder {
                value: u8,
            }
            fn field_value(h: &FieldHolder) -> &u8 {
                &h.value
            }

            #[derive(Clone, Copy)]
            struct TestTag1;
            impl SeedTag for TestTag1 {
                type Fallback<'de> = NoMatchSeed<'de>;
            }

            #[derive(Clone, Copy)]
            struct TestTag2;
            impl SeedTag2 for TestTag2 {}

            fn dead_seed(d: NoMatchSeed<'_>) {
                seed_leaf(&seed_on(&d, SeedLeaf)[()]);
            }

            let holder = FieldHolder { value: 1 };
            assert_eq!(*field_value(&holder), 1);

            let root = FieldLabel::Single("outer");
            let u8_carrier = ComposedSeedDispatch::of_field(field_value);
            assert_eq!(
                SeedAt(seed_leaf(&seed_on(&u8_carrier, SeedLeaf)[()]), root)
                    .deserialize(serde_json::json!(7))
                    .unwrap(),
                7
            );
            assert_eq!(
                SeedAt(seed_run(&seed_on(&u8_carrier, TestTag1)[()], dead_seed), root)
                    .deserialize(serde_json::json!(8))
                    .unwrap(),
                8
            );
            assert_eq!(
                SeedAt(seed_run2(&seed_on(&u8_carrier, TestTag2)[()], dead_seed, dead_seed), root)
                    .deserialize(serde_json::json!(9))
                    .unwrap(),
                9
            );

            let set_carrier = ComposedSeedDispatch::from_spec(&SpecDispatch::<
                '_,
                BTreeSet<ComposableOrd>,
            >::new());
            assert_eq!(
                SeedAt(seed_leaf(&seed_on(&set_carrier, SeedLeaf)[()]), root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(seed_run(&seed_on(&set_carrier, TestTag1)[()], dead_seed), root)
                    .deserialize(serde_json::json!([2, 2]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
            assert_eq!(
                SeedAt(seed_run2(&seed_on(&set_carrier, TestTag2)[()], dead_seed, dead_seed), root)
                    .deserialize(serde_json::json!([3, 3]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );

            let plain_carrier = ComposedSeedDispatch::<'_, ComposableOrd>::SELECT;
            assert_eq!(
                SeedAt(seed_leaf(&seed_on(&plain_carrier, SeedLeaf)[()]), root)
                    .deserialize(serde_json::json!(4))
                    .unwrap(),
                ComposableOrd(4)
            );
            assert_eq!(
                SeedAt(seed_run(&seed_on(&plain_carrier, TestTag1)[()], dead_seed), root)
                    .deserialize(serde_json::json!(5))
                    .unwrap(),
                ComposableOrd(5)
            );
            assert_eq!(
                SeedAt(
                    seed_run2(&seed_on(&plain_carrier, TestTag2)[()], dead_seed, dead_seed),
                    root
                )
                .deserialize(serde_json::json!(6))
                .unwrap(),
                ComposableOrd(6)
            );

            let nm: NoMatchSeed<'_> = dup_seed(&NoMatchSeed(PhantomData));
            dead_seed(nm);
            seed_run(&seed_on(&nm, TestTag1)[()], dead_seed);
            seed_run2(&seed_on(&nm, TestTag2)[()], dead_seed, dead_seed);
        }

        #[test]
        fn array_seed_tag_dispatches_fixed_arrays() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagArr, seed_leaf, seed_on,
                seed_run,
            };

            let root = FieldLabel::Single("outer");
            let arr_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, [BTreeSet<ComposableOrd>; 2]>::SELECT,
                    SeedTagArr,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(arr_seed, root)
                    .deserialize(serde_json::json!([[1], [2, 2]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 1: duplicate set element at index 1"
            );
        }

        #[test]
        fn map_seed_tags_dispatch_btree_map_and_total_map() {
            use alloc::collections::{BTreeMap, BTreeSet};
            use alloc::string::{String, ToString};

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagMap, SeedTagTotalMap,
                TotalMap, seed_leaf, seed_on, seed_run, seed_run2,
            };

            let root = FieldLabel::Single("outer");
            let map_seed = seed_run2(
                &seed_on(
                    &ComposedSeedDispatch::<'_, BTreeMap<String, BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagMap,
                )[()],
                |k| seed_leaf(&seed_on(&k, SeedLeaf)[()]),
                |v| seed_leaf(&seed_on(&v, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(map_seed, root)
                    .deserialize(serde_json::json!({ "k": [1, 1] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `k`: duplicate set element at index 1"
            );
            let total_seed =
                seed_run(
                    &seed_on(
                        &ComposedSeedDispatch::<
                            '_,
                            TotalMap<ComposableSlot, BTreeSet<ComposableOrd>>,
                        >::SELECT,
                        SeedTagTotalMap,
                    )[()],
                    |v| seed_leaf(&seed_on(&v, SeedLeaf)[()]),
                );
            assert_eq!(
                SeedAt(total_seed, root)
                    .deserialize(serde_json::json!({ "a": [1], "b": [2, 2] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `b`: duplicate set element at index 1"
            );
        }

        #[test]
        fn option_seed_tag_dispatches_option_fields() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagOpt, seed_leaf, seed_on,
                seed_run,
            };

            let root = FieldLabel::Single("outer");
            let opt_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Option<BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagOpt,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(opt_seed, root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn refined_seed_tags_dispatch_len_items_and_len_entries() {
            use alloc::collections::{BTreeMap, BTreeSet};
            use alloc::string::{String, ToString};
            use alloc::vec::Vec;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagRefinedMap,
                SeedTagRefinedVec, seed_leaf, seed_on, seed_run, seed_run2,
            };
            use crate::kernel::Refined;
            use crate::primitive::{LenEntries, LenItems};

            let root = FieldLabel::Single("outer");
            let rvec_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<
                        '_,
                        Refined<Vec<BTreeSet<ComposableOrd>>, LenItems<0, 3>>,
                    >::SELECT,
                    SeedTagRefinedVec,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(rvec_seed, root)
                    .deserialize(serde_json::json!([[1, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 0: duplicate set element at index 1"
            );

            let rmap_seed = seed_run2(
                &seed_on(
                    &ComposedSeedDispatch::<
                        '_,
                        Refined<BTreeMap<String, BTreeSet<ComposableOrd>>, LenEntries<0, 3>>,
                    >::SELECT,
                    SeedTagRefinedMap,
                )[()],
                |k| seed_leaf(&seed_on(&k, SeedLeaf)[()]),
                |v| seed_leaf(&seed_on(&v, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(rmap_seed, root)
                    .deserialize(serde_json::json!({ "k": [1, 1] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: key `k`: duplicate set element at index 1"
            );
        }

        #[test]
        fn result_seed_tag_dispatches_both_arms_independently() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagRes, seed_leaf, seed_on,
                seed_run2,
            };

            let root = FieldLabel::Single("outer");
            let res_seed = seed_run2(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Result<u8, BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagRes,
                )[()],
                |ok| seed_leaf(&seed_on(&ok, SeedLeaf)[()]),
                |err| seed_leaf(&seed_on(&err, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(res_seed, root)
                    .deserialize(serde_json::json!({ "Err": [3, 3] }))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn set_seed_tag_dispatches_nested_btree_sets() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagSet, seed_leaf, seed_on,
                seed_run,
            };

            let root = FieldLabel::Single("outer");
            let set_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, BTreeSet<BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagSet,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(set_seed, root)
                    .deserialize(serde_json::json!([[1, 2], [2, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn smart_pointer_seed_tags_dispatch_box_box_slice_and_cow() {
            use alloc::borrow::Cow;
            use alloc::boxed::Box;
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, NoMatchSeed, SeedAt, SeedLeaf, SeedTagBox,
                SeedTagBoxSlice, SeedTagCow, seed_leaf, seed_on, seed_run,
            };

            fn dead_seed(d: NoMatchSeed<'_>) {
                seed_leaf(&seed_on(&d, SeedLeaf)[()]);
            }
            dead_seed(NoMatchSeed(core::marker::PhantomData));

            let root = FieldLabel::Single("outer");
            let box_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Box<BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagBox,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(box_seed, root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );

            // Unsized `Box<str>` misses `SeedTagBox` and falls back cleanly.
            let bstr_seed = seed_run(
                &seed_on(&ComposedSeedDispatch::<'_, Box<str>>::SELECT, SeedTagBox)[()],
                dead_seed,
            );
            assert_eq!(
                SeedAt(bstr_seed, root).deserialize(serde_json::json!("ok")).unwrap().as_ref(),
                "ok"
            );

            let bslice_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Box<[BTreeSet<ComposableOrd>]>>::SELECT,
                    SeedTagBoxSlice,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(bslice_seed, root)
                    .deserialize(serde_json::json!([[1, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 0: duplicate set element at index 1"
            );

            let cow_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Cow<'static, BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagCow,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(cow_seed, root)
                    .deserialize(serde_json::json!([1, 1]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: duplicate set element at index 1"
            );
        }

        #[test]
        fn tuple_seed_tags_dispatch_arities_2_through_8() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagTup2, SeedTagTup3,
                SeedTagTup4, SeedTagTup5, SeedTagTup6, SeedTagTup7, SeedTagTup8, seed_leaf,
                seed_on, seed_run,
            };

            type S = BTreeSet<ComposableOrd>;
            let root = FieldLabel::Single("outer");
            macro_rules! check_tup {
                ($ty:ty, $tag:ident, |($($v:ident),+)|, $json:expr, $err:expr) => {
                    let s = seed_run(
                        &seed_on(&ComposedSeedDispatch::<'_, $ty>::SELECT, $tag)[()],
                        |($($v,)+)| ($(seed_leaf(&seed_on(&$v, SeedLeaf)[()]),)+),
                    );
                    assert_eq!(
                        SeedAt(s, root).deserialize($json).unwrap_err().to_string(),
                        $err
                    );
                };
            }
            check_tup!(
                (u8, S),
                SeedTagTup2,
                |(a, b)|,
                serde_json::json!([1, [2, 2]]),
                "field `outer`: index 1: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, S),
                SeedTagTup3,
                |(a, b, c)|,
                serde_json::json!([1, 2, [3, 3]]),
                "field `outer`: index 2: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, u8, S),
                SeedTagTup4,
                |(a, b, c, d)|,
                serde_json::json!([1, 2, 3, [4, 4]]),
                "field `outer`: index 3: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, u8, u8, S),
                SeedTagTup5,
                |(a, b, c, d, e)|,
                serde_json::json!([1, 2, 3, 4, [5, 5]]),
                "field `outer`: index 4: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, u8, u8, u8, S),
                SeedTagTup6,
                |(a, b, c, d, e, f)|,
                serde_json::json!([1, 2, 3, 4, 5, [6, 6]]),
                "field `outer`: index 5: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, u8, u8, u8, u8, S),
                SeedTagTup7,
                |(a, b, c, d, e, f, g)|,
                serde_json::json!([1, 2, 3, 4, 5, 6, [7, 7]]),
                "field `outer`: index 6: duplicate set element at index 1"
            );
            check_tup!(
                (u8, u8, u8, u8, u8, u8, u8, S),
                SeedTagTup8,
                |(a, b, c, d, e, f, g, h)|,
                serde_json::json!([1, 2, 3, 4, 5, 6, 7, [8, 8]]),
                "field `outer`: index 7: duplicate set element at index 1"
            );
        }

        #[test]
        fn vec_seed_tag_dispatches_vectors_and_cow_slices() {
            use alloc::borrow::Cow;
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;
            use alloc::vec::Vec;

            use serde::de::DeserializeSeed;

            use super::super::{
                ComposedSeedDispatch, FieldLabel, SeedAt, SeedLeaf, SeedTagCow, SeedTagVec,
                seed_leaf, seed_on, seed_run,
            };

            let root = FieldLabel::Single("outer");
            let vec_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Vec<BTreeSet<ComposableOrd>>>::SELECT,
                    SeedTagVec,
                )[()],
                |d| seed_leaf(&seed_on(&d, SeedLeaf)[()]),
            );
            assert_eq!(
                SeedAt(vec_seed, root)
                    .deserialize(serde_json::json!([[1], [2, 2]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 1: duplicate set element at index 1"
            );

            let cow_slice_seed = seed_run(
                &seed_on(
                    &ComposedSeedDispatch::<'_, Cow<'static, [BTreeSet<ComposableOrd>]>>::SELECT,
                    SeedTagCow,
                )[()],
                |d| {
                    seed_run(&seed_on(&d, SeedTagVec)[()], |e| {
                        seed_leaf(&seed_on(&e, SeedLeaf)[()])
                    })
                },
            );
            assert_eq!(
                SeedAt(cow_slice_seed, root)
                    .deserialize(serde_json::json!([[1, 1]]))
                    .unwrap_err()
                    .to_string(),
                "field `outer`: index 0: duplicate set element at index 1"
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod deserialize_labeled {
        #[test]
        fn set_plain_matches_first_duplicate_oracle() {
            use alloc::collections::BTreeSet;
            use alloc::string::ToString;

            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};
            use serde::de::DeserializeSeed;

            use super::super::{FieldLabel, SpecDispatch};

            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
            struct PlainOrd(u8);

            impl crate::kernel::ValueSeal for PlainOrd {}
            impl crate::Value for PlainOrd {}

            impl<'de> serde::Deserialize<'de> for PlainOrd {
                fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    u8::deserialize(d).map(Self)
                }
            }

            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::collection::vec(0_u8..=8, 0..=10), |raw| {
                let mut seen = BTreeSet::new();
                let first_dup = raw.iter().position(|&item| !seen.insert(item));
                let json = serde_json::json!(raw);
                let res =
                    SpecDispatch::<'_, BTreeSet<PlainOrd>>::new()[()](FieldLabel::Single("s"))
                        .deserialize(json);
                if let Some(idx) = first_dup {
                    let expected =
                        alloc::format!("field `s`: duplicate set element at index {idx}");
                    prop_assert_eq!(res.unwrap_err().to_string(), expected);
                } else {
                    let expected: BTreeSet<PlainOrd> = raw.into_iter().map(PlainOrd).collect();
                    prop_assert_eq!(res.unwrap(), expected);
                }
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn avoids_nested_array_buffers() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::arbitrary::any::<[[u8; 4]; 8]>(), |rows| {
                super::super::check_array_buffers(rows);
                Ok(())
            })
            .unwrap();
        }
    }

    mod str_cap {
        pub mod tightest {
            use proptest::prelude::*;

            use super::super::super::StrCap;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn tightest_is_commutative_and_respects_all_arms(
                    a in 0_usize..=500_usize,
                    b in 0_usize..=500_usize,
                ) {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    prop_assert_eq!(StrCap::Uncapped.tightest(StrCap::Bytes(a)), StrCap::Bytes(a));
                    prop_assert_eq!(StrCap::Bytes(a).tightest(StrCap::Uncapped), StrCap::Bytes(a));
                    prop_assert_eq!(StrCap::Bytes(lo).tightest(StrCap::Bytes(hi)), StrCap::Bytes(lo));
                    prop_assert_eq!(StrCap::Bytes(hi).tightest(StrCap::Bytes(lo)), StrCap::Bytes(lo));
                    prop_assert_eq!(StrCap::Chars(lo).tightest(StrCap::Chars(hi)), StrCap::Chars(lo));
                    prop_assert_eq!(StrCap::Chars(hi).tightest(StrCap::Chars(lo)), StrCap::Chars(lo));

                    let chars = a.max(1);
                    let tighter_bytes = chars * 4;
                    let looser_bytes = chars * 4 + 1;
                    prop_assert_eq!(StrCap::Bytes(tighter_bytes).tightest(StrCap::Chars(chars)), StrCap::Bytes(tighter_bytes));
                    prop_assert_eq!(StrCap::Chars(chars).tightest(StrCap::Bytes(tighter_bytes)), StrCap::Bytes(tighter_bytes));
                    prop_assert_eq!(StrCap::Bytes(looser_bytes).tightest(StrCap::Chars(chars)), StrCap::Chars(chars));
                    prop_assert_eq!(StrCap::Chars(chars).tightest(StrCap::Bytes(looser_bytes)), StrCap::Chars(chars));
                }
            }
        }

        pub mod widest {
            use proptest::prelude::*;

            use super::super::super::StrCap;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn widest_is_commutative_and_respects_all_arms(
                    a in 0_usize..=500_usize,
                    b in 0_usize..=500_usize,
                ) {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    prop_assert_eq!(StrCap::Bytes(lo).widest(StrCap::Bytes(hi)), StrCap::Bytes(hi));
                    prop_assert_eq!(StrCap::Bytes(hi).widest(StrCap::Bytes(lo)), StrCap::Bytes(hi));
                    prop_assert_eq!(StrCap::Chars(lo).widest(StrCap::Chars(hi)), StrCap::Chars(hi));
                    prop_assert_eq!(StrCap::Chars(hi).widest(StrCap::Chars(lo)), StrCap::Chars(hi));

                    let chars = a.max(1);
                    let smaller_bytes = chars * 4 - 1;
                    let larger_bytes = chars * 4;
                    prop_assert_eq!(StrCap::Bytes(larger_bytes).widest(StrCap::Chars(chars)), StrCap::Bytes(larger_bytes));
                    prop_assert_eq!(StrCap::Chars(chars).widest(StrCap::Bytes(larger_bytes)), StrCap::Bytes(larger_bytes));
                    prop_assert_eq!(StrCap::Bytes(smaller_bytes).widest(StrCap::Chars(chars)), StrCap::Bytes(larger_bytes));
                    prop_assert_eq!(StrCap::Chars(chars).widest(StrCap::Bytes(smaller_bytes)), StrCap::Bytes(larger_bytes));

                    prop_assert_eq!(StrCap::Bytes(a).widest(StrCap::Uncapped), StrCap::Uncapped);
                    prop_assert_eq!(StrCap::Uncapped.widest(StrCap::Chars(a)), StrCap::Uncapped);
                }
            }
        }

        pub mod with_normalization_slack {
            use proptest::prelude::*;

            use super::super::super::StrCap;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn adds_saturating_64_to_bounded_variants(n in any::<usize>()) {
                    prop_assert_eq!(StrCap::Bytes(n).with_normalization_slack(), StrCap::Bytes(n.saturating_add(64)));
                    prop_assert_eq!(StrCap::Chars(n).with_normalization_slack(), StrCap::Chars(n.saturating_add(64)));
                    prop_assert_eq!(StrCap::Uncapped.with_normalization_slack(), StrCap::Uncapped);
                }
            }
        }

        pub mod into_cap_policy {
            use proptest::prelude::*;

            use super::super::super::{CapPolicy, StrCap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_all_three_variants_without_loss(n in any::<usize>()) {
                    prop_assert_eq!(StrCap::Uncapped.into_cap_policy(), CapPolicy::Uncapped);
                    prop_assert_eq!(StrCap::Bytes(n).into_cap_policy(), CapPolicy::StrBytes(n));
                    prop_assert_eq!(StrCap::Chars(n).into_cap_policy(), CapPolicy::StrChars(n));
                }
            }
        }
    }

    mod cap_policy {
        pub mod tightest {
            use proptest::prelude::*;

            use super::super::super::CapPolicy;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn tightest_is_commutative_on_same_kind_and_respects_all_arms(
                    a in 0_usize..=500_usize,
                    b in 0_usize..=500_usize,
                ) {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    prop_assert_eq!(CapPolicy::Uncapped.tightest(CapPolicy::StrBytes(a)), CapPolicy::StrBytes(a));
                    prop_assert_eq!(CapPolicy::StrBytes(a).tightest(CapPolicy::Uncapped), CapPolicy::StrBytes(a));
                    prop_assert_eq!(CapPolicy::StrBytes(lo).tightest(CapPolicy::StrBytes(hi)), CapPolicy::StrBytes(lo));
                    prop_assert_eq!(CapPolicy::StrBytes(hi).tightest(CapPolicy::StrBytes(lo)), CapPolicy::StrBytes(lo));
                    prop_assert_eq!(CapPolicy::StrChars(lo).tightest(CapPolicy::StrChars(hi)), CapPolicy::StrChars(lo));
                    prop_assert_eq!(CapPolicy::StrChars(hi).tightest(CapPolicy::StrChars(lo)), CapPolicy::StrChars(lo));

                    // StrBytes vs StrChars on both sides of 4x boundary (both operand orders):
                    let chars = a.max(1);
                    let tighter_bytes = chars * 4;
                    let looser_bytes = chars * 4 + 1;
                    prop_assert_eq!(CapPolicy::StrBytes(tighter_bytes).tightest(CapPolicy::StrChars(chars)), CapPolicy::StrBytes(tighter_bytes));
                    prop_assert_eq!(CapPolicy::StrChars(chars).tightest(CapPolicy::StrBytes(tighter_bytes)), CapPolicy::StrBytes(tighter_bytes));
                    prop_assert_eq!(CapPolicy::StrBytes(looser_bytes).tightest(CapPolicy::StrChars(chars)), CapPolicy::StrChars(chars));
                    prop_assert_eq!(CapPolicy::StrChars(chars).tightest(CapPolicy::StrBytes(looser_bytes)), CapPolicy::StrChars(chars));

                    prop_assert_eq!(CapPolicy::SeqItems(lo).tightest(CapPolicy::SeqItems(hi)), CapPolicy::SeqItems(lo));
                    prop_assert_eq!(CapPolicy::SeqItems(hi).tightest(CapPolicy::SeqItems(lo)), CapPolicy::SeqItems(lo));
                    prop_assert_eq!(CapPolicy::MapEntries(lo).tightest(CapPolicy::MapEntries(hi)), CapPolicy::MapEntries(lo));
                    prop_assert_eq!(CapPolicy::MapEntries(hi).tightest(CapPolicy::MapEntries(lo)), CapPolicy::MapEntries(lo));
                    prop_assert_eq!(CapPolicy::SeqItems(a).tightest(CapPolicy::StrBytes(b)), CapPolicy::SeqItems(a));
                }
            }
        }
    }

    mod deserialize_capped_string {
        use alloc::string::String;

        use proptest::prelude::*;
        use serde::de::IntoDeserializer;
        use serde::de::value::BytesDeserializer;

        use super::super::test_support::{OwnedStringDe, TestErr};
        use super::super::{StrCap, deserialize_capped_string};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_iff_within_cap_across_borrowed_owned_and_wrong_type(
                max in 1_usize..=4_usize,
            ) {
                let ok_ascii = "a".repeat(max);
                let over_ascii = "a".repeat(max + 1);
                let over_4x = "a".repeat(max * 4 + 1);
                let ok_utf8 = "é".repeat(max);

                prop_assert_eq!(
                    deserialize_capped_string(
                        IntoDeserializer::<TestErr>::into_deserializer(ok_ascii.as_str()),
                        StrCap::Bytes(max),
                    ).unwrap(),
                    ok_ascii
                );
                prop_assert!(
                    deserialize_capped_string(
                        IntoDeserializer::<TestErr>::into_deserializer(over_ascii.as_str()),
                        StrCap::Bytes(max),
                    ).is_err()
                );
                let exact_emoji = "😀".repeat(max);
                let over_chars_2 = "a".repeat(max + 2);
                prop_assert_eq!(
                    deserialize_capped_string(
                        OwnedStringDe(exact_emoji.clone()),
                        StrCap::Chars(max),
                    )
                    .unwrap(),
                    exact_emoji
                );
                prop_assert!(
                    deserialize_capped_string(
                        OwnedStringDe(over_chars_2),
                        StrCap::Chars(max),
                    )
                    .is_err()
                );
                prop_assert_eq!(
                    deserialize_capped_string(
                        OwnedStringDe(ok_utf8.clone()),
                        StrCap::Chars(max),
                    ).unwrap(),
                    ok_utf8
                );
                prop_assert!(
                    deserialize_capped_string(
                        OwnedStringDe(over_ascii),
                        StrCap::Chars(max),
                    ).is_err()
                );
                prop_assert!(
                    deserialize_capped_string(
                        OwnedStringDe(over_4x),
                        StrCap::Chars(max),
                    ).is_err()
                );
                prop_assert_eq!(
                    deserialize_capped_string(
                        OwnedStringDe(String::from("any")),
                        StrCap::Uncapped,
                    ).unwrap(),
                    "any"
                );
                let res_type = deserialize_capped_string(
                    IntoDeserializer::<TestErr>::into_deserializer(0_u32),
                    StrCap::Bytes(max),
                );
                let msg = alloc::format!("{}", res_type.unwrap_err());
                prop_assert!(msg.contains("a bounded UTF-8 string"));
            }

            #[test]
            fn reads_bytes_exactly_as_the_text_they_hold(
                bytes in prop_oneof![
                    "[aé😀]{0,5}".prop_map(String::into_bytes),
                    proptest::collection::vec(any::<u8>(), 0..=5),
                ],
                max in 0_usize..=8_usize,
            ) {
                for cap in [StrCap::Bytes(max), StrCap::Chars(max), StrCap::Uncapped] {
                    let read = deserialize_capped_string(
                        BytesDeserializer::<TestErr>::new(&bytes),
                        cap,
                    );
                    match core::str::from_utf8(&bytes) {
                        Ok(text) => prop_assert_eq!(
                            read,
                            deserialize_capped_string(
                                IntoDeserializer::<TestErr>::into_deserializer(text),
                                cap,
                            )
                        ),
                        Err(_) => prop_assert!(read.unwrap_err().0.starts_with("invalid value")),
                    }
                }
            }
        }
    }

    mod deserialize_capped_vec {
        use core::sync::atomic::{AtomicUsize, Ordering};

        use proptest::prelude::*;
        use serde::de::IntoDeserializer;

        use super::super::deserialize_capped_vec;
        use super::super::test_support::{CountingSeqDe, TestErr};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn streams_bounded_prefix_and_aborts_at_max_plus_one(max in 1_usize..=6_usize) {
                let p_less = AtomicUsize::new(0);
                let less = deserialize_capped_vec::<usize, _>(
                    CountingSeqDe { total: max - 1, size_hint: None, fail_at: None, pulled: &p_less },
                    max,
                ).unwrap();
                prop_assert_eq!(less.len(), max - 1);

                let p_eq = AtomicUsize::new(0);
                let eq = deserialize_capped_vec::<usize, _>(
                    CountingSeqDe { total: max, size_hint: Some(usize::MAX), fail_at: None, pulled: &p_eq },
                    max,
                ).unwrap();
                prop_assert_eq!(eq.len(), max);

                let p_over = AtomicUsize::new(0);
                let res_over = deserialize_capped_vec::<usize, _>(
                    CountingSeqDe { total: max + 10, size_hint: Some(usize::MAX), fail_at: None, pulled: &p_over },
                    max,
                );
                prop_assert!(res_over.is_err());
                prop_assert_eq!(p_over.load(Ordering::SeqCst), max + 1);

                let p_err = AtomicUsize::new(0);
                let res_err = deserialize_capped_vec::<usize, _>(
                    CountingSeqDe { total: max, size_hint: None, fail_at: Some(0), pulled: &p_err },
                    max,
                );
                prop_assert!(res_err.is_err());

                let p_tail = AtomicUsize::new(0);
                let res_tail = deserialize_capped_vec::<usize, _>(
                    CountingSeqDe { total: max + 1, size_hint: None, fail_at: Some(max), pulled: &p_tail },
                    max,
                );
                prop_assert!(res_tail.is_err());

                let res_type = deserialize_capped_vec::<usize, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(0_u32),
                    max,
                );
                let msg = alloc::format!("{}", res_type.unwrap_err());
                prop_assert!(msg.contains("a bounded sequence"));
            }
        }
    }

    mod deserialize_set_labeled {
        use alloc::collections::BTreeSet;

        use proptest::prelude::*;
        use serde::de::value::SeqDeserializer;

        use super::super::test_support::TestErr;
        use super::super::{DeserializeLabeled, FieldLabel};

        fn first_duplicate_index(raw: &[u8]) -> Option<usize> {
            let mut seen = BTreeSet::new();
            raw.iter().position(|&item| !seen.insert(item))
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 128,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_first_duplicate_oracle_across_raw_sequences(
                raw in prop::collection::vec(0_u8..12_u8, 0..=16),
            ) {
                let expected_dup = first_duplicate_index(&raw);
                let res = BTreeSet::<u8>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new(raw.iter().copied()),
                    FieldLabel::Single("tags"),
                );
                match expected_dup {
                    None => {
                        let expected_set: BTreeSet<u8> = raw.into_iter().collect();
                        prop_assert_eq!(res.unwrap(), expected_set);
                    }
                    Some(dup_idx) => {
                        let err = res.unwrap_err();
                        prop_assert_eq!(
                            err.0,
                            alloc::format!("field `tags`: duplicate set element at index {dup_idx}")
                        );
                    }
                }
            }
        }
    }

    mod deserialize_capped_map {
        use core::sync::atomic::{AtomicUsize, Ordering};

        use proptest::prelude::*;
        use serde::de::IntoDeserializer;

        use super::super::deserialize_capped_map;
        use super::super::test_support::{CountingMapDe, MapFailAt, TestErr};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn streams_unique_entries_and_aborts_on_cap_or_duplicate(max in 2_usize..=6_usize) {
                let p_less = AtomicUsize::new(0);
                let less = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe { total: max - 1, duplicate_key: false, fail_at: None, pulled: &p_less },
                    max,
                ).unwrap();
                prop_assert_eq!(less.len(), max - 1);

                let p_eq = AtomicUsize::new(0);
                let eq = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe { total: max, duplicate_key: false, fail_at: None, pulled: &p_eq },
                    max,
                ).unwrap();
                prop_assert_eq!(eq.len(), max);

                let p_over = AtomicUsize::new(0);
                let res_over = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe { total: max + 10, duplicate_key: false, fail_at: None, pulled: &p_over },
                    max,
                );
                prop_assert!(res_over.is_err());
                prop_assert_eq!(p_over.load(Ordering::SeqCst), max + 1);

                let p_dup = AtomicUsize::new(0);
                let err_dup = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: max + 5,
                        duplicate_key: true,
                        fail_at: Some(MapFailAt::Value(1)),
                        pulled: &p_dup,
                    },
                    max,
                ).unwrap_err();
                let dup_msg = alloc::format!("{err_dup}");
                prop_assert!(dup_msg.contains("duplicate map key"));
                prop_assert_eq!(p_dup.load(Ordering::SeqCst), 2);

                let p_err = AtomicUsize::new(0);
                let res_err = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: max,
                        duplicate_key: false,
                        fail_at: Some(MapFailAt::Key(0)),
                        pulled: &p_err,
                    },
                    max,
                );
                prop_assert!(res_err.is_err());

                let p_val_err = AtomicUsize::new(0);
                let err_val = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: max,
                        duplicate_key: false,
                        fail_at: Some(MapFailAt::Value(0)),
                        pulled: &p_val_err,
                    },
                    max,
                ).unwrap_err();
                let val_msg = alloc::format!("{err_val}");
                prop_assert!(val_msg.contains("injected map value error"));

                let p_tail = AtomicUsize::new(0);
                let res_tail = deserialize_capped_map::<usize, u8, _>(
                    CountingMapDe {
                        total: max + 1,
                        duplicate_key: false,
                        fail_at: Some(MapFailAt::Key(max)),
                        pulled: &p_tail,
                    },
                    max,
                );
                prop_assert!(res_tail.is_err());

                let res_type = deserialize_capped_map::<usize, u8, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(0_u32),
                    max,
                );
                let msg = alloc::format!("{}", res_type.unwrap_err());
                prop_assert!(msg.contains("a bounded map with unique keys"));
            }
        }
    }

    mod str_len_cap {
        mod bytes_pair {
            use proptest::prelude::*;

            use super::super::super::StrLenCap;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn orders_distinct_pairs_and_collapses_equal_values(a in 0_usize..=200, b in 0_usize..=200) {
                    let pair = StrLenCap::bytes_pair(a, b);
                    if a == b {
                        prop_assert_eq!(pair, StrLenCap::BytesRange { min: a, max: a });
                    } else {
                        prop_assert_eq!(pair, StrLenCap::BytesPair(a.min(b), a.max(b)));
                    }
                    prop_assert_eq!(StrLenCap::bytes_pair(a, a), StrLenCap::BytesRange { min: a, max: a });
                }
            }
        }

        mod from_str_cap {
            use proptest::prelude::*;

            use super::super::super::{StrCap, StrLenCap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn round_trips_through_into_str_cap(n in 0_usize..=500) {
                    prop_assert_eq!(
                        StrLenCap::from_str_cap(StrCap::Uncapped).into_str_cap(),
                        StrCap::Uncapped
                    );
                    prop_assert_eq!(
                        StrLenCap::from_str_cap(StrCap::Bytes(n)),
                        StrLenCap::BytesRange { min: 0, max: n }
                    );
                    prop_assert_eq!(
                        StrLenCap::from_str_cap(StrCap::Chars(n)),
                        StrLenCap::CharsRange { min: 0, max: n }
                    );
                }
            }
        }

        mod into_str_cap {
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            use super::super::super::test_support::both;
            use super::super::super::{StrCap, StrLenCap};

            #[test]
            fn projects_every_variant_soundly() {
                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(1_usize..=100, 0_usize..=100), |(a, b)| {
                    prop_assert_eq!(StrLenCap::Uncapped.into_str_cap(), StrCap::Uncapped);
                    prop_assert_eq!(
                        StrLenCap::BytesRange { min: a, max: a }.into_str_cap(),
                        StrCap::Bytes(a)
                    );
                    prop_assert_eq!(
                        StrLenCap::BytesRange { min: a, max: b }.into_str_cap(),
                        if a > b { StrCap::Bytes(0) } else { StrCap::Bytes(b) }
                    );
                    prop_assert_eq!(
                        StrLenCap::CharsRange { min: a, max: a }.into_str_cap(),
                        StrCap::Chars(a)
                    );
                    prop_assert_eq!(
                        StrLenCap::CharsRange { min: a, max: b }.into_str_cap(),
                        if a > b { StrCap::Bytes(0) } else { StrCap::Chars(b) }
                    );
                    prop_assert_eq!(
                        StrLenCap::BytesPair(a, b).into_str_cap(),
                        StrCap::Bytes(a.max(b))
                    );
                    prop_assert_eq!(
                        StrLenCap::BytesIntervals {
                            count: 2,
                            ranges: [(a, a + 1), (a + 5, a + 6), (0, 0), (0, 0)],
                        }
                        .into_str_cap(),
                        StrCap::Bytes(a + 6)
                    );
                    prop_assert_eq!(
                        StrLenCap::BytesIntervals {
                            count: 6,
                            ranges: [(5, 2), (a, a + 2), (1, 1), (0, 0)],
                        }
                        .into_str_cap(),
                        StrCap::Bytes(a + 2)
                    );
                    prop_assert_eq!(
                        StrLenCap::BytesIntervals { count: 0, ranges: [(0, 0); 4] }.into_str_cap(),
                        StrCap::Bytes(0)
                    );
                    prop_assert_eq!(
                        both([(0, a - 1), (a, a), (4 * a + 1, 4 * a + 9)], a, a).into_str_cap(),
                        StrCap::Bytes(a)
                    );
                    prop_assert_eq!(both([(a, 4 * a)], 1, a).into_str_cap(), StrCap::Bytes(4 * a));
                    prop_assert_eq!(
                        both([(a, 4 * a + 1 + b)], 1, a).into_str_cap(),
                        StrCap::Chars(a)
                    );
                    Ok(())
                })
                .unwrap();
            }
        }

        mod intersect {
            use alloc::format;
            use alloc::string::String;
            use alloc::vec::Vec;
            use core::fmt::Write as _;

            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            use super::super::super::test_support::both;
            use super::super::super::{StrCap, StrLenCap, deserialize_capped_string};

            fn admits(cap: StrLenCap, nc: usize, nb: usize) -> bool {
                match cap {
                    StrLenCap::Uncapped => true,
                    StrLenCap::BytesRange { min, max } => nb >= min && nb <= max,
                    StrLenCap::BytesPair(a, b) => nb == a || nb == b,
                    StrLenCap::BytesIntervals { count, ranges } => {
                        let n = usize::from(count).min(4);
                        ranges[..n].iter().any(|&(lo, hi)| nb >= lo && nb <= hi)
                    }
                    StrLenCap::CharsRange { min, max } => nc >= min && nc <= max,
                    StrLenCap::BytesAndChars { count, ranges, min_chars, max_chars } => {
                        ranges[..usize::from(count)].iter().any(|&(lo, hi)| nb >= lo && nb <= hi)
                            && nc >= min_chars
                            && nc <= max_chars
                    }
                }
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn sound_over_all_valid_utf8_lengths_and_eliminates_dead_pairs() {
                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(
                    &(0_usize..=20, 0_usize..=20, 0_usize..=20, 0_usize..=20),
                    |(a1, b1, a2, b2)| {
                        let disjoint_iv = StrLenCap::BytesRange { min: 1, max: 2 }
                            .union(StrLenCap::BytesRange { min: 8, max: 9 });
                        let shapes = [
                            StrLenCap::Uncapped,
                            StrLenCap::BytesRange { min: a1, max: b1 },
                            StrLenCap::BytesRange { min: 9, max: 20 },
                            StrLenCap::bytes_pair(a1, b1),
                            disjoint_iv,
                            StrLenCap::CharsRange { min: a1, max: b1 },
                            StrLenCap::CharsRange { min: 1, max: 4 },
                            StrLenCap::CharsRange { min: 0, max: usize::MAX },
                            both([(1, 2), (8, 9)], a1, b1),
                        ];
                        let rhs_shapes = [
                            StrLenCap::Uncapped,
                            StrLenCap::BytesRange { min: a2, max: b2 },
                            StrLenCap::BytesRange { min: 17, max: 20 },
                            StrLenCap::bytes_pair(a2, b2),
                            StrLenCap::BytesPair(8, 1),
                            StrLenCap::BytesPair(1, 1),
                            StrLenCap::CharsRange { min: a2, max: b2 },
                            StrLenCap::CharsRange { min: 1, max: 4 },
                            both([(a2, a2 + b2)], 1, 4),
                        ];
                        for &l in &shapes {
                            for &r in &rhs_shapes {
                                let inter = l.intersect(r);
                                let cap = inter.into_str_cap();
                                for nc in 0_usize..=6 {
                                    for nb in nc..=(nc * 4).min(20) {
                                        if admits(l, nc, nb) && admits(r, nc, nb) {
                                            prop_assert!(admits(inter, nc, nb));
                                            match cap {
                                                StrCap::Uncapped => {}
                                                StrCap::Bytes(m) => prop_assert!(nb <= m),
                                                StrCap::Chars(m) => prop_assert!(nc <= m),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: a1, max: b1 }
                                .intersect(StrLenCap::BytesRange { min: a2, max: b2 }),
                            StrLenCap::BytesRange { min: a1.max(a2), max: b1.min(b2) }
                        );
                        prop_assert_eq!(
                            StrLenCap::CharsRange { min: a1, max: b1 }
                                .intersect(StrLenCap::CharsRange { min: a2, max: b2 }),
                            StrLenCap::CharsRange { min: a1.max(a2), max: b1.min(b2) }
                        );
                        let single_c = StrLenCap::CharsRange { min: a1 + 1, max: a1 + 1 };
                        let single_b = StrLenCap::BytesRange { min: a1 + 1, max: a1 + 1 };
                        prop_assert_eq!(
                            single_b.intersect(single_c),
                            both([(a1 + 1, a1 + 1)], a1 + 1, a1 + 1)
                        );
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: (a1 + 1) * 4, max: (a1 + 1) * 4 + 4 }
                                .intersect(single_c),
                            both([((a1 + 1) * 4, (a1 + 1) * 4 + 4)], a1 + 1, a1 + 1)
                        );
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: 1, max: 2 }
                                .intersect(StrLenCap::CharsRange { min: 3, max: 4 }),
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        );
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: 9, max: 20 }
                                .intersect(StrLenCap::CharsRange { min: 1, max: 4 }),
                            both([(9, 20)], 1, 4)
                        );
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: 1, max: 20 }
                                .intersect(StrLenCap::CharsRange { min: 3, max: 4 }),
                            both([(1, 20)], 3, 4)
                        );
                        prop_assert_eq!(
                            StrLenCap::BytesRange { min: 5, max: 2 }.intersect(single_c),
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        );
                        prop_assert_eq!(
                            single_b.intersect(StrLenCap::CharsRange { min: 5, max: 2 }),
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        );
                        prop_assert_eq!(
                            StrLenCap::bytes_pair(a1 + 1, a1 + 2).intersect(single_c),
                            both([(a1 + 1, a1 + 1), (a1 + 2, a1 + 2)], a1 + 1, a1 + 1)
                        );
                        prop_assert_eq!(
                            StrLenCap::bytes_pair(a1 + 1, a1 + 2)
                                .intersect(StrLenCap::CharsRange { min: 5, max: 2 }),
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        );
                        let p1 = StrLenCap::bytes_pair(a1, b1 + 50);
                        let p2 = StrLenCap::bytes_pair(b1 + 51, a1);
                        prop_assert_eq!(p1.intersect(p2).into_str_cap(), StrCap::Bytes(a1));
                        let p3 = StrLenCap::bytes_pair(b1 + 50, b1 + 51);
                        prop_assert_eq!(p1.intersect(p3).into_str_cap(), StrCap::Bytes(b1 + 50));
                        prop_assert_eq!(p1.intersect(p1), StrLenCap::BytesPair(a1, b1 + 50));
                        let dis = StrLenCap::bytes_pair(b1 + 52, b1 + 53);
                        prop_assert_eq!(p1.intersect(dis).into_str_cap(), StrCap::Bytes(0));
                        prop_assert_eq!(
                            disjoint_iv.intersect(StrLenCap::bytes_pair(1, 7)),
                            StrLenCap::BytesRange { min: 1, max: 1 }
                        );
                        Ok(())
                    },
                )
                .unwrap();
            }

            #[derive(Debug, Clone, Copy)]
            pub enum Clause {
                Bytes(usize, usize),
                Either(usize, usize),
                Chars(usize, usize),
            }

            impl Clause {
                pub const fn cap(self) -> StrLenCap {
                    match self {
                        Self::Bytes(min, max) => StrLenCap::BytesRange { min, max },
                        Self::Either(a, b) => StrLenCap::bytes_pair(a, b),
                        Self::Chars(min, max) => StrLenCap::CharsRange { min, max },
                    }
                }

                pub fn admits(self, chars: usize, bytes: usize) -> bool {
                    match self {
                        Self::Bytes(min, max) => (min..=max).contains(&bytes),
                        Self::Either(a, b) => bytes == a || bytes == b,
                        Self::Chars(min, max) => (min..=max).contains(&chars),
                    }
                }

                fn holds(self, text: &str) -> bool {
                    self.admits(text.chars().count(), text.len())
                }
            }

            pub fn clause() -> impl Strategy<Value = Clause> {
                prop_oneof![
                    (0_usize..=12, 0_usize..=12)
                        .prop_map(|(min, more)| Clause::Bytes(min, min + more)),
                    (0_usize..=24, 0_usize..=24).prop_map(|(a, b)| Clause::Either(a, b)),
                    (0_usize..=6, 0_usize..=3)
                        .prop_map(|(min, more)| Clause::Chars(min, min + more)),
                ]
            }

            fn texts() -> impl Iterator<Item = String> {
                (0_usize..=24).flat_map(|chars| {
                    (chars..=(chars * 4).min(24)).map(move |bytes| {
                        let mut extra = bytes - chars;
                        (0..chars)
                            .map(|_| {
                                let step = extra.min(3);
                                extra -= step;
                                ['a', 'é', '€', '🍋'][step]
                            })
                            .collect()
                    })
                })
            }

            fn escaped(text: &str) -> String {
                let mut json = String::from("\"");
                for unit in text.encode_utf16() {
                    write!(json, "\\u{unit:04x}").unwrap();
                }
                json.push('"');
                json
            }

            fn passes(cap: StrCap, json: &str) -> bool {
                deserialize_capped_string(&mut serde_json::Deserializer::from_str(json), cap)
                    .is_ok()
            }

            #[test]
            fn every_grouping_has_one_cap_and_valid_text_decodes() {
                TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&[clause(), clause(), clause()], |clauses| {
                    let [x, y, z] = clauses.map(Clause::cap);
                    let cap = x.intersect(y).intersect(z).into_str_cap();
                    for (p, q, r) in
                        [(x, y, z), (x, z, y), (y, x, z), (y, z, x), (z, x, y), (z, y, x)]
                    {
                        prop_assert_eq!(p.intersect(q).intersect(r).into_str_cap(), cap);
                        prop_assert_eq!(p.intersect(q.intersect(r)).into_str_cap(), cap);
                    }

                    let valid: Vec<String> = texts()
                        .filter(|text| clauses.iter().all(|clause| clause.holds(text)))
                        .collect();
                    for text in &valid {
                        let json = format!("\"{text}\"");
                        prop_assert!(passes(cap, &json));
                        prop_assert!(passes(cap, &escaped(text)));
                    }
                    let needed =
                        |size: fn(&String) -> usize| valid.iter().map(size).max().unwrap_or(0);
                    let bytes = StrCap::Bytes(needed(String::len));
                    let chars = StrCap::Chars(needed(|text| text.chars().count()));
                    prop_assert!([bytes, chars].contains(&cap));
                    Ok(())
                })
                .unwrap();
            }
        }

        mod union {
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            use super::super::super::test_support::both;
            use super::super::super::{StrCap, StrLenCap};
            use super::intersect::clause;

            fn admits(cap: StrLenCap, nc: usize, nb: usize) -> bool {
                match cap {
                    StrLenCap::Uncapped => true,
                    StrLenCap::BytesRange { min, max } => nb >= min && nb <= max,
                    StrLenCap::BytesPair(a, b) => nb == a || nb == b,
                    StrLenCap::BytesIntervals { count, ranges } => {
                        let n = usize::from(count).min(4);
                        ranges[..n].iter().any(|&(lo, hi)| nb >= lo && nb <= hi)
                    }
                    StrLenCap::CharsRange { min, max } => nc >= min && nc <= max,
                    StrLenCap::BytesAndChars { count, ranges, min_chars, max_chars } => {
                        ranges[..usize::from(count)].iter().any(|&(lo, hi)| nb >= lo && nb <= hi)
                            && nc >= min_chars
                            && nc <= max_chars
                    }
                }
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn sound_over_all_valid_utf8_lengths_and_preserves_singleton_pairs() {
                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(
                    &(0_usize..=20, 0_usize..=20, 0_usize..=20, 0_usize..=20),
                    |(a1, b1, a2, b2)| {
                        let four = StrLenCap::BytesIntervals {
                            count: 4,
                            ranges: [(0, 0), (8, 8), (16, 16), (19, 19)],
                        };
                        let last = 27 + a1;
                        prop_assert_eq!(
                            four.union(StrLenCap::BytesPair(last, last + 2)),
                            StrLenCap::BytesIntervals {
                                count: 4,
                                ranges: [(0, 0), (8, 8), (16, 19), (last, last + 2)],
                            }
                        );
                        let disjoint_iv = StrLenCap::BytesIntervals {
                            count: 3,
                            ranges: [(1, 2), (10, 11), (20, 21), (0, 0)],
                        };
                        let shapes = [
                            StrLenCap::Uncapped,
                            StrLenCap::BytesRange { min: a1, max: b1 },
                            StrLenCap::BytesPair(a1, b1),
                            disjoint_iv,
                            StrLenCap::CharsRange { min: a1, max: b1 },
                            both([(1, 2), (10, 11)], a1, b1),
                            both([(a1, a1 + b1)], a2, a2 + 2),
                            both([(1, 17)], 2, 4),
                            both([(13, 17)], 2, 4),
                            both([(1, 16)], 2, 4),
                        ];
                        let rhs_shapes = [
                            StrLenCap::Uncapped,
                            StrLenCap::BytesRange { min: a2, max: b2 },
                            StrLenCap::BytesPair(a2, b2),
                            StrLenCap::BytesIntervals {
                                count: 2,
                                ranges: [(5, 6), (13, 14), (0, 0), (0, 0)],
                            },
                            StrLenCap::CharsRange { min: a2, max: b2 },
                            both([(5, 6), (13, 14)], a2, b2),
                        ];
                        for &l in &shapes {
                            for &r in &rhs_shapes {
                                let u = l.union(r);
                                let cap = u.into_str_cap();
                                for nc in 0_usize..=8 {
                                    for nb in nc..=(nc * 4).min(24) {
                                        if admits(l, nc, nb) || admits(r, nc, nb) {
                                            prop_assert!(admits(u, nc, nb));
                                            match cap {
                                                StrCap::Uncapped => {}
                                                StrCap::Bytes(m) => prop_assert!(nb <= m),
                                                StrCap::Chars(m) => prop_assert!(nc <= m),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let s1 = StrLenCap::BytesRange { min: a1, max: a1 };
                        let s2 = StrLenCap::BytesRange { min: a2, max: a2 };
                        prop_assert_eq!(
                            s1.union(s2),
                            if a1.abs_diff(a2) <= 1 {
                                StrLenCap::BytesRange { min: a1.min(a2), max: a1.max(a2) }
                            } else {
                                StrLenCap::bytes_pair(a1, a2)
                            }
                        );
                        let non_singleton = StrLenCap::BytesRange { min: a2, max: a2 + 2 };
                        let u_ns = s1.union(non_singleton);
                        prop_assert!(admits(u_ns, a1, a1));
                        prop_assert!(admits(u_ns, a2 + 2, a2 + 2));
                        let c1 = StrLenCap::CharsRange { min: a1, max: a1 + b1 };
                        let c2 = StrLenCap::CharsRange { min: a2, max: a2 + b2 };
                        prop_assert_eq!(
                            c1.union(c2),
                            StrLenCap::CharsRange { min: a1.min(a2), max: (a1 + b1).max(a2 + b2) }
                        );
                        let empty_b = StrLenCap::BytesRange { min: 100, max: 50 };
                        let empty_c = StrLenCap::CharsRange { min: 100, max: 50 };
                        prop_assert_eq!(empty_b.union(s1), s1);
                        prop_assert_eq!(s1.union(empty_b), s1);
                        prop_assert_eq!(empty_c.union(s1), s1);
                        prop_assert_eq!(s1.union(empty_c), s1);
                        prop_assert_eq!(empty_b.union(c1), c1);
                        prop_assert_eq!(c1.union(empty_b), c1);
                        prop_assert_eq!(empty_c.union(c1), c1);
                        prop_assert_eq!(c1.union(empty_c), c1);
                        let empty_iv = StrLenCap::BytesIntervals {
                            count: 1,
                            ranges: [(5, 2), (0, 0), (0, 0), (0, 0)],
                        };
                        prop_assert_eq!(
                            empty_iv.union(empty_iv),
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        );
                        let sc = StrLenCap::CharsRange { min: a1 + 1, max: a1 + 1 };
                        prop_assert_eq!(
                            sc.union(StrLenCap::CharsRange { min: a1 + 3, max: a1 + 3 }),
                            StrLenCap::CharsRange { min: a1 + 1, max: a1 + 3 }
                        );
                        prop_assert_eq!(
                            StrLenCap::CharsRange { min: a1 + 3, max: a1 + 3 }.union(sc),
                            StrLenCap::CharsRange { min: a1 + 1, max: a1 + 3 }
                        );
                        Ok(())
                    },
                )
                .unwrap();
            }

            #[test]
            fn joins_conjunction_in_tighter_unit() {
                TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(
                    &(0_usize..=24, 0_usize..=24, 0_usize..=6, 0_usize..=3, clause()),
                    |(a, b, min, more, other)| {
                        let max = min + more;
                        let chars = StrLenCap::CharsRange { min, max };
                        let other = other.cap();
                        let fits = |len: usize| (min..=4 * max).contains(&len);

                        let (low, high) = (a.min(b), a.max(b));
                        let range = StrLenCap::BytesRange { min: low, max: high };
                        let first = low.max(min);
                        let from_range = if first > high.min(4 * max) {
                            StrLenCap::BytesRange { min: 1, max: 0 }
                        } else if high <= 4 * max {
                            StrLenCap::BytesRange { min: first, max: high }
                        } else {
                            StrLenCap::CharsRange { min: min.max(low.div_ceil(4)), max }
                        };
                        let from_pair = match (fits(a), fits(b)) {
                            (true, true) => StrLenCap::bytes_pair(a, b),
                            (true, false) => StrLenCap::BytesRange { min: a, max: a },
                            (false, true) => StrLenCap::BytesRange { min: b, max: b },
                            (false, false) => StrLenCap::BytesRange { min: 1, max: 0 },
                        };
                        for (bytes, alone) in
                            [(range, from_range), (StrLenCap::bytes_pair(a, b), from_pair)]
                        {
                            for both in [bytes.intersect(chars), chars.intersect(bytes)] {
                                prop_assert_eq!(both.union(other), alone.union(other));
                                prop_assert_eq!(other.union(both), other.union(alone));
                                prop_assert_eq!(both.into_str_cap(), alone.into_str_cap());
                            }
                        }
                        Ok(())
                    },
                )
                .unwrap();
            }
        }
    }

    mod deserialize_normalized_str {
        use alloc::format;

        use proptest::prelude::*;
        use serde::de::IntoDeserializer;

        use super::super::deserialize_normalized_str;
        use super::super::test_support::TestErr;
        use crate::primitive::{LenChars, Trim};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn trims_within_slack_and_rejects_oversized_or_empty(
                pad in 0_usize..=10_usize,
                len in 1_usize..=4_usize,
            ) {
                let core = "x".repeat(len);
                let padded = format!("{}{core}{}", " ".repeat(pad), " ".repeat(pad));
                let out = deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                    IntoDeserializer::<TestErr>::into_deserializer(padded.as_str()),
                ).unwrap();
                prop_assert_eq!(out.as_inner(), &core);

                let blank = " ".repeat(pad);
                prop_assert!(
                    deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                        IntoDeserializer::<TestErr>::into_deserializer(blank.as_str())
                    ).is_err()
                );

                let huge = "a".repeat(70 + pad);
                prop_assert!(
                    deserialize_normalized_str::<Trim, LenChars<1, 4>, _>(
                        IntoDeserializer::<TestErr>::into_deserializer(huge.as_str())
                    ).is_err()
                );
            }
        }
    }

    mod str_rule {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod string {
                    use alloc::string::String;

                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::{LenBytes, StrRule};

                    #[test]
                    fn enforces_str_rule_cap_on_arbitrary_lengths() {
                        use proptest::test_runner::{Config, TestRunner};

                        TestRunner::new(Config {
                            cases: 32,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(&(0_usize..=8_usize, 0_usize..=12), |(len, n)| {
                            use crate::composition::Or;
                            use crate::kernel::Refined;
                            use crate::primitive::LenBytesEither;

                            type Four = Or<LenBytesEither<1, 3>, LenBytesEither<5, 7>>;
                            type Six = Refined<String, StrRule<Or<Four, LenBytesEither<9, 11>>>>;
                            let raw = "b".repeat(n);
                            let wire = serde_json::to_string(&raw).unwrap();
                            let result = serde_json::from_str::<Six>(&wire);
                            prop_assert_eq!(result.is_ok(), n % 2 == 1);
                            let s = "a".repeat(len);
                            let res = <StrRule<LenBytes<1, 4>> as DeserializeRule<'_, String>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(s.as_str()),
                            );
                            prop_assert_eq!(res.is_ok(), len <= 4);
                            Ok(())
                        })
                        .unwrap();
                    }
                }
            }
        }
    }

    mod within {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::Within;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_u8_raw_carrier(v in any::<u8>()) {
                            let out = <Within<1, 10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out, v);
                        }
                    }
                }
            }
        }
    }

    mod at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::AtLeast;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_u8_raw_carrier(v in any::<u8>()) {
                            let out = <AtLeast<2> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out, v);
                        }
                    }
                }
            }
        }
    }

    mod at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::AtMost;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_u8_raw_carrier(v in any::<u8>()) {
                            let out = <AtMost<10> as DeserializeRule<'_, u8>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out, v);
                        }
                    }
                }
            }
        }
    }

    mod index_below {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod usize {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::primitive::IndexBelow;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_usize_raw_carrier(v in 0_usize..=100_usize) {
                            let out = <IndexBelow<16> as DeserializeRule<'_, usize>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out, v);
                        }
                    }
                }
            }
        }
    }

    mod duration_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::duration_de;
                    use crate::primitive::DurationInRange;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_duration(secs in 0_u64..=100_u64, nanos in 0_u32..1_000_000_000_u32) {
                            let out = <DurationInRange<0, 5_000_000_000> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                duration_de(secs, nanos),
                            ).unwrap();
                            prop_assert_eq!(out, Duration::new(secs, nanos));
                        }
                    }
                }
            }
        }
    }

    mod duration_at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::duration_de;
                    use crate::primitive::DurationAtLeast;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_duration(secs in 0_u64..=100_u64, nanos in 0_u32..1_000_000_000_u32) {
                            let out = <DurationAtLeast<0> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                duration_de(secs, nanos),
                            ).unwrap();
                            prop_assert_eq!(out, Duration::new(secs, nanos));
                        }
                    }
                }
            }
        }
    }

    mod duration_at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod duration {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::duration_de;
                    use crate::primitive::DurationAtMost;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_duration(secs in 0_u64..=100_u64, nanos in 0_u32..1_000_000_000_u32) {
                            let out = <DurationAtMost<5_000_000_000> as DeserializeRule<'_, Duration>>::deserialize_raw(
                                duration_de(secs, nanos),
                            ).unwrap();
                            prop_assert_eq!(out, Duration::new(secs, nanos));
                        }
                    }
                }
            }
        }
    }

    mod finite {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::boundary::float::Finite;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_finite_f64(
                            v in <f64 as crate::boundary::testing::FloatSample>::finite_strategy(),
                        ) {
                            let out = <Finite as DeserializeRule<'_, f64>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out.to_bits(), v.to_bits());
                        }
                    }
                }
            }
        }
    }

    mod float_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use proptest::prelude::*;
                    use serde::de::IntoDeserializer;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::TestErr;
                    use crate::boundary::float::FloatInRange;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn roundtrips_any_finite_f64(
                            v in <f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
                        ) {
                            let out = <FloatInRange<0, 1, 2, 1> as DeserializeRule<'_, f64>>::deserialize_raw(
                                IntoDeserializer::<TestErr>::into_deserializer(v),
                            ).unwrap();
                            prop_assert_eq!(out.to_bits(), v.to_bits());
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::date::{DateInRange, ymd_to_ce_days};

                        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
                        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn parses_valid_iso_date_strings(
                                date in crate::boundary::testing::date_range_strategy(MIN, MAX),
                            ) {
                                let iso = format!("{date}");
                                let d = <DateInRange<MIN, MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(iso.as_str()),
                                ).unwrap();
                                prop_assert_eq!(d, date);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_least {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::date::{DateAtLeast, ymd_to_ce_days};

                        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn parses_valid_iso_date_strings(
                                date in crate::boundary::testing::date_range_strategy(
                                    MIN,
                                    ymd_to_ce_days(2035, 12, 31).unwrap(),
                                ),
                            ) {
                                let iso = format!("{date}");
                                let d = <DateAtLeast<MIN> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(iso.as_str()),
                                ).unwrap();
                                prop_assert_eq!(d, date);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_most {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod chrono {
                    pub mod naive_date {
                        use ::chrono::NaiveDate;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::date::{DateAtMost, ymd_to_ce_days};

                        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn parses_valid_iso_date_strings(
                                date in crate::boundary::testing::date_range_strategy(
                                    ymd_to_ce_days(2025, 1, 1).unwrap(),
                                    MAX,
                                ),
                            ) {
                                let iso = format!("{date}");
                                let d = <DateAtMost<MAX> as DeserializeRule<'_, NaiveDate>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(iso.as_str()),
                                ).unwrap();
                                prop_assert_eq!(d, date);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_in_range {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod rust_decimal {
                    pub mod decimal {
                        use ::rust_decimal::Decimal;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::decimal::DecimalInRange;

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn parses_decimal_strings(mant in 0_i64..=10_000_i64, scale in 0_u32..=2_u32) {
                                let expected = Decimal::new(mant, scale);
                                let text = format!("{expected}");
                                let out = <DecimalInRange<0, 0, 10000, 0> as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(text.as_str()),
                                ).unwrap();
                                prop_assert_eq!(out, expected);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_max_scale {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod rust_decimal {
                    pub mod decimal {
                        use ::rust_decimal::Decimal;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::decimal::DecimalMaxScale;

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn parses_decimal_strings(mant in 0_i64..=10_000_i64, scale in 0_u32..=2_u32) {
                                let expected = Decimal::new(mant, scale);
                                let text = format!("{expected}");
                                let out = <DecimalMaxScale<2> as DeserializeRule<'_, Decimal>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(text.as_str()),
                                ).unwrap();
                                prop_assert_eq!(out, expected);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod http_url {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod url {
                    #[allow(clippy::module_inception)]
                    pub mod url {
                        use ::url::Url;
                        use alloc::format;
                        use proptest::prelude::*;
                        use serde::de::IntoDeserializer;

                        use super::super::super::super::super::super::DeserializeRule;
                        use super::super::super::super::super::super::test_support::TestErr;
                        use crate::boundary::url::{HttpUrl, HttpUrlError};

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn accepts_bounded_http_and_rejects_bad_scheme_or_oversized(path_len in 1_usize..=16_usize) {
                                let slug = "a".repeat(path_len);
                                let ok_url = format!("https://example.com/{slug}");
                                let parsed = <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                    IntoDeserializer::<TestErr>::into_deserializer(ok_url.as_str()),
                                ).unwrap();
                                prop_assert_eq!(parsed.host_str(), Some("example.com"));

                                let bad_url = format!("not-a-url/{slug}");
                                prop_assert_eq!(
                                    <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(bad_url.as_str()),
                                    ).unwrap_err().0,
                                    format!("{}", HttpUrlError::InvalidUrl)
                                );

                                let upper_scheme = format!("HTTPS://example.com/{slug}");
                                prop_assert_eq!(
                                    <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(
                                            upper_scheme.as_str()
                                        ),
                                    ).unwrap_err().0,
                                    format!("{}", HttpUrlError::NotCanonical)
                                );

                                let huge = format!("https://example.com/{}", "a".repeat(2_050 + path_len));
                                prop_assert_eq!(
                                    <HttpUrl as DeserializeRule<'_, Url>>::deserialize_raw(
                                        IntoDeserializer::<TestErr>::into_deserializer(huge.as_str()),
                                    ).unwrap_err().0,
                                    "string byte length exceeds ingress cap"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod uuid {
                    use ::uuid::Uuid;
                    use alloc::format;
                    use alloc::string::ToString;
                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{TestErr, UuidWireDe};
                    use crate::boundary::uuid::UuidVersion;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_matching_version_and_rejects_wrong_version_or_oversized(
                            mut bytes in any::<[u8; 16]>(),
                        ) {
                            bytes[6] = (bytes[6] & 0x0f) | (4 << 4);
                            bytes[8] = (bytes[8] & 0x3f) | 0x80;
                            let v4 = Uuid::from_bytes(bytes);
                            let s = format!("{v4}");
                            let parsed = <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(true, s.as_str(), None),
                            )
                            .unwrap();
                            prop_assert_eq!(parsed, v4);

                            prop_assert!(
                                <UuidVersion<7> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(true, s.as_str(), None),
                                )
                                .is_err()
                            );
                            let over = format!("{s}x");
                            prop_assert!(
                                <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(true, over.as_str(), None),
                                )
                                .is_err()
                            );

                            // Binary (non-human-readable) path:
                            let bin = <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                UuidWireDe(false, "", Some(v4.as_bytes())),
                            )
                            .unwrap();
                            prop_assert_eq!(bin, v4);
                            prop_assert_eq!(
                                <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(false, "", Some(Uuid::nil().as_bytes())),
                                )
                                .unwrap(),
                                Uuid::nil()
                            );
                            prop_assert!(
                                <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(false, "", Some(&bytes[..15])),
                                )
                                .is_err()
                            );
                            prop_assert!(
                                <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                    UuidWireDe(false, "", None),
                                )
                                .is_err()
                            );
                        }
                    }

                    #[test]
                    fn human_readable_input_takes_text_or_sixteen_bytes() {
                        use proptest::test_runner::{Config, TestRunner};

                        fn read(wire: UuidWireDe<'_>) -> Result<Uuid, TestErr> {
                            <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(wire)
                        }

                        TestRunner::new(Config {
                            cases: 128,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(
                            &(any::<[u8; 32]>(), 0_usize..=32, any::<bool>()),
                            |(raw, len, flag)| {
                                let sent = &raw[..len];
                                let result = read(UuidWireDe(true, "", Some(sent)));
                                prop_assert_eq!(result.is_ok(), len == 16);
                                let uuid = read(UuidWireDe(true, "", Some(&raw[..16]))).unwrap();
                                prop_assert_eq!(&uuid.as_bytes()[..], &raw[..16]);

                                let mut bytes = *uuid.as_bytes();
                                bytes[6] = 0x40 | (bytes[6] & 0x0f);
                                bytes[8] = 0x80 | (bytes[8] & 0x3f);
                                let uuid = Uuid::from_bytes(bytes);
                                let mut text = uuid.to_string();
                                prop_assert_eq!(read(UuidWireDe(true, &text, None)), Ok(uuid));
                                prop_assert!(read(UuidWireDe(true, &text[..len], None)).is_err());
                                text.push('0');
                                prop_assert!(read(UuidWireDe(true, &text, None)).is_err());

                                let json = flag.to_string();
                                let error =
                                    <UuidVersion<4> as DeserializeRule<'_, Uuid>>::deserialize_raw(
                                        &mut serde_json::Deserializer::from_str(&json),
                                    )
                                    .unwrap_err()
                                    .to_string();
                                prop_assert!(error.contains("UUID string or 16 bytes"));
                                Ok(())
                            },
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    mod len_items {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec::Vec;
                    use core::sync::atomic::AtomicUsize;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingSeqDe;
                    use crate::primitive::LenItems;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_max_item_cap(total in 0_usize..=6_usize) {
                            let p = AtomicUsize::new(0);
                            let res = <LenItems<1, 3> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe { total, size_hint: None, fail_at: None, pulled: &p },
                            );
                            prop_assert_eq!(res.is_ok(), total <= 3);
                        }
                    }
                }
            }
        }
    }

    mod distinct {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec::Vec;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::U8SeqDe;
                    use crate::primitive::Distinct;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn deserializes_arbitrary_u8_vectors(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 8),
                        ) {
                            let out = <Distinct as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                                U8SeqDe(items.clone()),
                            ).unwrap();
                            prop_assert_eq!(out, items);
                        }
                    }
                }
            }
        }
    }

    mod distinct_by {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod vec {
                    use alloc::vec::Vec;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::{SelfKey, U8SeqDe};
                    use crate::primitive::DistinctBy;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn deserializes_arbitrary_u8_vectors(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 8),
                        ) {
                            let out = <DistinctBy<SelfKey> as DeserializeRule<'_, Vec<u8>>>::deserialize_raw(
                                U8SeqDe(items.clone()),
                            ).unwrap();
                            prop_assert_eq!(out, items);
                        }
                    }
                }
            }
        }
    }

    mod len_entries {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod b_tree_map {
                    use alloc::collections::BTreeMap;
                    use core::sync::atomic::AtomicUsize;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingMapDe;
                    use crate::primitive::LenEntries;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_max_entry_cap(total in 0_usize..=6_usize) {
                            let p = AtomicUsize::new(0);
                            let res = <LenEntries<0, 3> as DeserializeRule<'_, BTreeMap<usize, u8>>>::deserialize_raw(
                                CountingMapDe { total, duplicate_key: false, fail_at: None, pulled: &p },
                            );
                            prop_assert_eq!(res.is_ok(), total <= 3);
                        }
                    }
                }
            }
        }
    }

    mod and {
        pub mod deserialize_rule {
            pub mod deserialize_raw {
                pub mod t {
                    use alloc::vec::Vec;
                    use core::sync::atomic::AtomicUsize;

                    use proptest::prelude::*;

                    use super::super::super::super::super::DeserializeRule;
                    use super::super::super::super::super::test_support::CountingSeqDe;
                    use crate::composition::And;
                    use crate::primitive::{Distinct, LenItems};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_tighter_cap_regardless_of_operand_order(total in 0_usize..=5_usize) {
                            let p_l = AtomicUsize::new(0);
                            let res_l = <And<LenItems<1, 2>, Distinct> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe { total, size_hint: None, fail_at: None, pulled: &p_l },
                            );
                            let p_r = AtomicUsize::new(0);
                            let res_r = <And<Distinct, LenItems<1, 2>> as DeserializeRule<'_, Vec<usize>>>::deserialize_raw(
                                CountingSeqDe { total, size_hint: None, fail_at: None, pulled: &p_r },
                            );
                            prop_assert_eq!(res_l.is_ok(), total <= 2);
                            prop_assert_eq!(res_r.is_ok(), total <= 2);
                        }
                    }
                }

                pub mod string {
                    use alloc::string::String;

                    use proptest::collection::vec;
                    use proptest::prelude::*;
                    use proptest::test_runner::{Config, TestRunner};

                    use super::super::super::super::super::test_support::{
                        EntryPoint, Raw, Split, TrimFour, and_combinations,
                    };
                    use crate::kernel::Predicate;

                    #[test]
                    fn every_reported_cap_matches_enforced_reader() {
                        let scalars = vec(prop::sample::select(&['a', 'é', '€', '🍋'][..]), 0..=7);
                        TestRunner::new(Config {
                            cases: 256,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(&scalars, |scalars| {
                            let text: String = scalars.into_iter().collect();
                            let padded = alloc::format!(" {text}");
                            let expected = (padded.len() <= 4).then_some(text.clone());
                            prop_assert_eq!(Raw::read::<TrimFour>(&padded).ok(), expected);
                            prop_assert!(TrimFour::check(&padded).is_err());
                            prop_assert_eq!(TrimFour::check(&text).is_ok(), text.len() <= 4);
                            for outcome in and_combinations::<Raw>(&text) {
                                prop_assert_eq!(outcome.reported, outcome.expected);
                                prop_assert_eq!(outcome.read, outcome.reported.admits(&text));
                                prop_assert_eq!(outcome.accepted, outcome.holds);
                            }
                            let long = text + "ab";
                            prop_assert_eq!(
                                Raw::read::<Split>(&long).unwrap_err().0,
                                "string byte length exceeds ingress cap"
                            );
                            Ok(())
                        })
                        .unwrap();
                    }
                }
            }

            pub mod deserialize_raw_labeled {
                pub mod string {
                    use alloc::string::String;

                    use proptest::collection::vec;
                    use proptest::prelude::*;
                    use proptest::test_runner::{Config, TestRunner};

                    use super::super::super::super::super::test_support::{
                        EntryPoint, Labeled, Split, and_combinations,
                    };

                    #[test]
                    fn every_reported_cap_matches_enforced_reader() {
                        let scalars = vec(prop::sample::select(&['a', 'é', '€', '🍋'][..]), 0..=7);
                        TestRunner::new(Config {
                            cases: 256,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(&scalars, |scalars| {
                            let text: String = scalars.into_iter().collect();
                            for outcome in and_combinations::<Labeled>(&text) {
                                prop_assert_eq!(outcome.reported, outcome.expected);
                                prop_assert_eq!(outcome.read, outcome.reported.admits(&text));
                                prop_assert_eq!(outcome.accepted, outcome.holds);
                            }
                            let long = text + "ab";
                            prop_assert_eq!(
                                Labeled::read::<Split>(&long).unwrap_err().0,
                                "field `s`: string byte length exceeds ingress cap"
                            );
                            Ok(())
                        })
                        .unwrap();
                    }
                }
            }

            pub mod deserialize_raw_field_label {
                pub mod string {
                    use alloc::string::String;

                    use proptest::collection::vec;
                    use proptest::prelude::*;
                    use proptest::test_runner::{Config, TestRunner};

                    use super::super::super::super::super::test_support::{
                        EntryPoint, FieldLabeled, Split, and_combinations,
                    };

                    #[test]
                    fn every_reported_cap_matches_enforced_reader() {
                        let scalars = vec(prop::sample::select(&['a', 'é', '€', '🍋'][..]), 0..=7);
                        TestRunner::new(Config {
                            cases: 256,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(&scalars, |scalars| {
                            let text: String = scalars.into_iter().collect();
                            for outcome in and_combinations::<FieldLabeled>(&text) {
                                prop_assert_eq!(outcome.reported, outcome.expected);
                                prop_assert_eq!(outcome.read, outcome.reported.admits(&text));
                                prop_assert_eq!(outcome.accepted, outcome.holds);
                            }
                            let long = text + "ab";
                            prop_assert_eq!(
                                FieldLabeled::read::<Split>(&long).unwrap_err().0,
                                "field `s`: string byte length exceeds ingress cap"
                            );
                            Ok(())
                        })
                        .unwrap();
                    }
                }
            }
        }
    }

    mod refined {
        pub mod serialize {
            use alloc::borrow::Cow;
            use alloc::boxed::Box;
            use alloc::format;
            use alloc::string::String;

            use proptest::prelude::*;

            use super::super::super::test_support::serialize_to_string;
            use crate::composition::And;
            use crate::kernel::Refined;
            use crate::primitive::{
                AsciiAlphanumeric, EachChar, LenBytes, NonEmpty, StrRule, Within,
            };

            type SampleStr =
                Refined<String, StrRule<And<LenBytes<1, 8>, EachChar<AsciiAlphanumeric>>>>;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn serializes_identically_to_inner_carrier(
                    refined in any::<Refined<u8, Within<1, 10>>>(),
                    sample in any::<SampleStr>(),
                ) {
                    prop_assert_eq!(serialize_to_string(&refined), format!("{}", refined.as_inner()));

                    let raw = sample.as_inner();
                    let owned = Refined::<String, StrRule<NonEmpty>>::try_new(raw.clone()).unwrap();
                    let view = owned.as_str_refined();
                    let borrowed = Refined::<&str, StrRule<NonEmpty>>::try_new(raw.as_str()).unwrap();
                    let boxed = Refined::<Box<str>, StrRule<NonEmpty>>::try_new(Box::from(raw.as_str())).unwrap();
                    let cow = Refined::<Cow<'_, str>, StrRule<NonEmpty>>::try_new(Cow::Borrowed(raw.as_str())).unwrap();
                    let expected = serialize_to_string(&owned);
                    prop_assert_eq!(serialize_to_string(&view), expected.as_str());
                    prop_assert_eq!(serialize_to_string(&borrowed), expected.as_str());
                    prop_assert_eq!(serialize_to_string(&boxed), expected.as_str());
                    prop_assert_eq!(serialize_to_string(&cow), expected.as_str());
                }
            }

            #[cfg(feature = "url")]
            #[test]
            fn distinct_urls_stay_distinct_after_json() {
                use alloc::collections::BTreeSet;
                use alloc::vec::Vec;

                use proptest::test_runner::{Config, TestRunner};
                use url::Url;

                #[cfg(unix)]
                use super::super::super::test_support::url_wire::web_from_path;
                use super::super::super::test_support::url_wire::{
                    check_changing, check_raw_pair, check_raw_unmarked, check_web_values,
                    web_without_host,
                };

                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                let edits = prop::collection::vec((0_u8..5, "[ -~\té]{0,6}"), 1..=6);
                runner
                    .run(&("[a-z0-9]{1,8}", 1_usize..=3, edits), |(id, count, edits)| {
                        let file = Url::parse(&format!("file:///{id}")).unwrap();
                        let urn = Url::parse(&format!("urn:{id}")).unwrap();
                        let (mut local, mut server) = (file.clone(), file.clone());
                        local.set_host(Some("localhost")).unwrap();
                        server.set_host(Some("server")).unwrap();
                        check_raw_pair(&file, &local, &file);
                        check_raw_pair(&file, &server, &server);

                        let (mut spaced, mut escaped) = (urn.clone(), urn.clone());
                        spaced.set_path(&format!("{id}{}", " ".repeat(count)));
                        escaped.set_path(&format!("{id}{}", "%20".repeat(count)));
                        check_raw_pair(&urn, &spaced, &urn);
                        check_raw_pair(&urn, &escaped, &escaped);
                        check_raw_unmarked();

                        let mut web = Url::parse(&format!("http://example.org/{id}")).unwrap();
                        check_changing(&web_without_host(&format!("/example.org/{id}")), &web);
                        #[cfg(unix)]
                        {
                            let (up, dots) = ("/x".repeat(count), "/..".repeat(count));
                            check_changing(&web_from_path(&format!("{up}{dots}/{id}")), &web);
                        }

                        let mut webs = BTreeSet::from([web.clone()]);
                        for (setter, text) in edits {
                            match setter {
                                0 => web.set_path(&text),
                                1 => web.set_query(Some(&text)),
                                2 => {
                                    web.path_segments_mut().unwrap().push(&text);
                                }
                                3 => web.set_host(Some("localhost")).unwrap(),
                                _ => web.set_scheme("https").unwrap(),
                            }
                            webs.insert(web.clone());
                        }
                        check_web_values(&webs.into_iter().collect::<Vec<_>>());
                        Ok(())
                    })
                    .unwrap();
            }
        }

        pub mod deserialize {
            use alloc::string::String;

            use proptest::prelude::*;
            use serde::Deserialize;
            use serde::de::IntoDeserializer;

            use super::super::super::test_support::TestErr;
            use crate::kernel::Refined;
            use crate::primitive::{LenBytes, StrRule};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_iff_carrier_satisfies_predicate(len in 0_usize..=6_usize) {
                    let s = "a".repeat(len);
                    let res = Refined::<String, StrRule<LenBytes<1, 4>>>::deserialize(
                        IntoDeserializer::<TestErr>::into_deserializer(s.as_str()),
                    );
                    prop_assert_eq!(res.is_ok(), (1..=4).contains(&len));
                }
            }
        }
    }

    mod refined_field_seed {
        mod with_label {
            use alloc::string::String;

            use proptest::prelude::*;
            use serde::de::{DeserializeSeed, IntoDeserializer};

            use super::super::super::RefinedFieldSeed;
            use super::super::super::test_support::TestErr;
            use crate::primitive::{LenBytes, StrRule};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn labels_only_validation_failures(len in 0_usize..=6_usize) {
                    type Seed = RefinedFieldSeed<String, StrRule<LenBytes<1, 4>>>;
                    type AndLeftSeed = RefinedFieldSeed<
                        alloc::vec::Vec<u8>,
                        crate::And<crate::primitive::LenItems<0, 2>, crate::primitive::Distinct>,
                    >;
                    type AndRightSeed = RefinedFieldSeed<
                        alloc::vec::Vec<u8>,
                        crate::And<crate::primitive::Distinct, crate::primitive::LenItems<0, 2>>,
                    >;
                    let s = "a".repeat(len);
                    let res = Seed::with_label("code")
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(s.as_str()));
                    if (1..=4).contains(&len) {
                        prop_assert_eq!(res.unwrap(), s);
                    } else {
                        let err = res.unwrap_err();
                        prop_assert!(err.0.contains("field `code`: "));
                    }
                    let over = [1_u8, 2, 3];
                    let err_l = AndLeftSeed::with_label("tags")
                        .deserialize(serde::de::value::SeqDeserializer::<_, TestErr>::new(
                            over.iter().copied(),
                        ))
                        .unwrap_err();
                    prop_assert!(err_l.0.contains("field `tags`: "));
                    let err_r = AndRightSeed::with_label("tags")
                        .deserialize(serde::de::value::SeqDeserializer::<_, TestErr>::new(
                            over.iter().copied(),
                        ))
                        .unwrap_err();
                    prop_assert!(err_r.0.contains("field `tags`: "));
                }
            }
        }

        pub mod default {
            use alloc::string::String;

            use proptest::prelude::*;
            use serde::de::{DeserializeSeed, IntoDeserializer};

            use super::super::super::RefinedFieldSeed;
            use super::super::super::test_support::TestErr;
            use crate::primitive::{LenBytes, StrRule};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn default_seed_decodes_admissible_values(
                    s in crate::boundary::testing::bounded_str_strategy(1, Some(4), 1, Some(4)),
                ) {
                    let seed = RefinedFieldSeed::<String, StrRule<LenBytes<1, 4>>>::default();
                    let out = seed.deserialize(IntoDeserializer::<TestErr>::into_deserializer(s.as_str())).unwrap();
                    prop_assert_eq!(out, s);
                }
            }
        }

        pub mod deserialize_seed {
            pub mod deserialize {
                use alloc::string::String;

                use proptest::prelude::*;
                use serde::de::{DeserializeSeed, IntoDeserializer};

                use super::super::super::super::RefinedFieldSeed;
                use super::super::super::super::test_support::TestErr;
                use crate::primitive::{LenBytes, StrRule};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn accepts_iff_field_satisfies_domain_predicate(len in 0_usize..=6_usize) {
                        type Seed = RefinedFieldSeed<String, StrRule<LenBytes<1, 4>>>;
                        let s = "a".repeat(len);
                        let res = Seed::default()
                            .deserialize(IntoDeserializer::<TestErr>::into_deserializer(s.as_str()));
                        prop_assert_eq!(res.is_ok(), (1..=4).contains(&len));
                        let labeled = Seed::with_label("code")
                            .deserialize(IntoDeserializer::<TestErr>::into_deserializer(s.as_str()));
                        prop_assert_eq!(labeled.is_ok(), (1..=4).contains(&len));
                        if len == 0 {
                            prop_assert!(!res.unwrap_err().0.contains("field `"));
                            prop_assert!(labeled.unwrap_err().0.contains("field `code`: "));
                        }
                    }
                }
            }
        }
    }

    mod deserialize_capped_string_with_label {
        use proptest::prelude::*;
        use serde::de::IntoDeserializer;

        use super::super::test_support::TestErr;
        use super::super::{FieldLabel, StrCap, deserialize_capped_string_with_label};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn labels_oversized_strings(len in 0usize..=6usize, cap in 0usize..=4usize) {
                let s = "a".repeat(len);
                let borrowed = deserialize_capped_string_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer(s.as_str()),
                    StrCap::Bytes(cap),
                    FieldLabel::Single("txt"),
                );
                prop_assert_eq!(borrowed.is_ok(), len <= cap);
                if let Err(err) = borrowed {
                    prop_assert!(err.0.contains("field `txt`: "));
                }
                let owned = deserialize_capped_string_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer(s),
                    StrCap::Bytes(cap),
                    FieldLabel::Single("txt"),
                );
                prop_assert_eq!(owned.is_ok(), len <= cap);
                if let Err(err) = owned {
                    prop_assert!(err.0.contains("field `txt`: "));
                }
                let wrong_ty = deserialize_capped_string_with_label(
                    IntoDeserializer::<TestErr>::into_deserializer(len),
                    StrCap::Bytes(cap),
                    FieldLabel::Single("txt"),
                )
                .unwrap_err();
                prop_assert!(wrong_ty.0.contains("bounded UTF-8 string"));
            }
        }
    }

    mod deserialize_labeled_impls {
        use alloc::boxed::Box;
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        use proptest::prelude::*;
        use serde::de::value::{MapDeserializer, SeqDeserializer};
        use serde::de::{DeserializeSeed, IntoDeserializer};

        use super::super::test_support::TestErr;
        use super::super::{DeserializeLabeled, FieldLabel, LabeledRefinedFieldSeed, SpecDispatch};
        use crate::kernel::Refined;
        use crate::primitive::AtLeast;

        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        struct PlainWrap(u8);
        impl<'de> serde::Deserialize<'de> for PlainWrap {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                u8::deserialize(d).map(Self)
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn mixed_map_chains_preserve_outer_key_and_nested_value_labels(
                outer in any::<u8>(),
                mid in any::<u8>(),
                inner in any::<u8>(),
                val in any::<u8>(),
            ) {
                type Port = Refined<u8, AtLeast<128>>;
                type Leaf = BTreeMap<PlainWrap, Port>;
                type Wrapped = BTreeMap<String, BTreeMap<Port, Option<Box<Vec<Leaf>>>>>;
                type Deep = BTreeMap<u8, BTreeMap<Port, BTreeMap<PlainWrap, Leaf>>>;
                let root = FieldLabel::Single("cfg");
                let label = root.child("groups");
                let msg = |e: serde_json::Error| alloc::format!("{e}");
                let port = |n| Port::deserialize_labeled(serde_json::json!(n), label);

                // Wrapped map chain (`ViaValues` + `Option`/`Box`/`Vec` + `Plain` key).
                let wrapped_json = serde_json::json!({
                    "k": { (alloc::format!("{outer}")): [{ (alloc::format!("{inner}")): val }] }
                });
                let wrapped_actual =
                    SpecDispatch::<Wrapped>::new()[()](label).deserialize(wrapped_json);
                let wrapped_expected = port(outer).and_then(|ok_outer| {
                    let leaf = Leaf::from([(PlainWrap(inner), port(val)?)]);
                    let inner_map = BTreeMap::from([(ok_outer, Some(Box::new(alloc::vec![leaf])))]);
                    Ok(Wrapped::from([(String::from("k"), inner_map)]))
                });
                prop_assert_eq!(
                    wrapped_actual.map_err(msg),
                    wrapped_expected.map_err(msg)
                );

                // Deep chain (`ViaKeys` + `ViaPlainKeys`): outer constrained key fails before inner value.
                let deep_json = serde_json::json!({
                    "1": { (alloc::format!("{outer}")): { (alloc::format!("{mid}")): { (alloc::format!("{inner}")): val } } }
                });
                let deep_actual =
                    SpecDispatch::<Deep>::new()[()](label).deserialize(deep_json);
                let deep_expected = port(outer).and_then(|ok_outer| {
                    let leaf = Leaf::from([(PlainWrap(inner), port(val)?)]);
                    let mid_map = BTreeMap::from([(PlainWrap(mid), leaf)]);
                    let outer_map = BTreeMap::from([(ok_outer, mid_map)]);
                    Ok(Deep::from([(1u8, outer_map)]))
                });
                prop_assert_eq!(deep_actual.map_err(msg), deep_expected.map_err(msg));

                // `Box<str>` key matches `String` key labeling.
                let box_in = || MapDeserializer::<_, TestErr>::new([("k", val)].into_iter());
                let box_actual = SpecDispatch::<Box<BTreeMap<Box<str>, Port>>>::new()[()](label)
                    .deserialize(box_in());
                let box_expected = BTreeMap::<String, Port>::deserialize_labeled(box_in(), label);
                prop_assert_eq!(
                    box_actual.map(|m| m["k"]),
                    box_expected.map(|m| m["k"])
                );
            }

            #[test]
            fn mixed_map_chains_preserve_wrapped_constrained_key_labels(
                outer in any::<u8>(),
                inner in any::<u8>(),
                val in any::<u8>(),
            ) {
                type Port = Refined<u8, AtLeast<128>>;
                type Leaf = BTreeMap<Port, PlainWrap>;
                type Wrapped = BTreeMap<Port, Option<Box<Vec<Leaf>>>>;
                let label = FieldLabel::Single("cfg").child("groups");
                let msg = |e: serde_json::Error| alloc::format!("{e}");
                let port = |n| Port::deserialize_labeled(serde_json::json!(n), label);
                let json = serde_json::json!({
                    (alloc::format!("{outer}")): [{ (alloc::format!("{inner}")): val }]
                });

                let actual = SpecDispatch::<Wrapped>::new()[()](label).deserialize(json);

                let expected = port(outer).and_then(|ok_outer| {
                    let leaf = Leaf::from([(port(inner)?, PlainWrap(val))]);
                    Ok(Wrapped::from([(ok_outer, Some(Box::new(alloc::vec![leaf])))]))
                });
                prop_assert_eq!(actual.map_err(msg), expected.map_err(msg));
            }

            #[test]
            fn constrained_keys_below_two_custom_keys_preserve_labels(
                outer in any::<u8>(),
                mid in any::<u8>(),
                inner in any::<u8>(),
                val in any::<u8>(),
            ) {
                type Port = Refined<u8, AtLeast<128>>;
                type Leaf = BTreeMap<Port, PlainWrap>;
                type Groups = BTreeMap<Port, BTreeMap<PlainWrap, Leaf>>;
                let label = FieldLabel::Single("cfg").child("groups");
                let msg = |e: serde_json::Error| alloc::format!("{e}");
                let port = |n| Port::deserialize_labeled(serde_json::json!(n), label);
                let json = serde_json::json!({
                    (alloc::format!("{outer}")): {
                        (alloc::format!("{mid}")): { (alloc::format!("{inner}")): val }
                    }
                });

                let actual = SpecDispatch::<Groups>::new()[()](label).deserialize(json);

                let expected = port(outer).and_then(|ok_outer| {
                    let leaf = Leaf::from([(port(inner)?, PlainWrap(val))]);
                    let mid_map = BTreeMap::from([(PlainWrap(mid), leaf)]);
                    Ok(Groups::from([(ok_outer, mid_map)]))
                });
                prop_assert_eq!(actual.map_err(msg), expected.map_err(msg));
            }

            #[test]
            fn boxed_str_keys_match_string_keys(key in any::<String>(), val in any::<u8>()) {
                type Port = Refined<u8, AtLeast<128>>;
                let label = FieldLabel::Single("ports");
                let input = || MapDeserializer::<_, TestErr>::new([(key.as_str(), val)].into_iter());

                let actual = SpecDispatch::<Box<BTreeMap<Box<str>, Port>>>::new()[()](label)
                    .deserialize(input());

                let expected = BTreeMap::<String, Port>::deserialize_labeled(input(), label);
                prop_assert_eq!(actual.map(|m| m[key.as_str()]), expected.map(|m| m[&key]));
            }

            #[test]
            fn labeled_containers_and_dispatch_preserve_label_on_failure(v in 0u8..=2u8) {
                type Pos = Refined<u8, AtLeast<1>>;
                let root = FieldLabel::Single("outer");
                let child = root.child("inner");
                let res = Pos::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(v),
                    child,
                );
                match res {
                    Ok(p) => prop_assert!(v >= 1 && *p.as_inner() == v),
                    Err(err) => {
                        prop_assert_eq!(v, 0);
                        prop_assert!(err.0.contains("field `outer`: field `inner`: "));
                    }
                }
                let opt_json = alloc::format!("{v}");
                let o_res = Option::<Pos>::deserialize_labeled(
                    &mut serde_json::Deserializer::from_str(&opt_json),
                    root,
                );
                prop_assert_eq!(o_res.is_ok(), v >= 1);
                let b_res = Box::<Pos>::deserialize_labeled(
                    IntoDeserializer::<TestErr>::into_deserializer(v),
                    root,
                );
                prop_assert_eq!(b_res.is_ok(), v >= 1);
                let v_res = Vec::<Pos>::deserialize_labeled(
                    SeqDeserializer::<_, TestErr>::new([v].into_iter()),
                    root,
                );
                prop_assert_eq!(v_res.is_ok(), v >= 1);
                let m_res = BTreeMap::<String, Pos>::deserialize_labeled(
                    MapDeserializer::<_, TestErr>::new([("k", v)].into_iter()),
                    root,
                );
                prop_assert_eq!(m_res.is_ok(), v >= 1);
                let d_pos = SpecDispatch::<Pos>::new();
                prop_assert_eq!(
                    d_pos[()](root)
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(v))
                        .is_ok(),
                    v >= 1
                );
                let d_u8 = SpecDispatch::<u8>::new();
                prop_assert_eq!(
                    d_u8[()](root)
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(v))
                        .unwrap(),
                    v
                );
                let d_plain = SpecDispatch::<PlainWrap>::new();
                prop_assert_eq!(
                    d_plain[()](root)
                        .deserialize(IntoDeserializer::<TestErr>::into_deserializer(v))
                        .unwrap(),
                    PlainWrap(v)
                );
                let seed = LabeledRefinedFieldSeed::<u8, AtLeast<1>>::with_field_label(child);
                prop_assert_eq!(
                    seed.deserialize(IntoDeserializer::<TestErr>::into_deserializer(v)).is_ok(),
                    v >= 1
                );
            }
        }
    }

    mod spec_dispatch {
        mod of_field {
            use alloc::collections::BTreeMap;
            use alloc::string::String;
            use alloc::vec::Vec;
            use core::num::Wrapping;

            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};
            use serde_json::json;

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::AtLeast;

            type Port = Refined<u8, AtLeast<1>>;

            #[test]
            fn dispatches_every_part_using_its_own_type_rule() {
                let config = Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                let label = FieldLabel::Single("ports");

                TestRunner::new(config)
                    .run(&(0_u8..=2), |raw| {
                        let error = (raw == 0).then(|| {
                            String::from("field `ports`: value 0 is below the allowed minimum")
                        });
                        let whole = SpecDispatch::of_field(own::<Port>());
                        let item = SpecDispatch::of_field(own::<Vec<Port>>()).elem();
                        let key = SpecDispatch::of_field(own::<BTreeMap<Port, u8>>()).key();
                        let value = SpecDispatch::of_field(own::<BTreeMap<u8, Port>>()).value();
                        let first = SpecDispatch::of_field(own::<(Port, u8)>()).tuple_elem::<0>();
                        for part in [whole, item, key, value, first] {
                            let read = read_json(part[()](label), json!(raw));
                            prop_assert_eq!(read.err(), error.clone());
                        }

                        let map = SpecDispatch::of_field(own::<BTreeMap<Wrapping<u8>, Port>>());
                        let read = read_json(map[()](label), json!({ "1": raw }));
                        prop_assert_eq!(read.err(), error.clone());

                        let plain = SpecDispatch::of_field(own::<Wrapping<u8>>());
                        let read = read_json(plain[()](label), json!(raw));
                        prop_assert_eq!(read, Ok(Wrapping(raw)));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod refined_seq_seed {
        mod new {
            use alloc::vec::Vec;

            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};
            use serde_json::json;

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, RefinedSeqSeed, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::{AtLeast, LenItems};

            #[test]
            fn accepts_exactly_sequences_satisfying_all_bounds() {
                let config = Config {
                    cases: 128,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                let label = FieldLabel::Single("ports");

                TestRunner::new(config)
                    .run(&proptest::collection::vec(0_u8..=9, 0..=4), |raw| {
                        let item = SpecDispatch::of_field(own::<Refined<u8, AtLeast<1>>>());
                        let seed = RefinedSeqSeed::<LenItems<1, 3>, _>::new(label, item[()](label));
                        let valid = (1..=3).contains(&raw.len()) && !raw.contains(&0);

                        let read = read_json(seed, json!(raw));

                        let labeled =
                            read.as_ref().is_err_and(|err| err.starts_with("field `ports`: "));
                        prop_assert_eq!(labeled, !valid);
                        let read = read.ok().map(|ports| {
                            ports.into_iter().map(Refined::into_inner).collect::<Vec<u8>>()
                        });
                        prop_assert_eq!(read, valid.then_some(raw));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod refined_map_seed {
        mod new {
            use alloc::collections::BTreeMap;

            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            use super::super::super::test_support::{own, read_json};
            use super::super::super::{FieldLabel, RefinedMapSeed, SpecDispatch};
            use crate::kernel::Refined;
            use crate::primitive::{AtLeast, LenEntries};

            #[test]
            fn accepts_exactly_maps_satisfying_all_bounds() {
                let config = Config {
                    cases: 128,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                let label = FieldLabel::Single("ports");
                let entries = proptest::collection::vec((0_u8..=9, 0_u8..=9), 0..=4);

                TestRunner::new(config)
                    .run(&entries, |entries| {
                        let raw: BTreeMap<u8, u8> = entries.into_iter().collect();
                        let part = SpecDispatch::of_field(own::<Refined<u8, AtLeast<1>>>());
                        let part = part[()](label);
                        let seed = RefinedMapSeed::<LenEntries<1, 3>, _, _>::new(label, part, part);
                        let valid = (1..=3).contains(&raw.len())
                            && raw.iter().all(|(key, value)| *key > 0 && *value > 0);

                        let read = read_json(seed, serde_json::to_value(&raw).unwrap());

                        let labeled =
                            read.as_ref().is_err_and(|err| err.starts_with("field `ports`: "));
                        prop_assert_eq!(labeled, !valid);
                        let read = read.ok().map(|ports| {
                            ports
                                .into_iter()
                                .map(|(key, value)| (key.into_inner(), value.into_inner()))
                                .collect::<BTreeMap<u8, u8>>()
                        });
                        prop_assert_eq!(read, valid.then_some(raw));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod total_map {
        use alloc::format;
        use alloc::string::{String, ToString};

        use proptest::prelude::*;

        use super::super::{DeserializeLabeled, FieldLabel, NonNullWire, WireInjective};
        use crate::kernel::{Refined, Value};
        use crate::primitive::{AtLeast, ClosedSet, TotalMap};

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Tier {
            Economy,
            Business,
        }

        impl crate::kernel::ValueSeal for Tier {}
        impl Value for Tier {}

        impl ClosedSet for Tier {
            const COUNT: usize = 2;

            fn index(self) -> usize {
                match self {
                    Self::Economy => 0,
                    Self::Business => 1,
                }
            }

            fn as_str(self) -> &'static str {
                match self {
                    Self::Economy => "economy",
                    Self::Business => "business",
                }
            }

            fn members() -> &'static [Self] {
                &[Self::Economy, Self::Business]
            }
        }

        #[test]
        fn serializes_deserializes_and_enforces_strict_total_map_contract() {
            fn assert_wire<T: WireInjective + NonNullWire>() {}
            assert_wire::<TotalMap<Tier, u32>>();

            let map = TotalMap::try_new([(Tier::Business, 400_u32), (Tier::Economy, 100)]).unwrap();
            let json = serde_json::to_string(&map).unwrap();
            assert_eq!(json, r#"{"economy":100,"business":400}"#);
            let round: TotalMap<Tier, u32> = serde_json::from_str(&json).unwrap();
            assert_eq!(round, map);

            // Reverse key order also decodes cleanly.
            let rev: TotalMap<Tier, u32> =
                serde_json::from_str(r#"{"business":400,"economy":100}"#).unwrap();
            assert_eq!(rev, map);

            // Non-map wire type triggers `expecting`.
            let non_map = serde_json::from_str::<TotalMap<Tier, u32>>("42").unwrap_err();
            assert!(
                non_map.to_string().contains("a map containing every closed-set key exactly once")
            );

            // Missing, duplicate, excess, unknown, oversized key, and bad value errors.
            let missing =
                serde_json::from_str::<TotalMap<Tier, u32>>(r#"{"economy":1}"#).unwrap_err();
            assert!(missing.to_string().contains("missing field `business`"));

            let dup = serde_json::from_str::<TotalMap<Tier, u32>>(r#"{"economy":1,"economy":2}"#)
                .unwrap_err();
            assert!(dup.to_string().contains("duplicate field `economy`"));

            let late_unknown = serde_json::from_str::<TotalMap<Tier, u32>>(
                r#"{"economy":1,"business":2,"extra":3}"#,
            )
            .unwrap_err();
            assert!(late_unknown.to_string().contains("unrecognized closed-set wire value"));

            let late_dup = serde_json::from_str::<TotalMap<Tier, u32>>(
                r#"{"economy":1,"business":2,"economy":"bad"}"#,
            )
            .unwrap_err();
            assert!(late_dup.to_string().contains("duplicate field `economy`"));

            let unknown =
                serde_json::from_str::<TotalMap<Tier, u32>>(r#"{"first":1,"business":2}"#)
                    .unwrap_err();
            assert!(unknown.to_string().contains("unrecognized closed-set wire value"));

            let long_key = format!(r#"{{"{}":1}}"#, "k".repeat(80));
            let oversized = serde_json::from_str::<TotalMap<Tier, u32>>(&long_key).unwrap_err();
            assert!(oversized.to_string().starts_with(&format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "k".repeat(crate::primitive::CLOSED_SET_ERROR_MAX_CHARS)
            )));

            let bad_val =
                serde_json::from_str::<TotalMap<Tier, u32>>(r#"{"economy":"bad","business":2}"#)
                    .unwrap_err();
            assert!(bad_val.to_string().contains("invalid type"));

            // Labeled deserialization preserves FieldLabel across domain value and map errors.
            let mut de = serde_json::Deserializer::from_str(r#"{"economy":0,"business":5}"#);
            let err = TotalMap::<Tier, Refined<u32, AtLeast<1>>>::deserialize_labeled(
                &mut de,
                FieldLabel::Single("fares"),
            )
            .unwrap_err();
            assert!(err.to_string().starts_with("field `fares`: "));

            let mut de_ok = serde_json::Deserializer::from_str(r#"{"economy":1,"business":5}"#);
            let ok = TotalMap::<Tier, Refined<u32, AtLeast<1>>>::deserialize_labeled(
                &mut de_ok,
                FieldLabel::Single("fares"),
            )
            .unwrap();
            assert_eq!(*ok[Tier::Economy].as_inner(), 1);
            assert_eq!(*ok[Tier::Business].as_inner(), 5);
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn round_trips_total_map_for_arbitrary_values(e in any::<u32>(), b in any::<u32>()) {
                let map = TotalMap::try_new([(Tier::Economy, e), (Tier::Business, b)]).unwrap();
                let json = serde_json::to_string(&map).unwrap();
                let decoded: TotalMap<Tier, u32> = serde_json::from_str(&json).unwrap();
                prop_assert_eq!(&decoded, &map);

                let swapped: String = format!(r#"{{"business":{b},"economy":{e}}}"#);
                let decoded_swapped: TotalMap<Tier, u32> = serde_json::from_str(&swapped).unwrap();
                prop_assert_eq!(&decoded_swapped, &map);
            }
        }
    }
}
