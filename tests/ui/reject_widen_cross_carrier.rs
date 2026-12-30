#[verin::domain(1..=8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TargetU16(u16);

#[verin::domain(2..=4, widens_to(TargetU16))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceU8(u8);

#[verin::domain(0..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TargetU8(u8);

#[verin::domain(0..=5, widens_to(TargetU8))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceI8(i8);

fn main() {}
