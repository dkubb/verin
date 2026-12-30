use core::time::Duration;
use std::collections::{BTreeMap, BTreeSet};

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct InnerModel {
    #[verin(1..=9)]
    id: u8,
}

#[verin::domain(1ms..=5s)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timeout(Duration);

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BoundedList(Vec<u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericMap<K, V>(BTreeMap<K, V>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDirectNonJsonKeys {
    opt_key: BTreeMap<Option<u8>, u8>,
    tuple_key: BTreeMap<(u8, u8), u8>,
    vec_key: BTreeMap<Vec<u8>, u8>,
    array_key: BTreeMap<[u8; 2], u8>,
    set_key: BTreeMap<BTreeSet<u8>, u8>,
    map_key: BTreeMap<BTreeMap<u8, u8>, u8>,
    result_key: BTreeMap<Result<u8, u8>, u8>,
    unit_key: BTreeMap<(), u8>,
    duration_key: BTreeMap<Duration, u8>,
    model_key: BTreeMap<InnerModel, u8>,
    generic_map: GenericMap<Option<u8>, u8>,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelNestedNonJsonKeys {
    #[verin(len_entries(0..=3))]
    inline_opt: BTreeMap<Option<u8>, u8>,
    opt_map: Option<BTreeMap<Option<u8>, u8>>,
    vec_map: Vec<BTreeMap<(u8, u8), u8>>,
    nested_map: BTreeMap<String, BTreeMap<Vec<u8>, u8>>,
}

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptKeyMap(BTreeMap<Option<u8>, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TupleKeyMap(BTreeMap<(u8, u8), u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecKeyMap(BTreeMap<Vec<u8>, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeoutKeyMap(BTreeMap<Timeout, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListKeyMap(BTreeMap<BoundedList, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelKeyMap(BTreeMap<InnerModel, u8>);

#[verin::domain(len(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfOptKeyMap(Vec<BTreeMap<Option<u8>, u8>>);

fn main() {}
