#![deny(deprecated)]

#[deprecated]
#[verin::domain(1..=3)]
#[derive(Debug)]
pub struct Old(u8);

#[allow(deprecated)]
#[derive(verin::Value)]
pub struct M {
    #[deprecated]
    pub f: Old,
    pub g: u8,
}

fn main() {}
