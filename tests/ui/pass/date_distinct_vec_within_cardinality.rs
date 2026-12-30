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

#[verin::domain(len(2..=2), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoTwoDays(Vec<TwoDays>);

#[verin::domain(len(1..=1), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct OneSingleDay(Vec<SingleDay>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeLastTwoDays(Vec<LastTwoDays>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeFirstTwoDays(Vec<FirstTwoDays>);

fn main() {
    let _ = TwoTwoDays::try_new(vec![
        TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(),
        TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap(),
    ])
    .unwrap();
    let _ = OneSingleDay::try_new(vec![
        SingleDay::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(),
    ])
    .unwrap();
    let _: fn(ThreeLastTwoDays, ThreeFirstTwoDays) = |_, _| {};
}
