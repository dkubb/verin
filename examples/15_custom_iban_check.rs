//! Custom pure domain invariant (`Iban`) via `Predicate<T>`.
//!
//! Least-power choice: reach for a custom `Predicate` only when a domain rule
//! cannot be expressed with built-in primitives (such as ISO-13616 MOD-97 IBAN
//! check digits). Combine built-in rules (`normalize`, `chars`, `each_char`)
//! with the custom predicate so `verin` still handles length, charset, and decode limits
//! and generates a flat domain error enum.

use verin::Predicate;

/// Error returned when an IBAN fails ISO-13616 MOD-97 checksum validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadIbanChecksum {
    /// Observed MOD-97 remainder (valid IBANs always yield `1`).
    pub remainder: u32,
}

impl core::fmt::Display for BadIbanChecksum {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "IBAN MOD-97 remainder was {}, expected 1", self.remainder)
    }
}

impl core::error::Error for BadIbanChecksum {}

/// Pure ISO-13616 MOD-97 checksum predicate (takes `&str`, cannot mutate).
pub struct IbanChecksum;

impl Predicate<str> for IbanChecksum {
    type Error = BadIbanChecksum;

    fn check(value: &str) -> Result<(), Self::Error> {
        let Some((prefix, rest)) = value.as_bytes().split_at_checked(4) else {
            return Err(BadIbanChecksum { remainder: 0 });
        };
        let mut rem: u32 = 0;
        for &b in rest.iter().chain(prefix) {
            if b.is_ascii_digit() {
                rem = (rem * 10 + u32::from(b - b'0')) % 97;
            } else if b.is_ascii_uppercase() {
                let expanded = u32::from(b - b'A' + 10);
                rem = (rem * 100 + expanded) % 97;
            } else {
                return Err(BadIbanChecksum { remainder: 0 });
            }
        }
        if rem == 1 { Ok(()) } else { Err(BadIbanChecksum { remainder: rem }) }
    }
}

/// International Bank Account Number with normalized uppercase ASCII and MOD-97 check.
///
/// Uses `no_proptest` here because this example omits an `Arbitrary` impl:
/// random alphanumeric strings pass ISO-13616 MOD-97 only ~1.03% of the time
/// (`1 / 97`). In production code that supplies a constructive handwritten
/// `Arbitrary` impl, use `manual_proptest` instead so `Iban` remains usable
/// inside default `#[verin::model]` types across all feature sets.
#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(15..=34),
    each_char(ascii_uppercase | ascii_digit),
    predicate(IbanChecksum),
    no_proptest,
)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Iban(String);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Valid German test IBAN (MOD-97 == 1):
    let iban: Iban = "  de89370400440532013000 ".parse()?;
    assert_eq!(iban.as_ref(), "DE89370400440532013000");

    // Wrong check digit fails cleanly in the custom predicate variant:
    assert!(matches!(
        "DE89370400440532013001".parse::<Iban>(),
        Err(IbanError::IbanChecksum(BadIbanChecksum { .. }))
    ));

    // Short strings fail before the checksum predicate ever runs:
    assert_eq!("DE89".parse::<Iban>(), Err(IbanError::CharLen { actual: 4 }));
    Ok(())
}
