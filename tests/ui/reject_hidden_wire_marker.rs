//! Regression: a caller macro expanding to `__VerinWireMarker` must not allow
//! a generic `BTreeMap` or `Vec` domain to claim `WireInjective` or
//! `NonNullWire` for a lossy key, value, or element.

use std::collections::BTreeMap;

type __VerinWireMarker = Option<Option<u8>>;

macro_rules! hidden {
    () => {
        __VerinWireMarker
    };
}

#[verin::domain(len_entries(1..=2), no_proptest)]
struct KeyMap<V>(BTreeMap<hidden!(), V>);

#[verin::domain(len_entries(1..=2), no_proptest)]
struct ValueMap<K>(BTreeMap<K, hidden!()>);

#[verin::domain(len(1..=2), no_proptest)]
struct Rows<T: verin::Value>(Vec<(T, hidden!())>);

fn require_wire_injective<T: verin::WireInjective>() {}

fn require_non_null<T: verin::NonNullWire>() {}

fn main() {
    require_wire_injective::<KeyMap<u8>>();
    require_non_null::<KeyMap<u8>>();
    require_wire_injective::<ValueMap<u8>>();
    require_non_null::<ValueMap<u8>>();
    require_wire_injective::<Rows<u8>>();
    require_non_null::<Rows<u8>>();
}
