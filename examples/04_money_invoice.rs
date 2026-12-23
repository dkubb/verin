//! Fixed-point financial amounts (`UnitPrice`, `TaxRate`) using `Decimal`.
//!
//! Least-power choice: financial quantities must never use binary floats
//! (`f64`). Composing a decimal range with `max_scale = 2` enforces exact
//! cent precision on the parsed `Decimal` carrier and prevents negative or
//! sub-cent values.
//!
//! Note on JSON ingress: `verin` validates the already-parsed `Decimal`
//! carrier. `serde_json` passes unquoted integers fitting `i64`/`u64`
//! directly without `f64` rounding, except `-0`, which it reads as the `f64`
//! value `-0.0` (still zero). Unquoted fractions, exponents, and integers
//! outside `i64`/`u64` pass through `f64` before `Decimal` validation runs;
//! quoted JSON strings bypass `f64` altogether. `rust_decimal::Decimal`
//! uses a 96-bit signed mantissa (`|m| <= 2^96 - 1`, holding 28–29 decimal
//! digits depending on magnitude) and a maximum scale of 28: some 29-digit
//! integers are exact while larger integers overflow, and `Decimal::from_str`
//! rounds fractional coefficients exceeding 28 decimal places (including
//! scientific notation before applying the exponent, such as
//! `"0.00000000000000000000000000101e26"` -> `0.10`). Even
//! `"7922816251426433759354395033.6"` can round up to
//! `7922816251426433759354395034` because its coefficient is `2^96`. For exact
//! input, check the canonical fixed-point spelling (no exponent, bounded
//! fractional digits), then require `Decimal::from_str_exact` to succeed before
//! passing the result to `try_new`.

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let amount = Decimal::from_str_exact("19.99").map_err(|err| err.to_string())?;
    let price = UnitPrice::try_new(amount)?;
    let tax = TaxRate::try_new(Decimal::new(825, 4))?; // 8.25%
    let qty = core::num::NonZeroU16::new(2).ok_or("non-zero quantity")?;

    assert_eq!(total_with_tax(price, qty, tax), Decimal::new(4328, 2));

    // Reject zero / negative prices:
    assert_eq!(
        UnitPrice::try_new(Decimal::ZERO),
        Err(UnitPriceError::BelowMin { value: Decimal::ZERO })
    );

    // Reject sub-cent precision (e.g. $19.995):
    let sub_cent = Decimal::new(19_995, 3);
    assert_eq!(UnitPrice::try_new(sub_cent), Err(UnitPriceError::ScaleExceedsMax { actual: 3 }));

    // Quoted JSON decimal strings preserve exact decimal digits through ingress:
    #[cfg(feature = "decimal-serde")]
    {
        let parsed: UnitPrice = serde_json::from_str(r#""19.99""#)?;
        assert_eq!(parsed, price);
        assert!(serde_json::from_str::<UnitPrice>(r#""0.0099999999999999999""#).is_err());
        assert!(serde_json::from_str::<UnitPrice>(r#""999999.99000000001""#).is_err());
    }
    Ok(())
}
