#![forbid(unsafe_code)]

fn first_byte(item: &[u8; 33]) -> u8 {
    item[0]
}

#[verin::domain(len(2..=2), distinct_by(first_byte, wire_key_preserving))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FixedHashes(Vec<[u8; 33]>);

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<FixedHashes>();
}
