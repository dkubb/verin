use std::collections::BTreeMap;

use chrono::NaiveDate;

#[verin::domain(2026-01-01..=2026-01-02)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoDays(NaiveDate);

#[verin::domain(2026-01-01..=2026-01-01)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SingleDay(NaiveDate);

#[verin::domain(+262142-12-30..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct LastTwoDays(NaiveDate);

#[verin::domain(..=-262143-01-02)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FirstTwoDays(NaiveDate);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoundaryDateModelMaps {
    #[verin(len_entries(2..=2))]
    two: BTreeMap<TwoDays, u8>,
    #[verin(len_entries(1..=1))]
    single: BTreeMap<SingleDay, u8>,
    #[verin(len_entries(3..=3))]
    last_two: BTreeMap<LastTwoDays, u8>,
    #[verin(len_entries(3..=3))]
    first_two: BTreeMap<FirstTwoDays, u8>,
}

fn main() {
    let _: fn(BoundaryDateModelMaps) = |_| {};
}
