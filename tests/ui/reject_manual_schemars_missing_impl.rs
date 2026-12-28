use core::time::Duration;
use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingIntSchema(u8);

#[verin::domain(chars(1..=4), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingStrSchema(String);

#[verin::domain(1ms..=5s, manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingDurSchema(Duration);

#[verin::domain(finite, manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissingFloatSchema(f64);

#[verin::domain(len(0..=2), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingVecSchema(Vec<u8>);

#[verin::domain(len_entries(0..=2), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMapSchema(BTreeMap<u8, u8>);

#[verin::closed_set(manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingSetSchema {
    Alpha,
}

#[verin::model(manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingModelSchema {
    #[verin(1..=9)]
    n: u8,
}

fn main() {}
