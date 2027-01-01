#![forbid(unsafe_code)]

use core::time::Duration;

#[verin::model(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CappedDelay {
    delay: verin::Refined<Duration, verin::DurationAtMost<1_000_000>>,
}

fn main() {
    let _ = core::any::type_name::<CappedDelay>();
}
