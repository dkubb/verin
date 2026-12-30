#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharsBorrowed {
    #[verin(chars(1..=2))]
    label: &'static str,
}

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytesBorrowed {
    #[verin(bytes(1..=2))]
    label: &'static str,
}

#[verin::model(no_proptest, no_serde)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonEmptyBorrowed {
    #[verin(non_empty)]
    label: &'static str,
}

fn main() {}
