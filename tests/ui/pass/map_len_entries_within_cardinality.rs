use core::num::NonZeroU8;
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

#[verin::domain(index_below(3))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Idx3(usize);

#[verin::domain(len_entries(2..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoolMap2(BTreeMap<bool, u8>);

#[verin::domain(len_entries(256..=256))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct U8Map256(BTreeMap<u8, u8>);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TriMap3(BTreeMap<Tri, u8>);

#[verin::domain(len_entries(11..=11))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SmallMap11(BTreeMap<Small, u8>);

#[verin::domain(len_entries(3..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexMap3(BTreeMap<Idx3, u8>);

#[verin::domain(len_entries(255..=255))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NonZeroU8Map255(BTreeMap<NonZeroU8, u8>);

#[verin::domain(len_entries(0..=5))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ZeroToFiveBoolMap(BTreeMap<bool, u8>);

#[verin::domain(len_entries(100..=100))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct StringMap100(BTreeMap<String, u8>);

#[verin::domain(len_entries(4..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenericMap<K, V>(BTreeMap<K, V>);

#[verin::domain(len_entries(2..=2), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoNanosMap2(BTreeMap<TwoNanos, u8>);

mod swapped {
    type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

    #[verin::domain(len_entries(300..=300))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SwappedMap300(BTreeMap<bool, u16>);
}

fn main() {
    let _ = BoolMap2::try_new(BTreeMap::from([(false, 1), (true, 2)])).unwrap();
    let _ = U8Map256::try_new((0_u8..=255).map(|k| (k, k)).collect()).unwrap();
    let _ = TriMap3::try_new(BTreeMap::from([(Tri::A, 1), (Tri::B, 2), (Tri::C, 3)])).unwrap();
    let _ = SmallMap11::try_new((0_u8..=10).map(|k| (Small::try_new(k).unwrap(), k)).collect())
        .unwrap();
    let _ = IndexMap3::try_new((0_usize..3).map(|k| (Idx3::try_new(k).unwrap(), k as u8)).collect())
        .unwrap();
    let _ = NonZeroU8Map255::try_new(
        (1_u8..=255).map(|k| (NonZeroU8::new(k).unwrap(), k)).collect(),
    )
    .unwrap();
    let _ = ZeroToFiveBoolMap::try_new(BTreeMap::new()).unwrap();
    let _ = StringMap100::try_new((0_u8..100).map(|k| (k.to_string(), k)).collect()).unwrap();
    let _ = GenericMap::try_new(BTreeMap::from([(0_u8, 1_u8), (1, 2), (2, 3), (3, 4)])).unwrap();
    let _ = TwoNanosMap2::try_new(BTreeMap::from([
        (TwoNanos::const_from_nanos::<1>(), 1),
        (TwoNanos::const_from_nanos::<2>(), 2),
    ]))
    .unwrap();
    let _ = swapped::SwappedMap300::try_new((0_u16..300).map(|k| (k, k % 2 == 0)).collect())
        .unwrap();
}
