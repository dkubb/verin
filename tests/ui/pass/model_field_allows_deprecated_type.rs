#![deny(deprecated)]

#[deprecated]
#[verin::domain(1..=3)]
#[derive(Debug)]
pub struct Old(u8);

#[verin::model]
#[derive(Debug)]
pub struct M {
    #[deprecated]
    #[allow(deprecated)]
    f: Old,
    g: u8,
}

fn main() {}
