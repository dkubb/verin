use chrono::NaiveDate;

#[verin::domain(2026-01-01..=2026-01-02)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoDays(NaiveDate);

#[verin::domain(2026-01-01..=2026-01-01)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SingleDay(NaiveDate);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeTwoDays(Vec<TwoDays>);

#[verin::domain(len(2..=2), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoSingleDays(Vec<SingleDay>);

fn main() {}
