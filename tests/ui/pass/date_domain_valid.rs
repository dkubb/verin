use std::collections::BTreeMap;

use chrono::NaiveDate;

#[verin::domain(2025-01-01..=2025-12-31)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(NaiveDate);

#[verin::domain(2025-01-01..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FromDay(NaiveDate);

#[verin::domain(..=2025-12-31)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UntilDay(NaiveDate);

#[verin::domain(2025-06-15..=2025-06-15)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SingleDay(NaiveDate);

#[verin::domain(len(0..=2), distinct, serde_cfg(feature = "chrono-serde"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Days(Vec<Day>);

#[verin::model(serde_cfg(feature = "chrono-serde"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    day: Option<Day>,
    #[verin(len(0..=2))]
    days: Vec<Day>,
    #[verin(len_entries(0..=2))]
    index: BTreeMap<Day, SingleDay>,
}

fn main() {
    let day: Day = "2025-06-15".parse().unwrap();
    let from_day: FromDay = "2025-01-01".parse().unwrap();
    let until_day: UntilDay = "2025-12-31".parse().unwrap();
    let single: SingleDay = "2025-06-15".parse().unwrap();
    let distinct = Days::try_new(vec![day]).unwrap();
    let mut index = BTreeMap::new();
    let _ = index.insert(day, single);
    let schedule = Schedule::try_new(Some(day), distinct.into_inner(), index).unwrap();
    assert_eq!(schedule.day().unwrap().to_string(), "2025-06-15");
    assert_eq!(from_day.as_inner().to_string(), "2025-01-01");
    assert_eq!(until_day.into_inner().to_string(), "2025-12-31");
}
