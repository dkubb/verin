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
pub use verin_macros::{Value, domain};

/// Hidden plumbing used by `verin-macros` expansions; not part of the public API.
#[doc(hidden)]
pub mod __private {
    pub use verin_core::kernel::{Gate, Implies, force_gate};
    pub use verin_core::primitive::{AtLeastGate, AtMostGate, IndexGate, WithinGate};
}

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, DomainType, Either, IndexBelow, Normalize, Or, Predicate,
        Refined, Value, Within, domain,
    };
}
