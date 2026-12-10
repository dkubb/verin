#[verin::domain(uuid_v7, 1..=10)]
#[derive(Debug, Clone, Copy)]
pub struct BadUuidCombo(::uuid::Uuid);

fn main() {}
