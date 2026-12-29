//! Integer domain bound literals whose value overflows their type suffix or
//! negates an unsigned suffix must fail to compile.

#[verin::domain(300u8..=400)]
struct OverflowU8(u16);

#[verin::domain(-1u8..=5)]
struct NegUnsignedU8(i8);

#[verin::domain(-0u8..=5)]
struct NegZeroU8(i8);

#[verin::domain(-0usize..=5)]
struct NegZeroUsize(isize);

#[verin::domain(128i8..=200)]
struct OverflowI8(i16);

#[verin::domain(-129i8..=0)]
struct UnderflowI8(i16);

fn main() {}
