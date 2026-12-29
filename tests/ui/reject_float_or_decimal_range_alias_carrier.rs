//! Float/decimal ranges on an opaque integer type alias must report a clear
//! carrier diagnostic rather than an internal `FloatOrDecimalRange` bound.

type AliasU8 = u8;

#[verin::domain(1.0..=5.0, no_serde, no_schemars, no_proptest)]
struct BadAlias(AliasU8);

fn main() {}
