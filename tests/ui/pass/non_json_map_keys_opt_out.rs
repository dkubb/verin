use core::num::NonZeroU16;
use std::collections::BTreeMap;

#[verin::domain(chars(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TagKey(String);

#[verin::domain(1..=9)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlotKey(u8);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    #[verin(wire = "web")]
    Web,
    #[verin(wire = "api")]
    Api,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct CustomKey(String);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidCharMap(BTreeMap<char, u8>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidBoolMap(BTreeMap<bool, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidIntMap(BTreeMap<NonZeroU16, u8>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidClosedSetMap(BTreeMap<Channel, u8>);

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidKeysModel {
    by_char: BTreeMap<char, u8>,
    by_bool: BTreeMap<bool, u8>,
    by_int: BTreeMap<i32, u8>,
    by_str: BTreeMap<String, u8>,
    by_tag: BTreeMap<TagKey, u8>,
    by_slot: BTreeMap<SlotKey, u8>,
    by_channel: BTreeMap<Channel, u8>,
    by_custom: BTreeMap<CustomKey, u8>,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSerdeNonJsonKeys {
    opt_key: BTreeMap<Option<u8>, u8>,
    tuple_key: BTreeMap<(u8, u8), u8>,
    vec_key: BTreeMap<Vec<u8>, u8>,
    nested: Option<BTreeMap<Option<u8>, u8>>,
}

#[verin::model(serde_cfg(false))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisabledSerdeNonJsonKeys {
    #[verin(len_entries(0..=3))]
    opt_key: BTreeMap<Option<u8>, u8>,
}

#[verin::domain(len_entries(0..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSerdeOptMap(BTreeMap<Option<u8>, u8>);

#[verin::domain(len_entries(0..=3), serde_cfg(false))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisabledSerdeOptMap(BTreeMap<Option<u8>, u8>);

#[verin::domain(len_entries(0..=3), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSerdeOptMap(BTreeMap<Option<u8>, u8>);

#[cfg(feature = "serde")]
impl serde::Serialize for ManualSerdeOptMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pairs: Vec<(Option<u8>, u8)> =
            self.as_inner().iter().map(|(&k, &v)| (k, v)).collect();
        serde::Serialize::serialize(&pairs, serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualSerdeOptMap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pairs: Vec<(Option<u8>, u8)> = serde::Deserialize::deserialize(deserializer)?;
        let map: BTreeMap<Option<u8>, u8> = pairs.into_iter().collect();
        Self::try_new(map).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(len_entries(0..=3), manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSerdeMap<K, V>(BTreeMap<K, V>);

#[cfg(feature = "serde")]
impl serde::Serialize for GenericManualSerdeMap<Option<u8>, u8> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pairs: Vec<(Option<u8>, u8)> =
            self.as_inner().iter().map(|(&k, &v)| (k, v)).collect();
        serde::Serialize::serialize(&pairs, serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for GenericManualSerdeMap<Option<u8>, u8> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pairs: Vec<(Option<u8>, u8)> = serde::Deserialize::deserialize(deserializer)?;
        let map: BTreeMap<Option<u8>, u8> = pairs.into_iter().collect();
        Self::try_new(map).map_err(serde::de::Error::custom)
    }
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultModelWithManualMap {
    manual: ManualSerdeOptMap,
    generic_manual: GenericManualSerdeMap<Option<u8>, u8>,
}

#[verin::model(manual_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSerdeModelWithOptMap {
    raw: BTreeMap<Option<u8>, u8>,
}

#[cfg(feature = "serde")]
impl serde::Serialize for ManualSerdeModelWithOptMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pairs: Vec<(Option<u8>, u8)> = self.raw().iter().map(|(&k, &v)| (k, v)).collect();
        serde::Serialize::serialize(&pairs, serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ManualSerdeModelWithOptMap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pairs: Vec<(Option<u8>, u8)> = serde::Deserialize::deserialize(deserializer)?;
        Ok(Self::new(pairs.into_iter().collect()))
    }
}

#[verin::domain(len_entries(0..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericNoSerdeMap<K, V>(BTreeMap<K, V>);

#[verin::domain(len_entries(0..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialNoSerdeOptMap<V>(BTreeMap<Option<u8>, V>);

#[verin::domain(len(0..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericNoSerdeVec<T>(Vec<T>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidGenericMap<K, V>(BTreeMap<K, V>);

mod swapped_alias {
    type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Entries<K>(BTreeMap<Option<u8>, K>);

    pub fn exercise() {
        let _ = Entries::<String>::try_new(BTreeMap::from([(String::from("k"), Some(1))]));
    }
}

fn main() {
    let _ = GenericNoSerdeMap::<Option<u8>, u8>::try_new(BTreeMap::new());
    let _ = PartialNoSerdeOptMap::<u8>::try_new(BTreeMap::new());
    let _ = GenericNoSerdeVec::<BTreeMap<Option<u8>, u8>>::try_new(Vec::new());
    let _ = ValidGenericMap::<String, u8>::try_new(BTreeMap::new());
    swapped_alias::exercise();
}
