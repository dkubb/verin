#![forbid(unsafe_code)]

use rust_decimal::Decimal;

#[verin::domain(0.01..=100.00, max_scale = 2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Price(Decimal);

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<Price>();
}
