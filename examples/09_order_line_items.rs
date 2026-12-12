//! Bounded, non-empty, unique collection (`OrderLines`).
//!
//! Least-power choice: store `Vec<LineItem>` (keeping per-item domain types)
//! refined by `len(1..=64)` and `distinct_by(LineItem::sku)` so callers get
//! panic-free `.first()`, bounded `serde` streaming, and checked `try_push`.

use core::num::NonZeroU16;
use verin::DomainType;

/// SKU identifier in 2..=16 uppercase ASCII characters.
#[verin::domain(chars(2..=16), each_char(ascii_uppercase | ascii_digit | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sku(String);

/// One order line item; `#[derive(verin::Value)]` asserts zero interior mutability.
#[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct LineItem {
    /// Product SKU identifier.
    pub sku: Sku,
    /// Ordered item count (at least 1).
    pub quantity: NonZeroU16,
}

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for LineItem {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("LineItem")
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Owned(format!(
            "{}#{:?}",
            core::any::type_name::<Self>(),
            core::any::TypeId::of::<Self>()
        ))
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "properties": {
                "sku": generator.subschema_for::<Sku>(),
                "quantity": generator.subschema_for::<NonZeroU16>(),
            },
            "required": ["sku", "quantity"],
            "additionalProperties": false
        })
    }
}

impl LineItem {
    fn sku(&self) -> &Sku {
        &self.sku
    }
}

/// Non-empty order with 1..=64 line items and no duplicate SKUs.
#[verin::domain(len(1..=64), distinct_by(LineItem::sku), no_proptest)]
#[derive(Debug, PartialEq, Eq)]
pub struct OrderLines(Vec<LineItem>);

/// Return the primary line item without `Option` or `.unwrap()` — `len(1..=64)`
/// guarantees at least one item exists.
fn primary_sku(lines: &OrderLines) -> &Sku {
    &lines.first().sku
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let hat = LineItem {
        sku: Sku::try_from("HAT-01")?,
        quantity: NonZeroU16::new(1).ok_or("non-zero quantity")?,
    };
    let coat = LineItem {
        sku: Sku::try_from("COAT-09")?,
        quantity: NonZeroU16::new(2).ok_or("non-zero quantity")?,
    };

    let mut lines = OrderLines::try_new(vec![hat.clone()])?;
    assert_eq!(primary_sku(&lines).as_ref(), "HAT-01");
    assert_eq!(lines.last().sku.as_ref(), "HAT-01");

    // Checked mutation preserves both length and uniqueness invariants:
    lines.try_push(coat)?;
    assert_eq!(lines.as_inner().len(), 2);
    assert_eq!(lines.try_clone()?, lines);
    assert_eq!(lines.last().sku.as_ref(), "COAT-09");

    // Pushing a duplicate SKU fails and leaves `lines` unchanged:
    assert_eq!(lines.try_push(hat), Err(OrderLinesError::Duplicate { index: 2 }));
    assert_eq!(lines.as_inner().len(), 2);

    // Empty orders are rejected at construction:
    assert_eq!(OrderLines::try_new(vec![]), Err(OrderLinesError::Len { actual: 0 }));
    Ok(())
}
