//! Compile-fail UI test: `http_url`, `uuid_v7`, and date range domains on
//! wrong carriers must fail with a single type mismatch at the inner field.

#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq)]
pub struct BadUrl(String);

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, PartialEq)]
pub struct BadUuid(String);

#[verin::domain(2025-01-01..=2035-12-31)]
#[derive(Debug, Clone, PartialEq)]
pub struct BadDate(String);

fn main() {}
