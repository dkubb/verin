use core::cell::Cell;

#[derive(verin::Value)]
pub enum Message {
    First(Cell<u8>),
    Last(u8),
}

fn main() {}
