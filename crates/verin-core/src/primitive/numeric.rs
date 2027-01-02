//! Verified integer range predicates (`Within`, `AtLeast`, `AtMost`) with
//! exact atomic error types and compile-time carrier-width gates.

use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
};

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};

/// Sealed trait for built-in integers supported by numeric range predicates.
///
/// Covers `i8..=i128`, `isize`, `u8..=u64`, `usize`, and their corresponding
/// `core::num::NonZero` carriers (`u128` and `NonZeroU128` are excluded because
/// they cannot widen losslessly into `i128`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a supported integer carrier for numeric range constraints",
    label = "numeric range constraints require an integer carrier (`i8..=i128`, `isize`, `u8..=u64`, `usize`, or `NonZero*`)",
    note = "use `chars(...)`/`bytes(...)` for `String`, `len(...)` for `Vec<T>`, `len_entries(...)` for `BTreeMap<K, V>`, or float/decimal/date/duration ranges for those carriers"
)]
pub trait Numeric: Sealed + Value + Copy + Ord + Debug + Display {
    /// Minimum representable value of `Self` as `i128`.
    const MIN_I128: i128;

    /// Maximum representable value of `Self` as `i128`.
    const MAX_I128: i128;

    /// Whether `0` is a valid inhabitant of `Self` (`false` for `NonZero*` carriers).
    const ALLOWS_ZERO: bool = true;

    /// Losslessly widen `self` into `i128`.
    fn to_i128(self) -> i128;

    /// Narrow an `i128` into `Self`, returning `None` if out of carrier range.
    fn from_i128(value: i128) -> Option<Self>;
}

macro_rules! impl_numeric {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Sealed for $ty {}
            impl Numeric for $ty {
                #[allow(clippy::cast_lossless)]
                const MIN_I128: i128 = <$ty>::MIN as i128;

                #[allow(clippy::cast_lossless)]
                const MAX_I128: i128 = <$ty>::MAX as i128;

                #[inline]
                #[allow(clippy::cast_lossless)]
                fn to_i128(self) -> i128 {
                    self as i128
                }

                #[inline]
                fn from_i128(value: i128) -> Option<Self> {
                    Self::try_from(value).ok()
                }
            }
        )*
    };
}

macro_rules! impl_nonzero_numeric {
    ($(($nz:ty, $prim:ty)),* $(,)?) => {
        $(
            impl Sealed for $nz {}
            impl Numeric for $nz {
                #[allow(clippy::cast_lossless)]
                const MIN_I128: i128 = <$nz>::MIN.get() as i128;

                #[allow(clippy::cast_lossless)]
                const MAX_I128: i128 = <$nz>::MAX.get() as i128;

                const ALLOWS_ZERO: bool = false;

                #[inline]
                #[allow(clippy::cast_lossless)]
                fn to_i128(self) -> i128 {
                    self.get() as i128
                }

                #[inline]
                fn from_i128(value: i128) -> Option<Self> {
                    <$prim>::try_from(value).ok().and_then(Self::new)
                }
            }
        )*
    };
}

impl_numeric!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);
impl_nonzero_numeric!(
    (NonZeroI8, i8),
    (NonZeroI16, i16),
    (NonZeroI32, i32),
    (NonZeroI64, i64),
    (NonZeroI128, i128),
    (NonZeroIsize, isize),
    (NonZeroU8, u8),
    (NonZeroU16, u16),
    (NonZeroU32, u32),
    (NonZeroU64, u64),
    (NonZeroUsize, usize),
);

/// Atomic error returned when a value falls strictly below an inclusive minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BelowMin<T> {
    /// Rejected value.
    pub value: T,
}

impl<T: Display> Display for BelowMin<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "value {} is below the allowed minimum", self.value)
    }
}

impl<T: Debug + Display> Error for BelowMin<T> {}

/// Atomic error returned when a value exceeds an inclusive maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AboveMax<T> {
    /// Rejected value.
    pub value: T,
}

impl<T: Display> Display for AboveMax<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "value {} exceeds the allowed maximum", self.value)
    }
}

impl<T: Debug + Display> Error for AboveMax<T> {}

/// Exact two-sided range error returned by [`Within<MIN, MAX>`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RangeError<T> {
    /// Value was strictly less than `MIN`.
    BelowMin {
        /// Rejected value.
        value: T,
    },
    /// Value was strictly greater than `MAX`.
    AboveMax {
        /// Rejected value.
        value: T,
    },
}

impl<T: Display> Display for RangeError<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::BelowMin { value } => write!(f, "value {value} is below the allowed minimum"),
            Self::AboveMax { value } => write!(f, "value {value} exceeds the allowed maximum"),
        }
    }
}

impl<T: Debug + Display> Error for RangeError<T> {}

/// Error returned by `FromStr` on parsed domain types, distinguishing raw
/// syntax failure from domain invariant rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError<P, D> {
    /// Failed to parse the raw carrier from text.
    Parse(P),
    /// Parsed the raw carrier, but it violated the domain invariant.
    Domain(D),
}

impl<P: Display, D: Display> Display for ParseError<P, D> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => Display::fmt(err, f),
            Self::Domain(err) => Display::fmt(err, f),
        }
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for ParseError<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Parse(err) => Some(err),
            Self::Domain(err) => Some(err),
        }
    }
}

/// Returns `true` iff `s` is a canonical non-negative base-10 integer spelling:
/// either `"0"` or `[1-9][0-9]*`.
#[must_use]
pub(crate) fn is_canonical_unsigned_int_str(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes == b"0"
        || (bytes.first().is_some_and(|b| matches!(b, b'1'..=b'9'))
            && bytes[1..].iter().all(u8::is_ascii_digit))
}

/// Returns `true` iff `s` is a canonical base-10 integer spelling:
/// either `"0"` or an optional `'-'` followed by `[1-9][0-9]*`
/// (rejecting leading `'+'`, leading zeros, `"-0"`, underscores, and whitespace).
#[must_use]
pub fn is_canonical_int_str(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix('-') {
        rest != "0" && is_canonical_unsigned_int_str(rest)
    } else {
        is_canonical_unsigned_int_str(s)
    }
}

/// Sealed canonical text parser used by macro-generated numeric, float, and
/// `Decimal` domain `FromStr` implementations.
pub trait CanonicalFromStr: core::str::FromStr + Sized + Sealed {
    /// Parse `s` after validating its canonical lexical spelling.
    ///
    /// # Errors
    ///
    /// Returns `<Self as core::str::FromStr>::Err` when `s` is non-canonical
    /// or fails carrier parsing.
    fn canonical_from_str(s: &str) -> Result<Self, Self::Err>;
}

macro_rules! impl_canonical_int_from_str {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl CanonicalFromStr for $ty {
                #[inline]
                fn canonical_from_str(s: &str) -> Result<Self, Self::Err> {
                    if is_canonical_int_str(s) {
                        <Self as core::str::FromStr>::from_str(s)
                    } else {
                        <Self as core::str::FromStr>::from_str("!")
                    }
                }
            }
        )+
    };
}

impl_canonical_int_from_str!(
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
    usize,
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
    NonZeroUsize,
);

/// Compile-time gate validating `T::MIN <= MIN <= MAX <= T::MAX`.
pub struct WithinGate<T: Numeric, const MIN: i128, const MAX: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const MIN: i128, const MAX: i128> Sealed for WithinGate<T, MIN, MAX> {}

impl<T: Numeric, const MIN: i128, const MAX: i128> Gate for WithinGate<T, MIN, MAX> {
    const VALID: () = {
        assert!(MIN <= MAX, "Within<MIN, MAX>: MIN must be <= MAX");
        assert!(MIN >= T::MIN_I128, "Within<MIN, MAX>: MIN is below carrier minimum");
        assert!(MAX <= T::MAX_I128, "Within<MIN, MAX>: MAX exceeds carrier maximum");
        assert!(
            T::ALLOWS_ZERO || !(MIN == 0 && MAX == 0),
            "Within<0, 0>: non-zero carrier has no valid value in 0..=0"
        );
    };
}

/// Inclusive integer range predicate `MIN..=MAX`.
pub struct Within<const MIN: i128, const MAX: i128>;

impl<T: Numeric, const MIN: i128, const MAX: i128> Predicate<T> for Within<MIN, MAX> {
    type Error = RangeError<T>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<WithinGate<T, MIN, MAX>>();
        let v = value.to_i128();
        if v < MIN {
            Err(RangeError::BelowMin { value: *value })
        } else if v > MAX {
            Err(RangeError::AboveMax { value: *value })
        } else {
            Ok(())
        }
    }
}

/// Compile-time gate validating `T::MIN <= MIN <= T::MAX`.
pub struct AtLeastGate<T: Numeric, const MIN: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const MIN: i128> Sealed for AtLeastGate<T, MIN> {}

impl<T: Numeric, const MIN: i128> Gate for AtLeastGate<T, MIN> {
    const VALID: () = {
        assert!(MIN >= T::MIN_I128, "AtLeast<MIN>: MIN is below carrier minimum");
        assert!(MIN <= T::MAX_I128, "AtLeast<MIN>: MIN exceeds carrier maximum");
    };
}

/// Lower-bounded integer predicate `MIN..`.
pub struct AtLeast<const MIN: i128>;

impl<T: Numeric, const MIN: i128> Predicate<T> for AtLeast<MIN> {
    type Error = BelowMin<T>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<AtLeastGate<T, MIN>>();
        if value.to_i128() < MIN { Err(BelowMin { value: *value }) } else { Ok(()) }
    }
}

/// Compile-time gate validating `T::MIN <= MAX <= T::MAX`.
pub struct AtMostGate<T: Numeric, const MAX: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const MAX: i128> Sealed for AtMostGate<T, MAX> {}

impl<T: Numeric, const MAX: i128> Gate for AtMostGate<T, MAX> {
    const VALID: () = {
        assert!(MAX >= T::MIN_I128, "AtMost<MAX>: MAX is below carrier minimum");
        assert!(MAX <= T::MAX_I128, "AtMost<MAX>: MAX exceeds carrier maximum");
    };
}

/// Upper-bounded integer predicate `..=MAX`.
pub struct AtMost<const MAX: i128>;

impl<T: Numeric, const MAX: i128> Predicate<T> for AtMost<MAX> {
    type Error = AboveMax<T>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<AtMostGate<T, MAX>>();
        if value.to_i128() > MAX { Err(AboveMax { value: *value }) } else { Ok(()) }
    }
}

/// Compile-time gates validating a constant integer `VAL` against `MIN..=MAX`.
///
/// Used by `#[verin::domain]` Verus `const_new::<N>()` expansions so out-of-range
/// constants fail to compile for both verified and unverified callers.
///
/// ```compile_fail,E0080
/// use verin_core::{Gate, primitive::const_value_gate};
/// const _: () = const_value_gate::u64<{(1 << 63) + 1}, 1, {1 << 63}>::VALID;
/// ```
#[allow(non_camel_case_types)]
pub mod const_value_gate {
    use crate::kernel::Gate;
    use crate::kernel::sealed::Sealed;

    macro_rules! impl_const_value_gates {
        ($($ty:ident),* $(,)?) => {
            $(
                /// Compile-time gate enforcing `MIN <= (VAL as i128) <= MAX`
                /// (and `VAL != 0` when `ALLOWS_ZERO` is `false`).
                #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
                pub struct $ty<
                    const VAL: core::primitive::$ty,
                    const MIN: core::primitive::i128,
                    const MAX: core::primitive::i128,
                    const ALLOWS_ZERO: bool = true,
                >;

                #[cfg(all(feature = "verus", verus_keep_ghost))]
                vstd::prelude::verus! {
                    /// Compile-time gate enforcing `MIN <= (VAL as i128) <= MAX`
                    /// (and `VAL != 0` when `ALLOWS_ZERO` is `false`).
                    pub struct $ty<
                        const VAL: core::primitive::$ty,
                        const MIN: core::primitive::i128,
                        const MAX: core::primitive::i128,
                        const ALLOWS_ZERO: bool = true,
                    >;
                }

                impl<
                    const VAL: core::primitive::$ty,
                    const MIN: core::primitive::i128,
                    const MAX: core::primitive::i128,
                    const ALLOWS_ZERO: bool,
                > Sealed for $ty<VAL, MIN, MAX, ALLOWS_ZERO>
                {}

                impl<
                    const VAL: core::primitive::$ty,
                    const MIN: core::primitive::i128,
                    const MAX: core::primitive::i128,
                    const ALLOWS_ZERO: bool,
                > Gate for $ty<VAL, MIN, MAX, ALLOWS_ZERO>
                {
                    #[allow(clippy::cast_lossless)]
                    const VALID: () = {
                        let v = VAL as core::primitive::i128;
                        assert!(ALLOWS_ZERO || v != 0, "constant value 0 is invalid for non-zero carrier");
                        assert!(v >= MIN, "constant value is below the allowed minimum");
                        assert!(v <= MAX, "constant value exceeds the allowed maximum");
                    };
                }
            )*
        };
    }

    impl_const_value_gates!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);
}

/// Sealed marker for primitive integer types permitted as named `const` range
/// endpoints in `#[verin::domain(...)]`.
///
/// Rejects floats, booleans, and characters at compile time before lowering to
/// `i128` const generics.
#[doc(hidden)]
pub trait IntBoundScalar: Copy + Sealed {
    /// `true` for signed primitive integers; `false` for unsigned ones.
    const IS_SIGNED: bool;
}

macro_rules! impl_int_bound_scalar {
    ($($ty:ty => $signed:expr),* $(,)?) => {
        $(
            impl IntBoundScalar for $ty {
                const IS_SIGNED: bool = $signed;
            }
        )*
    };
}

impl Sealed for u128 {}

impl_int_bound_scalar!(
    i8 => true,
    i16 => true,
    i32 => true,
    i64 => true,
    i128 => true,
    isize => true,
    u8 => false,
    u16 => false,
    u32 => false,
    u64 => false,
    u128 => false,
    usize => false,
);

/// Non-generic helper validating that an unsigned `const` bound did not wrap
/// into a negative `i128` when cast.
const fn assert_int_bound_inner(is_signed: bool, as_i128: i128) {
    assert!(is_signed || as_i128 >= 0, "unsigned const bound exceeds i128::MAX");
}

/// Compile-time guard verifying that a named `const` range endpoint is a
/// primitive integer representable as `i128` without sign wrap.
#[doc(hidden)]
pub const fn assert_int_bound<T: IntBoundScalar>(_val: T, as_i128: i128) {
    assert_int_bound_inner(T::IS_SIGNED, as_i128);
}

/// Sealed compile-time guard asserting that a numeric domain or model field's
/// resolved integer carrier matches the primitive integer suffix written on a
/// bound literal.
#[diagnostic::on_unimplemented(
    message = "integer bound suffix `{S}` does not match carrier `{Self}`",
    label = "use unsuffixed literals or match the carrier's primitive integer type"
)]
pub trait IntSuffixCarrier<S>: Sealed {}

macro_rules! impl_int_suffix_carrier {
    ($($prim:ty => $nz:ty),+ $(,)?) => {
        $(
            impl IntSuffixCarrier<$prim> for $prim {}
            impl IntSuffixCarrier<$prim> for $nz {}
        )+
    };
}

impl_int_suffix_carrier!(
    i8 => core::num::NonZeroI8,
    i16 => core::num::NonZeroI16,
    i32 => core::num::NonZeroI32,
    i64 => core::num::NonZeroI64,
    i128 => core::num::NonZeroI128,
    isize => core::num::NonZeroIsize,
    u8 => core::num::NonZeroU8,
    u16 => core::num::NonZeroU16,
    u32 => core::num::NonZeroU32,
    u64 => core::num::NonZeroU64,
    usize => core::num::NonZeroUsize,
);

impl IntSuffixCarrier<u128> for u128 {}

/// Compile-time assertion that `T` matches primitive integer literal suffix `S`.
#[doc(hidden)]
#[inline]
pub const fn assert_int_suffix_carrier<T: IntSuffixCarrier<S>, S>() {}

/// Non-generic range-cardinality core so every branch is instrumented once
/// rather than per-carrier monomorphization.
const fn numeric_range_cardinality_inner(
    min: i128,
    max: i128,
    carrier_min: i128,
    carrier_max: i128,
    allows_zero: bool,
) -> Option<u128> {
    if min > max || min < carrier_min || max > carrier_max {
        return None;
    }
    let span = max.abs_diff(min);
    if !allows_zero && min <= 0 && 0 <= max { Some(span) } else { span.checked_add(1) }
}

/// Exact number of valid values of integer carrier `T` in `min..=max`, or
/// `None` if the range is invalid or its cardinality exceeds `u128::MAX`.
#[doc(hidden)]
#[inline]
#[must_use]
pub const fn numeric_range_cardinality<T: Numeric>(min: i128, max: i128) -> Option<u128> {
    numeric_range_cardinality_inner(min, max, T::MIN_I128, T::MAX_I128, T::ALLOWS_ZERO)
}

#[cfg(test)]
fn check_conversions(value: i128) {
    macro_rules! check {
        ($($ty:ty),*) => {
            $(
                let expected = <$ty>::try_from(value).ok();
                assert_eq!(<$ty>::from_i128(value), expected);
                assert_eq!(expected.map(Numeric::to_i128), expected.map(|_| value));
                let nonzero = expected.and_then(core::num::NonZero::new);
                assert_eq!(core::num::NonZero::<$ty>::from_i128(value), nonzero);
                assert_eq!(nonzero.map(Numeric::to_i128), nonzero.map(|_| value));
            )*
        };
    }
    check!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod from_i128 {
        #[test]
        fn checks_both_neighbors_of_every_limit() {
            for bits in [0, 7, 8, 15, 16, 31, 32, 63, 64] {
                let power = 1_i128 << bits;
                for limit in [-power, power - 1] {
                    for value in limit - 1..=limit + 1 {
                        super::super::check_conversions(value);
                    }
                }
            }
            for value in [i128::MIN, i128::MIN + 1, i128::MAX - 1, i128::MAX] {
                super::super::check_conversions(value);
            }
        }
    }

    mod assert_int_suffix_carrier {
        use core::num::{
            NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
            NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
        };

        use super::super::assert_int_suffix_carrier;

        #[test]
        fn accepts_matching_integer_and_nonzero_carriers_in_const_and_runtime_contexts() {
            const _: () = assert_int_suffix_carrier::<i8, i8>();
            const _: () = assert_int_suffix_carrier::<NonZeroI8, i8>();
            const _: () = assert_int_suffix_carrier::<i16, i16>();
            const _: () = assert_int_suffix_carrier::<NonZeroI16, i16>();
            const _: () = assert_int_suffix_carrier::<i32, i32>();
            const _: () = assert_int_suffix_carrier::<NonZeroI32, i32>();
            const _: () = assert_int_suffix_carrier::<i64, i64>();
            const _: () = assert_int_suffix_carrier::<NonZeroI64, i64>();
            const _: () = assert_int_suffix_carrier::<i128, i128>();
            const _: () = assert_int_suffix_carrier::<NonZeroI128, i128>();
            const _: () = assert_int_suffix_carrier::<isize, isize>();
            const _: () = assert_int_suffix_carrier::<NonZeroIsize, isize>();
            const _: () = assert_int_suffix_carrier::<u8, u8>();
            const _: () = assert_int_suffix_carrier::<NonZeroU8, u8>();
            const _: () = assert_int_suffix_carrier::<u16, u16>();
            const _: () = assert_int_suffix_carrier::<NonZeroU16, u16>();
            const _: () = assert_int_suffix_carrier::<u32, u32>();
            const _: () = assert_int_suffix_carrier::<NonZeroU32, u32>();
            const _: () = assert_int_suffix_carrier::<u64, u64>();
            const _: () = assert_int_suffix_carrier::<NonZeroU64, u64>();
            const _: () = assert_int_suffix_carrier::<u128, u128>();
            const _: () = assert_int_suffix_carrier::<usize, usize>();
            const _: () = assert_int_suffix_carrier::<NonZeroUsize, usize>();
            assert_int_suffix_carrier::<i32, i32>();
            assert_int_suffix_carrier::<NonZeroI32, i32>();
            assert_int_suffix_carrier::<u16, u16>();
            assert_int_suffix_carrier::<NonZeroU16, u16>();
        }
    }

    use alloc::format;
    use core::error::Error;
    use core::fmt::{self, Display, Formatter};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SyntaxErr(i32);

    impl Display for SyntaxErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "syntax:{0}", self.0)
        }
    }

    impl Error for SyntaxErr {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomainErr(i32);

    impl Display for DomainErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "domain:{0}", self.0)
        }
    }

    impl Error for DomainErr {}

    mod canonical_from_str {
        use core::num::{
            NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
            NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
        };

        use super::{CanonicalFromStr, is_canonical_int_str};

        #[test]
        fn validates_canonical_integer_grammar_and_parses_all_integer_carriers() {
            for good in ["0", "5", "-5", "42", "-128", "100"] {
                assert!(is_canonical_int_str(good), "expected {good:?} to be valid");
            }
            for bad in
                ["", "-", "+5", "05", "005", "00", "+0", "-05", "-0", " 5", "5 ", "1_0", "0x5"]
            {
                assert!(!is_canonical_int_str(bad), "expected {bad:?} to be invalid");
            }
            macro_rules! check_signed {
                ($($ty:ty),+ $(,)?) => {
                    $(
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("0"), Ok(0));
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("-5"), Ok(-5));
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("+5").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("-0").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("05").is_err());
                    )+
                };
            }
            macro_rules! check_unsigned {
                ($($ty:ty),+ $(,)?) => {
                    $(
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("0"), Ok(0));
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("5"), Ok(5));
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("+5").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("05").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("-5").is_err());
                    )+
                };
            }
            macro_rules! check_nz_signed {
                ($($ty:ty),+ $(,)?) => {
                    $(
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("-5").unwrap().get(), -5);
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("0").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("+5").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("-05").is_err());
                    )+
                };
            }
            macro_rules! check_nz_unsigned {
                ($($ty:ty),+ $(,)?) => {
                    $(
                        assert_eq!(<$ty as CanonicalFromStr>::canonical_from_str("5").unwrap().get(), 5);
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("0").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("+5").is_err());
                        assert!(<$ty as CanonicalFromStr>::canonical_from_str("05").is_err());
                    )+
                };
            }
            check_signed!(i8, i16, i32, i64, i128, isize);
            check_unsigned!(u8, u16, u32, u64, usize);
            check_nz_signed!(
                NonZeroI8,
                NonZeroI16,
                NonZeroI32,
                NonZeroI64,
                NonZeroI128,
                NonZeroIsize
            );
            check_nz_unsigned!(NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize);
        }
    }

    mod above_max {
        mod display {
            mod fmt {
                use super::super::super::{AboveMax, format};

                #[test]
                fn formats_rejected_value() {
                    assert_eq!(
                        format!("{}", AboveMax { value: 51_u16 }),
                        "value 51 exceeds the allowed maximum"
                    );
                    assert_eq!(
                        format!("{}", AboveMax { value: -1_i32 }),
                        "value -1 exceeds the allowed maximum"
                    );
                }
            }
        }
    }

    mod at_least {
        mod predicate {
            mod check {
                mod t {
                    use super::super::super::super::{AtLeast, BelowMin, Predicate};

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        assert_eq!(AtLeast::<10>::check(&9_i32), Err(BelowMin { value: 9 }));
                        assert_eq!(AtLeast::<10>::check(&10_i32), Ok(()));
                        assert_eq!(AtLeast::<10>::check(&11_i32), Ok(()));
                    }
                }
            }
        }
    }

    mod at_most {
        mod predicate {
            mod check {
                mod t {
                    use super::super::super::super::{AboveMax, AtMost, Predicate};

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        assert_eq!(AtMost::<50>::check(&49_u16), Ok(()));
                        assert_eq!(AtMost::<50>::check(&50_u16), Ok(()));
                        assert_eq!(AtMost::<50>::check(&51_u16), Err(AboveMax { value: 51 }));
                    }
                }
            }
        }
    }

    mod below_min {
        mod display {
            mod fmt {
                use super::super::super::{BelowMin, format};

                #[test]
                fn formats_rejected_value() {
                    assert_eq!(
                        format!("{}", BelowMin { value: 9_i32 }),
                        "value 9 is below the allowed minimum"
                    );
                    assert_eq!(
                        format!("{}", BelowMin { value: -5_i32 }),
                        "value -5 is below the allowed minimum"
                    );
                }
            }
        }
    }

    mod parse_error {
        mod display {
            mod fmt {
                use super::super::super::{DomainErr, ParseError, SyntaxErr, format};

                #[test]
                fn formats_parse_and_domain_variants() {
                    let parse: ParseError<SyntaxErr, DomainErr> = ParseError::Parse(SyntaxErr(1));
                    let domain: ParseError<SyntaxErr, DomainErr> = ParseError::Domain(DomainErr(2));
                    assert_eq!(format!("{parse}"), "syntax:1");
                    assert_eq!(format!("{domain}"), "domain:2");
                }
            }
        }

        mod error {
            mod source {
                use super::super::super::{DomainErr, Error, ParseError, SyntaxErr, format};

                #[test]
                fn exposes_inner_error_for_both_variants() {
                    let parse: ParseError<SyntaxErr, DomainErr> = ParseError::Parse(SyntaxErr(3));
                    let domain: ParseError<SyntaxErr, DomainErr> = ParseError::Domain(DomainErr(4));
                    assert_eq!(format!("{}", parse.source().unwrap()), "syntax:3");
                    assert_eq!(format!("{}", domain.source().unwrap()), "domain:4");
                }
            }
        }
    }

    mod range_error {
        mod display {
            mod fmt {
                use super::super::super::{RangeError, format};

                #[test]
                fn formats_below_min_and_above_max() {
                    assert_eq!(
                        format!("{}", RangeError::BelowMin { value: 4_i32 }),
                        "value 4 is below the allowed minimum"
                    );
                    assert_eq!(
                        format!("{}", RangeError::AboveMax { value: 11_i32 }),
                        "value 11 exceeds the allowed maximum"
                    );
                }
            }
        }
    }

    mod assert_int_bound {
        use super::super::{assert_int_bound, assert_int_bound_inner};

        #[test]
        fn accepts_signed_and_non_wrapping_unsigned_bounds() {
            assert_int_bound(-128_i8, -128);
            assert_int_bound(255_u8, 255);
            assert_int_bound(i128::MAX as u128, i128::MAX);
            assert_int_bound_inner(true, i128::MIN);
            assert_int_bound_inner(false, 0);
        }

        #[test]
        #[allow(clippy::cast_possible_wrap)]
        #[should_panic(expected = "unsigned const bound exceeds i128::MAX")]
        fn rejects_wrapping_unsigned_bound() {
            assert_int_bound(u128::MAX, u128::MAX as i128);
        }
    }

    mod numeric_range_cardinality {
        use core::num::{NonZeroI8, NonZeroI128, NonZeroU8};

        use super::super::numeric_range_cardinality;

        #[test]
        fn computes_exact_counts_for_signed_unsigned_nonzero_and_invalid_ranges() {
            assert_eq!(numeric_range_cardinality::<u8>(1, 3), Some(3));
            assert_eq!(numeric_range_cardinality::<u8>(0, 10), Some(11));
            assert_eq!(numeric_range_cardinality::<u8>(0, 255), Some(256));
            assert_eq!(numeric_range_cardinality::<u8>(5, 5), Some(1));
            assert_eq!(numeric_range_cardinality::<i8>(-128, 127), Some(256));
            assert_eq!(numeric_range_cardinality::<i128>(i128::MIN, i128::MAX), None);
            assert_eq!(
                numeric_range_cardinality::<i128>(i128::MIN + 1, i128::MAX),
                Some(u128::MAX)
            );

            assert_eq!(numeric_range_cardinality::<NonZeroU8>(1, 3), Some(3));
            assert_eq!(numeric_range_cardinality::<NonZeroU8>(1, 255), Some(255));
            assert_eq!(numeric_range_cardinality::<NonZeroI8>(-2, 2), Some(4));
            assert_eq!(numeric_range_cardinality::<NonZeroI8>(-3, -1), Some(3));
            assert_eq!(numeric_range_cardinality::<NonZeroI8>(1, 3), Some(3));
            assert_eq!(numeric_range_cardinality::<NonZeroI8>(0, 0), Some(0));
            assert_eq!(
                numeric_range_cardinality::<NonZeroI128>(i128::MIN, i128::MAX),
                Some(u128::MAX)
            );

            assert_eq!(numeric_range_cardinality::<u8>(5, 4), None);
            assert_eq!(numeric_range_cardinality::<u8>(-1, 5), None);
            assert_eq!(numeric_range_cardinality::<u8>(0, 256), None);
        }
    }

    mod within {
        mod predicate {
            mod check {
                mod t {
                    use super::super::super::super::{Predicate, RangeError, Within};

                    #[test]
                    fn accepts_inclusive_bounds_and_rejects_outside() {
                        assert_eq!(
                            Within::<5, 10>::check(&4_i32),
                            Err(RangeError::BelowMin { value: 4 })
                        );
                        assert_eq!(Within::<5, 10>::check(&5_i32), Ok(()));
                        assert_eq!(Within::<5, 10>::check(&7_i32), Ok(()));
                        assert_eq!(Within::<5, 10>::check(&10_i32), Ok(()));
                        assert_eq!(
                            Within::<5, 10>::check(&11_i32),
                            Err(RangeError::AboveMax { value: 11 })
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod from_i128 {
        #[test]
        fn agrees_with_checked_narrowing_and_lossless_widening() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::arbitrary::any::<(i128, u64)>(), |(wide, unsigned)| {
                super::super::check_conversions(wide);
                super::super::check_conversions(i128::from(unsigned));
                Ok(())
            })
            .unwrap();
        }
    }

    use alloc::format;
    use core::error::Error;
    use core::fmt::{self, Display, Formatter};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SyntaxErr(i32);

    impl Display for SyntaxErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "syntax:{0}", self.0)
        }
    }

    impl Error for SyntaxErr {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DomainErr(i32);

    impl Display for DomainErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "domain:{0}", self.0)
        }
    }

    impl Error for DomainErr {}

    mod above_max {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{AboveMax, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn includes_value_in_message(value in any::<i32>()) {
                        let err = AboveMax { value };
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("value {value} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod at_least {
        mod predicate {
            mod check {
                mod t {
                    use proptest::prelude::*;

                    use super::super::super::super::{AtLeast, BelowMin, Predicate};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_lower_bound(
                            below in crate::boundary::testing::bounded_int_strategy::<i32>(-1000, 9),
                            above in crate::boundary::testing::bounded_int_strategy::<i32>(10, 1000),
                        ) {
                            prop_assert_eq!(AtLeast::<10>::check(&10), Ok(()));
                            prop_assert_eq!(
                                AtLeast::<10>::check(&below),
                                Err(BelowMin { value: below })
                            );
                            prop_assert_eq!(AtLeast::<10>::check(&above), Ok(()));
                        }
                    }
                }
            }
        }
    }

    mod at_most {
        mod predicate {
            mod check {
                mod t {
                    use proptest::prelude::*;

                    use super::super::super::super::{AboveMax, AtMost, Predicate};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_upper_bound(
                            within in crate::boundary::testing::bounded_int_strategy::<i32>(-1000, 50),
                            above in crate::boundary::testing::bounded_int_strategy::<i32>(51, 1000),
                        ) {
                            prop_assert_eq!(AtMost::<50>::check(&50), Ok(()));
                            prop_assert_eq!(AtMost::<50>::check(&within), Ok(()));
                            prop_assert_eq!(
                                AtMost::<50>::check(&above),
                                Err(AboveMax { value: above })
                            );
                        }
                    }
                }
            }
        }
    }

    mod below_min {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{BelowMin, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn includes_value_in_message(value in any::<i32>()) {
                        let err = BelowMin { value };
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("value {value} is below the allowed minimum")
                        );
                    }
                }
            }
        }
    }

    mod parse_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{DomainErr, ParseError, SyntaxErr, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn delegates_display_for_both_variants(p in any::<i32>(), d in any::<i32>()) {
                        let parse: ParseError<SyntaxErr, DomainErr> =
                            ParseError::Parse(SyntaxErr(p));
                        let domain: ParseError<SyntaxErr, DomainErr> =
                            ParseError::Domain(DomainErr(d));
                        prop_assert_eq!(format!("{parse}"), format!("{}", SyntaxErr(p)));
                        prop_assert_eq!(format!("{domain}"), format!("{}", DomainErr(d)));
                    }
                }
            }
        }

        mod error {
            mod source {
                use proptest::prelude::*;

                use super::super::super::{DomainErr, Error, ParseError, SyntaxErr, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn returns_inner_source_for_both_variants(p in any::<i32>(), d in any::<i32>()) {
                        let parse: ParseError<SyntaxErr, DomainErr> =
                            ParseError::Parse(SyntaxErr(p));
                        let domain: ParseError<SyntaxErr, DomainErr> =
                            ParseError::Domain(DomainErr(d));
                        prop_assert_eq!(
                            format!("{}", parse.source().unwrap()),
                            format!("{}", SyntaxErr(p))
                        );
                        prop_assert_eq!(
                            format!("{}", domain.source().unwrap()),
                            format!("{}", DomainErr(d))
                        );
                    }
                }
            }
        }
    }

    mod range_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{RangeError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_variants(low in any::<i32>(), high in any::<i32>()) {
                        let below = RangeError::BelowMin { value: low };
                        let above = RangeError::AboveMax { value: high };
                        prop_assert_eq!(
                            format!("{below}"),
                            format!("value {low} is below the allowed minimum")
                        );
                        prop_assert_eq!(
                            format!("{above}"),
                            format!("value {high} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod assert_int_bound {
        use proptest::prelude::*;

        use super::super::{assert_int_bound, assert_int_bound_inner};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            #[allow(clippy::cast_possible_wrap)]
            fn accepts_all_signed_and_in_range_unsigned_values(
                signed in any::<i128>(),
                unsigned in 0_u128..=(i128::MAX as u128),
            ) {
                assert_int_bound(signed, signed);
                assert_int_bound(unsigned, unsigned as i128);
                assert_int_bound_inner(true, signed);
                assert_int_bound_inner(false, unsigned as i128);
            }
        }
    }

    mod numeric_range_cardinality {
        use core::num::NonZeroI8;

        use proptest::prelude::*;

        use super::super::numeric_range_cardinality;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_enumerated_count_for_i8_and_nonzero_i8(
                a in -132_i128..=132_i128,
                b in -132_i128..=132_i128,
            ) {
                let valid = a <= b && a >= i128::from(i8::MIN) && b <= i128::from(i8::MAX);
                let expected_i8 = valid.then(|| (a..=b).count() as u128);
                let expected_nz = valid.then(|| (a..=b).filter(|&v| v != 0).count() as u128);
                prop_assert_eq!(numeric_range_cardinality::<i8>(a, b), expected_i8);
                prop_assert_eq!(numeric_range_cardinality::<NonZeroI8>(a, b), expected_nz);
                prop_assert_eq!(numeric_range_cardinality::<i128>(i128::MIN, i128::MAX), None);
                prop_assert_eq!(numeric_range_cardinality::<i8>(10, 5), None);
                prop_assert_eq!(numeric_range_cardinality::<i8>(-200, 0), None);
                prop_assert_eq!(numeric_range_cardinality::<i8>(0, 200), None);
                prop_assert_eq!(numeric_range_cardinality::<NonZeroI8>(-2, 2), Some(4));
                prop_assert_eq!(numeric_range_cardinality::<NonZeroI8>(-3, -1), Some(3));
                prop_assert_eq!(numeric_range_cardinality::<NonZeroI8>(1, 3), Some(3));
            }
        }
    }

    mod canonical_from_str {
        use alloc::format;

        use proptest::prelude::*;

        use super::super::{CanonicalFromStr, is_canonical_int_str};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn round_trips_display_and_rejects_non_canonical_prefixes(x in any::<i64>()) {
                let text = format!("{x}");
                prop_assert!(is_canonical_int_str(&text));
                prop_assert_eq!(i64::canonical_from_str(&text), Ok(x));
                let plus = format!("+{text}");
                prop_assert!(!is_canonical_int_str(&plus));
                prop_assert!(i64::canonical_from_str(&plus).is_err());
                if x >= 0 {
                    let padded = format!("0{text}");
                    prop_assert!(!is_canonical_int_str(&padded));
                    prop_assert!(i64::canonical_from_str(&padded).is_err());
                } else {
                    let padded = format!("-0{}", &text[1..]);
                    prop_assert!(!is_canonical_int_str(&padded));
                    prop_assert!(i64::canonical_from_str(&padded).is_err());
                }
            }
        }
    }

    mod within {
        mod predicate {
            mod check {
                mod t {
                    use proptest::prelude::*;

                    use super::super::super::super::{Predicate, RangeError, Within};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_inclusive_range(
                            below in crate::boundary::testing::bounded_int_strategy::<i32>(-1000, 4),
                            within in crate::boundary::testing::bounded_int_strategy::<i32>(5, 10),
                            above in crate::boundary::testing::bounded_int_strategy::<i32>(11, 1000),
                        ) {
                            prop_assert_eq!(Within::<5, 10>::check(&5), Ok(()));
                            prop_assert_eq!(Within::<5, 10>::check(&10), Ok(()));
                            prop_assert_eq!(
                                Within::<5, 10>::check(&below),
                                Err(RangeError::BelowMin { value: below })
                            );
                            prop_assert_eq!(Within::<5, 10>::check(&within), Ok(()));
                            prop_assert_eq!(
                                Within::<5, 10>::check(&above),
                                Err(RangeError::AboveMax { value: above })
                            );
                        }
                    }
                }
            }
        }
    }
}
