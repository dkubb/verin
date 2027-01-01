#![forbid(unsafe_code)]

use core::time::Duration;

#[verin::model(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CappedDelay {
    delay: verin::Refined<Duration, verin::DurationAtMost<1_000_000>>,
}

fn assert_proptest<T: proptest::arbitrary::Arbitrary>() {
    let _ = proptest::prelude::any::<T>();
}

fn main() {
    assert_proptest::<CappedDelay>();
}
