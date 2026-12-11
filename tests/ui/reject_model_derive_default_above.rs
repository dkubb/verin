#[derive(Debug, Default)]
#[verin::model]
pub struct BadModelAbove {
    #[verin(1..=10)]
    x: u8,
}

fn main() {}
