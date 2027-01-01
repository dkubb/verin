#![forbid(unsafe_code)]

use chrono::NaiveDate;

#[verin::domain(2025-01-01..=2025-12-31)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Day(NaiveDate);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OptionalDayModel {
    day: Option<Day>,
}

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<OptionalDayModel>();
}
