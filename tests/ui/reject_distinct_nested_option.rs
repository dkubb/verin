#[verin::domain(len(2..=2), distinct, no_proptest)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NestedNullDistinct(Vec<Option<Option<u8>>>);

fn main() {}
