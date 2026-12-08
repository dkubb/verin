//! Fixed-point financial amounts (`UnitPrice`, `TaxRate`) using `Decimal`.
//!
//! Least-power choice: financial quantities must never use binary floats
//! (`f64`). Composing a decimal range with `max_scale = 2` enforces exact
//! cent precision and prevents negative or sub-cent line prices at ingress.

use rust_decimal::Decimal;

/// Positive currency unit price in `0.01..=999_999.99` with at most 2 decimal places.
#[verin::domain(0.01..=999_999.99, max_scale = 2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitPrice(Decimal);

/// Non-negative tax rate in `0.0000..=0.5000` (up to 4 decimal places).
#[verin::domain(0.0..=0.5, max_scale = 4)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaxRate(Decimal);

/// Compute tax-inclusive line total using already-validated operands.
fn total_with_tax(price: UnitPrice, quantity: core::num::NonZeroU16, tax: TaxRate) -> Decimal {
    let subtotal = *price.as_inner() * Decimal::from(quantity.get());
    (subtotal * (Decimal::ONE + *tax.as_inner())).round_dp(2)
}

fn main() {
    let price = UnitPrice::try_new(Decimal::new(1999, 2)).unwrap();
    let tax = TaxRate::try_new(Decimal::new(825, 4)).unwrap(); // 8.25%
    let qty = core::num::NonZeroU16::new(2).unwrap();

    assert_eq!(total_with_tax(price, qty, tax), Decimal::new(4328, 2));

    // Reject zero / negative prices:
    assert_eq!(
        UnitPrice::try_new(Decimal::ZERO).unwrap_err(),
        UnitPriceError::BelowMin {
            value: Decimal::ZERO
        }
    );

    // Reject sub-cent precision (e.g. $19.995):
    let sub_cent = Decimal::new(19_995, 3);
    assert_eq!(
        UnitPrice::try_new(sub_cent).unwrap_err(),
        UnitPriceError::ScaleExceedsMax { actual: 3 }
    );
}
