#[verin::model]
pub struct Leak {
    #[verin(1..=10)]
    pub x: u8,
}

fn main() {}
