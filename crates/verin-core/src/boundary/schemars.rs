//! `schemars` JSON Schema / `OpenAPI` adapter derived directly from
//! [`crate::Schema`].

use alloc::borrow::Cow;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub use ::schemars;
use schemars::Schema as JsonSchemaVal;
pub use schemars::SchemaGenerator as SchemarsGenerator;
use serde_json::{Map, Value};

use crate::algebra::Schema;

/// Step a non-zero finite `f64` down by one ULP toward `-∞` (MSRV 1.85.0 safe).
fn f64_step_down_nonzero(x: f64) -> f64 {
    let bits = x.to_bits();
    if x > 0.0 { f64::from_bits(bits - 1) } else { f64::from_bits(bits + 1) }
}

/// Step a non-zero finite `f64` up by one ULP toward `+∞` (MSRV 1.85.0 safe).
fn f64_step_up_nonzero(x: f64) -> f64 {
    let bits = x.to_bits();
    if x > 0.0 { f64::from_bits(bits + 1) } else { f64::from_bits(bits - 1) }
}

/// Compare a serialized finite scientific-notation JSON number (`|f| >= 2^63`,
/// same sign as `target`) against `target` using exact `u128` integer
/// arithmetic, avoiding binary `f64` round-trip cancellation.
fn compare_large_json_decimal(token: &str, target: i128) -> core::cmp::Ordering {
    let body = token.strip_prefix('-').unwrap_or(token);
    let (mantissa, exp_str) = body.split_once('e').unwrap_or((body, "0"));
    let (whole, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = 0_u128;
    for b in whole.bytes().chain(frac.bytes()) {
        digits = digits * 10 + u128::from(b - b'0');
    }
    let exp = exp_str.trim_start_matches('+').parse::<u32>().unwrap_or(0);
    let frac_len = u32::try_from(frac.len()).unwrap_or(0);
    let mag = digits * 10_u128.pow(exp - frac_len);
    let target_mag = target.unsigned_abs();
    if target < 0 { target_mag.cmp(&mag) } else { mag.cmp(&target_mag) }
}

/// Encode an `i128` bound into a JSON number without losing precision across
/// `i64::MIN..=u64::MAX` (`i8..=i64`, `u8..=u64`, `isize`, `usize`). Values
/// outside that range fall back to IEEE-754 `f64` stepped **outward** (`-∞`
/// for `minimum`, `+∞` for `maximum`) until the exact decimal value of the
/// emitted JSON token encloses `v`, guaranteeing no valid serialized `i128`
/// value is ever rejected by exact-decimal JSON Schema validators.
#[allow(clippy::cast_precision_loss)]
fn i128_to_json_bound(v: i128, round_up: bool) -> Value {
    if let Ok(n) = i64::try_from(v) {
        Value::from(n)
    } else if let Ok(n) = u64::try_from(v) {
        Value::from(n)
    } else {
        let mut f = v as f64;
        loop {
            let val = Value::from(f);
            let ord = compare_large_json_decimal(&val.to_string(), v);
            if !round_up && ord.is_gt() {
                f = f64_step_down_nonzero(f);
            } else if round_up && ord.is_lt() {
                f = f64_step_up_nonzero(f);
            } else {
                return val;
            }
        }
    }
}

/// Compute a globally unique `schemars` schema ID for `T` by combining its
/// diagnostic type name with its Rust [`core::any::TypeId`], preventing `$defs`
/// collisions between identically named block-local models, vectors, and maps
/// while keeping clean `schema_name()` keys in non-colliding schemas.
#[must_use]
pub fn type_schema_id<T: 'static>() -> Cow<'static, str> {
    Cow::Owned(alloc::format!("{}#{:?}", core::any::type_name::<T>(), core::any::TypeId::of::<T>()))
}

fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn f32_wire_f64(value: f32) -> f64 {
    let fallback = f64::from(value);
    serde_json::to_string(&value).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(fallback)
}

fn float_schemars_impl(schema: &Schema, is_f32: bool) -> JsonSchemaVal {
    if is_f32 {
        if let Schema::FloatInterval { min, max } = schema {
            let (lo_f32, hi_f32) = crate::boundary::float::f32_inward_bounds(*min, *max);
            let lo = f64::from(lo_f32).min(f32_wire_f64(lo_f32));
            let hi = f64::from(hi_f32).max(f32_wire_f64(hi_f32));
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("number"));
            obj.insert(String::from("minimum"), Value::from(lo));
            obj.insert(String::from("maximum"), Value::from(hi));
            return JsonSchemaVal::from(obj);
        }
    }
    schema_to_schemars(schema)
}

/// Translate a float domain's canonical [`Schema`] into a `schemars` JSON
/// Schema, widening `f32` endpoints only to include each endpoint's canonical
/// `serde_json` (`ryu`) shortest-decimal wire representation so every valid
/// serialized `f32` value validates against its own JSON Schema.
#[must_use]
pub fn float_domain_schemars<T: crate::boundary::float::FloatCarrier>(
    schema: &Schema,
) -> JsonSchemaVal {
    float_schemars_impl(schema, T::IS_F32)
}

/// Translate a canonical `verin` [`Schema`] into a `schemars` JSON Schema
/// object (draft 2020-12 / `OpenAPI` 3.1 compatible).
#[must_use]
pub fn schema_to_schemars(schema: &Schema) -> JsonSchemaVal {
    match schema {
        Schema::Empty => JsonSchemaVal::from(false),
        Schema::Opaque => JsonSchemaVal::from(true),
        Schema::IntInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("integer"));
            obj.insert(String::from("minimum"), i128_to_json_bound(*min, false));
            obj.insert(String::from("maximum"), i128_to_json_bound(*max, true));
            JsonSchemaVal::from(obj)
        }
        Schema::FloatInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("number"));
            obj.insert(String::from("minimum"), Value::from(*min));
            obj.insert(String::from("maximum"), Value::from(*max));
            JsonSchemaVal::from(obj)
        }
        Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque: _ } => {
            let eff_min =
                if charset.allow_non_ascii { *min_chars } else { (*min_chars).max(*min_bytes) };
            let eff_max = if charset.is_empty() {
                Some(0)
            } else if charset.allow_non_ascii {
                *max_chars
            } else {
                crate::algebra::schema::min_opt(*max_chars, *max_bytes)
            };
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("string"));
            obj.insert(String::from("minLength"), Value::from(saturating_u32(eff_min)));
            if let Some(max_len) = eff_max {
                obj.insert(String::from("maxLength"), Value::from(saturating_u32(max_len)));
            }
            if let Some(pattern) = charset.to_regex_pattern() {
                obj.insert(String::from("pattern"), Value::from(pattern));
            }
            JsonSchemaVal::from(obj)
        }
        Schema::ClosedSet { variants } => {
            let values: Vec<Value> =
                variants.iter().map(|&v| Value::String(String::from(v))).collect();
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("string"));
            obj.insert(String::from("enum"), Value::Array(values));
            JsonSchemaVal::from(obj)
        }
        Schema::Seq { min_items, max_items, unique_items } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("array"));
            obj.insert(String::from("minItems"), Value::from(saturating_u32(*min_items)));
            if let Some(max_i) = max_items {
                obj.insert(String::from("maxItems"), Value::from(saturating_u32(*max_i)));
            }
            if *unique_items {
                obj.insert(String::from("uniqueItems"), Value::from(true));
            }
            JsonSchemaVal::from(obj)
        }
        Schema::Map { min_entries, max_entries } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("object"));
            obj.insert(String::from("minProperties"), Value::from(saturating_u32(*min_entries)));
            if let Some(max_e) = max_entries {
                obj.insert(String::from("maxProperties"), Value::from(saturating_u32(*max_e)));
            }
            JsonSchemaVal::from(obj)
        }
    }
}

/// Build a strict closed-object JSON Schema (`additionalProperties: false`,
/// every declared field required) for a `#[verin::model]` struct.
#[must_use]
pub fn model_object_schemars(fields: &[(&str, JsonSchemaVal)]) -> JsonSchemaVal {
    let mut properties = Map::new();
    let mut required = Vec::with_capacity(fields.len());
    for &(name, ref schema) in fields {
        properties.insert(String::from(name), Value::from(schema.clone()));
        required.push(Value::String(String::from(name)));
    }
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("object"));
    obj.insert(String::from("properties"), Value::Object(properties));
    obj.insert(String::from("required"), Value::Array(required));
    obj.insert(String::from("additionalProperties"), Value::Bool(false));
    JsonSchemaVal::from(obj)
}

/// Build an ISO-8601 4-digit calendar date JSON Schema
/// (`{"type": "string", "format": "date", "pattern": "^[0-9]{4}-..."}`).
///
/// The explicit 4-digit unsigned year pattern keeps this branch strictly
/// disjoint from signed extended years (`+YYYYY-...` / `-YYYY-...`) even under
/// default JSON Schema validators where `"format"` is annotation-only.
#[must_use]
pub fn date_field_schemars() -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("format"), Value::from("date"));
    obj.insert(
        String::from("pattern"),
        Value::from(r"^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"),
    );
    JsonSchemaVal::from(obj)
}

/// Build a JSON Schema for a `chrono::NaiveDate` field whose range can extend
/// outside four-digit years (`0000..=9999`), combining strict RFC 3339
/// `"format": "date"` for 4-digit years with a disjoint signed extended-year
/// pattern (`+YYYYY-MM-DD`, `-YYYY-MM-DD`, `-YYYYY-MM-DD`) so malformed strings
/// and invalid 4-digit calendar dates remain rejected under strict validation.
#[must_use]
pub fn extended_date_field_schemars() -> JsonSchemaVal {
    let mut extended = Map::new();
    extended.insert(String::from("type"), Value::from("string"));
    extended.insert(
        String::from("pattern"),
        Value::from(r"^([+-][0-9]{5,}|-[0-9]{4})-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"),
    );
    let mut obj = Map::new();
    obj.insert(
        String::from("oneOf"),
        Value::Array(alloc::vec![Value::from(date_field_schemars()), Value::Object(extended)]),
    );
    JsonSchemaVal::from(obj)
}

/// Build an HTTP/HTTPS URL JSON Schema (`{"type": "string", "minLength": 1, "maxLength": 2048, "pattern": "^https?://"}`).
///
/// Omits RFC 3986 `"format": "uri"` because `url::Url` implements the WHATWG
/// URL Standard (admitting paths such as `/discount/100%` or `/array[0]`),
/// ensuring strict format-validating JSON Schema consumers never reject valid
/// serialized HTTP/HTTPS URLs.
#[must_use]
pub fn http_url_schemars() -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("minLength"), Value::from(1_u32));
    obj.insert(String::from("maxLength"), Value::from(saturating_u32(crate::HTTP_URL_MAX_LEN)));
    obj.insert(String::from("pattern"), Value::from("^https?://"));
    JsonSchemaVal::from(obj)
}

/// Build an RFC 9562 versioned UUID JSON Schema (`"format": "uuid"`, exact
/// 36-byte canonical hyphenated length, and version + RFC 4122/9562 variant pattern).
///
/// Enforces [`crate::UuidVersionGate`] at compile time so unsupported versions
/// (`0`, `2`, `9..=255`) fail compilation instead of producing an invalid pattern.
#[cfg(feature = "uuid")]
#[must_use]
pub fn uuid_version_schemars<const V: u8>() -> JsonSchemaVal {
    crate::kernel::force_gate::<crate::boundary::uuid::UuidVersionGate<V>>();
    let uuid_len = saturating_u32(crate::boundary::uuid::UUID_STR_LEN);
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("format"), Value::from("uuid"));
    obj.insert(String::from("minLength"), Value::from(uuid_len));
    obj.insert(String::from("maxLength"), Value::from(uuid_len));
    obj.insert(
        String::from("pattern"),
        Value::from(alloc::format!(
            "^[0-9a-fA-F]{{8}}-[0-9a-fA-F]{{4}}-{V}[0-9a-fA-F]{{3}}-[89abAB][0-9a-fA-F]{{3}}-[0-9a-fA-F]{{12}}$"
        )),
    );
    JsonSchemaVal::from(obj)
}

/// Build a JSON Schema array object carrying optional `maxItems`, optional
/// `uniqueItems`, and an explicit `items` subschema.
#[must_use]
pub fn domain_seq_schemars(
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("array"));
    obj.insert(String::from("minItems"), Value::from(saturating_u32(min_items)));
    if let Some(max_i) = max_items {
        obj.insert(String::from("maxItems"), Value::from(saturating_u32(max_i)));
    }
    if unique_items {
        obj.insert(String::from("uniqueItems"), Value::from(true));
    }
    obj.insert(String::from("items"), Value::from(items));
    JsonSchemaVal::from(obj)
}

/// Build a bounded JSON Schema array object carrying an explicit `items` subschema.
#[must_use]
pub fn model_seq_schemars(
    min_items: usize,
    max_items: usize,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    domain_seq_schemars(min_items, Some(max_items), false, items)
}

/// Narrow a resolved map JSON Schema with inclusive `minProperties` and
/// `maxProperties` bounds while preserving all key and value constraints.
#[must_use]
pub fn model_map_schemars(
    min_entries: usize,
    max_entries: usize,
    base_map: JsonSchemaVal,
) -> JsonSchemaVal {
    let mut bounds = Map::new();
    bounds.insert(String::from("type"), Value::from("object"));
    bounds.insert(String::from("minProperties"), Value::from(saturating_u32(min_entries)));
    bounds.insert(String::from("maxProperties"), Value::from(saturating_u32(max_entries)));

    let mut obj = Map::new();
    obj.insert(
        String::from("allOf"),
        Value::Array(alloc::vec![Value::from(base_map), Value::Object(bounds)]),
    );
    JsonSchemaVal::from(obj)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod schema_to_schemars {
        use alloc::string::String;
        use alloc::vec;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::schema_to_schemars;
        use crate::algebra::{CharSet, Schema};

        fn into_object(val: JsonSchemaVal) -> Option<Map<String, Value>> {
            match Value::from(val) {
                Value::Object(obj) => Some(obj),
                _ => None,
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn maps_empty_opaque_numeric_closed_set_seq_and_map_schemas() {
            assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::from(false));
            assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::from(true));
            assert!(into_object(JsonSchemaVal::from(false)).is_none());

            let int_obj =
                into_object(schema_to_schemars(&Schema::IntInterval { min: -10, max: 42 }))
                    .unwrap();
            assert_eq!(int_obj.get("type"), Some(&Value::from("integer")));
            assert_eq!(int_obj.get("minimum"), Some(&Value::from(-10_i64)));
            assert_eq!(int_obj.get("maximum"), Some(&Value::from(42_i64)));

            // Exact integer precision above 2^53 (i64 and u64) + i128 fallback.
            let big_u64 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 9_007_199_254_740_993,
                max: i128::from(u64::MAX),
            }))
            .unwrap();
            assert_eq!(big_u64.get("minimum"), Some(&Value::from(9_007_199_254_740_993_i64)));
            assert_eq!(big_u64.get("maximum"), Some(&Value::from(u64::MAX)));

            let full_i128 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: i128::MIN,
                max: i128::MAX,
            }))
            .unwrap();
            assert!(full_i128.get("minimum").and_then(Value::as_f64).is_some());
            assert!(full_i128.get("maximum").and_then(Value::as_f64).is_some());

            // Outward rounding for i128 bounds outside i64::MIN..=u64::MAX (never rejects valid endpoints).
            let pos_outward = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 18_446_744_073_709_553_665_i128, // 2^64 + 2049 -> rounds down to 2^64
                max: 18_446_744_073_709_553_663_i128, // 2^64 + 2047 -> rounds up to 2^64 + 4096
            }))
            .unwrap();
            assert_eq!(
                pos_outward.get("minimum").and_then(Value::as_f64),
                Some(18_446_744_073_709_551_616.0_f64)
            );
            assert_eq!(
                pos_outward.get("maximum").and_then(Value::as_f64),
                Some(18_446_744_073_709_555_712.0_f64)
            );
            let neg_outward = into_object(schema_to_schemars(&Schema::IntInterval {
                min: -9_223_372_036_854_776_831_i128, // -(2^63 + 1023) -> rounds down to -(2^63 + 2048)
                max: -9_223_372_036_854_776_833_i128, // -(2^63 + 1025) -> rounds up to -2^63
            }))
            .unwrap();
            assert_eq!(
                neg_outward.get("minimum").and_then(Value::as_f64),
                Some(-9_223_372_036_854_777_856.0_f64)
            );
            assert_eq!(
                neg_outward.get("maximum").and_then(Value::as_f64),
                Some(-9_223_372_036_854_775_808.0_f64)
            );
            // Exact power-of-2 i128 bounds outside i64::MIN..=u64::MAX leave `f` unchanged in both directions.
            let exact_pow2 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 1_i128 << 65,
                max: 1_i128 << 66,
            }))
            .unwrap();
            assert_eq!(
                exact_pow2.get("minimum").and_then(Value::as_f64),
                Some(36_893_488_147_419_103_232.0_f64)
            );
            assert_eq!(
                exact_pow2.get("maximum").and_then(Value::as_f64),
                Some(73_786_976_294_838_206_464.0_f64)
            );
            // High positive i128::MAX as minimum steps down below 2^127.
            let near_max = into_object(schema_to_schemars(&Schema::IntInterval {
                min: i128::MAX,
                max: i128::MAX,
            }))
            .unwrap();
            assert!(
                near_max.get("minimum").and_then(Value::as_f64).unwrap()
                    < near_max.get("maximum").and_then(Value::as_f64).unwrap()
            );

            let flt_obj =
                into_object(schema_to_schemars(&Schema::FloatInterval { min: 0.25, max: 1.5 }))
                    .unwrap();
            assert_eq!(flt_obj.get("type"), Some(&Value::from("number")));
            assert_eq!(flt_obj.get("minimum"), Some(&Value::from(0.25)));
            assert_eq!(flt_obj.get("maximum"), Some(&Value::from(1.5)));

            let cs_obj = into_object(schema_to_schemars(&Schema::ClosedSet {
                variants: vec!["free", "pro"],
            }))
            .unwrap();
            assert_eq!(cs_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(
                cs_obj.get("enum"),
                Some(&Value::Array(vec![
                    Value::String("free".into()),
                    Value::String("pro".into()),
                ]))
            );

            let seq_obj = into_object(schema_to_schemars(&Schema::Seq {
                min_items: 1,
                max_items: Some(5),
                unique_items: true,
            }))
            .unwrap();
            assert_eq!(seq_obj.get("type"), Some(&Value::from("array")));
            assert_eq!(seq_obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(seq_obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(seq_obj.get("uniqueItems"), Some(&Value::from(true)));

            let seq_u = into_object(schema_to_schemars(&Schema::Seq {
                min_items: 0,
                max_items: None,
                unique_items: false,
            }))
            .unwrap();
            assert_eq!(seq_u.get("maxItems"), None);
            assert_eq!(seq_u.get("uniqueItems"), None);

            let map_obj = into_object(schema_to_schemars(&Schema::Map {
                min_entries: 2,
                max_entries: Some(8),
            }))
            .unwrap();
            assert_eq!(map_obj.get("type"), Some(&Value::from("object")));
            assert_eq!(map_obj.get("minProperties"), Some(&Value::from(2)));
            assert_eq!(map_obj.get("maxProperties"), Some(&Value::from(8)));

            let map_u =
                into_object(schema_to_schemars(&Schema::Map { min_entries: 0, max_entries: None }))
                    .unwrap();
            assert_eq!(map_u.get("maxProperties"), None);
        }

        #[test]
        fn maps_string_schemas_across_ascii_unicode_and_bound_combinations() {
            // Non-ASCII charset uses char bounds directly.
            let u_obj = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 2,
                max_chars: Some(6),
                min_bytes: 10,
                max_bytes: Some(4),
                charset: CharSet::ANY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(u_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(u_obj.get("minLength"), Some(&Value::from(2)));
            assert_eq!(u_obj.get("maxLength"), Some(&Value::from(6)));
            assert_eq!(u_obj.get("pattern"), None);

            // ASCII charset reconciles char and byte bounds for all 4 Option pairs.
            for (max_chars, max_bytes, expected_max) in [
                (Some(5), Some(3), Some(Value::from(3))),
                (Some(3), Some(5), Some(Value::from(3))),
                (Some(7), None, Some(Value::from(7))),
                (None, Some(9), Some(Value::from(9))),
                (None, None, None),
            ] {
                let obj = into_object(schema_to_schemars(&Schema::Str {
                    min_chars: 1,
                    max_chars,
                    min_bytes: 3,
                    max_bytes,
                    charset: CharSet::ASCII_DIGIT,
                    opaque: false,
                }))
                .unwrap();
                assert_eq!(obj.get("minLength"), Some(&Value::from(3)));
                assert_eq!(obj.get("maxLength"), expected_max.as_ref());
                assert_eq!(obj.get("pattern"), Some(&Value::from("^[0-9]*$")));
            }

            // Empty charset clamps maxLength to 0 (admitting only "").
            let empty_cs = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 0,
                max_chars: Some(5),
                min_bytes: 0,
                max_bytes: None,
                charset: CharSet::EMPTY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(empty_cs.get("minLength"), Some(&Value::from(0)));
            assert_eq!(empty_cs.get("maxLength"), Some(&Value::from(0)));
            assert_eq!(empty_cs.get("pattern"), None);
        }
    }

    mod model_object_schemars {
        use alloc::string::String;
        use alloc::vec;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_object_schemars;

        #[test]
        fn builds_closed_object_with_required_fields() {
            let val = Value::from(model_object_schemars(&[
                ("a", JsonSchemaVal::from(true)),
                ("b", JsonSchemaVal::from(false)),
            ]));
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("object")));
            assert_eq!(obj.get("additionalProperties"), Some(&Value::from(false)));
            assert_eq!(
                obj.get("required"),
                Some(&Value::Array(vec![
                    Value::String(String::from("a")),
                    Value::String(String::from("b")),
                ]))
            );
            let props = obj["properties"].as_object().unwrap();
            assert_eq!(props.get("a"), Some(&Value::from(true)));
            assert_eq!(props.get("b"), Some(&Value::from(false)));
        }
    }

    mod date_field_schemars {
        use serde_json::Value;

        use super::super::date_field_schemars;

        #[test]
        fn builds_iso_date_string_schema() {
            let val = Value::from(date_field_schemars());
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("string")));
            assert_eq!(obj.get("format"), Some(&Value::from("date")));
            assert_eq!(
                obj.get("pattern"),
                Some(&Value::from(r"^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"))
            );
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::uuid_version_schemars;

        #[test]
        fn builds_rfc9562_uuid_schema_with_version_and_variant_pattern() {
            const BUILDERS: [(u8, fn() -> JsonSchemaVal); 7] = [
                (1, uuid_version_schemars::<1>),
                (3, uuid_version_schemars::<3>),
                (4, uuid_version_schemars::<4>),
                (5, uuid_version_schemars::<5>),
                (6, uuid_version_schemars::<6>),
                (7, uuid_version_schemars::<7>),
                (8, uuid_version_schemars::<8>),
            ];
            for (v, build) in BUILDERS {
                let val = Value::from(build());
                let obj = val.as_object().unwrap();
                assert_eq!(obj.get("type"), Some(&Value::from("string")));
                assert_eq!(obj.get("format"), Some(&Value::from("uuid")));
                assert_eq!(obj.get("minLength"), Some(&Value::from(36)));
                assert_eq!(obj.get("maxLength"), Some(&Value::from(36)));
                let pat = obj.get("pattern").unwrap().as_str().unwrap();
                assert!(pat.contains(&alloc::format!("-{v}[0-9a-fA-F]{{3}}-[89abAB]")));
            }
        }
    }

    mod domain_seq_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::domain_seq_schemars;

        #[test]
        fn builds_array_with_optional_max_unique_and_items() {
            let bounded =
                Value::from(domain_seq_schemars(1, Some(5), true, JsonSchemaVal::from(true)));
            let obj = bounded.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("array")));
            assert_eq!(obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(obj.get("uniqueItems"), Some(&Value::from(true)));
            assert_eq!(obj.get("items"), Some(&Value::from(true)));

            let unbounded =
                Value::from(domain_seq_schemars(0, None, false, JsonSchemaVal::from(false)));
            let obj2 = unbounded.as_object().unwrap();
            assert_eq!(obj2.get("minItems"), Some(&Value::from(0)));
            assert_eq!(obj2.get("maxItems"), None);
            assert_eq!(obj2.get("uniqueItems"), None);
            assert_eq!(obj2.get("items"), Some(&Value::from(false)));
        }
    }

    mod model_seq_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_seq_schemars;

        #[test]
        fn builds_bounded_array_with_items() {
            let val = Value::from(model_seq_schemars(1, 5, JsonSchemaVal::from(true)));
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("array")));
            assert_eq!(obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(obj.get("items"), Some(&Value::from(true)));
        }
    }

    mod float_domain_schemars {
        use serde_json::Value;

        use super::super::float_domain_schemars;
        use crate::algebra::Schema;

        #[test]
        fn widens_f32_endpoints_to_include_ryu_wire_values_and_delegates_f64_and_non_float() {
            // Ratio 0.1..=1.0 on f32: minimum must admit JSON 0.1 (serialized 0.1_f32).
            let ratio_schema = Schema::FloatInterval { min: f64::from(0.1_f32), max: 1.0 };
            let ratio_val = Value::from(float_domain_schemars::<f32>(&ratio_schema));
            let ratio_obj = ratio_val.as_object().unwrap();
            assert_eq!(ratio_obj.get("type"), Some(&Value::from("number")));
            assert_eq!(ratio_obj.get("minimum").and_then(Value::as_f64), Some(0.1_f64));
            assert_eq!(ratio_obj.get("maximum").and_then(Value::as_f64), Some(1.0_f64));

            // Finite f32: bounds must admit serialized f32::MIN (-3.4028235e38) and f32::MAX (3.4028235e38).
            let finite_schema =
                Schema::FloatInterval { min: f64::from(f32::MIN), max: f64::from(f32::MAX) };
            let finite_val = Value::from(float_domain_schemars::<f32>(&finite_schema));
            let finite_obj = finite_val.as_object().unwrap();
            assert!(finite_obj.get("minimum").and_then(Value::as_f64).unwrap() <= -3.402_823_5e38);
            assert!(finite_obj.get("maximum").and_then(Value::as_f64).unwrap() >= 3.402_823_5e38);

            // Non-FloatInterval fallback on f32 and FloatInterval passthrough on f64.
            assert_eq!(
                Value::from(float_domain_schemars::<f32>(&Schema::Opaque)),
                Value::from(true)
            );
            let f64_val = Value::from(float_domain_schemars::<f64>(&ratio_schema));
            assert_eq!(
                f64_val.as_object().unwrap().get("minimum").and_then(Value::as_f64),
                Some(f64::from(0.1_f32))
            );
        }
    }

    mod model_map_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_map_schemars;

        #[test]
        fn narrows_base_map_schema_with_property_count_bounds() {
            let val = Value::from(model_map_schemars(0, 8, JsonSchemaVal::from(true)));
            let all_of = val.as_object().unwrap().get("allOf").unwrap().as_array().unwrap();
            assert_eq!(all_of.len(), 2);
            assert_eq!(all_of[0], Value::from(true));
            let bounds = all_of[1].as_object().unwrap();
            assert_eq!(bounds.get("type"), Some(&Value::from("object")));
            assert_eq!(bounds.get("minProperties"), Some(&Value::from(0)));
            assert_eq!(bounds.get("maxProperties"), Some(&Value::from(8)));
        }
    }

    mod http_url_schemars {
        use serde_json::Value;

        use super::super::http_url_schemars;

        #[test]
        fn builds_uri_format_string_schema_with_http_url_bounds() {
            let val = Value::from(http_url_schemars());
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("string")));
            assert_eq!(obj.get("format"), None);
            assert_eq!(obj.get("pattern"), Some(&Value::from("^https?://")));
            assert_eq!(obj.get("minLength"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxLength"), Some(&Value::from(2048)));
        }
    }

    mod extended_date_field_schemars {
        use serde_json::Value;

        use super::super::extended_date_field_schemars;

        #[test]
        fn builds_disjoint_one_of_rfc3339_and_extended_year_pattern() {
            let val = Value::from(extended_date_field_schemars());
            let one_of = val.as_object().unwrap().get("oneOf").unwrap().as_array().unwrap();
            assert_eq!(one_of.len(), 2);
            assert_eq!(one_of[0].get("format"), Some(&Value::from("date")));
            assert!(
                one_of[0].get("pattern").and_then(Value::as_str).unwrap().starts_with("^[0-9]{4}-")
            );
            assert!(one_of[1].get("pattern").and_then(Value::as_str).unwrap().starts_with('^'));
        }
    }

    mod type_schema_id {
        use super::super::type_schema_id;

        #[test]
        fn distinguishes_block_local_types_with_identical_type_names() {
            let first = {
                struct Entry;
                type_schema_id::<Entry>()
            };
            let second = {
                struct Entry;
                type_schema_id::<Entry>()
            };
            assert_ne!(first, second);
            assert!(first.contains("Entry#TypeId"));
            assert!(second.contains("Entry#TypeId"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod schema_to_schemars {
        use alloc::vec;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::schema_to_schemars;
        use crate::algebra::{CharSet, Schema};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_across_all_schema_variants(
                any_schema in any::<Schema>(),
                min_i in -10_000_i128..=0_i128,
                span_i in 0_i128..=10_000_i128,
                min_f in -1000.0_f64..=0.0_f64,
                span_f in 0.0_f64..=1000.0_f64,
                a in 0_usize..=100_usize,
                b in 0_usize..=100_usize,
            ) {
                let rendered_any = schema_to_schemars(&any_schema);
                prop_assert_eq!(
                    rendered_any.as_bool() == Some(true),
                    matches!(any_schema, Schema::Opaque)
                );
                prop_assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::from(false));
                prop_assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::from(true));

                let max_i = min_i + span_i;
                let int_val = Value::from(schema_to_schemars(&Schema::IntInterval { min: min_i, max: max_i }));
                if let Some(obj) = int_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("integer")));
                    prop_assert_eq!(obj.get("minimum"), Some(&Value::from(i64::try_from(min_i).unwrap())));
                    prop_assert_eq!(obj.get("maximum"), Some(&Value::from(i64::try_from(max_i).unwrap())));
                } else {
                    prop_assert!(false);
                }

                // Cover u64-exact (> i64::MAX) and i128-f64 fallback arms.
                let wide_u64 = Value::from(schema_to_schemars(&Schema::IntInterval {
                    min: i128::from(i64::MAX) + 1,
                    max: i128::from(u64::MAX),
                }));
                prop_assert_eq!(
                    wide_u64.as_object().unwrap().get("maximum"),
                    Some(&Value::from(u64::MAX))
                );
                let wide_i128 = Value::from(schema_to_schemars(&Schema::IntInterval {
                    min: i128::MIN,
                    max: i128::MAX,
                }));
                prop_assert!(
                    wide_i128.as_object().unwrap()["minimum"].as_f64().unwrap()
                        <= wide_i128.as_object().unwrap()["maximum"].as_f64().unwrap()
                );

                let max_f = min_f + span_f;
                let flt_val = Value::from(schema_to_schemars(&Schema::FloatInterval { min: min_f, max: max_f }));
                if let Some(obj) = flt_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("number")));
                    prop_assert!(obj["minimum"].as_f64().unwrap() <= obj["maximum"].as_f64().unwrap());
                } else {
                    prop_assert!(false);
                }

                // Empty charset always clamps maxLength to 0.
                let empty_cs_val = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: 0,
                    max_chars: Some(a + 1),
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::EMPTY,
                    opaque: false,
                }));
                prop_assert_eq!(
                    empty_cs_val.as_object().unwrap().get("maxLength"),
                    Some(&Value::from(0_u32))
                );

                // Non-ASCII string: min_chars and max_chars pass through unchanged.
                let unicode_some = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: a,
                    max_chars: Some(a + b),
                    min_bytes: a + 5,
                    max_bytes: Some(b),
                    charset: CharSet::ANY,
                    opaque: false,
                }));
                if let Some(obj) = unicode_some.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                    prop_assert_eq!(obj.get("minLength"), Some(&Value::from(u32::try_from(a).unwrap())));
                    prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(u32::try_from(a + b).unwrap())));
                    prop_assert_eq!(obj.get("pattern"), None);
                } else {
                    prop_assert!(false);
                }

                // ASCII string across all 4 (max_chars, max_bytes) option combinations.
                let expected_min = Value::from(u32::try_from(a.max(b)).unwrap());
                for (max_c, max_b, exp_max) in [
                    (Some(a), Some(b), Some(Value::from(u32::try_from(a.min(b)).unwrap()))),
                    (Some(a), None, Some(Value::from(u32::try_from(a).unwrap()))),
                    (None, Some(b), Some(Value::from(u32::try_from(b).unwrap()))),
                    (None, None, None),
                ] {
                    let s_val = Value::from(schema_to_schemars(&Schema::Str {
                        min_chars: a,
                        max_chars: max_c,
                        min_bytes: b,
                        max_bytes: max_b,
                        charset: CharSet::ASCII_LOWERCASE,
                        opaque: false,
                    }));
                    if let Some(obj) = s_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                        prop_assert_eq!(obj.get("minLength"), Some(&expected_min));
                        prop_assert_eq!(obj.get("maxLength"), exp_max.as_ref());
                        prop_assert!(obj.get("pattern").is_some());
                    } else {
                        prop_assert!(false);
                    }
                }

                // ClosedSet, Seq (Some + None), Map (Some + None).
                let cs_val = Value::from(schema_to_schemars(&Schema::ClosedSet { variants: vec!["x", "y"] }));
                if let Some(obj) = cs_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                    prop_assert_eq!(obj["enum"].as_array().unwrap().len(), 2);
                } else {
                    prop_assert!(false);
                }

                for (max_items, unique_items) in [(Some(a + b), true), (None, false)] {
                    let seq_val = Value::from(schema_to_schemars(&Schema::Seq {
                        min_items: a,
                        max_items,
                        unique_items,
                    }));
                    if let Some(obj) = seq_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                        prop_assert_eq!(obj.get("minItems"), Some(&Value::from(u32::try_from(a).unwrap())));
                        let expected_max = max_items.map(|m| Value::from(u32::try_from(m).unwrap()));
                        prop_assert_eq!(obj.get("maxItems"), expected_max.as_ref());
                        let expected_unique = unique_items.then_some(Value::from(true));
                        prop_assert_eq!(obj.get("uniqueItems"), expected_unique.as_ref());
                    } else {
                        prop_assert!(false);
                    }
                }

                for max_entries in [Some(a + b), None] {
                    let map_val = Value::from(schema_to_schemars(&Schema::Map { min_entries: a, max_entries }));
                    if let Some(obj) = map_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("object")));
                        prop_assert_eq!(obj.get("minProperties"), Some(&Value::from(u32::try_from(a).unwrap())));
                        let expected_max = max_entries.map(|m| Value::from(u32::try_from(m).unwrap()));
                        prop_assert_eq!(obj.get("maxProperties"), expected_max.as_ref());
                    } else {
                        prop_assert!(false);
                    }
                }
            }
        }
    }

    mod model_object_schemars {
        use alloc::vec::Vec;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_object_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn marks_all_fields_required_and_closed(flag in any::<bool>()) {
                let fields: Vec<(&str, JsonSchemaVal)> = alloc::vec![
                    ("first", JsonSchemaVal::from(flag)),
                    ("second", JsonSchemaVal::from(!flag)),
                ];
                let val = Value::from(model_object_schemars(&fields));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("object")));
                prop_assert_eq!(obj.get("additionalProperties"), Some(&Value::from(false)));
                prop_assert_eq!(obj["required"].as_array().unwrap().len(), 2);
                prop_assert_eq!(&obj["properties"]["first"], &Value::from(flag));
                prop_assert_eq!(&obj["properties"]["second"], &Value::from(!flag));
            }
        }
    }

    mod date_field_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::date_field_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_emits_string_date_format(_seed in any::<u8>()) {
                let val = Value::from(date_field_schemars());
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                prop_assert_eq!(obj.get("format"), Some(&Value::from("date")));
                prop_assert!(obj.get("pattern").is_some());
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::uuid_version_schemars;
        use crate::kernel::Refined;
        use crate::primitive::IndexBelow;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_uuid_format_and_exact_version_pattern(
                idx in any::<Refined<usize, IndexBelow<7>>>(),
            ) {
                const BUILDERS: [(u8, fn() -> JsonSchemaVal); 7] = [
                    (1, uuid_version_schemars::<1>),
                    (3, uuid_version_schemars::<3>),
                    (4, uuid_version_schemars::<4>),
                    (5, uuid_version_schemars::<5>),
                    (6, uuid_version_schemars::<6>),
                    (7, uuid_version_schemars::<7>),
                    (8, uuid_version_schemars::<8>),
                ];
                let (v, build) = *idx.get_from(&BUILDERS);
                let val = Value::from(build());
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                prop_assert_eq!(obj.get("format"), Some(&Value::from("uuid")));
                prop_assert_eq!(obj.get("minLength"), Some(&Value::from(36)));
                prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(36)));
                let pat = obj.get("pattern").unwrap().as_str().unwrap();
                let expected_frag = alloc::format!("-{v}[0-9a-fA-F]{{3}}-[89abAB]");
                prop_assert!(pat.contains(&expected_frag));
            }
        }
    }

    mod domain_seq_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::domain_seq_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_optional_max_unique_and_items(
                min in 0_usize..=100_usize,
                max_opt in proptest::option::of(0_usize..=100_usize),
                unique in any::<bool>(),
                flag in any::<bool>(),
            ) {
                let max = max_opt.map(|span| min + span);
                let val = Value::from(domain_seq_schemars(min, max, unique, JsonSchemaVal::from(flag)));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                prop_assert_eq!(obj.get("minItems"), Some(&Value::from(u32::try_from(min).unwrap())));
                let expected_max = max.map(|m| Value::from(u32::try_from(m).unwrap()));
                let expected_unique = unique.then(|| Value::from(true));
                prop_assert_eq!(obj.get("maxItems"), expected_max.as_ref());
                prop_assert_eq!(obj.get("uniqueItems"), expected_unique.as_ref());
                prop_assert_eq!(obj.get("items"), Some(&Value::from(flag)));
            }
        }
    }

    mod model_seq_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_seq_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_and_item_schema(
                min in 0_usize..=100_usize,
                span in 0_usize..=100_usize,
                flag in any::<bool>(),
            ) {
                let max = min + span;
                let val = Value::from(model_seq_schemars(min, max, JsonSchemaVal::from(flag)));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                prop_assert_eq!(obj.get("minItems"), Some(&Value::from(u32::try_from(min).unwrap())));
                prop_assert_eq!(obj.get("maxItems"), Some(&Value::from(u32::try_from(max).unwrap())));
                prop_assert_eq!(obj.get("items"), Some(&Value::from(flag)));
            }
        }
    }

    mod model_map_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_map_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_and_base_map_schema(
                min in 0_usize..=100_usize,
                span in 0_usize..=100_usize,
                flag in any::<bool>(),
            ) {
                let max = min + span;
                let val = Value::from(model_map_schemars(min, max, JsonSchemaVal::from(flag)));
                let all_of = val.as_object().unwrap().get("allOf").unwrap().as_array().unwrap();
                prop_assert_eq!(all_of.len(), 2);
                prop_assert_eq!(&all_of[0], &Value::from(flag));
                let bounds = all_of[1].as_object().unwrap();
                prop_assert_eq!(bounds.get("type"), Some(&Value::from("object")));
                prop_assert_eq!(
                    bounds.get("minProperties"),
                    Some(&Value::from(u32::try_from(min).unwrap())),
                );
                prop_assert_eq!(
                    bounds.get("maxProperties"),
                    Some(&Value::from(u32::try_from(max).unwrap())),
                );
            }
        }
    }

    mod http_url_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::http_url_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_emits_uri_format_with_bounds(_n in 0u8..8u8) {
                let val = Value::from(http_url_schemars());
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                prop_assert_eq!(obj.get("format"), None);
                prop_assert_eq!(obj.get("pattern"), Some(&Value::from("^https?://")));
                prop_assert_eq!(obj.get("minLength"), Some(&Value::from(1)));
                prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(2048)));
            }
        }
    }

    mod float_domain_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::float_domain_schemars;
        use crate::algebra::Schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn f32_schema_always_admits_both_exact_and_serialized_endpoints(
                a in <f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
                b in <f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
            ) {
                let (lo_f32, hi_f32) = if a <= b { (a, b) } else { (b, a) };
                let schema =
                    Schema::FloatInterval { min: f64::from(lo_f32), max: f64::from(hi_f32) };
                let js = Value::from(float_domain_schemars::<f32>(&schema));
                let obj = js.as_object().unwrap();
                let min_bound = obj.get("minimum").and_then(Value::as_f64).unwrap();
                let max_bound = obj.get("maximum").and_then(Value::as_f64).unwrap();
                let lo_wire: f64 = serde_json::to_string(&lo_f32).unwrap().parse().unwrap();
                let hi_wire: f64 = serde_json::to_string(&hi_f32).unwrap().parse().unwrap();
                prop_assert!(min_bound <= f64::from(lo_f32) && min_bound <= lo_wire);
                prop_assert!(max_bound >= f64::from(hi_f32) && max_bound >= hi_wire);

                prop_assert_eq!(
                    Value::from(float_domain_schemars::<f32>(&Schema::Opaque)),
                    Value::from(true)
                );
                let f64_js = Value::from(float_domain_schemars::<f64>(&schema));
                prop_assert_eq!(
                    f64_js.as_object().unwrap().get("minimum").and_then(Value::as_f64),
                    Some(f64::from(lo_f32))
                );
            }
        }
    }

    mod extended_date_field_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::extended_date_field_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_emits_two_branch_one_of(_n in 0u8..8u8) {
                let val = Value::from(extended_date_field_schemars());
                let one_of = val.as_object().unwrap().get("oneOf").unwrap().as_array().unwrap();
                prop_assert_eq!(one_of.len(), 2);
                prop_assert_eq!(one_of[0].get("format"), Some(&Value::from("date")));
                prop_assert!(one_of[1].get("pattern").is_some());
            }
        }
    }

    mod type_schema_id {
        use proptest::prelude::*;

        use super::super::type_schema_id;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn distinct_types_always_yield_distinct_ids(pick in 0u8..2u8) {
                let id_u8 = type_schema_id::<u8>();
                let id_u16 = type_schema_id::<u16>();
                prop_assert_ne!(id_u8.as_ref(), id_u16.as_ref());
                if pick == 0 {
                    prop_assert!(id_u8.contains("u8#TypeId"));
                } else {
                    prop_assert!(id_u16.contains("u16#TypeId"));
                }
            }
        }
    }
}
