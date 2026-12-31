//! Compile-fail UI test: integer literal bounds outside a known primitive or
//! `NonZero*` carrier range must fail at the attribute macro rather than in
//! `verin-core` const evaluation.

#[verin::domain(0..=300)]
#[derive(Debug)]
pub struct AboveU8Max(u8);

#[verin::domain(-1..=5)]
#[derive(Debug)]
pub struct BelowU8Min(u8);

#[verin::domain(0..=70000)]
#[derive(Debug)]
pub struct AboveU16Max(u16);

#[verin::domain(-129..=0)]
#[derive(Debug)]
pub struct BelowI8Min(i8);

#[verin::domain(0..=18446744073709551616)]
#[derive(Debug)]
pub struct AboveU64Max(u64);

#[verin::domain(0..=5)]
#[derive(Debug)]
pub struct ZeroOnNonZeroU8(core::num::NonZeroU8);

#[verin::domain(0..=0)]
#[derive(Debug)]
pub struct ZeroSingletonOnNonZeroI8(core::num::NonZeroI8);

#[verin::domain(300..)]
#[derive(Debug)]
pub struct AtLeastAboveU8Max(u8);

#[verin::domain(..=-1)]
#[derive(Debug)]
pub struct AtMostBelowU8Min(u8);

#[verin::model]
#[derive(Debug)]
pub struct BadModelBounds {
    #[verin(0..=300)]
    over: u8,
    #[verin(0..=5)]
    nz: core::num::NonZeroU8,
    #[verin(300..)]
    lo: u8,
    #[verin(..=-1)]
    hi: u8,
}

fn main() {}
