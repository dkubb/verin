use std::collections::BTreeMap;

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BorrowedVec(Vec<&'static str>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BorrowedMap(BTreeMap<&'static str, u8>);

fn main() {}
