#![forbid(unsafe_code)]

use core::time::Duration;

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<Duration, verin::DurationAtLeast<1_000_000>>,
}

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<Holder>();
}
