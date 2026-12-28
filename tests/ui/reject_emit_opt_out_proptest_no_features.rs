use std::collections::BTreeMap;

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestDom(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotEvenLen;

impl core::fmt::Display for NotEvenLen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("odd")
    }
}

pub struct EvenLen;

impl verin::Predicate<str> for EvenLen {
    type Error = NotEvenLen;

    fn check(value: &str) -> Result<(), Self::Error> {
        if value.len().is_multiple_of(2) { Ok(()) } else { Err(NotEvenLen) }
    }
}

#[verin::domain(non_empty, predicate(EvenLen), error_copy)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomPredNoArb(String);

#[verin::closed_set(no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoProptestSet {
    Alpha,
}

#[verin::model(no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProptestInner {
    #[verin(1..=9)]
    v: u8,
}

#[verin::domain(len(0..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualProptestVec<T>(Vec<T>);

#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNoProptest {
    p: NoProptestDom,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelImplicitAndOtherProptest {
    word: CustomPredNoArb,
    set: NoProptestSet,
    inner: NoProptestInner,
    opt: Option<NoProptestDom>,
    #[verin(len(0..=2))]
    list: Vec<NoProptestDom>,
    #[verin(len_entries(0..=2))]
    map: BTreeMap<u8, NoProptestDom>,
    borrowed_manual: GenericManualProptestVec<&'static str>,
}

#[verin::domain(len(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VecOfNoProptest(Vec<NoProptestDom>);

#[verin::domain(len_entries(0..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapOfNoProptest(BTreeMap<u8, NoProptestDom>);

fn main() {}
