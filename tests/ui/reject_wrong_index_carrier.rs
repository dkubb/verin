//! Compile-fail UI test: `index_below` on non-`usize` integer carriers must
//! fail with a single type mismatch at the inner field.

#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotU32(u32);

#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotIsize(isize);

fn main() {}
