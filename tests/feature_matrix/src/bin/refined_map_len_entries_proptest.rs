#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<BTreeMap<String, u8>, verin::LenEntries<1, 4>>,
}

fn assert_proptest<T: proptest::arbitrary::Arbitrary>() {
    let _ = proptest::prelude::any::<T>();
}

fn main() {
    assert_proptest::<Holder>();
}
