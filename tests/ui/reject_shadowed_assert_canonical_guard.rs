//! Regression: a caller-defined `assert!` macro must NOT bypass the
//! compile-time canonicalized-bound guards on shadowed primitive integer
//! aliases in `#[verin::domain]` or `#[verin::model]`.

#[allow(unused_macros)]
macro_rules! assert {
    ($($t:tt)*) => {
        ()
    };
}

#[allow(non_camel_case_types)]
type i8 = i16;

#[allow(non_camel_case_types)]
type u8 = i16;

#[verin::domain(-128..=1, no_proptest)]
struct ShadowedLower(i8);

#[verin::domain(-1..=127, no_proptest)]
struct ShadowedUpper(i8);

#[verin::domain(0..=1, no_proptest)]
struct ShadowedUnsigned(u8);

#[verin::model(no_proptest)]
struct ShadowedModelLower {
    #[verin(-128..=1)]
    n: i8,
}

#[verin::model(no_proptest)]
struct ShadowedModelUpper {
    #[verin(-1..=127)]
    n: i8,
}

fn main() {}
