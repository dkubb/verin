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

fn main() {
    let _ = Composite::new(1).legacy();
}
