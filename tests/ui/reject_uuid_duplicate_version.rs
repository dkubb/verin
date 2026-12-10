#[verin::domain(uuid_v4, uuid_v7)]
#[derive(Debug, Clone, Copy)]
pub struct DuplicateUuidVersion(::uuid::Uuid);

fn main() {}
