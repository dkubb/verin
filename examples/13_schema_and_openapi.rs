//! Self-hosted canonical `Schema` algebra and `OpenAPI` / JSON Schema export.
//!
//! Least-power choice: declare the domain invariant ONCE on the Rust type and
//! derive runtime validation, `serde` `DoS` caps, `Schema` intersection checks,
//! AND `schemars` JSON Schema / `OpenAPI` from that single verified source of truth.

use verin::{DomainType, Schema};

/// TCP port in the registered user-port band (`1024..=49151`).
#[verin::domain(1024..=49_151)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPort(u16);

/// Privileged well-known port (`1..=1023`).
#[verin::domain(1..=1_023)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivilegedPort(u16);

/// Normalized 3..=8 uppercase ASCII alphanumeric flight code.
#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(3..=8),
    each_char(ascii_uppercase | ascii_digit),
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightCode(String);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Inspect canonical verified schemas at runtime:
    let user_schema = UserPort::schema();
    let priv_schema = PrivilegedPort::schema();

    // Exact intersection proves the two port bands are disjoint (`Schema::Empty`):
    assert_eq!(user_schema.intersect(&priv_schema), Schema::Empty);

    // 2. Emit OpenAPI / JSON Schema directly from the same verified `Schema`
    //    (requires `schemars` feature):
    let port_json_schema = schemars::schema_for!(UserPort);
    let port_json = serde_json::to_value(&port_json_schema)?;
    assert_eq!(port_json["minimum"], 1024.0);
    assert_eq!(port_json["maximum"], 49_151.0);

    let flight_json_schema = schemars::schema_for!(FlightCode);
    let flight_json = serde_json::to_value(&flight_json_schema)?;
    assert_eq!(flight_json["minLength"], 3);
    assert_eq!(flight_json["maxLength"], 8);
    Ok(())
}
