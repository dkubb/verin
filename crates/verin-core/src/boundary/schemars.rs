//! `schemars` JSON Schema / `OpenAPI` adapter derived directly from
//! [`crate::Schema`].

use alloc::string::String;
use alloc::vec::Vec;

pub use ::schemars;
use schemars::Schema as JsonSchemaVal;
pub use schemars::SchemaGenerator as SchemarsGenerator;
use serde_json::{Map, Value};

use crate::algebra::Schema;

/// Translate a canonical `verin` [`Schema`] into a `schemars` JSON Schema
/// object (draft 2020-12 / `OpenAPI` 3.1 compatible).
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn schema_to_schemars(schema: &Schema) -> JsonSchemaVal {
    match schema {
        Schema::Empty => JsonSchemaVal::from(false),
        Schema::Opaque => JsonSchemaVal::from(true),
        Schema::IntInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("integer"));
            obj.insert(String::from("minimum"), Value::from(*min as f64));
            obj.insert(String::from("maximum"), Value::from(*max as f64));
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
            let eff_max = if charset.allow_non_ascii {
                *max_chars
            } else {
                match (max_chars, max_bytes) {
                    (Some(a), Some(b)) => Some((*a).min(*b)),
                    (Some(a), None) | (None, Some(a)) => Some(*a),
                    (None, None) => None,
                }
            };
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("string"));
            obj.insert(
                String::from("minLength"),
                Value::from(eff_min.min(u32::MAX as usize) as u32),
            );
            if let Some(max_len) = eff_max {
                obj.insert(
                    String::from("maxLength"),
                    Value::from(max_len.min(u32::MAX as usize) as u32),
                );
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
            obj.insert(
                String::from("minItems"),
                Value::from((*min_items).min(u32::MAX as usize) as u32),
            );
            if let Some(max_i) = max_items {
                obj.insert(
                    String::from("maxItems"),
                    Value::from((*max_i).min(u32::MAX as usize) as u32),
                );
            }
            if *unique_items {
                obj.insert(String::from("uniqueItems"), Value::from(true));
            }
            JsonSchemaVal::from(obj)
        }
        Schema::Map { min_entries, max_entries } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("object"));
            obj.insert(
                String::from("minProperties"),
                Value::from((*min_entries).min(u32::MAX as usize) as u32),
            );
            if let Some(max_e) = max_entries {
                obj.insert(
                    String::from("maxProperties"),
                    Value::from((*max_e).min(u32::MAX as usize) as u32),
                );
            }
            JsonSchemaVal::from(obj)
        }
    }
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
        fn maps_empty_opaque_numeric_closed_set_seq_and_map_schemas() {
            assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::from(false));
            assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::from(true));
            assert!(into_object(JsonSchemaVal::from(false)).is_none());

            let int_obj =
                into_object(schema_to_schemars(&Schema::IntInterval { min: -10, max: 42 }))
                    .unwrap();
            assert_eq!(int_obj.get("type"), Some(&Value::from("integer")));
            assert_eq!(int_obj.get("minimum"), Some(&Value::from(-10.0)));
            assert_eq!(int_obj.get("maximum"), Some(&Value::from(42.0)));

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
                    prop_assert!(obj["minimum"].as_f64().unwrap() <= obj["maximum"].as_f64().unwrap());
                } else {
                    prop_assert!(false);
                }

                let max_f = min_f + span_f;
                let flt_val = Value::from(schema_to_schemars(&Schema::FloatInterval { min: min_f, max: max_f }));
                if let Some(obj) = flt_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("number")));
                    prop_assert!(obj["minimum"].as_f64().unwrap() <= obj["maximum"].as_f64().unwrap());
                } else {
                    prop_assert!(false);
                }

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
}
