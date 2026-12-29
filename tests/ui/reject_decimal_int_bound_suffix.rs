//! Bare `rust_decimal::Decimal` carriers must reject integer-suffixed bounds
//! on both endpoints.

use rust_decimal::Decimal;

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8LowOnBareDecimal(Decimal);

#[verin::domain(1..=5u8, no_serde, no_schemars, no_proptest)]
struct U8HighOnBareDecimal(Decimal);

fn main() {}
