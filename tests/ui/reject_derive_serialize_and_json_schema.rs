//! Compile-fail UI test: `#[derive(Serialize)]` and `#[derive(JsonSchema)]`
//! on verin models, domains, and closed sets must fail with actionable messages
//! rather than bare `E0119` or `ModelSeal` errors, and `#[derive(Default)]` on
//! a domain must refer to domain invariants.

#[verin::model]
#[derive(Debug, serde::Serialize)]
pub struct ModelSer {
    #[verin(1..=9)]
    a: u8,
}

#[verin::model]
#[derive(Debug, schemars::JsonSchema)]
pub struct ModelSchema {
    #[verin(1..=9)]
    a: u8,
}

#[verin::domain(1..=9)]
#[derive(Debug, Serialize)]
pub struct DomainSer(u8);

#[verin::domain(1..=9)]
#[derive(Debug, JsonSchema)]
pub struct DomainSchema(u8);

#[verin::domain(1..=9)]
#[derive(Debug, Default)]
pub struct DomainDefault(u8);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ClosedSer {
    A,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, JsonSchema)]
pub enum ClosedSchema {
    A,
}

fn main() {}
