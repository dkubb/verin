#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<u16, verin::AtMost<100>>,
}

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<Holder>();
}
