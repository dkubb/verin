//! `DoS`-capped HTTP JSON ingress (`CreateDeploymentRequest`).
//!
//! Least-power choice: bound every string, sequence, and map at the type level.
//! `verin` checks borrowed strings before copying them, aborts collections at
//! the first excess item or key, and rejects unknown and duplicate fields.
//! Because `serde_json` can buffer a full string before passing it to `verin`,
//! also enforce an outer request-size limit.

use std::collections::BTreeMap;

/// Short deployment tag (`1..=16` UTF-8 bytes).
#[verin::domain(bytes(1..=16), each_char(ascii_lowercase | ascii_digit | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseTag(String);

/// Environment variable name (`1..=32` uppercase ASCII identifier chars).
#[verin::domain(bytes(1..=32), each_char(ascii_uppercase | ascii_digit | '_'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnvKey(String);

/// Environment variable value (`0..=256` UTF-8 bytes, single-line printable).
#[verin::domain(bytes(0..=256), printable_line)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvValue(String);

/// HTTP API request payload with bounded strings, bounded `Vec`, and bounded `BTreeMap`.
///
/// With the `serde` feature enabled, `#[verin::model]` generates strict flat
/// deserialization rejecting unknown, duplicate, and missing fields while
/// enforcing declared string and collection bounds.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateDeploymentRequest {
    tag: ReleaseTag,

    #[verin(len(1..=3))]
    regions: Vec<ReleaseTag>,

    #[verin(len_entries(0..=8))]
    env: BTreeMap<EnvKey, EnvValue>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let valid = r#"{
        "tag": "v2-4-0",
        "regions": ["us-east-1", "eu-west-1"],
        "env": { "LOG_LEVEL": "info" }
    }"#;
    let req: CreateDeploymentRequest = serde_json::from_str(valid)?;
    assert_eq!(req.tag().as_ref(), "v2-4-0");
    assert_eq!(req.regions().len(), 2);

    // Tag exceeds 16 bytes; the data error points to the closing quote of the string:
    let huge_tag = r#"{"tag":"this-release-tag-is-far-too-long","regions":["us-east-1"],"env":{}}"#;
    let result = serde_json::from_str::<CreateDeploymentRequest>(huge_tag);
    assert!(matches!(result, Err(e) if e.is_data() && e.column() == 41));

    // `serde_json` scans the entire string before calling `verin`, so it reports the bad escape:
    let bad_escape = r#"{"tag":"this-release-tag-is-far-too-long\q"}"#;
    let result = serde_json::from_str::<CreateDeploymentRequest>(bad_escape);
    assert!(matches!(result, Err(e) if e.is_syntax()));

    // Oversized array aborts immediately on the 4th item without decoding tail items:
    let too_many_regions = r#"{"tag":"v1","regions":["a","b","c","d","e","f"],"env":{}}"#;
    assert!(serde_json::from_str::<CreateDeploymentRequest>(too_many_regions).is_err());

    // Sequence decoding stops at the 4th item, so the invalid escape in the 5th is never parsed:
    let bad_tail = r#"{"tag":"v1","regions":["a","b","c","d","\q"]}"#;
    let result = serde_json::from_str::<CreateDeploymentRequest>(bad_tail);
    assert!(matches!(result, Err(e) if e.is_data() && e.column() == 39));

    // Unknown fields are rejected strictly by default:
    let unknown_field = r#"{"tag":"v1","regions":["us-east-1"],"env":{},"admin":true}"#;
    assert!(serde_json::from_str::<CreateDeploymentRequest>(unknown_field).is_err());
    Ok(())
}
