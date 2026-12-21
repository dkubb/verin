#![deny(deprecated)]

#[deprecated]
#[verin::domain(1..=3)]
#[derive(Debug)]
pub struct Old(u8);

#[allow(deprecated)]
#[verin::model]
#[derive(Debug)]
pub struct M {
    #[deprecated]
    f: Old,
    g: u8,
}

fn main() {}
