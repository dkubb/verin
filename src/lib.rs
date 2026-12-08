//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow untrusted inputs at a single audited construction boundary and carry
//! zero-cost domain invariants downstream.

#![no_std]
#![forbid(unsafe_code)]

pub use verin_core::{
    AboveMax, And, AtLeast, AtMost, BelowMin, Chain, DomainType, Either, IndexBelow,
    IndexOutOfRange, Normalize, Numeric, Or, ParseError, Predicate, RangeError, Refined, Value,
    Within,
};

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, DomainType, Either, IndexBelow, Normalize, Or, Predicate,
        Refined, Value, Within,
    };
}
