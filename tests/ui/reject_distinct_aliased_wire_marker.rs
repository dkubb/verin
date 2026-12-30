//! Regression: a caller type alias literally named `__VerinWireMarker` must
//! NOT hijack the delegated `WireInjective`/`NonNullWire` marker generic on
//! transparent `Vec` or `BTreeMap` domain wrappers to certify non-injective
//! float wrappers.

use std::collections::BTreeMap;

#[verin::domain(finite, no_proptest)]
#[derive(Debug, PartialEq)]
struct Ratio(f64);

type __VerinWireMarker = Ratio;

#[verin::domain(len(1..=1), no_proptest)]
#[derive(Debug, PartialEq)]
struct WrappedVec(Vec<__VerinWireMarker>);

#[verin::domain(len_entries(1..=1), no_proptest)]
#[derive(Debug, PartialEq)]
struct WrappedMap(BTreeMap<u8, __VerinWireMarker>);

fn require_non_null<T: verin::NonNullWire>() {}

fn main() {
    require_non_null::<WrappedVec>();
    require_non_null::<WrappedMap>();
}
