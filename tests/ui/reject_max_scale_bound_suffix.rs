//! `max_scale` expects a `u32` (or unsuffixed) integer literal.

#[verin::domain(max_scale = 2u8)]
struct BadScaleU8(u8);

#[verin::domain(max_scale = 2usize)]
struct BadScaleUsize(u8);

fn main() {}
