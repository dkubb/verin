use std::collections::BTreeMap;

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::domain(1..=9, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeDom(u8);

#[verin::domain(1..=9, serde_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisabledSerdeDom(u8);

#[verin::domain(1..=9, serde_cfg(true))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnabledSerdeDom(u8);

fn id_key(v: &u8) -> &u8 {
    v
}

#[verin::domain(len(0..=2), distinct_by(id_key))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InMemoryDistinct(Vec<u8>);

#[verin::model(no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchingNoProptest {
    a: NoProptestDom,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoSerde {
    a: NoSerdeDom,
    b: InMemoryDistinct,
    c: Option<NoSerdeDom>,
}

#[verin::model(serde_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchingDisabledSerde {
    a: DisabledSerdeDom,
}

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchingEnabledSerde {
    a: EnabledSerdeDom,
}

#[verin::domain(len(0..=2), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoProptestVec(Vec<NoProptestDom>);

#[verin::domain(len_entries(0..=2), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoProptestMap(BTreeMap<u8, NoProptestDom>);

#[verin::domain(len(0..=2), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoSerdeVec(Vec<NoSerdeDom>);

#[verin::domain(len_entries(0..=2), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingNoSerdeMap(BTreeMap<u8, NoSerdeDom>);

fn main() {}
