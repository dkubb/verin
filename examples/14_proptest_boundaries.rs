//! Constructive `proptest` generation, boundary matrices, and totality checks.
//!
//! Least-power choice: because ingress normalization (`trim`, `ascii_uppercase`)
//! is separated from the pure carried invariant, `proptest` generates admissible
//! values constructively WITH ZERO REJECTION LOOPS and works seamlessly even
//! when `trim` is combined with `chars(3..=8)`.

use verin::testing::{assert_boundaries, prop_total};

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Normalized flight code (`trim` + `ascii_uppercase` + `3..=8` chars).
#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(3..=8),
    each_char(ascii_uppercase | ascii_digit),
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightCode(String);

fn apply_discount(rate: DiscountRate, price_cents: u64) -> u64 {
    let pct = u128::from(*rate.as_inner());
    let discount = u64::try_from(u128::from(price_cents) * pct / 100).unwrap_or(price_cents);
    price_cents - discount
}

fn main() {
    // 1. One-line boundary test matrix derived directly from each type's `Schema`:
    //    checks min, min-1, max, max+1, edge chars, and schema-vs-runtime agreement.
    assert_boundaries::<DiscountRate>();
    assert_boundaries::<FlightCode>();

    // 2. Constructive property test: every generated `(DiscountRate, u64)` is
    //    guaranteed valid (no rejection sampling) and `apply_discount` never panics.
    prop_total(
        proptest::prelude::any::<(DiscountRate, u64)>(),
        |(rate, price)| {
            let discounted = apply_discount(rate, price);
            assert!(discounted <= price);
        },
    );
}
