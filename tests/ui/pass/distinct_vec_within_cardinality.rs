use std::borrow::Cow;
use core::num::NonZeroI8;
use core::time::Duration;

const THREE: usize = 3;

#[verin::domain(1ns..=2ns)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoNanos(Duration);

fn cow_rep_key<'a>(value: &'a Cow<'static, bool>) -> &'a u8 {
    match (value, **value) {
        (Cow::Borrowed(_), false) => &0,
        (Cow::Owned(_), false) => &1,
        (Cow::Borrowed(_), true) => &2,
        (Cow::Owned(_), true) => &3,
    }
}

#[verin::domain(1..=3)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Three(u8);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tri {
    A,
    B,
    C,
}

#[verin::domain(-2..=2)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct NonZeroFour(NonZeroI8);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeOfThree(Vec<Three>);

#[verin::domain(len(THREE..=THREE), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConstThreeOfThree(Vec<Three>);

#[verin::domain(len(0..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ZeroToFourOfThree(Vec<Three>);

#[verin::domain(len(2..=2), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoBools(Vec<bool>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeTris(Vec<Tri>);

#[verin::domain(len(4..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FourNonZeroFour(Vec<NonZeroFour>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeOptBools(Vec<Option<bool>>);

#[verin::domain(len(100..=100), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ManyStrings(Vec<String>);

#[verin::domain(len(4..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GenericDistinct<T>(Vec<T>);

#[verin::domain(len(2..=2), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoTwoNanos(Vec<TwoNanos>);

#[verin::domain(len(4..=4), distinct_by(cow_rep_key), no_proptest)]
#[derive(Debug, PartialEq, Eq)]
struct FourDistinctByCowBools(Vec<Cow<'static, bool>>);

fn main() {
    let vals = vec![
        Three::const_new::<1>(),
        Three::const_new::<2>(),
        Three::const_new::<3>(),
    ];
    let _ = ThreeOfThree::try_new(vals.clone()).unwrap();
    let _ = ConstThreeOfThree::try_new(vals).unwrap();
    let _ = ZeroToFourOfThree::try_new(Vec::new()).unwrap();
    let _ = TwoBools::try_new(vec![false, true]).unwrap();
    let _ = ThreeTris::try_new(vec![Tri::A, Tri::B, Tri::C]).unwrap();
    let _ = FourNonZeroFour::try_new(vec![
        NonZeroFour::try_new(NonZeroI8::new(-2).unwrap()).unwrap(),
        NonZeroFour::try_new(NonZeroI8::new(-1).unwrap()).unwrap(),
        NonZeroFour::try_new(NonZeroI8::new(1).unwrap()).unwrap(),
        NonZeroFour::try_new(NonZeroI8::new(2).unwrap()).unwrap(),
    ])
    .unwrap();
    let _ = ThreeOptBools::try_new(vec![None, Some(false), Some(true)]).unwrap();
    let _ = ManyStrings::try_new((0..100).map(|i| i.to_string()).collect()).unwrap();
    let _ = GenericDistinct::try_new(vec![1_u8, 2, 3, 4]).unwrap();
    let _ = TwoTwoNanos::try_new(vec![
        TwoNanos::const_from_nanos::<1>(),
        TwoNanos::const_from_nanos::<2>(),
    ])
    .unwrap();
    let _ = FourDistinctByCowBools::try_new(vec![
        Cow::Borrowed(&false),
        Cow::Owned(false),
        Cow::Borrowed(&true),
        Cow::Owned(true),
    ])
    .unwrap();
}
