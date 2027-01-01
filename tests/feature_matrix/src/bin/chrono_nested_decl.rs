#![forbid(unsafe_code)]

use chrono::NaiveDate;

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InlineBooking {
    #[verin(2025-01-01..=2025-12-31)]
    date: NaiveDate,
}

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NestedBooking {
    booking: InlineBooking,
}

fn main() {
    let _ = core::any::type_name::<NestedBooking>();
}
