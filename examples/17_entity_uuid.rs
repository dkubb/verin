//! Nominal RFC 9562 versioned entity identifiers (`OrderId` v7, `IdempotencyKey` v4).
//!
//! Least-power choice: `#[verin::domain(uuid_v7)]` and `#[verin::domain(uuid_v4)]`
//! validate both the RFC 4122 / RFC 9562 variant bits (`10xx`) and the exact
//! version nibble at the ingress boundary — automatically excluding `Uuid::nil()`,
//! `Uuid::max()`, cross-version mixups, and non-canonical string formats while
//! minting distinct nominal ID types that cannot be accidentally swapped.

use uuid::Uuid;

/// Time-ordered RFC 9562 `UUIDv7` identifying a persisted order.
#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OrderId(Uuid);

/// Random RFC 9562 `UUIDv4` deduplicating a client write request.
#[verin::domain(uuid_v4)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IdempotencyKey(Uuid);

/// Pure domain logic accepting distinct, pre-validated nominal UUID types.
fn record_dispatch(order_id: OrderId, key: IdempotencyKey) -> String {
    format!("order={order_id} key={key}")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let order_id: OrderId = "018f6b18-9c44-7e3a-8b11-123456789abc".parse()?;
    let key: IdempotencyKey = "550e8400-e29b-41d4-a716-446655440000".parse()?;

    let audit = record_dispatch(order_id, key);
    assert_eq!(
        audit,
        "order=018f6b18-9c44-7e3a-8b11-123456789abc key=550e8400-e29b-41d4-a716-446655440000"
    );

    // Rejects nil/max UUIDs, wrong versions, non-RFC-9562 variants, and non-canonical formats:
    assert_eq!(OrderId::try_new(Uuid::nil()), Err(OrderIdError::InvalidVariant));
    assert_eq!(IdempotencyKey::try_new(Uuid::max()), Err(IdempotencyKeyError::InvalidVariant));
    assert_eq!(
        OrderId::try_new(*key.as_inner()),
        Err(OrderIdError::WrongVersion { expected: 7, actual: 4 })
    );
    assert_eq!(
        IdempotencyKey::try_new(*order_id.as_inner()),
        Err(IdempotencyKeyError::WrongVersion { expected: 4, actual: 7 })
    );
    assert_eq!(
        "{018f6b18-9c44-7e3a-8b11-123456789abc}".parse::<OrderId>(),
        Err(OrderIdError::InvalidFormat)
    );
    Ok(())
}
