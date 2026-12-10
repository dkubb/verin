#[verin::domain(uuid_v2)]
#[derive(Debug, Clone, Copy)]
pub struct BadUuidVersion(::uuid::Uuid);

fn main() {}
