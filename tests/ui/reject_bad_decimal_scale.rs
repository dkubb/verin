#[verin::domain(max_scale = 29)]
#[derive(Debug, Clone, Copy)]
pub struct BadScale(::rust_decimal::Decimal);

fn main() {}
