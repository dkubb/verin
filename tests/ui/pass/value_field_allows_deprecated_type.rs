#![deny(deprecated)]

#[deprecated]
#[verin::domain(1..=3)]
#[derive(Debug)]
pub struct Old(u8);

#[derive(verin::Value)]
pub struct M {
    #[deprecated]
    #[allow(warnings, deprecated)]
    pub f: Old,
    pub g: u8,
}

fn main() {}
