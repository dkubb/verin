//! Layer 4 boundary adapters for foreign carriers and optional integrations.
//!
//! Boundary modules never call `Refined::from_proven`; they validate through
//! pure [`crate::Predicate`] implementations and compose via Layer 0.

pub mod date;
#[cfg(feature = "decimal")]
pub mod decimal;
#[cfg(feature = "serde")]
pub(crate) mod field_label;
pub mod float;
#[cfg(feature = "serde")]
pub(crate) mod labeled_de;
#[cfg(feature = "regex")]
pub mod pattern;
pub mod range_dispatch;
#[cfg(feature = "schemars")]
pub mod schemars;
#[cfg(feature = "serde")]
pub mod serde;
#[cfg(any(test, feature = "proptest"))]
pub mod testing;
#[cfg(feature = "unicode")]
pub mod unicode;
#[cfg(feature = "url")]
pub mod url;
#[cfg(feature = "uuid")]
pub mod uuid;
pub mod wire;
