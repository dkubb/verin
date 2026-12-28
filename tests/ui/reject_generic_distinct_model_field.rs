use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
struct LossyItem {
    n: u8,
    tag: u8,
}

#[verin::domain(len(0..=3), distinct, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenDistinct<T>(Vec<T>);

#[verin::domain(len(0..=1), distinct, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenDistinctSingle<T>(Vec<T>);

#[verin::domain(distinct, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenDistinctUnbounded<T>(Vec<T>);

#[verin::domain(len(0..=3), distinct, serde_cfg(true), no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenDistinctCfgOn<T>(Vec<T>);

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DirectModel {
    f: GenDistinct<Option<Option<u8>>>,
}

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SingleModel {
    f: GenDistinctSingle<Option<Option<u8>>>,
}

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct UnboundedUnitModel {
    f: GenDistinctUnbounded<Option<()>>,
}

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct CfgOnModel {
    f: GenDistinctCfgOn<Option<Option<u8>>>,
}

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NestedContainersModel {
    opt: Option<GenDistinct<Option<Option<u8>>>>,
    list: Vec<GenDistinct<Option<Option<u8>>>>,
    map: BTreeMap<u8, GenDistinct<LossyItem>>,
}

#[verin::domain(len(0..=2), no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct WrappedVec(Vec<GenDistinct<Option<Option<u8>>>>);

fn main() {}
