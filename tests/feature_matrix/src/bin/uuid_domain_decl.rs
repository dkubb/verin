#![forbid(unsafe_code)]

use uuid::Uuid;

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EventId(Uuid);

fn main() {
    let _ = core::any::type_name::<EventId>();
}
