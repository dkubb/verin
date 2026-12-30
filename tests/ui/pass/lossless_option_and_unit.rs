use core::marker::PhantomData;
use std::collections::{BTreeMap, BTreeSet};

#[verin::domain(0..=2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Small(u8);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Inner {
    x: Small,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct LosslessOptionsAndUnits {
    unit: (),
    marker: PhantomData<u8>,
    opt_val: Option<Small>,
    opt_inner: Option<Inner>,
    opt_vec_opt: Option<Vec<Option<Small>>>,
    opt_map_opt: Option<BTreeMap<u8, Option<Small>>>,
    opt_set_opt: Option<BTreeSet<Option<Small>>>,
    opt_result_unit: Option<Result<(), u8>>,
    opt_tuple_opt: Option<(Option<Small>, u8)>,
    opt_array_opt: Option<[Option<Small>; 2]>,
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct InMemoryLossyAllowed {
    oo: Option<Option<Small>>,
    u: Option<()>,
    p: Option<PhantomData<u8>>,
}

#[verin::domain(len(0..=3), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct InMemoryDomainAllowed(Vec<Option<Option<Small>>>);

#[verin::model(serde_cfg(any()), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct InactiveSerdeCfgAllowed {
    oo: Option<Option<Small>>,
}

#[verin::domain(len(0..=3), manual_serde, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenericManualVec<T>(Vec<T>);

#[cfg(feature = "serde")]
impl serde::Serialize for GenericManualVec<Option<Option<Small>>> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let encoded: Vec<u8> = self
            .as_inner()
            .iter()
            .map(|item| match item {
                None => 0,
                Some(None) => 1,
                Some(Some(s)) => s.as_inner() + 2,
            })
            .collect();
        encoded.serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for GenericManualVec<Option<Option<Small>>> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Vec::<u8>::deserialize(deserializer)?;
        let items = raw
            .into_iter()
            .map(|tag| match tag {
                0 => Ok(None),
                1 => Ok(Some(None)),
                n => Small::try_new(n - 2).map(|s| Some(Some(s))).map_err(serde::de::Error::custom),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::try_new(items).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(len_entries(0..=3), manual_serde, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenericManualMap<K, V>(BTreeMap<K, V>);

#[cfg(feature = "serde")]
impl serde::Serialize for GenericManualMap<u8, Option<()>> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let encoded: BTreeMap<u8, bool> =
            self.as_inner().iter().map(|(&k, v)| (k, v.is_some())).collect();
        encoded.serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for GenericManualMap<u8, Option<()>> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = BTreeMap::<u8, bool>::deserialize(deserializer)?;
        let items = raw.into_iter().map(|(k, present)| (k, present.then_some(()))).collect();
        Self::try_new(items).map_err(serde::de::Error::custom)
    }
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelWithGenericManualLosslessCodecs {
    xs: GenericManualVec<Option<Option<Small>>>,
    flags: GenericManualMap<u8, Option<()>>,
}

fn main() {
    let val = Small::const_new::<1>();
    let _model = LosslessOptionsAndUnits::new(
        (),
        PhantomData,
        Some(val),
        Some(Inner::new(val)),
        Some(vec![None, Some(val)]),
        Some(BTreeMap::from([(1, None)])),
        Some(BTreeSet::from([None, Some(val)])),
        Some(Ok(())),
        Some((None, 2)),
        Some([None, Some(val)]),
    );
    let _mem = InMemoryLossyAllowed::new(Some(None), Some(()), Some(PhantomData));
    let _dom = InMemoryDomainAllowed::try_new(vec![None, Some(None)]).unwrap();
    let _cfg = InactiveSerdeCfgAllowed::new(Some(None));
    let _manual = ModelWithGenericManualLosslessCodecs::new(
        GenericManualVec::try_new(vec![None, Some(None), Some(Some(val))]).unwrap(),
        GenericManualMap::try_new(BTreeMap::from([(1, None), (2, Some(()))])).unwrap(),
    );
}
