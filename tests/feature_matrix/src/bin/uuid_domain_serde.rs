#![forbid(unsafe_code)]

use uuid::Uuid;

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EventId(Uuid);

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<EventId>();
}
