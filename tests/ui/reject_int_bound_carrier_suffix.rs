//! Suffixed integer domain bounds must match the resolved carrier type.

use core::num::NonZeroU16;

type AliasU16 = u16;
type Decimal = u16;
type Real = f64;

#[verin::domain(1i64..=5, no_serde, no_schemars, no_proptest)]
struct I64OnI32(i32);

#[verin::domain(1usize..=5, no_serde, no_schemars, no_proptest)]
struct UsizeOnU32(u32);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnU16(u16);

#[verin::domain(1..=5u8, no_serde, no_schemars, no_proptest)]
struct U8UpperOnU16(u16);

#[verin::domain(1u8.., no_serde, no_schemars, no_proptest)]
struct U8AtLeastOnU16(u16);

#[verin::domain(..=5u8, no_serde, no_schemars, no_proptest)]
struct U8AtMostOnU16(u16);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnNzU16(NonZeroU16);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnAliasU16(AliasU16);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnBareDecimalAlias(Decimal);

#[verin::domain(1..=5u8, no_serde, no_schemars, no_proptest)]
struct U8UpperOnBareDecimalAlias(Decimal);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnF64(f64);

#[verin::domain(1u8..=5, no_serde, no_schemars, no_proptest)]
struct U8OnRealAlias(Real);

fn main() {}
