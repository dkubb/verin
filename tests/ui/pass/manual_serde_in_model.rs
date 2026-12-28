use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ManualWireDigit(u8);

#[cfg(feature = "serde")]
impl serde::Serialize for ManualWireDigit {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(*self.as_inner())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualWireDigit {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u8::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

fn key_id(x: &u8) -> &u8 {
    x
}

#[verin::domain(len(1..=2), distinct_by(key_id), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualDistinctVec(Vec<u8>);

#[cfg(feature = "serde")]
impl serde::Serialize for ManualDistinctVec {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_inner().serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualDistinctVec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Vec::<u8>::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

#[verin::closed_set(manual_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualWireMode {
    Fast,
}

#[cfg(feature = "serde")]
impl serde::Serialize for ManualWireMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualWireMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(len(1..=2), distinct, manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSerdeVec<T: Ord>(Vec<T>);

#[verin::domain(len_entries(1..=2), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSerdeMap<K, V>(BTreeMap<K, V>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultModelWithManualSerde {
    digit: ManualWireDigit,
    distinct: ManualDistinctVec,
    mode: ManualWireMode,
    #[verin(len(1..=2))]
    digits: Vec<ManualWireDigit>,
    #[verin(len_entries(1..=2))]
    table: BTreeMap<ManualWireDigit, ManualWireMode>,
}

#[verin::model(manual_serde, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualSerdeModel {
    #[verin(1..=9)]
    n: u8,
}

#[cfg(feature = "serde")]
impl serde::Serialize for ManualSerdeModel {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(*self.n())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualSerdeModel {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u8::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

fn main() {}
