use std::collections::BTreeMap;

#[verin::domain(1..=9, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeDom(u8);

#[verin::domain(1..=9, serde_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisabledSerdeDom(u8);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoSerde {
    w: NoSerdeDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelNestedSerde {
    cfg_off: DisabledSerdeDom,
    opt: Option<NoSerdeDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoSerdeDom>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoSerde(Vec<NoSerdeDom>);

fn main() {}
