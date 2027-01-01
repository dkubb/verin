#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<String, verin::StrRule<verin::NormalRelativePath>>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
