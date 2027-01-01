#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<BTreeMap<String, u8>, verin::LenEntries<1, 4>>,
}

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<Holder>();
}
