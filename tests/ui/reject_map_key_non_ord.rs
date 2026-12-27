use std::collections::BTreeMap;

#[verin::domain(len_entries(0..=2), no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq)]
struct FloatKeyMap(BTreeMap<f64, u8>);

fn main() {}
