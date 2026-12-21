//! A caller macro in a `where` clause expanding to `__VerinWireMarker` must
//! keep resolving to the caller's type so lossless generic collection domains
//! still implement `NonNullWire`.

use std::collections::BTreeMap;

pub struct __VerinWireMarker;

pub trait Tagged<Tag> {}
impl Tagged<__VerinWireMarker> for u8 {}

macro_rules! hidden {
    () => {
        __VerinWireMarker
    };
}

#[verin::domain(len_entries(1..=2), no_proptest)]
struct Table<K>(BTreeMap<K, u8>)
where
    K: Tagged<hidden!()>;

#[verin::domain(len(1..=2), no_proptest)]
struct List<T>(Vec<T>)
where
    T: Tagged<hidden!()>;

fn require_non_null<T: verin::NonNullWire>() {}

fn main() {
    require_non_null::<Table<u8>>();
    require_non_null::<List<u8>>();
}
