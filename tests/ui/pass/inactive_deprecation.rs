#![forbid(deprecated)]

#[verin::model]
#[derive(Debug, Clone, Copy)]
pub struct Checked {
    #[cfg_attr(any(), deprecated)]
    #[verin(1..=3)]
    legacy: u8,
}

#[verin::model]
#[derive(Debug, Clone, Copy)]
pub struct Composite {
    #[cfg_attr(all(), cfg_attr(any(), deprecated))]
    legacy: u8,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Live,
    #[cfg_attr(any(), deprecated)]
    Old,
}

fn main() {
    let _ = Composite::new(1).legacy();
    let _ = Choice::Old;
}
