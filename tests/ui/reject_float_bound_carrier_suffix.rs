//! Float range bound suffixes must match the resolved float carrier across
//! primitive types, type aliases, and non-float carriers.

type Real = f64;
type MyF = f32;

#[verin::domain(1.0f32..=5.0f32, no_serde, no_schemars, no_proptest)]
struct F32OnF64(f64);

#[verin::domain(1.0..=5.0f32, no_serde, no_schemars, no_proptest)]
struct F32UpperOnF64(f64);

#[verin::domain(1f32..=5, no_serde, no_schemars, no_proptest)]
struct F32OnRealAlias(Real);

#[verin::domain(1.0f64..=5.0f64, no_serde, no_schemars, no_proptest)]
struct F64OnF32Alias(MyF);

#[verin::domain(1f32..=5, no_serde, no_schemars, no_proptest)]
struct F32OnU8(u8);

fn main() {}
