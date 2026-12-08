//! Layer 4 boundary adapters for foreign carriers and optional integrations.
//!
//! Boundary modules never call `Refined::from_proven`; they validate through
//! pure [`crate::Predicate`] implementations and compose via Layer 0.

#[cfg(feature = "chrono")]
pub mod date;
