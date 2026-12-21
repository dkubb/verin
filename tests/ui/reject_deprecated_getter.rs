#![deny(deprecated)]

#[verin::model]
#[derive(Debug, Clone, Copy)]
pub struct Model {
    #[cfg_attr(all(), doc = "legacy", cfg_attr(all(), deprecated(note = "use live")))]
    legacy: u8,
    live: u8,
}

fn main() {
    let _ = Model::new(1, 2).legacy();
}
