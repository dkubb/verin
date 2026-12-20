//! Bounded, non-empty, unique collection (`OrderLines`).
//!
//! Least-power choice: store `Vec<LineItem>` (keeping per-item domain types)
//! refined by `len(1..=64)` and `distinct_by(LineItem::sku, wire_key_preserving)`
//! so callers get panic-free `.first()`, bounded `serde` streaming, and checked
//! `try_push`. Generated codecs require `wire_key_preserving`, asserting that
//! equal SKUs remain equal and distinct SKUs remain distinct across encode and
//! decode under every supported format and feature set; in-memory `distinct_by`
//! checks need no opt-in.

use verin::DomainType;

/// SKU identifier in 2..=16 uppercase ASCII characters.
#[verin::domain(chars(2..=16), each_char(ascii_uppercase | ascii_digit | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sku(String);

/// One order line item; `#[verin::model]` guarantees zero interior mutability,
/// object-only human-readable JSON deserialization, and a matching strict JSON Schema.
#[verin::model(no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineItem {
    /// Product SKU identifier.
    sku: Sku,
    /// Ordered item count (at least 1).
    #[verin(1..)]
    quantity: u16,
}

/// Non-empty order with 1..=64 line items and no duplicate SKUs.
#[verin::domain(len(1..=64), distinct_by(LineItem::sku, wire_key_preserving), no_proptest)]
#[derive(Debug, PartialEq, Eq)]
pub struct OrderLines(Vec<LineItem>);

/// Return the primary line item without `Option` or `.unwrap()` — `len(1..=64)`
/// guarantees at least one item exists.
fn primary_sku(lines: &OrderLines) -> &Sku {
    lines.first().sku()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let hat = LineItem::try_new(Sku::try_from("HAT-01")?, 1)?;
    let coat = LineItem::try_new(Sku::try_from("COAT-09")?, 2)?;

    let mut lines = OrderLines::try_new(vec![hat.clone()])?;
    assert_eq!(primary_sku(&lines).as_ref(), "HAT-01");
    assert_eq!(lines.last().sku().as_ref(), "HAT-01");

    // Checked mutation preserves both length and uniqueness invariants:
    lines.try_push(coat)?;
    assert_eq!(lines.as_inner().len(), 2);
    assert_eq!(lines.try_clone()?, lines);
    assert_eq!(lines.last().sku().as_ref(), "COAT-09");

    // Pushing a duplicate SKU fails and leaves `lines` unchanged:
    assert_eq!(lines.try_push(hat), Err(OrderLinesError::Duplicate { index: 2 }));
    assert_eq!(lines.as_inner().len(), 2);

    // Empty orders are rejected at construction:
    assert_eq!(OrderLines::try_new(vec![]), Err(OrderLinesError::Len { actual: 0 }));

    // Human-readable JSON accepts objects and rejects positional arrays or unknown keys:
    #[cfg(feature = "serde")]
    {
        let wire = serde_json::to_string(&lines)?;
        assert_eq!(serde_json::from_str::<OrderLines>(&wire)?, lines);

        // Distinct quantities never mask a duplicate SKU across encode/decode:
        let more_hats = LineItem::try_new(lines.first().sku().clone(), 2)?;
        let dup_wire = serde_json::to_string(&[lines.first(), &more_hats])?;
        assert!(serde_json::from_str::<OrderLines>(&dup_wire).is_err());

        // Distinct JSON spellings that decode to the same SKU are caught as duplicates:
        let escaped = r#"[{"sku":"HAT-01","quantity":1},{"sku":"\u0048AT-01","quantity":2}]"#;
        assert_eq!(serde_json::from_str::<Vec<LineItem>>(escaped)?[1], more_hats);
        assert!(matches!(
            serde_json::from_str::<OrderLines>(escaped),
            Err(err) if err.to_string().contains("DuplicateError { index: 1 }")
        ));

        let canonical = r#"[{"sku":"HAT-01","quantity":1}]"#;
        let decoded: OrderLines = serde_json::from_str(canonical)?;
        assert_eq!(decoded.first().sku().as_ref(), "HAT-01");
        assert_eq!(serde_json::to_string(&decoded)?, canonical);
        assert!(serde_json::from_str::<OrderLines>(r#"[["HAT-01",1]]"#).is_err());
        assert!(
            serde_json::from_str::<OrderLines>(r#"[{"sku":"HAT-01","quantity":1,"extra":true}]"#)
                .is_err()
        );
    }
    Ok(())
}
