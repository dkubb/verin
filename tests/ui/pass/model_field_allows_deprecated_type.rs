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

/// The check reads the deprecated type in generated code, where the field's
/// allowance must still apply.
#[verin::model]
#[verin::check(Odd, "must be odd", exec = Self::odd)]
#[derive(Debug)]
pub struct Checked {
    #[allow(deprecated)]
    f: Old,
    g: u8,
}

impl Checked {
    #[allow(deprecated)]
    const fn odd(_: &Old, g: &u8) -> bool {
        *g % 2 == 1
    }
}

fn main() {}
