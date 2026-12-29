//! Float suffixes on `rust_decimal::Decimal` and `Decimal` type aliases must
//! fail at compile time via `FloatSuffixCarrier`.

use rust_decimal::Decimal;

type Money = Decimal;

#[verin::domain(1.0f64..=5.0f64, no_serde, no_schemars, no_proptest)]
struct F64OnDecimal(Decimal);

#[verin::domain(1.0f64..=5.0f64, no_serde, no_schemars, no_proptest)]
struct F64OnMoneyAlias(Money);

fn main() {}
