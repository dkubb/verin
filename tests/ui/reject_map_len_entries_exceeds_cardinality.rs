use core::num::NonZeroU8;
use core::time::Duration;
use std::collections::BTreeMap;

const TWELVE: usize = 12;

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

#[verin::domain(index_below(3))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Idx3(usize);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoolMap3(BTreeMap<bool, u8>);

#[verin::domain(len_entries(257..=257))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct U8Map257(BTreeMap<u8, u8>);

#[verin::domain(len_entries(4..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TriMap4(BTreeMap<Tri, u8>);

#[verin::domain(len_entries(12..=12))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SmallMap12(BTreeMap<Small, u8>);

#[verin::domain(len_entries(TWELVE..=TWELVE))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConstSmallMap12(BTreeMap<Small, u8>);

#[verin::domain(len_entries(4..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexMap4(BTreeMap<Idx3, u8>);

#[verin::domain(len_entries(256..=256))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NonZeroU8Map256(BTreeMap<NonZeroU8, u8>);

#[verin::domain(len_entries(3..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoNanosMap3(BTreeMap<TwoNanos, u8>);

mod swapped {
    type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

    #[verin::domain(len_entries(3..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SwappedBoolMap3(BTreeMap<u16, bool>);
}

fn main() {}
