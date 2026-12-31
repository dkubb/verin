//! Compile-fail UI test: reversed `Decimal` literal ranges must fail at the
//! attribute macro rather than in `verin-core` const evaluation.

#[verin::domain(1.00..=0.00, max_scale = 2)]
#[derive(Debug)]
pub struct ReversedDecimal(rust_decimal::Decimal);

fn main() {}
