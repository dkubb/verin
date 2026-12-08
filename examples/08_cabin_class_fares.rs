//! Finite wire vocabulary (`CabinClass`) paired with a total map (`TotalMap`).
//!
//! Least-power choice: whenever a string field has a small, fixed set of known
//! values, use `#[verin::closed_set]` instead of a regex or `String`. Pairing it
//! with `TotalMap<CabinClass, V>` guarantees every cabin class has a fare and
//! makes lookup O(1) and panic-free.

use verin::TotalMap;

/// Closed set of airline cabin classes with canonical wire strings.
///
/// Duplicate wire strings fail at compile time. Generates `parse`, `as_str`,
/// `members`, `FromStr`, `TryFrom<&str>`, `Display`, `AsRef<str>`, exact
/// `Schema`, `serde`, `schemars`, and `proptest` impls.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CabinClass {
    /// Standard economy seating.
    #[verin(wire = "economy")]
    Economy,
    /// Business class cabin.
    #[verin(wire = "business")]
    Business,
    /// First class cabin.
    #[verin(wire = "first")]
    First,
}

/// Fare lookup cannot miss a cabin class because `TotalMap` proves totality.
fn quote_fare_cents(fares: &TotalMap<CabinClass, u32>, cabin: CabinClass) -> u32 {
    fares[cabin]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cabin: CabinClass = "business".parse()?;
    assert_eq!(cabin, CabinClass::Business);
    assert_eq!(cabin.as_str(), "business");

    let fares = TotalMap::try_new([
        (CabinClass::Economy, 19_900),
        (CabinClass::Business, 89_900),
        (CabinClass::First, 189_900),
    ])?;

    assert_eq!(quote_fare_cents(&fares, cabin), 89_900);

    // Missing a variant is rejected at construction:
    let incomplete = TotalMap::try_new([(CabinClass::Economy, 19_900)]);
    assert!(incomplete.is_err());

    // Unknown wire values return a bounded diagnostic snippet (<= 64 chars):
    let Err(err) = "steerage".parse::<CabinClass>() else {
        return Err("expected invalid wire string to fail".into());
    };
    assert_eq!(err.received(), "steerage");
    Ok(())
}
