#![forbid(unsafe_code)]

#[verin::closed_set(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    A,
    B,
}

#[verin::domain(len(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rows<K: verin::ClosedSet>(Vec<verin::TotalMap<K, u8>>);

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<Rows<Slot>>();
}
