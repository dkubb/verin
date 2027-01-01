#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<Vec<u8>, verin::LenItems<1, 4>>,
}

fn assert_proptest<T: proptest::arbitrary::Arbitrary>() {
    let _ = proptest::prelude::any::<T>();
}

fn main() {
    assert_proptest::<Holder>();
}
