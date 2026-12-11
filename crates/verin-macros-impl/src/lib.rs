//! `verin-macros-impl` — pure `proc-macro2` / `syn` expansion engine for `verin-macros`.
//!
//! Keeping all parsing, validation, and code generation in a regular library
//! crate (separate from the thin `proc-macro = true` shims in `verin-macros`)
//! makes every macro expansion path directly inspectable by `cargo-mutants` and
//! `rti --mutate` as well as standard `cargo test` and LLVM coverage gates.

#![forbid(unsafe_code)]

mod bounds;
/// Expansion engine for `#[verin::closed_set]`.
pub mod closed_set;
/// Expansion engine for `#[verin::domain]`.
pub mod domain;
mod domain_boundary;
mod domain_collection;
mod domain_duration;
mod domain_str;
/// Expansion engine for `#[verin::model]`.
pub mod model;
mod schema_emit;
mod serde_emit;
/// Expansion engine for `#[derive(verin::Value)]`.
pub mod value;
/// Expansion engine for `verin::verus!`.
pub mod verus_attr;
mod verus_emit;
