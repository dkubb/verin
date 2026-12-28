use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ManualDigit(u8);

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for ManualDigit {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        (1_u8..=9_u8).prop_map(|n| Self::try_new(n).unwrap()).boxed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotEvenLen;

impl core::fmt::Display for NotEvenLen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("length must be even")
    }
}

pub struct EvenLen;

impl verin::Predicate<str> for EvenLen {
    type Error = NotEvenLen;

    fn check(value: &str) -> Result<(), Self::Error> {
        if value.len().is_multiple_of(2) { Ok(()) } else { Err(NotEvenLen) }
    }
}

#[verin::domain(non_empty, predicate(EvenLen), manual_proptest, error_copy)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvenWord(String);

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for EvenWord {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        proptest::strategy::Just(Self::try_new("ab".to_owned()).unwrap()).boxed()
    }
}

#[verin::closed_set(manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualMode {
    Fast,
}

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for ManualMode {
    type Parameters = ();
    type Strategy = proptest::strategy::Just<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        proptest::strategy::Just(Self::Fast)
    }
}

#[verin::domain(len(1..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualList(Vec<ManualDigit>);

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for ManualList {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        proptest::arbitrary::any::<ManualDigit>()
            .prop_map(|d| Self::try_new(vec![d]).unwrap())
            .boxed()
    }
}

#[verin::domain(1..=9, no_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoProptestDigit(u8);

#[verin::domain(len(1..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualList<T>(Vec<T>);

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for GenericManualList<NoProptestDigit> {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        (1_u8..=9_u8)
            .prop_map(|n| Self::try_new(vec![NoProptestDigit::try_new(n).unwrap()]).unwrap())
            .boxed()
    }
}

#[verin::domain(len_entries(1..=2), manual_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualMap<K, V>(BTreeMap<K, V>);

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for GenericManualMap<u8, NoProptestDigit> {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        (1_u8..=9_u8)
            .prop_map(|n| {
                Self::try_new(BTreeMap::from([(n, NoProptestDigit::try_new(n).unwrap())])).unwrap()
            })
            .boxed()
    }
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultModelWithManualFields {
    digit: ManualDigit,
    word: EvenWord,
    mode: ManualMode,
    list: ManualList,
    generic_list: GenericManualList<NoProptestDigit>,
    generic_map: GenericManualMap<u8, NoProptestDigit>,
    #[verin(len(1..=2))]
    words: Vec<EvenWord>,
    #[verin(len_entries(1..=2))]
    table: BTreeMap<ManualDigit, EvenWord>,
}

#[verin::model(manual_proptest)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualProptestModel {
    #[verin(1..=9)]
    n: u8,
}

#[cfg(feature = "proptest")]
impl proptest::arbitrary::Arbitrary for ManualProptestModel {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;
        (1_u8..=9_u8).prop_map(|n| Self::try_new(n).unwrap()).boxed()
    }
}

fn main() {}
