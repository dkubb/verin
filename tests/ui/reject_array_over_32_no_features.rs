fn first(item: &[u8; 33]) -> &u8 {
    &item[0]
}

#[verin::domain(1..=10, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::domain(1..=10, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeDom(u8);

#[verin::domain(len(2), distinct_by(first, wire_key_preserving))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistinctOver32(Vec<[u8; 33]>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOver32 {
    bytes: [u8; 33],
}

#[verin::domain(len(1..=2), no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Over32MissingSchemarsOptOut(Vec<[u8; 33]>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenNoProptest {
    items: [NoProptestDom; 0],
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenNoSerde {
    items: [NoSerdeDom; 0],
}

fn main() {}
