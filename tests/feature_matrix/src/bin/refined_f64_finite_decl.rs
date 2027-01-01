#![forbid(unsafe_code)]

#[verin::model]
#[derive(Debug, PartialEq)]
struct Holder {
    value: verin::Refined<f64, verin::Finite>,
}

fn main() {
    let _ = core::any::type_name::<Holder>();
}
