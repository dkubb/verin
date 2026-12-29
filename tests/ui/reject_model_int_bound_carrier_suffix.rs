//! Inline `#[verin(...)]` numeric bound suffixes must match the resolved
//! carrier type.

use core::num::NonZeroU16;

type AliasU16 = u16;

#[verin::model(no_serde, no_schemars, no_proptest)]
struct BadModelSuffixes {
    #[verin(1i64..=5)]
    a: i32,
    #[verin(1usize..=5)]
    b: u32,
    #[verin(1u8..=5)]
    c: AliasU16,
    #[verin(1u8..=5)]
    d: NonZeroU16,
    #[verin(..=5u8)]
    e: u16,
    #[verin(1u8..)]
    f: u16,
    #[verin(1..=5u8)]
    g: u16,
}

fn main() {}
