#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
struct TaggedScalar {
    n: u8,
    #[serde(skip)]
    tag: u8,
}

impl schemars::JsonSchema for TaggedScalar {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("TaggedScalar")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        u8::json_schema(generator)
    }
}

#[verin::domain(len(2..=2), distinct, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TaggedDistinct(Vec<TaggedScalar>);

fn main() {}
