use std::collections::BTreeMap;

#[verin::domain(len(1..=2), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSerdeNames(Vec<String>);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct WrappedNoSerde(pub NoSerdeNames);

#[verin::domain(1..=9, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSchemarsDigit(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct WrappedNoSchemars(pub NoSchemarsDigit);

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDigit(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct WrappedNoProptest(pub NoProptestDigit);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L1(pub [u8; 33]);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L2(pub L1);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L3(pub L2);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C1(pub Vec<C2>);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C2(pub Vec<C3>);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C3(pub Option<Box<C1>>, pub &'static str);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[verin_value_bounds(T)]
pub struct ExplicitBound<T>(pub T, pub [u8; 33]);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecLossyOption(pub Option<Option<Box<Self>>>);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecNonJsonMap(pub BTreeMap<Option<u8>, Box<Self>>);

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsingWrappedNoSerde {
    names: WrappedNoSerde,
}

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelUsingWrappedNoSchemars {
    digit: WrappedNoSchemars,
}

#[verin::model(no_serde, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelUsingWrappedNoProptest {
    digit: WrappedNoProptest,
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsingDeepOver32 {
    deep: L3,
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsingCycleBorrowed {
    cycle: C1,
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsingExplicitBound {
    explicit: ExplicitBound<u8>,
}

#[verin::model(no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsingRecContainers {
    lossy: RecLossyOption,
    non_json: RecNonJsonMap,
}

fn main() {}
