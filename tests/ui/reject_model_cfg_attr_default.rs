#[verin::model]
#[cfg_attr(all(), derive(Default))]
pub struct BadModelCfgAttr {
    #[verin(1..=10)]
    x: u8,
}

fn main() {}
