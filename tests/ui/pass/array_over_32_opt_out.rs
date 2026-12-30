use std::collections::BTreeMap;

#[verin::domain(1..=10, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSchemarsDom(u8);

#[verin::domain(1..=10, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSerdeDom(u8);

#[verin::domain(1..=10, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[verin::domain(len(1..=2), no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Over32OptOut(Vec<[u8; 33]>);

#[verin::model(no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOver32OptOut {
    bytes: [u8; 33],
}

#[verin::domain(len(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Max32Ok(Vec<[u8; 32]>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenSchemarsOk {
    empty_no_schemars: [NoSchemarsDom; 0],
    empty_lossy_opt: [Option<()>; 0],
    empty_non_json_map: [BTreeMap<Option<u8>, u8>; 0],
}

#[verin::model(no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenOver32NoSerdeOk {
    empty_over32: [[u8; 33]; 0],
    empty_no_serde: [NoSerdeDom; 0],
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenNoProptestOptOut {
    empty_no_proptest: [NoProptestDom; 0],
}

#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroLenBorrowedOptOut {
    empty_borrowed: [&'static str; 0],
}

fn main() {
    let big = Over32OptOut::try_new(vec![[1u8; 33]]).unwrap();
    assert_eq!(big.as_inner().len(), 1);
    let model = ModelOver32OptOut::new([2u8; 33]);
    assert_eq!(model.bytes()[0], 2);
    let ok = Max32Ok::try_new(vec![[3u8; 32]]).unwrap();
    assert_eq!(ok.as_inner()[0][0], 3);
    let z1 = ZeroLenSchemarsOk::new([], [], []);
    assert!(z1.empty_no_schemars().is_empty());
    assert!(z1.empty_lossy_opt().is_empty());
    assert!(z1.empty_non_json_map().is_empty());
    let z2 = ZeroLenOver32NoSerdeOk::new([], []);
    assert!(z2.empty_over32().is_empty());
    assert!(z2.empty_no_serde().is_empty());
    let z3 = ZeroLenNoProptestOptOut::new([]);
    assert!(z3.empty_no_proptest().is_empty());
    let z4 = ZeroLenBorrowedOptOut::new([]);
    assert!(z4.empty_borrowed().is_empty());
}
