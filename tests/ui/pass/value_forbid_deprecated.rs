#![forbid(deprecated)]

#[derive(verin::Value)]
pub struct Named {
    #[deprecated]
    pub old: u8,
}

#[derive(verin::Value)]
pub struct Tuple(#[deprecated] pub u8);

#[derive(verin::Value)]
pub enum Choice {
    #[deprecated]
    Old,
    Tuple(#[deprecated] u8),
    Named { #[deprecated] old: u8 },
}

fn main() {}
