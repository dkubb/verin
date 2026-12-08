//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow untrusted inputs at a single audited construction boundary and carry
//! zero-cost domain invariants downstream.

#![no_std]
#![forbid(unsafe_code)]

pub use verin_core::{And, Chain, DomainType, Either, Normalize, Or, Predicate, Refined, Value};

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{And, Chain, DomainType, Either, Normalize, Or, Predicate, Refined, Value};
}
