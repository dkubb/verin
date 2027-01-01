#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<u16, verin::AtMost<100>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
