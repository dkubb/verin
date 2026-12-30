use std::collections::BTreeMap;
use std::time::Duration;

use verin::{
    Distinct, DistinctBy, DistinctChecker, DuplicateError, DurationAtMost, IndexBelow, NonEmpty,
    Or, Predicate, PredicateSchema, Refined, Schema, StrRule, WireInjective, Within,
    check_distinct_by,
};

#[verin::domain(1..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Code(u8);

#[verin::domain(len(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Names(Vec<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Tag(pub u8);
impl WireInjective for Tag {}
#[cfg(feature = "proptest")]
impl proptest::prelude::Arbitrary for Tag {
    type Parameters = ();
    type Strategy = proptest::strategy::Map<proptest::num::u8::Any, fn(u8) -> Self>;
    fn arbitrary_with((): ()) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        proptest::prelude::any::<u8>().prop_map(Tag)
    }
}

pub struct CertifiedKey;
impl DistinctChecker<u8> for CertifiedKey {
    fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
        check_distinct_by(items, |x| x)
    }
}
#[cfg(feature = "serde")]
impl verin::WireKeyPreserving<u8> for CertifiedKey {}

pub struct CustomSchemaPred;
impl Predicate<u8> for CustomSchemaPred {
    type Error = &'static str;
    fn check(value: &u8) -> Result<(), Self::Error> {
        if *value <= 10 { Ok(()) } else { Err("too large") }
    }
}
impl PredicateSchema<u8> for CustomSchemaPred {
    fn schema() -> Schema {
        Schema::IntInterval { min: 0, max: 10 }
    }
}

#[verin::model(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinedWithinOk {
    value: Refined<u8, Within<1, 10>>,
}

#[verin::model(no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedStrRuleOk {
    text: Refined<String, StrRule<NonEmpty>>,
}

#[verin::model(no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedDistinctOk {
    nums: Refined<Vec<u8>, Distinct>,
    codes: Refined<Vec<Code>, Distinct>,
    tags: Refined<Vec<Tag>, Distinct>,
    groups: Refined<Vec<Names>, Distinct>,
}

#[verin::model(no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedDistinctByCertifiedOk {
    items: Refined<Vec<u8>, DistinctBy<CertifiedKey>>,
}

#[verin::model(no_serde, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinedCustomSchemaOk {
    value: Refined<u8, CustomSchemaPred>,
}

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinedDurationOk {
    timeout: Refined<Duration, DurationAtMost<1_000_000>>,
}

#[verin::domain(len_entries(1..=2), no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedIndexMapOk(BTreeMap<String, Refined<usize, IndexBelow<4>>>);

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, PartialEq, Eq)]
pub struct RefinedNoSerdeOptOut {
    boxed: Refined<Box<str>, StrRule<NonEmpty>>,
    disjunction: Refined<u8, Or<Within<1, 2>, Within<4, 5>>>,
}

fn main() {
    let within = RefinedWithinOk::new(Refined::<u8, Within<1, 10>>::try_new(5).unwrap());
    assert_eq!(*within.value().as_inner(), 5);

    let text = RefinedStrRuleOk::new(
        Refined::<String, StrRule<NonEmpty>>::try_new(String::from("ok")).unwrap(),
    );
    assert_eq!(text.text().as_inner(), "ok");

    let names = Names::try_new(vec![String::from("a")]).unwrap();
    let distinct = RefinedDistinctOk::new(
        Refined::<Vec<u8>, Distinct>::try_new(vec![1, 2]).unwrap(),
        Refined::<Vec<Code>, Distinct>::try_new(vec![Code::const_new::<1>()]).unwrap(),
        Refined::<Vec<Tag>, Distinct>::try_new(vec![Tag(1)]).unwrap(),
        Refined::<Vec<Names>, Distinct>::try_new(vec![names]).unwrap(),
    );
    assert_eq!(distinct.nums().as_inner(), &[1, 2]);
    assert_eq!(distinct.codes().as_inner().len(), 1);
    assert_eq!(distinct.tags().as_inner(), &[Tag(1)]);
    assert_eq!(distinct.groups().as_inner().len(), 1);

    let cert = RefinedDistinctByCertifiedOk::new(
        Refined::<Vec<u8>, DistinctBy<CertifiedKey>>::try_new(vec![3, 4]).unwrap(),
    );
    assert_eq!(cert.items().as_inner(), &[3, 4]);

    let custom = RefinedCustomSchemaOk::new(Refined::<u8, CustomSchemaPred>::try_new(7).unwrap());
    assert_eq!(*custom.value().as_inner(), 7);

    let dur = Refined::<Duration, DurationAtMost<1_000_000>>::try_new(Duration::ZERO).unwrap();
    let model = RefinedDurationOk::new(dur);
    assert_eq!(*model.timeout().as_inner(), Duration::ZERO);

    let mut raw = BTreeMap::new();
    raw.insert(String::from("a"), Refined::<usize, IndexBelow<4>>::try_new(2).unwrap());
    let map = RefinedIndexMapOk::try_new(raw).unwrap();
    assert_eq!(*map.as_inner()["a"].as_inner(), 2);

    let boxed = Refined::<Box<str>, StrRule<NonEmpty>>::try_new("ok".into()).unwrap();
    let disj = Refined::<u8, Or<Within<1, 2>, Within<4, 5>>>::try_new(4).unwrap();
    let opt_out = RefinedNoSerdeOptOut::new(boxed, disj);
    assert_eq!(&**opt_out.boxed().as_inner(), "ok");
    assert_eq!(*opt_out.disjunction().as_inner(), 4);
}
