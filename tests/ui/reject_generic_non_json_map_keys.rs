use std::collections::BTreeMap;

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericMap<K, V>(BTreeMap<K, V>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialGenericOptKeyMap<V>(BTreeMap<Option<u8>, V>);

#[verin::domain(len(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericVec<T>(Vec<T>);

#[verin::domain(len(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialGenericVec<V>(Vec<BTreeMap<Option<u8>, V>>);

fn main() {
    let _ = GenericMap::<Option<u8>, u8>::try_new(BTreeMap::new());
    let _ = PartialGenericOptKeyMap::<u8>::try_new(BTreeMap::new());
    let _ = GenericVec::<BTreeMap<Option<u8>, u8>>::try_new(Vec::new());
    let _ = PartialGenericVec::<u8>::try_new(Vec::new());
}
