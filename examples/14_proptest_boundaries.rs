//! Constructive `proptest` generation, boundary matrices, and totality checks.
//!
//! Least-power choice: because ingress normalization (`trim`, `ascii_uppercase`)
//! is separated from the pure carried invariant, `proptest` generates admissible
//! values constructively WITH ZERO REJECTION LOOPS and works seamlessly even
//! when `trim` is combined with `chars(3..=8)`.

use verin::testing::{prop_total, try_assert_boundaries};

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
    // Check numeric endpoints, midpoint, and representable neighbors.
    assert!(try_assert_boundaries::<DiscountRate>());

    // Trimming makes the flight code schema opaque; check normalization explicitly.
    assert!(!try_assert_boundaries::<FlightCode>());
    assert!(FlightCode::try_new(" ab1 ".to_owned()).is_ok_and(|code| code.as_inner() == "AB1"));
    assert!(FlightCode::try_new(" ab ".to_owned()).is_err());

    // 2. Constructive property test: every generated `(DiscountRate, u64)` is
    //    guaranteed valid (no rejection sampling) and `apply_discount` never panics.
    prop_total(proptest::prelude::any::<(DiscountRate, u64)>(), |(rate, price)| {
        let discounted = apply_discount(rate, price);
        assert!(discounted <= price);
    });
}
