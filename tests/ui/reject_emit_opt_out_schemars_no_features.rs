use std::collections::BTreeMap;

#[verin::domain(1..=9, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSchemarsDom(u8);

#[verin::domain(1..=9, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeDom(u8);

#[verin::domain(1..=9, schemars_cfg(false))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisabledSchemarsDom(u8);

#[verin::closed_set(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSchemarsSet {
    Alpha,
}

#[verin::model(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSchemarsInner {
    #[verin(1..=9)]
    v: u8,
}

#[verin::domain(chars(1..=4), borrowed = CodeRef)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code(String);

#[verin::domain(len(0..=2), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSchemaVec<T>(Vec<T>);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoSchemars {
    s: NoSchemarsDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOtherSchemars {
    cfg_off: DisabledSchemarsDom,
    set: NoSchemarsSet,
    inner: NoSchemarsInner,
    opt: Option<NoSchemarsDom>,
    #[verin(len(0..=2))]
    list: Vec<NoSchemarsDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoSchemarsDom>,
    unrelated_flag: GenericManualSchemaVec<NoSerdeDom>,
}

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelBorrowedView {
    code: CodeRef<'static>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoSchemars(Vec<NoSchemarsDom>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapOfNoSchemars(BTreeMap<u8, NoSchemarsDom>);

fn main() {}
