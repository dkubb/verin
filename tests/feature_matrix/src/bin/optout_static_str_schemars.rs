#![forbid(unsafe_code)]

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StaticLabel {
    #[verin(chars(1..=2))]
    label: &'static str,
}

fn assert_schemars<T: schemars::JsonSchema>() {
    let _ = schemars::schema_for!(T);
}

fn main() {
    assert_schemars::<StaticLabel>();
}
