use std::collections::BTreeMap;

#[verin::domain(1..=9, manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ManualSchemaDigit(u8);

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for ManualSchemaDigit {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ManualSchemaDigit")
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "integer", "minimum": 1, "maximum": 9 })
    }
}

#[verin::closed_set(manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualSchemaMode {
    Fast,
}

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for ManualSchemaMode {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ManualSchemaMode")
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "enum": ["Fast"] })
    }
}

#[verin::domain(1..=9, no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoSchemaDigit(u8);

#[verin::domain(len(1..=2), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSchemaVec<T>(Vec<T>);

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for GenericManualSchemaVec<NoSchemaDigit> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("GenericManualSchemaVec_NoSchemaDigit")
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "array",
            "items": { "type": "integer", "minimum": 1, "maximum": 9 },
            "minItems": 1,
            "maxItems": 2
        })
    }
}

#[verin::domain(len_entries(1..=2), manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericManualSchemaMap<K, V>(BTreeMap<K, V>);

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for GenericManualSchemaMap<u8, NoSchemaDigit> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("GenericManualSchemaMap_u8_NoSchemaDigit")
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "additionalProperties": { "type": "integer", "minimum": 1, "maximum": 9 },
            "minProperties": 1,
            "maxProperties": 2
        })
    }
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultModelWithManualSchemars {
    digit: ManualSchemaDigit,
    mode: ManualSchemaMode,
    generic_vec: GenericManualSchemaVec<NoSchemaDigit>,
    generic_map: GenericManualSchemaMap<u8, NoSchemaDigit>,
    #[verin(len(1..=2))]
    digits: Vec<ManualSchemaDigit>,
    #[verin(len_entries(1..=2))]
    table: BTreeMap<ManualSchemaDigit, ManualSchemaMode>,
}

#[verin::model(manual_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualSchemarsModel {
    #[verin(1..=9)]
    n: u8,
}

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for ManualSchemarsModel {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ManualSchemarsModel")
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "properties": { "n": { "type": "integer", "minimum": 1, "maximum": 9 } },
            "required": ["n"],
            "additionalProperties": false
        })
    }
}

fn main() {}
