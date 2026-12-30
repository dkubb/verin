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
struct BoundaryModelMaps {
    #[verin(len_entries(2..=2))]
    bools: BTreeMap<bool, u8>,
    #[verin(len_entries(256..=256))]
    bytes: BTreeMap<u8, u8>,
    #[verin(len_entries(3..=3))]
    tris: BTreeMap<Tri, u8>,
    #[verin(len_entries(11..=11))]
    smalls: BTreeMap<Small, u8>,
    #[verin(len_entries(0..=5))]
    optional_bools: BTreeMap<bool, u8>,
    #[verin(len_entries(100..=100))]
    strings: BTreeMap<String, u8>,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoundaryDurationModelMap {
    #[verin(len_entries(2..=2))]
    nanos: BTreeMap<TwoNanos, u8>,
}

mod swapped {
    type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SwappedModelMap {
        #[verin(len_entries(300..=300))]
        entries: BTreeMap<bool, u16>,
    }
}

fn main() {
    let _ = BoundaryModelMaps::try_new(
        BTreeMap::from([(false, 1), (true, 2)]),
        (0_u8..=255).map(|k| (k, k)).collect(),
        BTreeMap::from([(Tri::A, 1), (Tri::B, 2), (Tri::C, 3)]),
        (0_u8..=10).map(|k| (Small::try_new(k).unwrap(), k)).collect(),
        BTreeMap::new(),
        (0_u8..100).map(|k| (k.to_string(), k)).collect(),
    )
    .unwrap();
    let _ = BoundaryDurationModelMap::try_new(BTreeMap::from([
        (TwoNanos::const_from_nanos::<1>(), 1),
        (TwoNanos::const_from_nanos::<2>(), 2),
    ]))
    .unwrap();
    let _ = swapped::SwappedModelMap::try_new((0_u16..300).map(|k| (k, k % 2 == 0)).collect())
        .unwrap();
}
