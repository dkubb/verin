use std::collections::BTreeMap;

#[verin::domain(1..=9, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSchemarsDom(u8);

#[verin::domain(1..=9, schemars_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisabledSchemarsDom(u8);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoSchemars {
    s: NoSchemarsDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelNestedSchemars {
    cfg_off: DisabledSchemarsDom,
    opt: Option<NoSchemarsDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoSchemarsDom>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoSchemars(Vec<NoSchemarsDom>);

fn main() {}
