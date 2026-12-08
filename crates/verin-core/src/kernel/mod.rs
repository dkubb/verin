//! Layer 0 refinement microkernel.
//!
//! Contains the single audited construction boundary `Refined::from_proven`,
//! which is `pub(in crate::kernel)` so no other module or crate can call it.

mod carrier;
mod const_ctor;
pub(crate) mod sealed;
mod traits;
mod value;

pub use carrier::Refined;
pub use traits::{AlwaysValidGate, DomainType, Gate, Implies, Normalize, Predicate, force_gate};
pub use value::Value;
