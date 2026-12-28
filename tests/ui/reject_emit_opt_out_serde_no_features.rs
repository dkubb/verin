use std::collections::BTreeMap;

#[verin::domain(1..=9, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoSerdeDom(u8);

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::domain(1..=9, no_proptest, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoPropOrSerdeDom(u8);

#[verin::domain(1..=9, serde_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisabledSerdeDom(u8);

#[verin::closed_set(no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSerdeSet {
    Alpha,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeInner {
    #[verin(1..=9)]
    v: u8,
}

fn id_key(v: &u8) -> &u8 {
    v
}

#[verin::domain(len(0..=2), distinct_by(id_key))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InMemoryDistinct(Vec<u8>);

#[verin::domain(len(0..=2), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSerdeVec<T>(Vec<T>);

#[verin::domain(len(0..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualProptestVec<T>(Vec<T>);

#[verin::domain(len_entries(0..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualProptestMap<K, V>(BTreeMap<K, V>);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoSerde {
    w: NoSerdeDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOtherSerde {
    cfg_off: DisabledSerdeDom,
    set: NoSerdeSet,
    inner: NoSerdeInner,
    distinct: InMemoryDistinct,
    opt: Option<NoSerdeDom>,
    #[verin(len(0..=2))]
    list: Vec<NoSerdeDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoSerdeDom>,
    unrelated_flag: GenericManualSerdeVec<NoProptestDom>,
    mixed_proptest_map: GenericManualProptestMap<NoSerdeDom, NoProptestDom>,
    mixed_proptest_vec: GenericManualProptestVec<NoPropOrSerdeDom>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoSerde(Vec<NoSerdeDom>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapOfNoSerde(BTreeMap<u8, NoSerdeDom>);

fn main() {}
