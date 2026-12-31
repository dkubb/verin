//! Compile-fail UI test: `#[derive(Clone)]` on a `distinct_by` collection of
//! non-`Copy` items must surface the `try_clone()` diagnostic rather than a
//! bare `Copy` bound failure.

#[verin::model]
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    #[verin(0..=5)]
    id: u8,
    #[verin(0..=50)]
    label: u8,
}

fn item_id(item: &Item) -> &u8 {
    item.id()
}

#[verin::domain(len(1..=5), distinct_by(item_id, wire_key_preserving))]
#[derive(Debug, Clone, PartialEq)]
pub struct Items(Vec<Item>);

fn main() {}
