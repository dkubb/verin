use std::cell::Cell;
use std::collections::BTreeMap;

use verin::{LenItems, Refined, TotalMap};

#[verin::domain(len(1..=2), no_serde, no_schemars, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names(Vec<String>);

#[verin::closed_set(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSchemarsSlot {
    A,
    B,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct Wrapped(pub Names);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecursiveWrapped {
    pub names: Names,
    pub next: Option<Box<Self>>,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct OuterWrapped(pub Wrapped);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct MutA {
    pub names: Names,
    pub other: Option<Box<MutB>>,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct MutB {
    pub other: Option<Box<MutA>>,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct WrappedNonJsonMap(pub BTreeMap<Option<u8>, u8>);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NullableWrapper {
    pub maybe: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EmptyBraced {}

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct DerivedUnit;

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct DerivedUnitNewtype(pub ());

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct DerivedOptionNewtype(pub Option<u8>);

// Nested wrappers up to and past the 8-level stratification depth limit.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L1(pub [u8; 33]);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L2(pub L1);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L3(pub L2);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L4(pub L3);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L5(pub L4);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L6(pub L5);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L7(pub L6);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L8(pub L7);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct L9(pub L8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct R1(pub &'static str);
#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct R2(pub R1);
#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct R3(pub R2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct Opt1(pub Option<Option<u8>>);
#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct Opt2(pub Opt1);
#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub struct Opt3(pub Opt2);

// 3-node mutual recursion: C1 -> C2 -> C3 -> C1 + &'static str.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C1(pub Vec<C2>);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C2(pub Vec<C3>);
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct C3(pub Option<Box<C1>>, pub &'static str);

// Non-generic recursive Refined, relative PhantomData with Cell, and TotalMap
// whose key omits schemars (must not leak NO_SCHEMARS through TotalMap).
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct SelfRefined(pub Refined<Vec<Self>, LenItems<1, 2>>);

#[derive(Debug, verin::Value)]
pub struct RelPhantom(pub core::marker::PhantomData<(Self, Cell<u8>)>);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct TotalMapSelf(pub TotalMap<NoSchemarsSlot, Option<Box<Self>>>);

// Explicit #[verin_value_bounds(...)] must still propagate unmentioned field flags.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[verin_value_bounds(T)]
pub struct ExplicitBound<T>(pub T, pub [u8; 33]);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[verin_value_bounds()]
pub struct EmptyExplicitBound(pub [u8; 33]);

// Recursive containers must propagate their own flags at 1 hop.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecArray33(pub [Option<Box<Self>>; 33]);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecLossyOption(pub Option<Option<Box<Self>>>);

#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct RecNonJsonMap(pub BTreeMap<Option<u8>, Box<Self>>);

#[verin::model(no_serde, no_schemars, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOptOut {
    wrapped: Wrapped,
    outer: OuterWrapped,
    recursive: RecursiveWrapped,
    mut_b: MutB,
}

#[verin::model(no_schemars, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelWithOptionalDerivedNullable {
    wrapped: Option<NullableWrapper>,
    braced: Option<EmptyBraced>,
}

fn main() {
    use verin::Value;
    use verin::__private::{
        VALUE_FLAG_BORROWED, VALUE_FLAG_LOSSY_OPTION, VALUE_FLAG_NON_JSON_MAP_KEY,
        VALUE_FLAG_NO_SCHEMARS, VALUE_FLAG_NO_SERDE, VALUE_FLAG_NULLABLE_WIRE,
    };

    assert_eq!(<NullableWrapper as Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<EmptyBraced as Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<DerivedUnit as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NULLABLE_WIRE);
    assert_eq!(<DerivedUnitNewtype as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NULLABLE_WIRE);
    assert_eq!(<DerivedOptionNewtype as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NULLABLE_WIRE);
    assert_eq!(
        <Option<DerivedUnit> as Value>::__VERIN_BOUNDARY_FLAGS,
        VALUE_FLAG_NULLABLE_WIRE | VALUE_FLAG_LOSSY_OPTION
    );
    assert_eq!(<TotalMapSelf as Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<RelPhantom as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NULLABLE_WIRE);
    assert_eq!(<SelfRefined as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NO_SCHEMARS);
    assert_eq!(
        <WrappedNonJsonMap as Value>::__VERIN_BOUNDARY_FLAGS,
        VALUE_FLAG_NON_JSON_MAP_KEY
    );
    assert_eq!(<Wrapped as Value>::__VERIN_BOUNDARY_FLAGS, <Names as Value>::__VERIN_BOUNDARY_FLAGS);
    assert_eq!(
        <OuterWrapped as Value>::__VERIN_BOUNDARY_FLAGS,
        <Names as Value>::__VERIN_BOUNDARY_FLAGS
    );
    assert_eq!(
        <RecursiveWrapped as Value>::__VERIN_BOUNDARY_FLAGS,
        <Names as Value>::__VERIN_BOUNDARY_FLAGS
    );
    assert_eq!(<MutB as Value>::__VERIN_BOUNDARY_FLAGS, <Names as Value>::__VERIN_BOUNDARY_FLAGS);

    let over32 = VALUE_FLAG_NO_SERDE | VALUE_FLAG_NO_SCHEMARS;
    assert_eq!(<L3 as Value>::__VERIN_BOUNDARY_FLAGS, over32);
    assert_eq!(<L8 as Value>::__VERIN_BOUNDARY_FLAGS, over32);
    assert_eq!(<L9 as Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<R3 as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
    assert_eq!(
        <Opt3 as Value>::__VERIN_BOUNDARY_FLAGS,
        VALUE_FLAG_NULLABLE_WIRE | VALUE_FLAG_LOSSY_OPTION
    );
    assert_eq!(<C1 as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
    assert_eq!(<ExplicitBound<u8> as Value>::__VERIN_BOUNDARY_FLAGS, over32);
    assert_eq!(<EmptyExplicitBound as Value>::__VERIN_BOUNDARY_FLAGS, over32);
    assert_eq!(<RecArray33 as Value>::__VERIN_BOUNDARY_FLAGS, over32);
    assert_eq!(
        <RecLossyOption as Value>::__VERIN_BOUNDARY_FLAGS,
        VALUE_FLAG_NULLABLE_WIRE | VALUE_FLAG_LOSSY_OPTION
    );
    assert_eq!(<RecNonJsonMap as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NON_JSON_MAP_KEY);

    let names = Names::try_new(vec![String::from("a")]).unwrap();
    let model = ModelOptOut::new(
        Wrapped(names.clone()),
        OuterWrapped(Wrapped(names.clone())),
        RecursiveWrapped { names, next: None },
        MutB { other: None },
    );
    assert_eq!(model.wrapped().0.as_inner().len(), 1);
    let opt = ModelWithOptionalDerivedNullable::new(
        Some(NullableWrapper { maybe: None }),
        Some(EmptyBraced {}),
    );
    assert!(opt.wrapped().is_some());
    assert!(opt.braced().is_some());
}
