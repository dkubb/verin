#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<u8, verin::Within<1, 10>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
