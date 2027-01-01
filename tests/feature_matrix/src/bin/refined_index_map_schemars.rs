#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[verin::domain(len_entries(1..=1))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexMap(BTreeMap<String, verin::Refined<usize, verin::IndexBelow<4>>>);

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<IndexMap>();
}
