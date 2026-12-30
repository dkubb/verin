use std::collections::BTreeMap;

use chrono::NaiveDate;

#[verin::domain(2026-01-01..=2026-01-02)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoDays(NaiveDate);

#[verin::domain(2026-01-01..=2026-01-01)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SingleDay(NaiveDate);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct UninhabitedDateModelMaps {
    #[verin(len_entries(3..=3))]
    two: BTreeMap<TwoDays, u8>,
    #[verin(len_entries(2..=2))]
    single: BTreeMap<SingleDay, u8>,
}

fn main() {}
