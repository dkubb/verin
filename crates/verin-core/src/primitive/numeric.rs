//! Verified integer range predicates (`Within`, `AtLeast`, `AtMost`) with
//! exact atomic error types and compile-time carrier-width gates.

use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};

/// Sealed trait for built-in integers supported by numeric range predicates.
///
/// Covers `i8..=i128`, `isize`, `u8..=u64`, and `usize` (`u128` is excluded
/// because it cannot widen losslessly into `i128`).
pub trait Numeric: Sealed + Value + Copy + Ord + Debug + Display {
    /// Minimum representable value of `Self` as `i128`.
    const MIN_I128: i128;

    /// Maximum representable value of `Self` as `i128`.
    const MAX_I128: i128;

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

impl_numeric!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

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

/// Compile-time gate validating `T::MIN <= MIN <= MAX <= T::MAX`.
pub struct WithinGate<T: Numeric, const MIN: i128, const MAX: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const MIN: i128, const MAX: i128> Sealed for WithinGate<T, MIN, MAX> {}

impl<T: Numeric, const MIN: i128, const MAX: i128> Gate for WithinGate<T, MIN, MAX> {
    const VALID: () = {
        assert!(MIN <= MAX, "Within<MIN, MAX>: MIN must be <= MAX");
        assert!(MIN >= T::MIN_I128, "Within<MIN, MAX>: MIN is below carrier minimum");
        assert!(MAX <= T::MAX_I128, "Within<MIN, MAX>: MAX exceeds carrier maximum");
    };
}

/// Inclusive integer range predicate `MIN..=MAX`.
pub struct Within<const MIN: i128, const MAX: i128>;

impl<T: Numeric, const MIN: i128, const MAX: i128> Predicate<T> for Within<MIN, MAX> {
    type Error = RangeError<T>;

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

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<AtMostGate<T, MAX>>();
        if value.to_i128() > MAX { Err(AboveMax { value: *value }) } else { Ok(()) }
    }
}
