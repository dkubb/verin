//! Normalized string value object (`FlightCode`) with zero-allocation borrows.
//!
//! Least-power choice: `chars(3..=8)` + `each_char(ascii_uppercase | ascii_digit)` is
//! strictly simpler, faster, and algebraically inspectable compared to a regex.
//! Ingress normalization (`trim`, `ascii_uppercase`) runs once at construction
//! before the pure carried invariant is checked.

use std::collections::HashMap;

/// Normalized 3..=8 uppercase ASCII alphanumeric flight code (e.g. `"BA2490"`).
///
/// Generates:
/// - `FlightCode` (owned `String`, implements `FromStr`, `TryFrom<&str>`,
///   `Display`, `AsRef<str>`, `Borrow<str>`)
/// - `FlightCodeRef<'a>` (zero-allocation `Copy` borrowed view, `#![forbid(unsafe_code)]`)
/// - `FlightCodeError` containing ONLY `CharLen { actual }` and
///   `InvalidChar { byte_offset, ch }` — zero `unreachable` arms needed.
#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(3..=8),
    each_char(ascii_uppercase | ascii_digit),
    borrowed = FlightCodeRef,
)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlightCode(String);

/// Accepts either an owned `&FlightCode` (via `.as_domain_ref()`) or a
/// zero-allocation borrowed `FlightCodeRef::try_new("BA2490")`.
fn gate_assignment<'a>(
    gates: &'a HashMap<FlightCode, &'static str>,
    code: FlightCodeRef<'_>,
) -> Option<&'a str> {
    // `Borrow<str>` lets `HashMap<FlightCode, _>` look up by `&str` with zero allocation.
    gates.get(code.as_str()).copied()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Ingress trims surrounding whitespace and uppercases once at the boundary.
    let ba: FlightCode = "  ba2490 \n".parse()?;
    assert_eq!(ba.as_ref(), "BA2490");

    let mut gates = HashMap::new();
    gates.insert(ba.clone(), "Gate B14");

    // Pass owned value as proof-carrying borrowed view:
    assert_eq!(gate_assignment(&gates, ba.as_domain_ref()), Some("Gate B14"));

    // Or validate a borrowed `&str` without copying the text (custom rules may still allocate, e.g. for an error):
    let borrowed = FlightCodeRef::try_new("BA2490")?;
    assert_eq!(gate_assignment(&gates, borrowed), Some("Gate B14"));

    // Exact minimal error enum — no dead `ByteLen` / `HexLen` / `Empty` variants.
    assert_eq!(FlightCode::try_from("AB"), Err(FlightCodeError::CharLen { actual: 2 }));
    assert_eq!(
        FlightCode::try_from("BA-249"),
        Err(FlightCodeError::InvalidChar { byte_offset: 2, ch: '-' })
    );
    Ok(())
}
