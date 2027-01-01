#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<BTreeMap<String, u8>, verin::LenEntries<1, 4>>,
}

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<Holder>();
}
