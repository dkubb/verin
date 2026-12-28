use std::collections::BTreeMap;

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoProptest {
    p: NoProptestDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelNestedProptest {
    opt: Option<NoProptestDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoProptestDom>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoProptest(Vec<NoProptestDom>);

fn main() {}
