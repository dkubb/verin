//! Audited `const fn` constructors inside `crate::kernel`.
//!
//! Because `Refined::from_proven` is `pub(in crate::kernel)`, these tiny
//! `const fn` constructors keep every const-checked construction strictly
//! inside the kernel boundary without exposing `from_proven` to Layer 1–4 or
//! proc-macros.

#[cfg(all(feature = "verus", verus_keep_ghost))]
use alloc::collections::BTreeMap;
use alloc::string::String;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use alloc::vec::Vec;
use core::marker::PhantomData;
use core::time::Duration;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::laws_eq::obeys_concrete_eq;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::string::StringSliceAdditionalSpecFns;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::utf8::encode_utf8;

use super::carrier::Refined;
use super::traits::force_gate;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use super::value::Value;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::composition::{And, Either};
use crate::primitive::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, DurationAboveMax,
    DurationAtLeast, DurationAtMost, DurationBelowMin, DurationBoundGate, DurationInRange,
    DurationRangeError, DurationRangeGate, IndexBelow, IndexGate, IndexOutOfRange, LenChars,
    RangeError, StrRule, Within, WithinGate,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::primitive::{
    Distinct, DuplicateError, LenEntries, LenError, LenGate, LenItems, NonEmptyGate,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::verus_proofs::{VerusStrImpliesPost, VerusStrPred, spec_distinct};

/// Const-time carrier conversion bridge used by `#[verin::domain]` `const_new`
/// so aliased `NonZero*` carriers and shadowed integer type names convert from
/// primitive const parameters without `E0741` or wrong-carrier mismatches.
#[doc(hidden)]
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct ConstCtor<T>(PhantomData<fn() -> T>);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl ConstCtor<i128> {
    /// Convert an `i128` constant directly into `i128`.
    #[inline]
    #[must_use]
    pub const fn try_from_i128(raw: i128) -> Option<i128> {
        Some(raw)
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl ConstCtor<core::num::NonZeroI128> {
    /// Convert a non-zero `i128` constant into `NonZeroI128`.
    #[inline]
    #[must_use]
    pub const fn try_from_i128(raw: i128) -> Option<core::num::NonZeroI128> {
        core::num::NonZeroI128::new(raw)
    }
}

macro_rules! impl_const_ctor_int {
    ($($ty:ty),* $(,)?) => {
        $(
            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl ConstCtor<$ty> {
                /// Convert an `i128` constant into `$ty` if in range.
                #[inline]
                #[must_use]
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_lossless
                )]
                pub const fn try_from_i128(raw: i128) -> Option<$ty> {
                    if raw >= (<$ty>::MIN as i128) && raw <= (<$ty>::MAX as i128) {
                        Some(raw as $ty)
                    } else {
                        None
                    }
                }
            }
        )*
    };
}

macro_rules! impl_const_ctor_nonzero {
    ($($nz:ty => $prim:ty),* $(,)?) => {
        $(
            #[cfg(all(feature = "verus", verus_keep_ghost))]
            verified_ctor!($prim, $prim, true, raw, Some(raw as $prim));
            #[cfg(all(feature = "verus", verus_keep_ghost))]
            verified_ctor!($nz, $prim, false, raw, <$nz>::new(raw as $prim));

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl ConstCtor<$nz> {
                /// Convert a non-zero in-range `i128` constant into `$nz`.
                #[inline]
                #[must_use]
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_lossless
                )]
                pub const fn try_from_i128(raw: i128) -> Option<$nz> {
                    if raw >= (<$prim>::MIN as i128) && raw <= (<$prim>::MAX as i128) {
                        <$nz>::new(raw as $prim)
                    } else {
                        None
                    }
                }
            }
        )*
    };
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
verus! {
    /// Verified counterpart of the constant conversion bridge.
    #[doc(hidden)]
    pub struct ConstCtor<T>(PhantomData<T>);
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
macro_rules! verified_ctor {
    ($ty:ty, $prim:ty, $zero:literal, $raw:ident, $convert:expr) => {
        verus! {
            impl ConstCtor<$ty> {
                /// Lower limit before narrowing the constant.
                pub const MIN: i128 = <$prim>::MIN as i128;

                /// Upper limit before narrowing the constant.
                pub const MAX: i128 = <$prim>::MAX as i128;

                /// Zero policy for the compile-time gate.
                pub const ALLOWS_ZERO: bool = $zero;

                /// Whether the carrier can represent this integer.
                pub open spec fn accepts(value: int) -> bool {
                    (<$prim>::MIN as int) <= value && value <= (<$prim>::MAX as int)
                        && ($zero || value != 0)
                }

                /// Convert a representable constant without changing its value.
                pub const fn try_from_i128($raw: i128) -> (out: Option<$ty>)
                    requires Self::accepts($raw as int),
                    ensures out matches Some(v) && (v@ as int) == ($raw as int),
                {
                    $convert
                }
            }
        }
    };
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
verified_ctor!(i128, i128, true, raw, Some(raw));
#[cfg(all(feature = "verus", verus_keep_ghost))]
verified_ctor!(core::num::NonZeroI128, i128, false, raw, core::num::NonZeroI128::new(raw));

impl_const_ctor_int!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
impl_const_ctor_nonzero!(
    core::num::NonZeroI8 => i8,
    core::num::NonZeroI16 => i16,
    core::num::NonZeroI32 => i32,
    core::num::NonZeroI64 => i64,
    core::num::NonZeroIsize => isize,
    core::num::NonZeroU8 => u8,
    core::num::NonZeroU16 => u16,
    core::num::NonZeroU32 => u32,
    core::num::NonZeroU64 => u64,
    core::num::NonZeroUsize => usize,
);

/// Construct a character-bounded `Refined<String, StrRule<LenChars<0, MAX>>>`
/// by retaining at most `MAX` Unicode scalar values from `raw`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
#[must_use]
pub(crate) fn refined_truncated_chars<const MAX: usize>(
    raw: &str,
) -> (Refined<String, StrRule<LenChars<0, MAX>>>, bool) {
    let (prefix, truncated) = if raw.len() <= MAX {
        (raw, false)
    } else if let Some((idx, _)) = raw.char_indices().nth(MAX) {
        (&raw[..idx], true)
    } else {
        (raw, false)
    };
    (Refined::from_proven(String::from(prefix)), truncated)
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Verus-verified character-bounded constructor retaining at most `MAX`
    /// Unicode scalar values from `raw` as an exact prefix alongside whether
    /// `raw` exceeded `MAX` scalar values.
    #[inline]
    #[must_use]
    pub(crate) fn refined_truncated_chars<const MAX: usize>(
        raw: &str,
    ) -> (out: (Refined<String, StrRule<LenChars<0, MAX>>>, bool))
        ensures
            out.0.spec_inner()@.len() <= MAX as nat,
            out.0.spec_inner()@.len() == if raw@.len() <= MAX as nat { raw@.len() } else { MAX as nat },
            out.0.spec_inner()@ =~= raw@.subrange(0, out.0.spec_inner()@.len() as int),
            <LenChars<0, MAX> as VerusStrPred>::spec_str_holds(out.0.spec_inner()@),
            out.1 == (raw@.len() > MAX as nat),
    {
        let mut out = String::new();
        let mut it = raw.chars();
        let mut count: usize = 0;
        loop
            invariant
                0 <= count <= MAX,
                count as int <= raw@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it)
                    == raw@.subrange(count as int, raw@.len() as int),
                out@.len() == count as int,
                forall|j: int| 0 <= j && j < count as int ==> (#[trigger] out@[j]) == raw@[j],
            ensures
                out@.len() == if raw@.len() <= MAX as nat { raw@.len() } else { MAX as nat },
                out@ =~= raw@.subrange(0, out@.len() as int),
                vstd::std_specs::iter::IteratorSpec::remaining(&it)
                    == raw@.subrange(out@.len() as int, raw@.len() as int),
            decreases MAX - count,
        {
            if count == MAX {
                proof {
                    assert(out@ =~= raw@.subrange(0, MAX as int));
                }
                break;
            }
            match it.next() {
                Some(ch) => {
                    proof {
                        assert(raw@.subrange(count as int, raw@.len() as int)[0] == raw@[count as int]);
                        assert(raw@.subrange(count as int, raw@.len() as int).skip(1)
                            =~= raw@.subrange(count as int + 1, raw@.len() as int));
                    }
                    out.push(ch);
                    count += 1;
                }
                None => {
                    proof {
                        assert(raw@.subrange(count as int, raw@.len() as int).len() == 0);
                        assert(out@ =~= raw@.subrange(0, raw@.len() as int));
                    }
                    break;
                }
            }
        }
        let truncated = it.next().is_some();
        (Refined::from_proven(out), truncated)
    }
}

impl<const MIN_NANOS: u128, const MAX_NANOS: u128>
    Refined<Duration, DurationInRange<MIN_NANOS, MAX_NANOS>>
{
    /// Const-compatible checked constructor for `DurationInRange`.
    ///
    /// # Errors
    ///
    /// Returns [`DurationRangeError::BelowMin`] or [`DurationRangeError::AboveMax`] when out of range.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, DurationRangeError> {
        force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
        let nanos = raw.as_nanos();
        if nanos < MIN_NANOS {
            Err(DurationRangeError::BelowMin { value: raw })
        } else if nanos > MAX_NANOS {
            Err(DurationRangeError::AboveMax { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

impl<const MIN_NANOS: u128> Refined<Duration, DurationAtLeast<MIN_NANOS>> {
    /// Const-compatible checked constructor for `DurationAtLeast`.
    ///
    /// # Errors
    ///
    /// Returns [`DurationBelowMin`] when `raw < MIN_NANOS`.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, DurationBelowMin> {
        force_gate::<DurationBoundGate<MIN_NANOS>>();
        if raw.as_nanos() < MIN_NANOS {
            Err(DurationBelowMin { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

impl<const MAX_NANOS: u128> Refined<Duration, DurationAtMost<MAX_NANOS>> {
    /// Const-compatible checked constructor for `DurationAtMost`.
    ///
    /// # Errors
    ///
    /// Returns [`DurationAboveMax`] when `raw > MAX_NANOS`.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, DurationAboveMax> {
        force_gate::<DurationBoundGate<MAX_NANOS>>();
        if raw.as_nanos() > MAX_NANOS {
            Err(DurationAboveMax { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<const N: usize> Refined<usize, IndexBelow<N>> {
    /// Const-compatible checked constructor for `IndexBelow<N>`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexOutOfRange`] when `raw >= N`.
    #[inline]
    pub const fn const_try_new(raw: usize) -> Result<Self, IndexOutOfRange> {
        force_gate::<IndexGate<N>>();
        if raw < N { Ok(Self::from_proven(raw)) } else { Err(IndexOutOfRange { value: raw }) }
    }

    /// Checked addition preserving the `0..N` bound without redundant upper check.
    #[inline]
    #[must_use]
    pub const fn checked_add(self, rhs: usize) -> Option<Self> {
        let cur = *self.as_inner();
        if rhs < N && cur < N - rhs { Some(Self::from_proven(cur + rhs)) } else { None }
    }

    /// Checked subtraction preserving the `0..N` bound without redundant upper check.
    #[inline]
    #[must_use]
    pub const fn checked_sub(self, rhs: usize) -> Option<Self> {
        match self.as_inner().checked_sub(rhs) {
            Some(diff) => Some(Self::from_proven(diff)),
            None => None,
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    impl<const N: usize> Refined<usize, IndexBelow<N>> {
        /// Verified checked constructor for `IndexBelow<N>`.
        #[inline]
        pub const fn const_try_new(raw: usize) -> (out: Result<Self, IndexOutOfRange>)
            ensures
                out matches Ok(v) ==> (v.spec_inner() == raw && (raw as int) < (N as int)),
                out matches Err(err) ==> (
                    err == IndexOutOfRange { value: raw }
                    && (raw as int) >= (N as int)
                ),
        {
            force_gate::<IndexGate<N>>();
            if raw < N {
                Ok(Self::from_proven(raw))
            } else {
                Err(IndexOutOfRange { value: raw })
            }
        }

        /// Verified checked addition preserving `0..N`.
        #[inline]
        #[must_use]
        pub const fn checked_add(self, rhs: usize) -> (out: Option<Self>)
            ensures
                out matches Some(v) ==> (
                    (v.spec_inner() as int) == (self.spec_inner() as int) + (rhs as int)
                    && (v.spec_inner() as int) < (N as int)
                ),
                out matches None ==> (self.spec_inner() as int) + (rhs as int) >= (N as int),
        {
            let cur = *self.as_inner();
            if rhs < N && cur < N - rhs {
                Some(Self::from_proven(cur + rhs))
            } else {
                None
            }
        }

        /// Verified checked subtraction preserving `0..N`.
        #[inline]
        #[must_use]
        pub const fn checked_sub(self, rhs: usize) -> (out: Option<Self>)
            requires
                (self.spec_inner() as int) < (N as int),
            ensures
                out matches Some(v) ==> (
                    (v.spec_inner() as int) == (self.spec_inner() as int) - (rhs as int)
                    && (v.spec_inner() as int) < (N as int)
                ),
                out matches None ==> (self.spec_inner() as int) < (rhs as int),
        {
            let cur = *self.as_inner();
            if cur >= rhs {
                Some(Self::from_proven(cur - rhs))
            } else {
                None
            }
        }
    }
}

macro_rules! impl_numeric_const_ctors {
    ($($ty:ty),* $(,)?) => {
        $(
            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                /// Const-compatible checked constructor for `Within<MIN, MAX>`.
                ///
                /// # Errors
                ///
                /// Returns [`RangeError::BelowMin`] or [`RangeError::AboveMax`] when out of range.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, RangeError<$ty>> {
                    force_gate::<WithinGate<$ty, MIN, MAX>>();
                    let v = raw as i128;
                    if v < MIN {
                        Err(RangeError::BelowMin { value: raw })
                    } else if v > MAX {
                        Err(RangeError::AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                    /// Verified checked constructor for `Within<MIN, MAX>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, RangeError<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw as int)
                                && (raw as int) <= (MAX as int)
                            ),
                            out matches Err(RangeError::BelowMin { value }) ==> (
                                value == raw && (raw as int) < (MIN as int)
                            ),
                            out matches Err(RangeError::AboveMax { value }) ==> (
                                value == raw && (raw as int) > (MAX as int)
                            ),
                    {
                        force_gate::<WithinGate<$ty, MIN, MAX>>();
                        let v = raw as i128;
                        if v < MIN {
                            Err(RangeError::BelowMin { value: raw })
                        } else if v > MAX {
                            Err(RangeError::AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                /// Const-compatible checked constructor for `AtLeast<MIN>`.
                ///
                /// # Errors
                ///
                /// Returns [`BelowMin`] when `raw < MIN`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, BelowMin<$ty>> {
                    force_gate::<AtLeastGate<$ty, MIN>>();
                    if (raw as i128) < MIN {
                        Err(BelowMin { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                    /// Verified checked constructor for `AtLeast<MIN>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, BelowMin<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw as int)
                            ),
                            out matches Err(err) ==> (
                                err == BelowMin { value: raw }
                                && (raw as int) < (MIN as int)
                            ),
                    {
                        force_gate::<AtLeastGate<$ty, MIN>>();
                        if (raw as i128) < MIN {
                            Err(BelowMin { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                /// Const-compatible checked constructor for `AtMost<MAX>`.
                ///
                /// # Errors
                ///
                /// Returns [`AboveMax`] when `raw > MAX`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, AboveMax<$ty>> {
                    force_gate::<AtMostGate<$ty, MAX>>();
                    if (raw as i128) > MAX {
                        Err(AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                    /// Verified checked constructor for `AtMost<MAX>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, AboveMax<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (raw as int) <= (MAX as int)
                            ),
                            out matches Err(err) ==> (
                                err == AboveMax { value: raw }
                                && (raw as int) > (MAX as int)
                            ),
                    {
                        force_gate::<AtMostGate<$ty, MAX>>();
                        if (raw as i128) > MAX {
                            Err(AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }
        )*
    };
}

impl_numeric_const_ctors!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

macro_rules! impl_nonzero_const_ctors {
    ($($ty:ty),* $(,)?) => {
        $(
            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                /// Const-compatible checked constructor for `Within<MIN, MAX>` on a `NonZero` carrier.
                ///
                /// # Errors
                ///
                /// Returns [`RangeError::BelowMin`] or [`RangeError::AboveMax`] when out of range.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, RangeError<$ty>> {
                    force_gate::<WithinGate<$ty, MIN, MAX>>();
                    let v = raw.get() as i128;
                    if v < MIN {
                        Err(RangeError::BelowMin { value: raw })
                    } else if v > MAX {
                        Err(RangeError::AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                    /// Verified checked constructor for `Within<MIN, MAX>` on a `NonZero` carrier.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, RangeError<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw@ as int)
                                && (raw@ as int) <= (MAX as int)
                            ),
                            out matches Err(RangeError::BelowMin { value }) ==> (
                                value == raw && (raw@ as int) < (MIN as int)
                            ),
                            out matches Err(RangeError::AboveMax { value }) ==> (
                                value == raw && (raw@ as int) > (MAX as int)
                            ),
                    {
                        force_gate::<WithinGate<$ty, MIN, MAX>>();
                        let v = raw.get() as i128;
                        if v < MIN {
                            Err(RangeError::BelowMin { value: raw })
                        } else if v > MAX {
                            Err(RangeError::AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                /// Const-compatible checked constructor for `AtLeast<MIN>` on a `NonZero` carrier.
                ///
                /// # Errors
                ///
                /// Returns [`BelowMin`] when `raw.get() < MIN`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, BelowMin<$ty>> {
                    force_gate::<AtLeastGate<$ty, MIN>>();
                    if (raw.get() as i128) < MIN {
                        Err(BelowMin { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                    /// Verified checked constructor for `AtLeast<MIN>` on a `NonZero` carrier.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, BelowMin<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw@ as int)
                            ),
                            out matches Err(err) ==> (
                                err == BelowMin { value: raw }
                                && (raw@ as int) < (MIN as int)
                            ),
                    {
                        force_gate::<AtLeastGate<$ty, MIN>>();
                        if (raw.get() as i128) < MIN {
                            Err(BelowMin { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                /// Const-compatible checked constructor for `AtMost<MAX>` on a `NonZero` carrier.
                ///
                /// # Errors
                ///
                /// Returns [`AboveMax`] when `raw.get() > MAX`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, AboveMax<$ty>> {
                    force_gate::<AtMostGate<$ty, MAX>>();
                    if (raw.get() as i128) > MAX {
                        Err(AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                    /// Verified checked constructor for `AtMost<MAX>` on a `NonZero` carrier.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub const fn const_try_new(raw: $ty) -> (out: Result<Self, AboveMax<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (raw@ as int) <= (MAX as int)
                            ),
                            out matches Err(err) ==> (
                                err == AboveMax { value: raw }
                                && (raw@ as int) > (MAX as int)
                            ),
                    {
                        force_gate::<AtMostGate<$ty, MAX>>();
                        if (raw.get() as i128) > MAX {
                            Err(AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }
        )*
    };
}

impl_nonzero_const_ctors!(
    core::num::NonZeroI8,
    core::num::NonZeroI16,
    core::num::NonZeroI32,
    core::num::NonZeroI64,
    core::num::NonZeroI128,
    core::num::NonZeroIsize,
    core::num::NonZeroU8,
    core::num::NonZeroU16,
    core::num::NonZeroU32,
    core::num::NonZeroU64,
    core::num::NonZeroUsize,
);

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Verified O(n^2) pairwise distinctness checker for `Vec<T>` under Verus.
    fn verus_check_distinct<T: PartialEq>(items: &[T]) -> (out: Result<(), DuplicateError>)
        requires
            obeys_concrete_eq::<T>(),
        ensures
            out.is_ok() <==> spec_distinct(items@),
            out matches Err(DuplicateError { index }) ==> (
                0 <= (index as int)
                && (index as int) < items@.len()
                && spec_distinct(items@.subrange(0, index as int))
                && (exists|j: int|
                    0 <= j && j < (index as int)
                    && #[trigger] items@[j] == items@[index as int])
            ),
    {
        proof {
            reveal(obeys_concrete_eq);
        }
        let len = items.len();
        let mut i: usize = 0;
        while i < len
            invariant
                0 <= i <= len,
                len == items@.len(),
                obeys_concrete_eq::<T>(),
                forall|a: int, b: int|
                    0 <= a && a < b && b < i ==> #[trigger] items@[a] != #[trigger] items@[b],
            decreases len - i,
        {
            let mut j: usize = 0;
            while j < i
                invariant
                    0 <= j <= i,
                    i < len,
                    len == items@.len(),
                    obeys_concrete_eq::<T>(),
                    forall|a: int, b: int|
                        0 <= a && a < b && b < i ==> #[trigger] items@[a] != #[trigger] items@[b],
                    forall|a: int| 0 <= a && a < j ==> #[trigger] items@[a] != items@[i as int],
                decreases i - j,
            {
                if items[j] == items[i] {
                    proof {
                        reveal(obeys_concrete_eq);
                        assert(items@[j as int] == items@[i as int]);
                    }
                    return Err(DuplicateError { index: i });
                }
                proof {
                    reveal(obeys_concrete_eq);
                }
                j += 1;
            }
            i += 1;
        }
        Ok(())
    }

    impl<P: VerusStrPred> Refined<String, StrRule<P>> {
        /// Verified checked constructor for `Refined<String, StrRule<P>>`.
        #[inline]
        pub fn verus_try_new(raw: String) -> (out: Result<Self, P::VerusErr>)
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && P::spec_str_holds(raw@)
                ),
                out matches Err(err) ==> (
                    !P::spec_str_holds(raw@)
                    && P::spec_str_err(raw@, err)
                ),
        {
            match P::verus_check_str(raw.as_str()) {
                Ok(()) => Ok(Self::from_proven(raw)),
                Err(err) => Err(err),
            }
        }

        /// Verified shared `&str` borrow exposing both UTF-8 bytes and Unicode scalars to Z3.
        #[inline]
        #[must_use]
        pub fn verus_as_str(&self) -> (out: &str)
            ensures
                out@ == self.spec_inner()@,
                out.spec_bytes() == encode_utf8(self.spec_inner()@),
        {
            self.as_inner().as_str()
        }

        /// Verified zero-cost conversion into a borrowed `Refined<&str, StrRule<P>>`.
        #[inline]
        #[must_use]
        pub fn verus_as_str_refined(&self) -> (out: Refined<&str, StrRule<P>>)
            ensures
                out.spec_inner()@ == self.spec_inner()@,
        {
            Refined::from_proven(self.as_inner().as_str())
        }

        /// Verified clone preserving the exact inner `String`.
        #[inline]
        #[must_use]
        pub fn verus_clone(&self) -> (out: Self)
            ensures
                out.spec_inner()@ == self.spec_inner()@,
        {
            Self::from_proven(self.as_inner().clone())
        }
    }

    impl<U: VerusStrPred, Post: VerusStrPred> Refined<String, StrRule<And<U, Post>>> {
        /// Verified checked constructor for a pre-normalized string whose
        /// postcondition `Post::spec_str_holds(raw@)` is already proved by Z3.
        #[inline]
        pub fn verus_try_new_post(raw: String) -> (out: Result<Self, U::VerusErr>)
            requires
                Post::spec_str_holds(raw@),
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && And::<U, Post>::spec_str_holds(raw@)
                ),
                out matches Err(err) ==> (
                    !And::<U, Post>::spec_str_holds(raw@)
                    && U::spec_str_err(raw@, err)
                ),
        {
            match U::verus_check_str(raw.as_str()) {
                Ok(()) => Ok(Self::from_proven(raw)),
                Err(err) => Err(err),
            }
        }
    }

    impl<'a, P: VerusStrPred> Refined<&'a str, StrRule<P>> {
        /// Verified checked constructor for borrowed `Refined<&'a str, StrRule<P>>`.
        #[inline]
        pub fn verus_try_new_ref(raw: &'a str) -> (out: Result<Self, P::VerusErr>)
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && P::spec_str_holds(raw@)
                ),
                out matches Err(err) ==> (
                    !P::spec_str_holds(raw@)
                    && P::spec_str_err(raw@, err)
                ),
        {
            match P::verus_check_str(raw) {
                Ok(()) => Ok(Self::from_proven(raw)),
                Err(err) => Err(err),
            }
        }

        /// Verified zero-cost borrowed `&'a str` accessor exposing UTF-8 bytes and Unicode scalars.
        #[inline]
        #[must_use]
        pub const fn verus_as_str_ref(&self) -> (out: &'a str)
            ensures
                out@ == self.spec_inner()@,
                out.spec_bytes() == encode_utf8(self.spec_inner()@),
        {
            *self.as_inner()
        }
    }

    impl<'a, U: VerusStrPred, Post: VerusStrPred> Refined<&'a str, StrRule<And<U, Post>>> {
        /// Verified borrowed `&'a str` constructor using a Z3-proved
        /// implication witness `U: VerusStrImpliesPost<Post, W>`, returning
        /// only `U::VerusErr` with zero unreachable `NotNormalized` arm.
        #[doc(hidden)]
        #[inline]
        pub fn verus_try_new_ref_implied_post<W>(raw: &'a str) -> (out: Result<Self, U::VerusErr>)
            where
                U: VerusStrImpliesPost<Post, W>,
            requires
                <U as VerusStrImpliesPost<Post, W>>::spec_gate(),
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && <And<U, Post> as VerusStrPred>::spec_str_holds(raw@)
                ),
                out matches Err(err) ==> (
                    !<And<U, Post> as VerusStrPred>::spec_str_holds(raw@)
                    && U::spec_str_err(raw@, err)
                ),
        {
            match U::verus_check_str(raw) {
                Ok(()) => {
                    proof {
                        <U as VerusStrImpliesPost<Post, W>>::lemma_implies(raw@);
                    }
                    Ok(Self::from_proven(raw))
                }
                Err(err) => Err(err),
            }
        }
    }

    impl<T: Value + Clone, P> Refined<Vec<T>, P> {
        /// Verified element-preserving clone for `Clone` element `Vec<T>` domains
        /// whose element `Clone` obeys equality (`obeys_clone_eq::<T>()`).
        #[inline]
        #[must_use]
        pub fn verus_clone_eq(&self) -> (out: Self)
            requires
                vstd::pervasive::obeys_clone_eq::<T>(),
            ensures
                out.spec_inner()@ =~= self.spec_inner()@,
        {
            let cloned = self.as_inner().clone();
            proof {
                assert forall|j: int| 0 <= j < cloned@.len() implies #[trigger] cloned@[j] == self.spec_inner()@[j] by {
                    assert(vstd::pervasive::cloned(self.spec_inner()@[j], cloned@[j]));
                }
            }
            Self::from_proven(cloned)
        }
    }

    impl<T: Value, const MIN: usize, const MAX: usize> Refined<Vec<T>, LenItems<MIN, MAX>> {
        /// Verified panic-free first-element borrow for non-empty `LenItems<MIN, MAX>` domains.
        #[inline]
        #[must_use]
        pub fn verus_first(&self) -> (out: &T)
            requires
                self.spec_inner()@.len() >= 1,
            ensures
                *out == self.spec_inner()@[0],
        {
            force_gate::<NonEmptyGate<MIN>>();
            &self.as_inner()[0]
        }

        /// Verified panic-free last-element borrow for non-empty `LenItems<MIN, MAX>` domains.
        #[inline]
        #[must_use]
        pub fn verus_last(&self) -> (out: &T)
            requires
                self.spec_inner()@.len() >= 1,
            ensures
                *out == self.spec_inner()@[self.spec_inner()@.len() - 1],
        {
            force_gate::<NonEmptyGate<MIN>>();
            let v = self.as_inner();
            &v[v.len() - 1]
        }

        /// Verified clone for `LenItems<MIN, MAX>` domains: preserves length,
        /// per-index `cloned` relation, and full sequence equality when
        /// `obeys_clone_eq::<T>()` holds.
        #[inline]
        #[must_use]
        pub fn verus_clone_len(&self) -> (out: Self)
            where
                T: Clone,
            ensures
                out.spec_inner()@.len() == self.spec_inner()@.len(),
                forall|j: int| 0 <= j < self.spec_inner()@.len() ==>
                    vstd::pervasive::cloned(self.spec_inner()@[j], #[trigger] out.spec_inner()@[j]),
                vstd::pervasive::obeys_clone_eq::<T>() ==>
                    out.spec_inner()@ == self.spec_inner()@,
        {
            let cloned = self.as_inner().clone();
            proof {
                assert forall|j: int| 0 <= j < self.spec_inner()@.len() implies
                    vstd::pervasive::cloned(self.spec_inner()@[j], #[trigger] cloned@[j]) by {}
                if vstd::pervasive::obeys_clone_eq::<T>() {
                    assert(cloned@ =~= self.spec_inner()@);
                }
            }
            Self::from_proven(cloned)
        }
        /// Verified checked constructor for `LenItems<MIN, MAX>`.
        #[inline]
        pub fn verus_try_new(raw: Vec<T>) -> (out: Result<Self, LenError>)
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && (MIN as int) <= raw@.len()
                    && raw@.len() <= (MAX as int)
                ),
                out matches Err(err) ==> (
                    (err.actual as int) == raw@.len()
                    && (raw@.len() < (MIN as int) || raw@.len() > (MAX as int))
                ),
        {
            force_gate::<LenGate<MIN, MAX>>();
            let actual = raw.len();
            if actual < MIN || actual > MAX {
                Err(LenError { actual })
            } else {
                Ok(Self::from_proven(raw))
            }
        }

        /// Verified push returning an updated carrier while preserving `MIN <= len <= MAX`.
        ///
        /// Clones before pushing because `vstd`'s `Vec::push` is not marked `no_unwind`,
        /// so Verus disallows taking `&mut self.0` on a wrapper carrying `type_invariant`.
        #[inline]
        pub fn verus_try_push_cloned(&self, item: T) -> (out: Result<Self, LenError>)
            where
                T: Clone,
            requires
                (MIN as int) <= self.spec_inner()@.len(),
                self.spec_inner()@.len() <= (MAX as int),
            ensures
                out matches Ok(next) ==> (
                    next.spec_inner()@.len() == self.spec_inner()@.len() + 1
                    && next.spec_inner()@[self.spec_inner()@.len() as int] == item
                    && (forall|j: int| 0 <= j < self.spec_inner()@.len() ==>
                        vstd::pervasive::cloned(
                            self.spec_inner()@[j],
                            #[trigger] next.spec_inner()@[j],
                        ))
                    && (vstd::pervasive::obeys_clone_eq::<T>() ==>
                        next.spec_inner()@ == self.spec_inner()@.push(item))
                    && (MIN as int) <= next.spec_inner()@.len()
                    && next.spec_inner()@.len() <= (MAX as int)
                ),
                out matches Err(err) ==> (
                    self.spec_inner()@.len() == (MAX as int)
                    && (err.actual as int) == (if MAX == usize::MAX { usize::MAX as int } else { (MAX as int) + 1 })
                ),
        {
            let cur_len = self.as_inner().len();
            if cur_len >= MAX {
                return Err(LenError { actual: cur_len.saturating_add(1) });
            }
            let mut next = self.as_inner().clone();
            next.push(item);
            proof {
                assert forall|j: int| 0 <= j < self.spec_inner()@.len() implies
                    vstd::pervasive::cloned(
                        self.spec_inner()@[j],
                        #[trigger] next@[j],
                    ) by {
                    assert(next@[j] == next@.subrange(0, self.spec_inner()@.len() as int)[j]);
                }
                if vstd::pervasive::obeys_clone_eq::<T>() {
                    assert(next@ =~= self.spec_inner()@.push(item));
                }
            }
            Ok(Self::from_proven(next))
        }
    }

    impl<T: Value + Ord> Refined<Vec<T>, Distinct> {
        /// Verified checked constructor for `Distinct`.
        #[inline]
        pub fn verus_try_new(raw: Vec<T>) -> (out: Result<Self, DuplicateError>)
            requires
                obeys_concrete_eq::<T>(),
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && spec_distinct(raw@)
                ),
                out matches Err(DuplicateError { index }) ==> (
                    !spec_distinct(raw@)
                    && 0 <= (index as int)
                    && (index as int) < raw@.len()
                    && spec_distinct(raw@.subrange(0, index as int))
                    && (exists|j: int|
                        0 <= j && j < (index as int)
                        && #[trigger] raw@[j] == raw@[index as int])
                ),
        {
            match verus_check_distinct(raw.as_slice()) {
                Ok(()) => Ok(Self::from_proven(raw)),
                Err(err) => Err(err),
            }
        }

        /// Verified push returning an updated carrier while preserving pairwise distinctness.
        #[inline]
        pub fn verus_try_push_cloned(&self, item: T) -> (out: Result<Self, DuplicateError>)
            where
                T: Clone,
            requires
                obeys_concrete_eq::<T>(),
                vstd::pervasive::obeys_clone_eq::<T>(),
                spec_distinct(self.spec_inner()@),
            ensures
                out matches Ok(next) ==> (
                    next.spec_inner()@ == self.spec_inner()@.push(item)
                    && spec_distinct(next.spec_inner()@)
                ),
                out matches Err(DuplicateError { index }) ==> (
                    !spec_distinct(self.spec_inner()@.push(item))
                    && (index as int) == self.spec_inner()@.len()
                ),
        {
            let slice = self.as_inner().as_slice();
            let len = slice.len();
            let mut i: usize = 0;
            while i < len
                invariant
                    0 <= i <= len,
                    len == slice@.len(),
                    slice@ == self.spec_inner()@,
                    obeys_concrete_eq::<T>(),
                    forall|a: int| 0 <= a && a < i ==> #[trigger] slice@[a] != item,
                decreases len - i,
            {
                if slice[i] == item {
                    proof {
                        reveal(obeys_concrete_eq);
                        let pushed = self.spec_inner()@.push(item);
                        assert(pushed[i as int] == pushed[len as int]);
                    }
                    return Err(DuplicateError { index: len });
                }
                proof {
                    reveal(obeys_concrete_eq);
                }
                i += 1;
            }
            let mut next = self.verus_clone_eq();
            next.verus_push_inner(item);
            Ok(next)
        }
    }

    impl<T: Value + Ord, const MIN: usize, const MAX: usize>
        Refined<Vec<T>, And<LenItems<MIN, MAX>, Distinct>>
    {
        /// Verified panic-free first-element borrow for non-empty distinct `Vec<T>` domains.
        #[inline]
        #[must_use]
        pub fn verus_first(&self) -> (out: &T)
            requires
                self.spec_inner()@.len() >= 1,
            ensures
                *out == self.spec_inner()@[0],
        {
            force_gate::<NonEmptyGate<MIN>>();
            &self.as_inner()[0]
        }

        /// Verified panic-free last-element borrow for non-empty distinct `Vec<T>` domains.
        #[inline]
        #[must_use]
        pub fn verus_last(&self) -> (out: &T)
            requires
                self.spec_inner()@.len() >= 1,
            ensures
                *out == self.spec_inner()@[self.spec_inner()@.len() - 1],
        {
            force_gate::<NonEmptyGate<MIN>>();
            let v = self.as_inner();
            &v[v.len() - 1]
        }
        /// Verified checked constructor for `And<LenItems<MIN, MAX>, Distinct>`.
        #[inline]
        pub fn verus_try_new(raw: Vec<T>) -> (out: Result<Self, Either<LenError, DuplicateError>>)
            requires
                obeys_concrete_eq::<T>(),
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner()@ == raw@
                    && (MIN as int) <= raw@.len()
                    && raw@.len() <= (MAX as int)
                    && spec_distinct(raw@)
                ),
                out matches Err(Either::Left(err)) ==> (
                    (err.actual as int) == raw@.len()
                    && (raw@.len() < (MIN as int) || raw@.len() > (MAX as int))
                ),
                out matches Err(Either::Right(DuplicateError { index })) ==> (
                    (MIN as int) <= raw@.len()
                    && raw@.len() <= (MAX as int)
                    && !spec_distinct(raw@)
                    && 0 <= (index as int)
                    && (index as int) < raw@.len()
                    && spec_distinct(raw@.subrange(0, index as int))
                    && (exists|j: int|
                        0 <= j && j < (index as int)
                        && #[trigger] raw@[j] == raw@[index as int])
                ),
        {
            force_gate::<LenGate<MIN, MAX>>();
            let actual = raw.len();
            if actual < MIN || actual > MAX {
                return Err(Either::Left(LenError { actual }));
            }
            match verus_check_distinct(raw.as_slice()) {
                Ok(()) => Ok(Self::from_proven(raw)),
                Err(err) => Err(Either::Right(err)),
            }
        }

        /// Verified push returning an updated carrier while preserving `MIN <= len <= MAX` and distinctness.
        #[inline]
        pub fn verus_try_push_cloned(&self, item: T) -> (out: Result<Self, Either<LenError, DuplicateError>>)
            where
                T: Clone,
            requires
                obeys_concrete_eq::<T>(),
                vstd::pervasive::obeys_clone_eq::<T>(),
                (MIN as int) <= self.spec_inner()@.len(),
                self.spec_inner()@.len() <= (MAX as int),
                spec_distinct(self.spec_inner()@),
            ensures
                out matches Ok(next) ==> (
                    next.spec_inner()@ == self.spec_inner()@.push(item)
                    && (MIN as int) <= next.spec_inner()@.len()
                    && next.spec_inner()@.len() <= (MAX as int)
                    && spec_distinct(next.spec_inner()@)
                ),
                out matches Err(Either::Left(err)) ==> (
                    self.spec_inner()@.len() == (MAX as int)
                    && (err.actual as int) == (if MAX == usize::MAX { usize::MAX as int } else { (MAX as int) + 1 })
                ),
                out matches Err(Either::Right(DuplicateError { index })) ==> (
                    self.spec_inner()@.len() < (MAX as int)
                    && !spec_distinct(self.spec_inner()@.push(item))
                    && (index as int) == self.spec_inner()@.len()
                ),
        {
            let cur_len = self.as_inner().len();
            if cur_len >= MAX {
                return Err(Either::Left(LenError { actual: cur_len.saturating_add(1) }));
            }
            let slice = self.as_inner().as_slice();
            let mut i: usize = 0;
            while i < cur_len
                invariant
                    0 <= i <= cur_len,
                    cur_len < MAX,
                    cur_len == slice@.len(),
                    slice@ == self.spec_inner()@,
                    obeys_concrete_eq::<T>(),
                    forall|a: int| 0 <= a && a < i ==> #[trigger] slice@[a] != item,
                decreases cur_len - i,
            {
                if slice[i] == item {
                    proof {
                        reveal(obeys_concrete_eq);
                        let pushed = self.spec_inner()@.push(item);
                        assert(pushed[i as int] == pushed[cur_len as int]);
                        assert(self.spec_inner()@.len() == cur_len as int);
                        assert((cur_len as int) < (MAX as int));
                    }
                    return Err(Either::Right(DuplicateError { index: cur_len }));
                }
                proof {
                    reveal(obeys_concrete_eq);
                }
                i += 1;
            }
            let mut next = self.verus_clone_eq();
            next.verus_push_inner(item);
            Ok(next)
        }
    }

    impl<K: Value, V: Value, const MIN: usize, const MAX: usize>
        Refined<BTreeMap<K, V>, LenEntries<MIN, MAX>>
    {
        /// Verified checked constructor for `BTreeMap<K, V>` with `LenEntries<MIN, MAX>`.
        #[inline]
        pub fn verus_try_new(raw: BTreeMap<K, V>) -> (out: Result<Self, LenError>)
            requires
                vstd::std_specs::btree::key_obeys_cmp_spec::<K>(),
            ensures
                out matches Ok(v) ==> (
                    v.spec_inner() == raw
                    && (MIN as nat) <= raw@.len()
                    && raw@.len() <= (MAX as nat)
                ),
                out matches Err(err) ==> (
                    (err.actual as nat) == raw@.len()
                    && (raw@.len() < (MIN as nat) || raw@.len() > (MAX as nat))
                ),
        {
            proof {
                broadcast use vstd::std_specs::btree::group_btree_axioms;
            }
            force_gate::<LenGate<MIN, MAX>>();
            let actual = raw.len();
            if actual < MIN || actual > MAX {
                Err(LenError { actual })
            } else {
                Ok(Self::from_proven(raw))
            }
        }

        /// Verified entry count of a `LenEntries` `BTreeMap` carrier.
        #[inline]
        pub fn verus_len(&self) -> (out: usize)
            requires
                vstd::std_specs::btree::key_obeys_cmp_spec::<K>(),
            ensures
                out as nat == self.spec_inner()@.len(),
        {
            proof {
                broadcast use vstd::std_specs::btree::group_btree_axioms;
            }
            self.as_inner().len()
        }

        /// Verified emptiness check of a `LenEntries` `BTreeMap` carrier.
        #[inline]
        pub fn verus_is_empty(&self) -> (out: bool)
            requires
                vstd::std_specs::btree::key_obeys_cmp_spec::<K>(),
            ensures
                out == (self.spec_inner()@.len() == 0),
        {
            proof {
                broadcast use vstd::std_specs::btree::group_btree_axioms;
            }
            self.as_inner().len() == 0
        }
    }

    impl<K: Value + Clone, V: Value + Clone, const MIN: usize, const MAX: usize>
        Refined<BTreeMap<K, V>, LenEntries<MIN, MAX>>
    {
        /// Verified clone of a `LenEntries` `BTreeMap` carrier preserving keys,
        /// per-key value `cloned` relation, and full map equality when
        /// `obeys_clone_eq::<V>()` holds.
        #[inline]
        pub fn verus_clone_map(&self) -> (out: Self)
            requires
                vstd::pervasive::obeys_clone_eq::<K>(),
            ensures
                out.spec_inner()@.dom() == self.spec_inner()@.dom(),
                out.spec_inner()@.len() == self.spec_inner()@.len(),
                forall|key: K| self.spec_inner()@.dom().contains(key) ==>
                    vstd::pervasive::cloned(
                        self.spec_inner()@[key],
                        #[trigger] out.spec_inner()@[key],
                    ),
                vstd::pervasive::obeys_clone_eq::<V>() ==>
                    out.spec_inner()@ == self.spec_inner()@,
        {
            proof {
                broadcast use vstd::std_specs::btree::group_btree_axioms;
            }
            let cloned = self.as_inner().clone();
            proof {
                assert forall|key: K| self.spec_inner()@.dom().contains(key) implies
                    vstd::pervasive::cloned(self.spec_inner()@[key], #[trigger] cloned@[key]) by {
                    assert(cloned@.dom().contains(key));
                }
                if vstd::pervasive::obeys_clone_eq::<V>() {
                    assert(cloned@ =~= self.spec_inner()@);
                }
            }
            Self::from_proven(cloned)
        }
    }
}

#[cfg(test)]
fn check_high_bit(value: u64) {
    use crate::{AtLeast, AtMost, Refined, Within};
    const HIGH: i128 = 1 << 63;
    let wide = i128::from(value);
    let within = Refined::<u64, Within<1, HIGH>>::const_try_new(value).map(Refined::into_inner);
    let expected = if wide < 1 {
        Err(crate::RangeError::BelowMin { value })
    } else if wide > HIGH {
        Err(crate::RangeError::AboveMax { value })
    } else {
        Ok(value)
    };
    assert_eq!(within, expected);
    assert_eq!(Refined::<u64, AtLeast<1>>::const_try_new(value).is_ok(), wide >= 1);
    assert_eq!(Refined::<u64, AtMost<{ HIGH - 1 }>>::const_try_new(value).is_ok(), wide < HIGH);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod const_try_new {
        #[test]
        fn preserves_unsigned_high_bit() {
            use crate::{force_gate, primitive::const_value_gate};
            const HIGH: u64 = 1 << 63;
            force_gate::<const_value_gate::u64<HIGH, 1, { 1 << 63 }>>();
            for value in [0, 1, HIGH - 1, HIGH, HIGH + 1, u64::MAX] {
                super::super::check_high_bit(value);
            }
        }
    }

    mod const_ctor {
        pub(super) mod i128 {
            pub(super) mod try_from_i128 {
                use crate::kernel::ConstCtor;

                #[test]
                fn preserves_zero_and_both_extremes() {
                    assert_eq!(ConstCtor::<i128>::try_from_i128(i128::MIN), Some(i128::MIN));
                    assert_eq!(ConstCtor::<i128>::try_from_i128(0), Some(0));
                    assert_eq!(ConstCtor::<i128>::try_from_i128(i128::MAX), Some(i128::MAX));
                }
            }
        }

        pub(super) mod core {
            pub(super) mod num {
                pub(super) mod non_zero_i128 {
                    pub(super) mod try_from_i128 {
                        use core::num::NonZeroI128;

                        use crate::kernel::ConstCtor;

                        #[test]
                        fn rejects_zero_and_preserves_both_extremes() {
                            assert_eq!(ConstCtor::<NonZeroI128>::try_from_i128(0), None);
                            assert_eq!(
                                ConstCtor::<NonZeroI128>::try_from_i128(i128::MIN)
                                    .map(NonZeroI128::get),
                                Some(i128::MIN)
                            );
                            assert_eq!(
                                ConstCtor::<NonZeroI128>::try_from_i128(i128::MAX)
                                    .map(NonZeroI128::get),
                                Some(i128::MAX)
                            );
                        }
                    }
                }
            }
        }

        pub(super) mod try_from_i128 {
            use core::num::{
                NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroIsize, NonZeroU8, NonZeroU16,
                NonZeroU32, NonZeroU64, NonZeroUsize,
            };

            use super::super::super::ConstCtor;

            #[test]
            #[allow(clippy::cast_lossless)]
            fn converts_in_range_and_rejects_out_of_range_and_zero_for_generated_carriers() {
                macro_rules! check_int {
                    ($ty:ty) => {{
                        let min = <$ty>::MIN as i128;
                        let max = <$ty>::MAX as i128;
                        assert_eq!(ConstCtor::<$ty>::try_from_i128(min), Some(<$ty>::MIN));
                        assert_eq!(ConstCtor::<$ty>::try_from_i128(0), Some(0));
                        assert_eq!(ConstCtor::<$ty>::try_from_i128(max), Some(<$ty>::MAX));
                        assert_eq!(ConstCtor::<$ty>::try_from_i128(min - 1), None);
                        assert_eq!(ConstCtor::<$ty>::try_from_i128(max + 1), None);
                    }};
                }

                check_int!(i8);
                check_int!(i16);
                check_int!(i32);
                check_int!(i64);
                check_int!(isize);
                check_int!(u8);
                check_int!(u16);
                check_int!(u32);
                check_int!(u64);
                check_int!(usize);

                macro_rules! check_nz {
                    ($nz:ty, $prim:ty) => {{
                        let min = <$prim>::MIN as i128;
                        let max = <$prim>::MAX as i128;
                        assert_eq!(ConstCtor::<$nz>::try_from_i128(0), None);
                        assert_eq!(
                            ConstCtor::<$nz>::try_from_i128(1).map(<$nz>::get),
                            Some(1 as $prim)
                        );
                        assert_eq!(
                            ConstCtor::<$nz>::try_from_i128(max).map(<$nz>::get),
                            Some(<$prim>::MAX)
                        );
                        if min < 0 {
                            assert_eq!(
                                ConstCtor::<$nz>::try_from_i128(min).map(<$nz>::get),
                                Some(<$prim>::MIN)
                            );
                        }
                        assert_eq!(ConstCtor::<$nz>::try_from_i128(min - 1), None);
                        assert_eq!(ConstCtor::<$nz>::try_from_i128(max + 1), None);
                    }};
                }

                check_nz!(NonZeroI8, i8);
                check_nz!(NonZeroI16, i16);
                check_nz!(NonZeroI32, i32);
                check_nz!(NonZeroI64, i64);
                check_nz!(NonZeroIsize, isize);
                check_nz!(NonZeroU8, u8);
                check_nz!(NonZeroU16, u16);
                check_nz!(NonZeroU32, u32);
                check_nz!(NonZeroU64, u64);
                check_nz!(NonZeroUsize, usize);
            }
        }
    }

    mod refined_truncated_chars {
        use super::super::refined_truncated_chars;

        #[test]
        fn retains_up_to_max_unicode_scalars() {
            let (empty, trunc_empty) = refined_truncated_chars::<4>("");
            assert_eq!((empty.as_inner().as_str(), trunc_empty), ("", false));
            let (short, trunc_short) = refined_truncated_chars::<4>("abc");
            assert_eq!((short.as_inner().as_str(), trunc_short), ("abc", false));
            let (exact, trunc_exact) = refined_truncated_chars::<4>("abcd");
            assert_eq!((exact.as_inner().as_str(), trunc_exact), ("abcd", false));
            let (utf8_short, trunc_utf8_short) = refined_truncated_chars::<4>("ééé");
            assert_eq!((utf8_short.as_inner().as_str(), trunc_utf8_short), ("ééé", false));
            let (over, trunc_over) = refined_truncated_chars::<4>("abcdef");
            assert_eq!((over.as_inner().as_str(), trunc_over), ("abcd", true));
            let (utf8_over, trunc_utf8_over) = refined_truncated_chars::<4>("ééééé");
            assert_eq!((utf8_over.as_inner().as_str(), trunc_utf8_over), ("éééé", true));
        }
    }

    mod refined {
        pub(super) mod duration {
            pub(super) mod duration_in_range {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationInRange, DurationRangeError};

                    type Window = Refined<Duration, DurationInRange<250_000_000, 30_000_000_000>>;

                    #[test]
                    fn accepts_bounds_and_interior_and_rejects_outside() {
                        const CONST_OK: Result<Window, DurationRangeError> =
                            Window::const_try_new(Duration::from_secs(1));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(1));

                        let d_min = Duration::from_millis(250);
                        let d_max = Duration::from_secs(30);
                        let d_low = Duration::from_millis(249);
                        let d_high = Duration::from_secs(31);

                        assert_eq!(*Window::const_try_new(d_min).unwrap().as_inner(), d_min);
                        assert_eq!(*Window::const_try_new(d_max).unwrap().as_inner(), d_max);
                        assert_eq!(
                            Window::const_try_new(d_low),
                            Err(DurationRangeError::BelowMin { value: d_low })
                        );
                        assert_eq!(
                            Window::const_try_new(d_high),
                            Err(DurationRangeError::AboveMax { value: d_high })
                        );
                    }
                }
            }

            pub(super) mod duration_at_least {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationAtLeast, DurationBelowMin};

                    type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        const CONST_OK: Result<MinDelay, DurationBelowMin> =
                            MinDelay::const_try_new(Duration::from_secs(1));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(1));

                        let low = Duration::from_millis(999);
                        let above = Duration::from_secs(5);
                        assert_eq!(
                            MinDelay::const_try_new(low),
                            Err(DurationBelowMin { value: low })
                        );
                        assert_eq!(*MinDelay::const_try_new(above).unwrap().as_inner(), above);
                    }
                }
            }

            pub(super) mod duration_at_most {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationAboveMax, DurationAtMost};

                    type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        const CONST_OK: Result<MaxDelay, DurationAboveMax> =
                            MaxDelay::const_try_new(Duration::from_secs(5));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(5));

                        let below = Duration::from_secs(1);
                        let high = Duration::new(5, 1);
                        assert_eq!(*MaxDelay::const_try_new(below).unwrap().as_inner(), below);
                        assert_eq!(
                            MaxDelay::const_try_new(high),
                            Err(DurationAboveMax { value: high })
                        );
                    }
                }
            }
        }

        pub(super) mod usize {
            pub(super) mod index_below {
                pub(super) mod const_try_new {
                    use crate::kernel::Refined;
                    use crate::primitive::{IndexBelow, IndexOutOfRange};

                    type Idx4 = Refined<core::primitive::usize, IndexBelow<4>>;

                    #[test]
                    fn accepts_in_bounds_and_rejects_at_or_above_n() {
                        const CONST_OK: Result<Idx4, IndexOutOfRange> = Idx4::const_try_new(0);
                        assert_eq!(*CONST_OK.unwrap().as_inner(), 0);
                        assert_eq!(*Idx4::const_try_new(3).unwrap().as_inner(), 3);
                        assert_eq!(Idx4::const_try_new(4), Err(IndexOutOfRange { value: 4 }));
                        assert_eq!(Idx4::const_try_new(99), Err(IndexOutOfRange { value: 99 }));
                    }
                }

                pub(super) mod checked_add {
                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx4 = Refined<core::primitive::usize, IndexBelow<4>>;

                    #[test]
                    fn adds_within_bounds_and_returns_none_on_overflow_or_out_of_range() {
                        type Wide = Refined<usize, IndexBelow<{ usize::MAX }>>;
                        const ADD_OK: Option<Idx4> = match Idx4::const_try_new(1) {
                            Ok(v) => v.checked_add(2),
                            Err(_) => None,
                        };
                        assert_eq!(*ADD_OK.unwrap().as_inner(), 3);

                        let high = Wide::const_try_new(usize::MAX - 1).unwrap();
                        assert_eq!(high.checked_add(0), Some(high));
                        assert_eq!(high.checked_add(1), None);
                        assert_eq!(high.checked_add(2), None);

                        let idx = Idx4::const_try_new(1).unwrap();
                        assert_eq!(*idx.checked_add(0).unwrap().as_inner(), 1);
                        assert_eq!(idx.checked_add(3), None);
                        assert_eq!(idx.checked_add(4), None);
                        assert_eq!(idx.checked_add(core::primitive::usize::MAX), None);
                    }
                }

                pub(super) mod checked_sub {
                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx8 = Refined<core::primitive::usize, IndexBelow<8>>;

                    #[test]
                    fn subtracts_within_bounds_and_returns_none_on_underflow() {
                        const SUB_OK: Option<Idx8> = match Idx8::const_try_new(5) {
                            Ok(v) => v.checked_sub(3),
                            Err(_) => None,
                        };
                        assert_eq!(*SUB_OK.unwrap().as_inner(), 2);

                        let idx = Idx8::const_try_new(5).unwrap();
                        assert_eq!(*idx.checked_sub(5).unwrap().as_inner(), 0);
                        assert_eq!(idx.checked_sub(6), None);
                        assert_eq!(idx.checked_sub(core::primitive::usize::MAX), None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod const_try_new {
        #[test]
        fn matches_wide_comparisons() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::arbitrary::any::<u64>(), |value| {
                super::super::check_high_bit(value);
                Ok(())
            })
            .unwrap();
        }
    }

    mod const_ctor {
        pub(super) mod i128 {
            pub(super) mod try_from_i128 {
                use proptest::prelude::*;

                use crate::kernel::ConstCtor;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn preserves_every_input(raw in any::<i128>()) {
                        prop_assert_eq!(ConstCtor::<i128>::try_from_i128(raw), Some(raw));
                    }
                }
            }
        }

        pub(super) mod core {
            pub(super) mod num {
                pub(super) mod non_zero_i128 {
                    pub(super) mod try_from_i128 {
                        use core::num::NonZeroI128;
                        use proptest::prelude::*;

                        use crate::kernel::ConstCtor;

                        #[test]
                        fn matches_nonzero_construction() {
                            use proptest::test_runner::{Config, TestRunner};

                            assert_eq!(ConstCtor::<NonZeroI128>::try_from_i128(0), None);
                            TestRunner::new(Config {
                                cases: 32,
                                max_local_rejects: 0,
                                max_global_rejects: 0,
                                failure_persistence: None,
                                ..Config::default()
                            })
                            .run(&any::<i128>(), |raw| {
                                prop_assert_eq!(
                                    ConstCtor::<NonZeroI128>::try_from_i128(raw),
                                    NonZeroI128::new(raw)
                                );
                                Ok(())
                            })
                            .unwrap();
                        }
                    }
                }
            }
        }

        pub(super) mod try_from_i128 {
            use core::num::{
                NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroIsize, NonZeroU8, NonZeroU16,
                NonZeroU32, NonZeroU64, NonZeroUsize,
            };

            use proptest::prelude::*;

            use super::super::super::ConstCtor;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                #[allow(clippy::cast_lossless)]
                fn matches_try_from_and_nonzero_semantics_across_generated_carriers(
                    raw in any::<i128>(),
                    small_i8 in any::<i8>(),
                    small_u8 in any::<u8>(),
                ) {
                    macro_rules! prop_int {
                        ($ty:ty, $sample:expr) => {{
                            let min = <$ty>::MIN as i128;
                            let max = <$ty>::MAX as i128;
                            prop_assert_eq!(
                                ConstCtor::<$ty>::try_from_i128(raw),
                                <$ty>::try_from(raw).ok()
                            );
                            let s = i128::from($sample);
                            prop_assert_eq!(
                                ConstCtor::<$ty>::try_from_i128(s),
                                <$ty>::try_from(s).ok()
                            );
                            prop_assert_eq!(ConstCtor::<$ty>::try_from_i128(min - 1), None);
                            prop_assert_eq!(ConstCtor::<$ty>::try_from_i128(max + 1), None);
                        }};
                    }

                    prop_int!(i8, small_i8);
                    prop_int!(i16, small_i8);
                    prop_int!(i32, small_i8);
                    prop_int!(i64, small_i8);
                    prop_int!(isize, small_i8);
                    prop_int!(u8, small_u8);
                    prop_int!(u16, small_u8);
                    prop_int!(u32, small_u8);
                    prop_int!(u64, small_u8);
                    prop_int!(usize, small_u8);

                    macro_rules! prop_nz {
                        ($nz:ty, $prim:ty, $sample:expr) => {{
                            let min = <$prim>::MIN as i128;
                            let max = <$prim>::MAX as i128;
                            prop_assert_eq!(
                                ConstCtor::<$nz>::try_from_i128(raw),
                                <$prim>::try_from(raw).ok().and_then(<$nz>::new)
                            );
                            let s = i128::from($sample);
                            prop_assert_eq!(
                                ConstCtor::<$nz>::try_from_i128(s),
                                <$prim>::try_from(s).ok().and_then(<$nz>::new)
                            );
                            prop_assert_eq!(ConstCtor::<$nz>::try_from_i128(0), None);
                            prop_assert_eq!(ConstCtor::<$nz>::try_from_i128(min - 1), None);
                            prop_assert_eq!(ConstCtor::<$nz>::try_from_i128(max + 1), None);
                        }};
                    }

                    prop_nz!(NonZeroI8, i8, small_i8);
                    prop_nz!(NonZeroI16, i16, small_i8);
                    prop_nz!(NonZeroI32, i32, small_i8);
                    prop_nz!(NonZeroI64, i64, small_i8);
                    prop_nz!(NonZeroIsize, isize, small_i8);
                    prop_nz!(NonZeroU8, u8, small_u8);
                    prop_nz!(NonZeroU16, u16, small_u8);
                    prop_nz!(NonZeroU32, u32, small_u8);
                    prop_nz!(NonZeroU64, u64, small_u8);
                    prop_nz!(NonZeroUsize, usize, small_u8);
                }
            }
        }
    }

    mod refined_truncated_chars {
        use alloc::string::String;
        use proptest::prelude::*;
        use proptest::string::string_regex;

        use super::super::refined_truncated_chars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_chars_take_max_for_arbitrary_utf8(
                raw in string_regex("\\PC{0,32}").expect("valid pattern"),
            ) {
                let (bounded, truncated) = refined_truncated_chars::<8>(&raw);
                let expected: String = raw.chars().take(8).collect();
                prop_assert_eq!(bounded.as_inner(), &expected);
                prop_assert_eq!(truncated, raw.chars().count() > 8);
                prop_assert!(bounded.as_inner().chars().count() <= 8);
                let (utf8_fit, utf8_trunc) = refined_truncated_chars::<4>("ééé");
                prop_assert_eq!((utf8_fit.as_inner().as_str(), utf8_trunc), ("ééé", false));
            }
        }
    }

    mod refined {
        pub(super) mod duration {
            pub(super) mod duration_in_range {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationInRange, DurationRangeError};

                    const MIN: u128 = 1_000_000_000;
                    const MAX: u128 = 10_000_000_000;
                    type Window = Refined<Duration, DurationInRange<MIN, MAX>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_below_inside_and_above_nanos(
                            low_ns in 0_u64..=999_999_999_u64,
                            in_ns in 1_000_000_000_u64..=10_000_000_000_u64,
                            high_ns in 10_000_000_001_u64..=60_000_000_000_u64,
                        ) {
                            let low = Duration::from_nanos(low_ns);
                            let mid = Duration::from_nanos(in_ns);
                            let high = Duration::from_nanos(high_ns);

                            prop_assert_eq!(
                                *Window::const_try_new(Duration::from_nanos(1_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(1_000_000_000)
                            );
                            prop_assert_eq!(
                                *Window::const_try_new(Duration::from_nanos(10_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(10_000_000_000)
                            );
                            prop_assert_eq!(
                                Window::const_try_new(low),
                                Err(DurationRangeError::BelowMin { value: low })
                            );
                            prop_assert_eq!(*Window::const_try_new(mid).unwrap().as_inner(), mid);
                            prop_assert_eq!(
                                Window::const_try_new(high),
                                Err(DurationRangeError::AboveMax { value: high })
                            );
                        }
                    }
                }
            }

            pub(super) mod duration_at_least {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationAtLeast, DurationBelowMin};

                    type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_durations_at_min_nanos(
                            low_ns in 0_u64..=999_999_999_u64,
                            ok_ns in 1_000_000_000_u64..=60_000_000_000_u64,
                        ) {
                            let low = Duration::from_nanos(low_ns);
                            let ok = Duration::from_nanos(ok_ns);

                            prop_assert_eq!(
                                *MinDelay::const_try_new(Duration::from_nanos(1_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(1_000_000_000)
                            );
                            prop_assert_eq!(
                                MinDelay::const_try_new(low),
                                Err(DurationBelowMin { value: low })
                            );
                            prop_assert_eq!(*MinDelay::const_try_new(ok).unwrap().as_inner(), ok);
                        }
                    }
                }
            }

            pub(super) mod duration_at_most {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationAboveMax, DurationAtMost};

                    type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_durations_at_max_nanos(
                            ok_ns in 0_u64..=5_000_000_000_u64,
                            high_ns in 5_000_000_001_u64..=60_000_000_000_u64,
                        ) {
                            let ok = Duration::from_nanos(ok_ns);
                            let high = Duration::from_nanos(high_ns);

                            prop_assert_eq!(
                                *MaxDelay::const_try_new(Duration::from_nanos(5_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(5_000_000_000)
                            );
                            prop_assert_eq!(*MaxDelay::const_try_new(ok).unwrap().as_inner(), ok);
                            prop_assert_eq!(
                                MaxDelay::const_try_new(high),
                                Err(DurationAboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }

        pub(super) mod usize {
            pub(super) mod index_below {
                pub(super) mod const_try_new {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{IndexBelow, IndexOutOfRange};

                    type Idx16 = Refined<core::primitive::usize, IndexBelow<16>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_below_n_and_rejects_at_or_above_n(
                            ok in 0_usize..16_usize,
                            bad in 16_usize..=10_000_usize,
                        ) {
                            prop_assert_eq!(*Idx16::const_try_new(15).unwrap().as_inner(), 15);
                            prop_assert_eq!(
                                Idx16::const_try_new(16),
                                Err(IndexOutOfRange { value: 16 })
                            );
                            prop_assert_eq!(*Idx16::const_try_new(ok).unwrap().as_inner(), ok);
                            prop_assert_eq!(
                                Idx16::const_try_new(bad),
                                Err(IndexOutOfRange { value: bad })
                            );
                        }
                    }
                }

                pub(super) mod checked_add {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx8 = Refined<core::primitive::usize, IndexBelow<8>>;

                    #[test]
                    fn matches_checked_bounded_addition() {
                        use proptest::test_runner::{Config, TestRunner};

                        TestRunner::new(Config {
                            cases: 32,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(&(any::<Idx8>(), 0_usize..16_usize), |(idx, delta)| {
                            type Wide = Refined<usize, IndexBelow<{ usize::MAX }>>;
                            let base = *idx.as_inner();
                            let high = usize::MAX - 1 - base;
                            let wide = Wide::const_try_new(high).unwrap();
                            let expected = high.checked_add(delta).filter(|&n| n < usize::MAX);
                            prop_assert_eq!(
                                wide.checked_add(delta).map(Refined::into_inner),
                                expected
                            );
                            let sum = base + delta;
                            if sum < 8 {
                                prop_assert_eq!(
                                    idx.checked_add(delta).map(Refined::into_inner),
                                    Some(sum)
                                );
                            } else {
                                prop_assert_eq!(idx.checked_add(delta), None);
                            }

                            prop_assert_eq!(
                                idx.checked_add(0).map(Refined::into_inner),
                                Some(base)
                            );
                            prop_assert_eq!(idx.checked_add(8), None);
                            prop_assert_eq!(idx.checked_add(core::primitive::usize::MAX), None);
                            Ok(())
                        })
                        .unwrap();
                    }
                }

                pub(super) mod checked_sub {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx32 = Refined<core::primitive::usize, IndexBelow<32>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn agrees_with_usize_checked_sub_for_valid_and_underflow(
                            idx in any::<Idx32>(),
                            extra in 1_usize..=64_usize,
                        ) {
                            let val = *idx.as_inner();
                            let ok_rhs = val / 2;
                            let ok_res = idx.checked_sub(ok_rhs);
                            prop_assert_eq!(ok_res.map(Refined::into_inner), val.checked_sub(ok_rhs));

                            let underflow_rhs = val + extra;
                            prop_assert_eq!(idx.checked_sub(underflow_rhs), None);
                        }
                    }
                }
            }
        }
    }
}
