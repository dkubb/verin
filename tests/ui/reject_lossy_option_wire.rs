use core::marker::PhantomData;
use std::collections::{BTreeMap, BTreeSet};

#[verin::domain(0..=2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Small(u8);

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct NestedOptionModel {
    oo: Option<Option<Small>>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct UnitOptionModel {
    u: Option<()>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct PhantomOptionModel {
    p: Option<PhantomData<u8>>,
}

#[verin::model(no_proptest)]
#[verin::check(Missing, "required", exec = Option::is_some)]
#[derive(Debug)]
struct CheckedPhantomOption {
    tag: Option<PhantomData<u8>>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct BoxedNestedOptionModel {
    b: Option<Box<Option<Small>>>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct VecNestedOptionModel {
    v: Vec<Option<Option<Small>>>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct MapNestedOptionModel {
    m: BTreeMap<u8, Option<Option<Small>>>,
}

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct SetNestedOptionModel {
    s: BTreeSet<Option<Option<Small>>>,
}

#[verin::domain(len(0..=3))]
#[derive(Debug, PartialEq, Eq)]
struct VecNestedOptionDomain(Vec<Option<Option<Small>>>);

#[verin::domain(len_entries(0..=3))]
#[derive(Debug, PartialEq, Eq)]
struct MapUnitOptionDomain(BTreeMap<u8, Option<()>>);

#[verin::domain(len(0..=3))]
#[derive(Debug, PartialEq, Eq)]
struct GenericList<T>(Vec<T>);

#[verin::model]
#[derive(Debug, PartialEq, Eq)]
struct GenericNestedOptionModel {
    xs: GenericList<Option<Option<Small>>>,
}

fn main() {}
