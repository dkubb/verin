#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[verin::domain(len_entries(1..=1))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexMap(BTreeMap<String, verin::Refined<usize, verin::IndexBelow<4>>>);

fn main() {
    let _ = core::any::type_name::<IndexMap>();
}
