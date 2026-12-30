#[verin::model(no_proptest, no_serde, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineBorrowedOptOut {
    #[verin(chars(1..=2))]
    chars_label: &'static str,
    #[verin(bytes(1..=2))]
    bytes_label: &'static str,
    #[verin(non_empty)]
    non_empty_label: &'static str,
}

#[verin::model(no_proptest, no_serde, manual_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineBorrowedManualSchemars {
    #[verin(chars(1..=2))]
    label: &'static str,
}

#[cfg(feature = "schemars")]
impl schemars::JsonSchema for InlineBorrowedManualSchemars {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("InlineBorrowedManualSchemars")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<String>()
    }
}

fn main() {
    let ok = InlineBorrowedOptOut::try_new("a", "b", "c").unwrap();
    assert_eq!(*ok.chars_label(), "a");
    let manual = InlineBorrowedManualSchemars::try_new("ab").unwrap();
    assert_eq!(*manual.label(), "ab");
}
