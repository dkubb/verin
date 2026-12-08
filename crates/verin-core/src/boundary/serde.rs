//! `DoS`-capped `serde` integration for [`Refined`] and `#[verin::model]`.
//!
//! Every [`DeserializeRule`] implementation **must** declare an explicit
//! `const CAP_POLICY: CapPolicy` with no default value. String rules reject
//! oversized payloads before heap allocation, and sequence/map rules abort
//! streaming at `MAX + 1` items/entries (including duplicate map keys) without
//! decoding tail input.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Formatter};
use core::marker::PhantomData;
use core::time::Duration;

pub use ::serde;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor,
};
use serde::ser::{Serialize, Serializer};

use crate::boundary::float::{Finite, FloatCarrier, FloatInRange};
use crate::composition::{And, Or};
use crate::kernel::{Normalize, Predicate, Refined, Value};
use crate::primitive::{
    AtLeast, AtMost, CharPredicate, Distinct, DistinctBy, DistinctChecker, DurationAtLeast,
    DurationAtMost, DurationInRange, EachChar, IndexBelow, LenBytes, LenBytesEither, LenChars,
    LenEntries, LenItems, NonEmpty, NormalRelativePath, Numeric, StrRule, Within,
};

#[cfg(feature = "chrono-serde")]
use crate::boundary::date::{DateAtLeast, DateAtMost, DateInRange};
#[cfg(feature = "decimal-serde")]
use crate::boundary::decimal::{DecimalInRange, DecimalMaxScale};
#[cfg(feature = "regex")]
use crate::boundary::pattern::{MatchesRegex, RegexPattern};
#[cfg(feature = "unicode")]
use crate::boundary::unicode::IsNfc;
#[cfg(feature = "url-serde")]
use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl, parse_http_url};

/// Wire-ingress `DoS` cap policy declared by every [`DeserializeRule`].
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

impl CapPolicy {
    /// Combine two policies under logical conjunction (`And`), keeping the
    /// tighter bound.
    #[must_use]
    pub const fn tightest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Uncapped, p) | (p, Self::Uncapped) => p,
            (Self::StrBytes(a), Self::StrBytes(b)) => Self::StrBytes(if a <= b { a } else { b }),
            (Self::StrChars(a), Self::StrChars(b)) => Self::StrChars(if a <= b { a } else { b }),
            (Self::StrBytes(b), Self::StrChars(c)) | (Self::StrChars(c), Self::StrBytes(b)) => {
                if b <= c.saturating_mul(4) { Self::StrBytes(b) } else { Self::StrChars(c) }
            }
            (Self::SeqItems(a), Self::SeqItems(b)) => Self::SeqItems(if a <= b { a } else { b }),
            (Self::MapEntries(a), Self::MapEntries(b)) => {
                Self::MapEntries(if a <= b { a } else { b })
            }
            (a, _) => a,
        }
    }

    /// Combine two policies under logical disjunction (`Or`), keeping the wider
    /// bound so valid inputs matching either branch are never spuriously cut off.
    #[must_use]
    pub const fn widest(self, other: Self) -> Self {
        match (self, other) {
            (Self::StrBytes(a), Self::StrBytes(b)) => Self::StrBytes(if a >= b { a } else { b }),
            (Self::StrChars(a), Self::StrChars(b)) => Self::StrChars(if a >= b { a } else { b }),
            (Self::StrBytes(b), Self::StrChars(c)) | (Self::StrChars(c), Self::StrBytes(b)) => {
                if b >= c.saturating_mul(4) { Self::StrBytes(b) } else { Self::StrChars(c) }
            }
            (Self::SeqItems(a), Self::SeqItems(b)) => Self::SeqItems(if a >= b { a } else { b }),
            (Self::MapEntries(a), Self::MapEntries(b)) => {
                Self::MapEntries(if a >= b { a } else { b })
            }
            _ => Self::Uncapped,
        }
    }

    /// Expand a string cap with bounded headroom for ingress normalizers
    /// (such as `trim`), preventing whitespace bombs while allowing reasonable
    /// leading/trailing padding.
    #[must_use]
    pub const fn with_normalization_slack(self) -> Self {
        match self {
            Self::StrBytes(n) => Self::StrBytes(n.saturating_add(64)),
            Self::StrChars(n) => Self::StrChars(n.saturating_add(64)),
            other => other,
        }
    }
}

fn check_str_cap(policy: CapPolicy, s: &str) -> Result<(), &'static str> {
    match policy {
        CapPolicy::StrBytes(max) if s.len() > max => Err("string byte length exceeds ingress cap"),
        CapPolicy::StrChars(max) if s.len() > max.saturating_mul(4) || s.chars().count() > max => {
            Err("string character count exceeds ingress cap")
        }
        _ => Ok(()),
    }
}

/// Deserialize a raw string enforcing `policy` (`StrBytes` or `StrChars`)
/// **before** heap-allocating borrowed slices.
///
/// # Errors
///
/// Returns a `serde` error if the wire value is not a string or exceeds the
/// configured byte/char cap.
pub fn deserialize_capped_string<'de, D>(
    deserializer: D,
    policy: CapPolicy,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct CappedStringVisitor(CapPolicy);

    impl CappedStringVisitor {
        fn check_len<E: de::Error>(&self, s: &str) -> Result<(), E> {
            check_str_cap(self.0, s).map_err(E::custom)
        }
    }

    impl Visitor<'_> for CappedStringVisitor {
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
    }

    deserializer.deserialize_string(CappedStringVisitor(policy))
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
    struct CappedVecVisitor<T> {
        max: usize,
        _marker: PhantomData<T>,
    }

    impl<'de, T: Deserialize<'de>> Visitor<'de> for CappedVecVisitor<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let cap = seq.size_hint().unwrap_or(0).min(self.max).min(64);
            let mut out = Vec::with_capacity(cap);
            while out.len() < self.max {
                match seq.next_element::<T>()? {
                    Some(item) => out.push(item),
                    None => return Ok(out),
                }
            }
            if seq.next_element::<IgnoredAny>()?.is_some() {
                return Err(de::Error::custom("sequence item count exceeds ingress cap"));
            }
            Ok(out)
        }
    }

    deserializer.deserialize_seq(CappedVecVisitor { max, _marker: PhantomData })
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
    struct CappedMapVisitor<K, V> {
        max: usize,
        _marker: PhantomData<(K, V)>,
    }

    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> Visitor<'de> for CappedMapVisitor<K, V> {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded map with unique keys")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            let mut seen = 0usize;
            while seen < self.max {
                match map.next_entry::<K, V>()? {
                    Some((k, v)) => {
                        if out.insert(k, v).is_some() {
                            return Err(de::Error::custom("duplicate map key"));
                        }
                        seen += 1;
                    }
                    None => return Ok(out),
                }
            }
            if map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {
                return Err(de::Error::custom("map entry count exceeds ingress cap"));
            }
            Ok(out)
        }
    }

    deserializer.deserialize_map(CappedMapVisitor { max, _marker: PhantomData })
}

/// Explicit `DoS`-capped deserialization rule for a carried predicate.
///
/// `CAP_POLICY` has **no default**: every rule author must make an explicit
/// boundedness decision.
pub trait DeserializeRule<'de, T: Value>: Predicate<T> {
    /// Wire-ingress `DoS` cap enforced prior to/during deserialization.
    const CAP_POLICY: CapPolicy;

    /// Deserialize the raw carrier `T` while enforcing [`Self::CAP_POLICY`].
    ///
    /// # Errors
    ///
    /// Returns a `serde` error if wire decoding fails or violates the cap.
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error>;
}

/// Explicit `DoS`-capped policy declaration for borrowed string predicates
/// (`Predicate<str>`).
pub trait StrCapPolicy: Predicate<str> {
    /// Wire-ingress cap enforced when deserializing owned `String` values.
    const CAP_POLICY: CapPolicy;
}

impl<const MIN: usize, const MAX: usize> StrCapPolicy for LenBytes<MIN, MAX> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(MAX);
}

impl<const A: usize, const B: usize> StrCapPolicy for LenBytesEither<A, B> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(if A >= B { A } else { B });
}

impl<const MIN: usize, const MAX: usize> StrCapPolicy for LenChars<MIN, MAX> {
    const CAP_POLICY: CapPolicy = CapPolicy::StrChars(MAX);
}

impl StrCapPolicy for NonEmpty {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;
}

impl<C: CharPredicate> StrCapPolicy for EachChar<C> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;
}

impl StrCapPolicy for NormalRelativePath {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;
}

#[cfg(feature = "regex")]
impl<P: RegexPattern> StrCapPolicy for MatchesRegex<P> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;
}

#[cfg(feature = "unicode")]
impl StrCapPolicy for IsNfc {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;
}

impl<L: StrCapPolicy, R: StrCapPolicy> StrCapPolicy for And<L, R> {
    const CAP_POLICY: CapPolicy = L::CAP_POLICY.tightest(R::CAP_POLICY);
}

impl<L: StrCapPolicy, R: StrCapPolicy> StrCapPolicy for Or<L, R> {
    const CAP_POLICY: CapPolicy = L::CAP_POLICY.widest(R::CAP_POLICY);
}

impl<'de, P: StrCapPolicy> DeserializeRule<'de, String> for StrRule<P> {
    const CAP_POLICY: CapPolicy = P::CAP_POLICY;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        deserialize_capped_string(deserializer, Self::CAP_POLICY)
    }
}

/// Deserialize a normalized `Refined<String, StrRule<P>>` applying bounded
/// pre-allocation capping (with normalization slack) before running `N` and `P`.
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

impl<'de, const MIN_NANOS: u128, const MAX_NANOS: u128> DeserializeRule<'de, Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Duration::deserialize(deserializer)
    }
}

impl<'de, const MIN_NANOS: u128> DeserializeRule<'de, Duration> for DurationAtLeast<MIN_NANOS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Duration::deserialize(deserializer)
    }
}

impl<'de, const MAX_NANOS: u128> DeserializeRule<'de, Duration> for DurationAtMost<MAX_NANOS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Duration::deserialize(deserializer)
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

#[cfg(feature = "chrono-serde")]
impl<'de, const MIN_DAYS: i32, const MAX_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate>
    for DateInRange<MIN_DAYS, MAX_DAYS>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        chrono::NaiveDate::deserialize(deserializer)
    }
}

#[cfg(feature = "chrono-serde")]
impl<'de, const MIN_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate> for DateAtLeast<MIN_DAYS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        chrono::NaiveDate::deserialize(deserializer)
    }
}

#[cfg(feature = "chrono-serde")]
impl<'de, const MAX_DAYS: i32> DeserializeRule<'de, chrono::NaiveDate> for DateAtMost<MAX_DAYS> {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::NaiveDate, D::Error> {
        chrono::NaiveDate::deserialize(deserializer)
    }
}

#[cfg(feature = "decimal-serde")]
impl<'de, const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    DeserializeRule<'de, rust_decimal::Decimal>
    for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        <rust_decimal::Decimal as Deserialize>::deserialize(deserializer)
    }
}

#[cfg(feature = "decimal-serde")]
impl<'de, const MAX_SCALE: u32> DeserializeRule<'de, rust_decimal::Decimal>
    for DecimalMaxScale<MAX_SCALE>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<rust_decimal::Decimal, D::Error> {
        <rust_decimal::Decimal as Deserialize>::deserialize(deserializer)
    }
}

#[cfg(feature = "url-serde")]
impl<'de> DeserializeRule<'de, url::Url> for HttpUrl {
    const CAP_POLICY: CapPolicy = CapPolicy::StrBytes(HTTP_URL_MAX_LEN);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<url::Url, D::Error> {
        let raw = deserialize_capped_string(deserializer, Self::CAP_POLICY)?;
        parse_http_url(&raw).map(Refined::into_inner).map_err(de::Error::custom)
    }
}

impl<'de, T: Value + Deserialize<'de>, const MIN: usize, const MAX: usize>
    DeserializeRule<'de, Vec<T>> for LenItems<MIN, MAX>
{
    const CAP_POLICY: CapPolicy = CapPolicy::SeqItems(MAX);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        deserialize_capped_vec(deserializer, MAX)
    }
}

impl<'de, T: Value + Ord + Deserialize<'de>> DeserializeRule<'de, Vec<T>> for Distinct {
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        Vec::<T>::deserialize(deserializer)
    }
}

impl<'de, T: Value + Deserialize<'de>, C: DistinctChecker<T>> DeserializeRule<'de, Vec<T>>
    for DistinctBy<C>
{
    const CAP_POLICY: CapPolicy = CapPolicy::Uncapped;

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
        Vec::<T>::deserialize(deserializer)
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
}

#[inline]
fn choose_rule_fn<F>(use_left: bool, left: F, right: F) -> F {
    if use_left { left } else { right }
}

impl<'de, T, L, R> DeserializeRule<'de, T> for And<L, R>
where
    T: Value,
    L: DeserializeRule<'de, T>,
    R: DeserializeRule<'de, T>,
{
    const CAP_POLICY: CapPolicy = L::CAP_POLICY.tightest(R::CAP_POLICY);

    #[inline]
    fn deserialize_raw<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        let decode: fn(D) -> Result<T, D::Error> = choose_rule_fn(
            L::CAP_POLICY.tightest(R::CAP_POLICY) == L::CAP_POLICY,
            L::deserialize_raw,
            R::deserialize_raw,
        );
        decode(deserializer)
    }
}

impl<T: Value + Serialize, P> Serialize for Refined<T, P> {
    #[inline]
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_inner().serialize(serializer)
    }
}

impl<'de, T, P> Deserialize<'de> for Refined<T, P>
where
    T: Value,
    P: DeserializeRule<'de, T>,
    P::Error: fmt::Debug,
{
    #[inline]
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = P::deserialize_raw(deserializer)?;
        Self::try_new(raw).map_err(|err| de::Error::custom(format_args!("{err:?}")))
    }
}

/// [`DeserializeSeed`] helper used by `#[verin::model]` to stream-deserialize
/// a constrained field directly through its [`DeserializeRule`] cap.
pub struct RefinedFieldSeed<T, P>(PhantomData<fn() -> (T, P)>);

impl<T, P> Default for RefinedFieldSeed<T, P> {
    #[inline]
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<'de, T, P> DeserializeSeed<'de> for RefinedFieldSeed<T, P>
where
    T: Value,
    P: DeserializeRule<'de, T>,
    P::Error: fmt::Debug,
{
    type Value = T;

    #[inline]
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        Refined::<T, P>::deserialize(deserializer).map(Refined::into_inner)
    }
}
