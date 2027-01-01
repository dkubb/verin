#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<String, verin::StrRule<verin::LenChars<1, 8>>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
