//! Self-hosted canonical `Schema` algebra and `OpenAPI` / JSON Schema export.
//!
//! Least-power choice: declare the domain invariant ONCE on the Rust type and
//! derive runtime validation, `serde` size limits, `Schema` intersection checks,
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
    assert_eq!(port_json["minimum"], 1024);
    assert_eq!(port_json["maximum"], 49_151);

    // Normalizing string domains honor schemars' contract:
    // - Default `Contract::Deserialize` admits raw wire input (padded + mixed case).
    // - `Contract::Serialize` emits the canonical post-normalization constraints.
    let flight_de_schema = schemars::schema_for!(FlightCode);
    let flight_de_json = serde_json::to_value(&flight_de_schema)?;
    assert_eq!(flight_de_json["minLength"], 3);
    assert_eq!(flight_de_json["maxLength"], 72);

    let ser_gen = schemars::generate::SchemaSettings::default()
        .with(|s| s.contract = schemars::generate::Contract::Serialize)
        .into_generator();
    let flight_ser_json = serde_json::to_value(ser_gen.into_root_schema_for::<FlightCode>())?;
    assert_eq!(flight_ser_json["minLength"], 3);
    assert_eq!(flight_ser_json["maxLength"], 8);
    assert_eq!(flight_ser_json["pattern"], "^[0-9A-Z]*$");
    Ok(())
}
