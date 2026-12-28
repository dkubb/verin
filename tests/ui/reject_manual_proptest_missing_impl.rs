use core::time::Duration;
use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingIntArb(u8);

#[verin::domain(chars(1..=4), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingStrArb(String);

#[verin::domain(1ms..=5s, manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingDurArb(Duration);

#[verin::domain(finite, manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissingFloatArb(f64);

#[verin::domain(len(0..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingVecArb(Vec<u8>);

#[verin::domain(len_entries(0..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMapArb(BTreeMap<u8, u8>);

#[verin::closed_set(manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingSetArb {
    Alpha,
}

#[verin::model(manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingModelArb {
    #[verin(1..=9)]
    n: u8,
}

fn main() {}
