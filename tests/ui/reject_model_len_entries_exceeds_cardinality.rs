use core::time::Duration;
use std::collections::BTreeMap;

#[verin::domain(1ns..=2ns)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoNanos(Duration);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tri {
    A,
    B,
    C,
}

#[verin::domain(0..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Small(u8);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct UninhabitedModelMaps {
    #[verin(len_entries(3..=3))]
    bools: BTreeMap<bool, u8>,
    #[verin(len_entries(257..=257))]
    bytes: BTreeMap<u8, u8>,
    #[verin(len_entries(4..=4))]
    tris: BTreeMap<Tri, u8>,
    #[verin(len_entries(12..=12))]
    smalls: BTreeMap<Small, u8>,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct UninhabitedDurationModelMap {
    #[verin(len_entries(3..=3))]
    nanos: BTreeMap<TwoNanos, u8>,
}

mod swapped {
    type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UninhabitedSwappedModelMap {
        #[verin(len_entries(3..=3))]
        bools: BTreeMap<u16, bool>,
    }
}

fn main() {}
