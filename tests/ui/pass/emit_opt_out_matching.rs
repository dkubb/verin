use std::collections::BTreeMap;

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::model(no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchingNoProptest {
    a: NoProptestDom,
}

#[verin::domain(len(0..=2), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoProptestVec(Vec<NoProptestDom>);

#[verin::domain(len_entries(0..=2), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoProptestMap(BTreeMap<u8, NoProptestDom>);

fn main() {}
