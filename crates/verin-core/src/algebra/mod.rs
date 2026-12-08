//! Layer 2 self-hosted canonical [`Schema`] algebra.
//!
//! Provides exact closed-form representations of carried domain invariants,
//! intersection/emptiness proofs (`Schema::intersect`), and denotation oracles
//! used by `schemars` `OpenAPI` export and `proptest` / `verin::testing`.

pub mod schema;

pub use schema::{CharSet, CharSetOf, PredicateSchema, Schema, StrSchemaOf};
