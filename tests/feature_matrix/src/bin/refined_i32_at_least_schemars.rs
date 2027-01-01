#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<i32, verin::AtLeast<0>>,
}

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<Holder>();
}
