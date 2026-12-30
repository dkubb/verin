use std::collections::BTreeMap;
use std::time::Duration;

use verin::{DurationAtMost, IndexBelow, NonEmpty, Or, Refined, StrRule, Within};

#[verin::model(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinedDurationModel {
    timeout: Refined<Duration, DurationAtMost<1_000_000>>,
}

#[verin::domain(len_entries(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedIndexMap(BTreeMap<String, Refined<usize, IndexBelow<4>>>);

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, PartialEq, Eq)]
pub struct RefinedStringModel {
    text: Refined<String, NonEmpty>,
}

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, PartialEq, Eq)]
pub struct RefinedBoxedStrModel {
    text: Refined<Box<str>, StrRule<NonEmpty>>,
}

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinedOrModel {
    code: Refined<u8, Or<Within<1, 2>, Within<4, 5>>>,
}

fn main() {}
