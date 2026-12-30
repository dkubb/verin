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

#[verin::domain(len_entries(2..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoDaysMap2(BTreeMap<TwoDays, u8>);

#[verin::domain(len_entries(1..=1))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SingleDayMap1(BTreeMap<SingleDay, u8>);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct LastTwoDaysMap3(BTreeMap<LastTwoDays, u8>);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FirstTwoDaysMap3(BTreeMap<FirstTwoDays, u8>);

fn main() {
    let _ = TwoDaysMap2::try_new(BTreeMap::from([
        (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(), 1),
        (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap(), 2),
    ]))
    .unwrap();
    let _ = SingleDayMap1::try_new(BTreeMap::from([(
        SingleDay::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(),
        1,
    )]))
    .unwrap();
    let _: fn(LastTwoDaysMap3, FirstTwoDaysMap3) = |_, _| {};
}
