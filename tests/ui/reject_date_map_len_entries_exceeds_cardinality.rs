use std::collections::BTreeMap;

use chrono::NaiveDate;

#[verin::domain(2026-01-01..=2026-01-02)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoDays(NaiveDate);

#[verin::domain(2026-01-01..=2026-01-01)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SingleDay(NaiveDate);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoDaysMap3(BTreeMap<TwoDays, u8>);

#[verin::domain(len_entries(2..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SingleDayMap2(BTreeMap<SingleDay, u8>);

fn main() {}
