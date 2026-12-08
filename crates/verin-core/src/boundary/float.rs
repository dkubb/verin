//! Quarantined IEEE-754 floating-point predicates (`f32` and `f64`).
//!
//! All predicates structurally exclude `NaN` and `±inf` before checking bounds,
//! and encode range bounds as compile-time exact rational pairs `(NUM, DEN)`.

use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};

/// Sealed helper trait exposing finite checks and `f64` widening for `f32`/`f64`.
pub trait FloatCarrier: Sealed + Copy + Debug + Display {
    /// Returns `true` if `self` is `NaN`.
    fn is_nan(self) -> bool;

    /// Returns `true` if `self` is positive or negative infinity.
    fn is_infinite(self) -> bool;

    /// Convert to `f64` without precision loss.
    fn to_f64(self) -> f64;
}

impl Sealed for f32 {}
impl FloatCarrier for f32 {
    #[inline]
    fn is_nan(self) -> bool {
        f32::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f32::is_infinite(self)
    }

    #[inline]
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
}

impl Sealed for f64 {}
impl FloatCarrier for f64 {
    #[inline]
    fn is_nan(self) -> bool {
        f64::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f64::is_infinite(self)
    }

    #[inline]
    fn to_f64(self) -> f64 {
        self
    }
}

/// Error returned by [`Finite`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FiniteError {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
}

impl Display for FiniteError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
        }
    }
}

impl Error for FiniteError {}

/// Predicate requiring a finite floating-point value (neither `NaN` nor `±inf`).
pub struct Finite;

impl<T: FloatCarrier> Predicate<T> for Finite {
    type Error = FiniteError;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        if value.is_nan() {
            return Err(FiniteError::IsNan);
        }
        if value.is_infinite() {
            return Err(FiniteError::IsInfinite);
        }
        Ok(())
    }
}

/// Error returned by [`FloatInRange`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatRangeError<T> {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
    /// Finite value fell below the allowed inclusive minimum.
    BelowMin {
        /// Rejected value.
        value: T,
    },
    /// Finite value exceeded the allowed inclusive maximum.
    AboveMax {
        /// Rejected value.
        value: T,
    },
}

impl<T: Display> Display for FloatRangeError<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
            Self::BelowMin { value } => write!(f, "value {value} is below the allowed minimum"),
            Self::AboveMax { value } => write!(f, "value {value} exceeds the allowed maximum"),
        }
    }
}

impl<T: Debug + Display> Error for FloatRangeError<T> {}

/// Compile-time gate enforcing non-zero denominators and `MIN <= MAX` for
/// [`FloatInRange`].
pub struct FloatRangeGate<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Sealed
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
}

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Gate
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    const VALID: () = {
        assert!(MIN_DEN > 0 && MAX_DEN > 0, "float rational denominator must be > 0");
        assert!(
            (MIN_NUM as i128) * (MAX_DEN as i128) <= (MAX_NUM as i128) * (MIN_DEN as i128),
            "float range requires MIN <= MAX"
        );
    };
}

/// Predicate requiring a finite float in `[MIN_NUM / MIN_DEN, MAX_NUM / MAX_DEN]`.
pub struct FloatInRange<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> Predicate<T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    type Error = FloatRangeError<T>;

    #[inline]
    #[allow(clippy::cast_precision_loss)]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>>();
        if value.is_nan() {
            return Err(FloatRangeError::IsNan);
        }
        if value.is_infinite() {
            return Err(FloatRangeError::IsInfinite);
        }
        let v = value.to_f64();
        let min = (MIN_NUM as f64) / (MIN_DEN as f64);
        let max = (MAX_NUM as f64) / (MAX_DEN as f64);
        if v < min {
            return Err(FloatRangeError::BelowMin { value: *value });
        }
        if v > max {
            return Err(FloatRangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}
