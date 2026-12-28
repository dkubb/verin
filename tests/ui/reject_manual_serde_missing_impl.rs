use core::time::Duration;
use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingBothIntSerde(u8);

#[verin::domain(chars(1..=4), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingDeStr(String);

impl serde::Serialize for MissingDeStr {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

#[verin::domain(1ms..=5s, manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingSerDur(Duration);

impl<'de> serde::Deserialize<'de> for MissingSerDur {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::try_new(Duration::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(finite, manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissingBothFloatSerde(f64);

#[verin::domain(len(0..=2), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingDeVec(Vec<u8>);

impl serde::Serialize for MissingDeVec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.as_inner().serialize(s)
    }
}

#[verin::domain(len_entries(0..=2), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingSerMap(BTreeMap<u8, u8>);

impl<'de> serde::Deserialize<'de> for MissingSerMap {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::try_new(BTreeMap::<u8, u8>::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[verin::closed_set(manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingSerSet {
    Alpha,
}

impl<'de> serde::Deserialize<'de> for MissingSerSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[verin::model(manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingDeModel {
    #[verin(1..=9)]
    n: u8,
}

impl serde::Serialize for MissingDeModel {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u8(*self.n())
    }
}

fn main() {}
