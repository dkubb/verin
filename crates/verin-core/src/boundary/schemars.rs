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
        Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque } => {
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
            let pattern = if *opaque { None } else { charset.to_regex_pattern() };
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
