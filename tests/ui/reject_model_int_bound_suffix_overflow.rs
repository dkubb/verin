//! Inline `#[verin(...)]` numeric bounds must reject integer literal suffix
//! overflow and negated unsigned suffixes.

#[verin::model]
struct OverflowU8 {
    #[verin(300u8..=400)]
    a: u16,
}

#[verin::model]
struct NegUnsignedU8 {
    #[verin(-1u8..=5)]
    b: i8,
}

#[verin::model]
struct NegZeroUsize {
    #[verin(-0usize..=5)]
    c: isize,
}

#[verin::model]
struct OverflowI8 {
    #[verin(..=128i8)]
    d: i16,
}

fn main() {}
