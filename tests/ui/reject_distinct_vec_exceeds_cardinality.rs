use core::num::NonZeroI8;
use core::time::Duration;

const FOUR: usize = 4;

#[verin::domain(1ns..=2ns)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TwoNanos(Duration);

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

#[verin::domain(len(4..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FourOfThree(Vec<Three>);

#[verin::domain(len(FOUR..=FOUR), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConstFourOfThree(Vec<Three>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeBools(Vec<bool>);

#[verin::domain(len(4..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FourTris(Vec<Tri>);

#[verin::domain(len(5..=5), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FiveNonZeroFour(Vec<NonZeroFour>);

#[verin::domain(len(4..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FourOptBools(Vec<Option<bool>>);

#[verin::domain(len(3..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreeTwoNanos(Vec<TwoNanos>);

fn main() {}
