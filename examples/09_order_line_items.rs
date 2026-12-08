//! Bounded, non-empty, unique collection (`OrderLines`).
//!
//! Least-power choice: store `Vec<LineItem>` (keeping per-item domain types)
//! refined by `len(1..=64)` and `distinct_by(LineItem::sku)` so callers get
//! panic-free `.first()`, bounded `serde` streaming, and checked `try_push`.

use core::num::NonZeroU16;

/// SKU identifier in 2..=16 uppercase ASCII characters.
#[verin::domain(chars(2..=16), each_char(ascii_uppercase | ascii_digit | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sku(String);

/// One order line item; `#[derive(verin::Value)]` asserts zero interior mutability.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
pub struct LineItem {
    pub sku: Sku,
    pub quantity: NonZeroU16,
}

impl LineItem {
    fn sku(&self) -> &Sku {
        &self.sku
    }
}

/// Non-empty order with 1..=64 line items and no duplicate SKUs.
#[verin::domain(len(1..=64), distinct_by(LineItem::sku))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderLines(Vec<LineItem>);

/// Return the primary line item without `Option` or `.unwrap()` — `len(1..=64)`
/// guarantees at least one item exists.
fn primary_sku(lines: &OrderLines) -> &Sku {
    &lines.first().sku
}

fn main() {
    let hat = LineItem {
        sku: Sku::try_from("HAT-01").unwrap(),
        quantity: NonZeroU16::new(1).unwrap(),
    };
    let coat = LineItem {
        sku: Sku::try_from("COAT-09").unwrap(),
        quantity: NonZeroU16::new(2).unwrap(),
    };

    let mut lines = OrderLines::try_new(vec![hat.clone()]).unwrap();
    assert_eq!(primary_sku(&lines).as_ref(), "HAT-01");

    // Checked mutation preserves both length and uniqueness invariants:
    lines.try_push(coat).unwrap();
    assert_eq!(lines.as_inner().len(), 2);

    // Pushing a duplicate SKU fails and leaves `lines` unchanged:
    assert!(lines.try_push(hat).is_err());
    assert_eq!(lines.as_inner().len(), 2);

    // Empty orders are rejected at construction:
    assert_eq!(
        OrderLines::try_new(vec![]).unwrap_err(),
        OrderLinesError::Len { actual: 0 }
    );
}
