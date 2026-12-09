//! `schemars` JSON Schema / `OpenAPI` adapter derived directly from
//! [`crate::Schema`].

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

pub use ::schemars;
pub use schemars::r#gen::SchemaGenerator as SchemarsGenerator;
use schemars::schema::{
    ArrayValidation, InstanceType, NumberValidation, ObjectValidation, Schema as JsonSchemaVal,
    SchemaObject, StringValidation,
};

use crate::algebra::Schema;

/// Translate a canonical `verin` [`Schema`] into a `schemars` JSON Schema
/// object (draft-07 / `OpenAPI` compatible).
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn schema_to_schemars(schema: &Schema) -> JsonSchemaVal {
    match schema {
        Schema::Empty => JsonSchemaVal::Bool(false),
        Schema::Opaque => JsonSchemaVal::Bool(true),
        Schema::IntInterval { min, max } => JsonSchemaVal::Object(SchemaObject {
            instance_type: Some(InstanceType::Integer.into()),
            number: Some(Box::new(NumberValidation {
                minimum: Some(*min as f64),
                maximum: Some(*max as f64),
                ..NumberValidation::default()
            })),
            ..SchemaObject::default()
        }),
        Schema::FloatInterval { min, max } => JsonSchemaVal::Object(SchemaObject {
            instance_type: Some(InstanceType::Number.into()),
            number: Some(Box::new(NumberValidation {
                minimum: Some(*min),
                maximum: Some(*max),
                ..NumberValidation::default()
            })),
            ..SchemaObject::default()
        }),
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
            let pattern = charset.to_regex_pattern();
            JsonSchemaVal::Object(SchemaObject {
                instance_type: Some(InstanceType::String.into()),
                string: Some(Box::new(StringValidation {
                    min_length: Some(eff_min.min(u32::MAX as usize) as u32),
                    max_length: eff_max.map(|m| m.min(u32::MAX as usize) as u32),
                    pattern,
                })),
                ..SchemaObject::default()
            })
        }
        Schema::ClosedSet { variants } => {
            let values: Vec<serde_json::Value> =
                variants.iter().map(|&v| serde_json::Value::String(String::from(v))).collect();
            JsonSchemaVal::Object(SchemaObject {
                instance_type: Some(InstanceType::String.into()),
                enum_values: Some(values),
                ..SchemaObject::default()
            })
        }
        Schema::Seq { min_items, max_items } => JsonSchemaVal::Object(SchemaObject {
            instance_type: Some(InstanceType::Array.into()),
            array: Some(Box::new(ArrayValidation {
                min_items: Some((*min_items).min(u32::MAX as usize) as u32),
                max_items: max_items.map(|m| m.min(u32::MAX as usize) as u32),
                ..ArrayValidation::default()
            })),
            ..SchemaObject::default()
        }),
        Schema::Map { min_entries, max_entries } => JsonSchemaVal::Object(SchemaObject {
            instance_type: Some(InstanceType::Object.into()),
            object: Some(Box::new(ObjectValidation {
                min_properties: Some((*min_entries).min(u32::MAX as usize) as u32),
                max_properties: max_entries.map(|m| m.min(u32::MAX as usize) as u32),
                ..ObjectValidation::default()
            })),
            ..SchemaObject::default()
        }),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod schema_to_schemars {
        use alloc::boxed::Box;
        use alloc::vec;

        use schemars::schema::{InstanceType, Schema as JsonSchemaVal, SchemaObject, SingleOrVec};

        use super::super::schema_to_schemars;
        use crate::algebra::{CharSet, Schema};

        fn into_object(val: JsonSchemaVal) -> Option<SchemaObject> {
            match val {
                JsonSchemaVal::Object(obj) => Some(obj),
                JsonSchemaVal::Bool(_) => None,
            }
        }

        #[test]
        fn maps_empty_opaque_numeric_closed_set_seq_and_map_schemas() {
            assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::Bool(false));
            assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::Bool(true));
            assert!(into_object(JsonSchemaVal::Bool(false)).is_none());

            let int_obj =
                into_object(schema_to_schemars(&Schema::IntInterval { min: -10, max: 42 }))
                    .unwrap();
            assert_eq!(
                int_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::Integer)))
            );
            let num = int_obj.number.unwrap();
            assert_eq!(num.minimum, Some(-10.0));
            assert_eq!(num.maximum, Some(42.0));

            let flt_obj =
                into_object(schema_to_schemars(&Schema::FloatInterval { min: 0.25, max: 1.5 }))
                    .unwrap();
            assert_eq!(
                flt_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::Number)))
            );
            let fnum = flt_obj.number.unwrap();
            assert_eq!(fnum.minimum, Some(0.25));
            assert_eq!(fnum.maximum, Some(1.5));

            let cs_obj = into_object(schema_to_schemars(&Schema::ClosedSet {
                variants: vec!["free", "pro"],
            }))
            .unwrap();
            assert_eq!(
                cs_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::String)))
            );
            assert_eq!(
                cs_obj.enum_values,
                Some(vec![
                    serde_json::Value::String("free".into()),
                    serde_json::Value::String("pro".into()),
                ])
            );

            let seq_obj =
                into_object(schema_to_schemars(&Schema::Seq { min_items: 1, max_items: Some(5) }))
                    .unwrap();
            assert_eq!(
                seq_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::Array)))
            );
            let arr = seq_obj.array.unwrap();
            assert_eq!(arr.min_items, Some(1));
            assert_eq!(arr.max_items, Some(5));

            let seq_u =
                into_object(schema_to_schemars(&Schema::Seq { min_items: 0, max_items: None }))
                    .unwrap();
            assert_eq!(seq_u.array.unwrap().max_items, None);

            let map_obj = into_object(schema_to_schemars(&Schema::Map {
                min_entries: 2,
                max_entries: Some(8),
            }))
            .unwrap();
            assert_eq!(
                map_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::Object)))
            );
            let obj = map_obj.object.unwrap();
            assert_eq!(obj.min_properties, Some(2));
            assert_eq!(obj.max_properties, Some(8));

            let map_u =
                into_object(schema_to_schemars(&Schema::Map { min_entries: 0, max_entries: None }))
                    .unwrap();
            assert_eq!(map_u.object.unwrap().max_properties, None);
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
            assert_eq!(
                u_obj.instance_type,
                Some(SingleOrVec::Single(Box::new(InstanceType::String)))
            );
            let u_str = u_obj.string.unwrap();
            assert_eq!(u_str.min_length, Some(2));
            assert_eq!(u_str.max_length, Some(6));
            assert_eq!(u_str.pattern, None);

            // ASCII charset reconciles char and byte bounds for all 4 Option pairs.
            for (max_chars, max_bytes, expected_max) in [
                (Some(5), Some(3), Some(3)),
                (Some(3), Some(5), Some(3)),
                (Some(7), None, Some(7)),
                (None, Some(9), Some(9)),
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
                let sv = obj.string.unwrap();
                assert_eq!(sv.min_length, Some(3));
                assert_eq!(sv.max_length, expected_max);
                assert_eq!(sv.pattern.as_deref(), Some("^[0-9]*$"));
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
        use schemars::schema::{InstanceType, Schema as JsonSchemaVal};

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
                    matches!(rendered_any, JsonSchemaVal::Bool(true)),
                    matches!(any_schema, Schema::Opaque)
                );
                prop_assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::Bool(false));
                prop_assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::Bool(true));

                let max_i = min_i + span_i;
                if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::IntInterval { min: min_i, max: max_i }) {
                    prop_assert_eq!(obj.instance_type, Some(InstanceType::Integer.into()));
                    let nv = obj.number.unwrap();
                    prop_assert!(nv.minimum.unwrap() <= nv.maximum.unwrap());
                } else {
                    prop_assert!(false);
                }

                let max_f = min_f + span_f;
                if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::FloatInterval { min: min_f, max: max_f }) {
                    prop_assert_eq!(obj.instance_type, Some(InstanceType::Number.into()));
                    let nv = obj.number.unwrap();
                    prop_assert!(nv.minimum.unwrap() <= nv.maximum.unwrap());
                } else {
                    prop_assert!(false);
                }

                // Non-ASCII string: min_chars and max_chars pass through unchanged.
                let unicode_some = schema_to_schemars(&Schema::Str {
                    min_chars: a,
                    max_chars: Some(a + b),
                    min_bytes: a + 5,
                    max_bytes: Some(b),
                    charset: CharSet::ANY,
                    opaque: false,
                });
                if let JsonSchemaVal::Object(obj) = unicode_some {
                    prop_assert_eq!(obj.instance_type, Some(InstanceType::String.into()));
                    let sv = obj.string.unwrap();
                    prop_assert_eq!(sv.min_length, Some(u32::try_from(a).unwrap()));
                    prop_assert_eq!(sv.max_length, Some(u32::try_from(a + b).unwrap()));
                } else {
                    prop_assert!(false);
                }

                // ASCII string across all 4 (max_chars, max_bytes) option combinations.
                let expected_min = u32::try_from(a.max(b)).unwrap();
                for (max_c, max_b, exp_max) in [
                    (Some(a), Some(b), Some(u32::try_from(a.min(b)).unwrap())),
                    (Some(a), None, Some(u32::try_from(a).unwrap())),
                    (None, Some(b), Some(u32::try_from(b).unwrap())),
                    (None, None, None),
                ] {
                    if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::Str {
                        min_chars: a,
                        max_chars: max_c,
                        min_bytes: b,
                        max_bytes: max_b,
                        charset: CharSet::ASCII_LOWERCASE,
                        opaque: false,
                    }) {
                        prop_assert_eq!(obj.instance_type, Some(InstanceType::String.into()));
                        let sv = obj.string.unwrap();
                        prop_assert_eq!(sv.min_length, Some(expected_min));
                        prop_assert_eq!(sv.max_length, exp_max);
                    } else {
                        prop_assert!(false);
                    }
                }

                // ClosedSet, Seq (Some + None), Map (Some + None).
                if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::ClosedSet { variants: vec!["x", "y"] }) {
                    prop_assert_eq!(obj.instance_type, Some(InstanceType::String.into()));
                    prop_assert_eq!(obj.enum_values.unwrap().len(), 2);
                } else {
                    prop_assert!(false);
                }

                for max_items in [Some(a + b), None] {
                    if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::Seq { min_items: a, max_items }) {
                        prop_assert_eq!(obj.instance_type, Some(InstanceType::Array.into()));
                        let av = obj.array.unwrap();
                        prop_assert_eq!(av.min_items, Some(u32::try_from(a).unwrap()));
                        prop_assert_eq!(av.max_items, max_items.map(|m| u32::try_from(m).unwrap()));
                    } else {
                        prop_assert!(false);
                    }
                }

                for max_entries in [Some(a + b), None] {
                    if let JsonSchemaVal::Object(obj) = schema_to_schemars(&Schema::Map { min_entries: a, max_entries }) {
                        prop_assert_eq!(obj.instance_type, Some(InstanceType::Object.into()));
                        let ov = obj.object.unwrap();
                        prop_assert_eq!(ov.min_properties, Some(u32::try_from(a).unwrap()));
                        prop_assert_eq!(ov.max_properties, max_entries.map(|m| u32::try_from(m).unwrap()));
                    } else {
                        prop_assert!(false);
                    }
                }
            }
        }
    }
}
