//! Regression: a caller type alias literally named `__VerinWireMarker` must
//! NOT hijack the delegated `WireInjective`/`NonNullWire` marker generic on
//! transparent `Vec` or `BTreeMap` domain wrappers to certify lossy `Option<()>`.

use std::collections::BTreeMap;

type __VerinWireMarker = Option<()>;

#[verin::domain(len(1..=1), no_proptest)]
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WrappedVec(Vec<__VerinWireMarker>);

#[verin::domain(len_entries(1..=1), no_proptest)]
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WrappedMap(BTreeMap<u8, __VerinWireMarker>);

fn require_non_null<T: verin::NonNullWire>() {}

fn main() {
    require_non_null::<WrappedVec>();
    require_non_null::<WrappedMap>();
}
