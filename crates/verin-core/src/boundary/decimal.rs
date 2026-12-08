//! Quarantined `rust_decimal::Decimal` range and scale predicates.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

use rust_decimal::Decimal;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};
use crate::primitive::numeric::RangeError;

impl Value for Decimal {}

/// Maximum scale supported by `rust_decimal::Decimal`.
pub const DECIMAL_MAX_SCALE: u32 = 28;

pub(crate) const fn pow10(exp: u32) -> i128 {
    let mut acc: i128 = 1;
    let mut i = 0;
    while i < exp {
        acc *= 10;
        i += 1;
    }
    acc
}

pub(crate) const fn decimal_le(a_mant: i128, a_scale: u32, b_mant: i128, b_scale: u32) -> bool {
    let a_div = pow10(a_scale);
    let b_div = pow10(b_scale);
    let a_int = a_mant / a_div;
    let b_int = b_mant / b_div;
    let a_frac = (a_mant % a_div) * pow10(DECIMAL_MAX_SCALE - a_scale);
    let b_frac = (b_mant % b_div) * pow10(DECIMAL_MAX_SCALE - b_scale);
    a_int < b_int || (a_int == b_int && a_frac <= b_frac)
}

/// Compile-time gate validating `DecimalInRange` scales and ordering.
pub struct DecimalRangeGate<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Sealed
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
}

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Gate
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    const VALID: () = {
        assert!(
            MIN_SCALE <= DECIMAL_MAX_SCALE && MAX_SCALE <= DECIMAL_MAX_SCALE,
            "decimal scale must be <= 28"
        );
        assert!(
            decimal_le(MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE),
            "decimal range requires MIN <= MAX"
        );
    };
}

/// Predicate requiring `min <= decimal <= max` using exact fixed-point bounds.
pub struct DecimalInRange<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    Predicate<Decimal> for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    type Error = RangeError<Decimal>;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        let min = Decimal::from_i128_with_scale(MIN_MANT, MIN_SCALE);
        let max = Decimal::from_i128_with_scale(MAX_MANT, MAX_SCALE);
        if *value < min {
            return Err(RangeError::BelowMin { value: *value });
        }
        if *value > max {
            return Err(RangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}

/// Error returned when a [`Decimal`] exceeds the allowed fractional scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecimalScaleError {
    /// Observed decimal scale (number of fractional digits).
    pub actual: u32,
}

impl Display for DecimalScaleError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "decimal scale {} exceeds allowed maximum", self.actual)
    }
}

impl Error for DecimalScaleError {}

/// Compile-time gate enforcing `MAX_SCALE <= 28`.
pub struct DecimalScaleGate<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Sealed for DecimalScaleGate<MAX_SCALE> {}

impl<const MAX_SCALE: u32> Gate for DecimalScaleGate<MAX_SCALE> {
    const VALID: () = {
        assert!(MAX_SCALE <= DECIMAL_MAX_SCALE, "decimal max_scale must be <= 28");
    };
}

/// Predicate requiring `value.scale() <= MAX_SCALE`.
pub struct DecimalMaxScale<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Predicate<Decimal> for DecimalMaxScale<MAX_SCALE> {
    type Error = DecimalScaleError;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalScaleGate<MAX_SCALE>>();
        let actual = value.scale();
        if actual > MAX_SCALE {
            return Err(DecimalScaleError { actual });
        }
        Ok(())
    }
}
