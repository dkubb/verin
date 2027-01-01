#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<i32, verin::AtLeast<0>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
