#![forbid(unsafe_code)]

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StaticLabel {
    #[verin(chars(1..=2))]
    label: &'static str,
}

fn main() {
    let _ = StaticLabel::try_new("ok");
}
