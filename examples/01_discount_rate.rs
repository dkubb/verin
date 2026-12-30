//! Bounded integer domain type (`DiscountRate`) and total arithmetic.
//!
//! Least-power choice: `u8` already bounds the lower end at `0`, so
//! `..=100` (equivalent to `0..=100` on `u8`) narrows the upper end to
//! the exact percentage domain with a single reachable error variant.

use core::str::FromStr;

/// Percentage discount in `0..=100`.
///
/// Generates:
/// - `DiscountRate::try_new(u8) -> Result<Self, DiscountRateError>` (`const fn`)
/// - `DiscountRate::const_new::<const N: u8>() -> Self` (compile-time checked)
/// - `FromStr`, `TryFrom<u8>`, `Display`, `AsRef<u8>`, `as_inner`, `into_inner`
/// - `DiscountRateError::AboveMax { value: u8 }` (zero dead variants)
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiscountRate(u8);

impl DiscountRate {
    /// Default promotional discount validated at compile time (zero `.unwrap()`).
    pub const STANDARD_PROMO: Self = Self::const_new::<15>();
}

/// Apply a discount to `price_cents` without re-checking `rate <= 100`.
///
/// The type guarantees `0 <= rate <= 100`, so `discount <= price_cents`
/// and the subtraction cannot underflow.
fn apply_discount(rate: DiscountRate, price_cents: u64) -> u64 {
    let pct = u128::from(*rate.as_inner());
    let discount = u64::try_from(u128::from(price_cents) * pct / 100).unwrap_or(price_cents);
    price_cents - discount
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Compile-time constant: editing `15` to `101` is a compile error.
    let promo = DiscountRate::STANDARD_PROMO;
    assert_eq!(apply_discount(promo, 100), 85);
    assert_eq!(apply_discount(promo, u64::MAX), 15_679_732_462_653_118_873);

    // Runtime construction from an external integer or string (CLI / query param).
    let half_off = DiscountRate::try_new(50)?;
    let parsed = DiscountRate::from_str("50")?;
    assert_eq!(half_off, parsed);
    assert_eq!(half_off.to_string(), "50");

    // Exhaustive error matching: only `AboveMax` exists because `u8` cannot go below 0.
    assert_eq!(DiscountRate::try_new(101), Err(DiscountRateError::AboveMax { value: 101 }));
    Ok(())
}
