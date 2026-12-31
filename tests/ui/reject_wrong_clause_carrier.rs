//! Compile-fail UI test: `len`, `distinct`, `len_entries`, `chars`, and
//! integer range clauses on unsupported carriers (both domains and inline model
//! fields) must emit concise wrong-carrier diagnostics instead of cascading
//! internal trait errors.

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct MapWithVecLen(std::collections::BTreeMap<String, u8>);

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct StrWithVecLen(String);

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct SetWithVecLen(std::collections::BTreeSet<u8>);

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct ArrayWithVecLen([u8; 4]);

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct BoxSliceWithVecLen(Box<[u8]>);

#[verin::domain(len(1..=2))]
#[derive(Debug)]
pub struct DequeWithVecLen(std::collections::VecDeque<u8>);

#[verin::domain(distinct)]
#[derive(Debug, Clone, PartialEq)]
pub struct SetWithDistinct(std::collections::BTreeSet<u8>);

#[verin::domain(len_entries(1..=2))]
#[derive(Debug)]
pub struct VecWithMapLen(Vec<u8>);

#[verin::domain(len_entries(1..=2))]
#[derive(Debug)]
pub struct HashMapWithMapLen(std::collections::HashMap<String, u8>);

#[verin::domain(1..=9)]
#[derive(Debug)]
pub struct StringWithIntRange(String);

#[verin::model]
#[derive(Debug)]
pub struct ModelCharsOnU8 {
    #[verin(chars(1..=2))]
    x: u8,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelCharsOnVec {
    #[verin(chars(1..=2))]
    x: Vec<u8>,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelLenOnMap {
    #[verin(len(1..=2))]
    x: std::collections::BTreeMap<String, u8>,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelLenEntriesOnVec {
    #[verin(len_entries(1..=2))]
    x: Vec<u8>,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelIntOnString {
    #[verin(1..=9)]
    x: String,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelIntOnF64 {
    #[verin(0..=9)]
    x: f64,
}

#[verin::model]
#[derive(Debug)]
pub struct ModelDateOnString {
    #[verin(2025-01-01..=2035-12-31)]
    x: String,
}

fn main() {}
