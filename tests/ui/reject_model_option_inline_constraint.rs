#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct OptionalInline {
    #[verin(0..=5)]
    priority: Option<u8>,
}

fn main() {
    let _ = OptionalInline::try_new(Some(3));
}
