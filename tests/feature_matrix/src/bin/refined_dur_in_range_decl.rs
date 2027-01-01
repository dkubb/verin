#![forbid(unsafe_code)]

use core::time::Duration;

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<Duration, verin::DurationInRange<1_000_000, 5_000_000_000>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
