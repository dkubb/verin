use std::collections::BTreeMap;

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawDateVec(Vec<chrono::NaiveDate>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawDecimalMap(BTreeMap<u8, rust_decimal::Decimal>);

fn main() {}
