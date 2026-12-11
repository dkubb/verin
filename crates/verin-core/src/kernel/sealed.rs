//! Sealed trait module preventing external crates from forging kernel proofs.

use super::value::Value;

pub trait Sealed {}

/// Parameterized seal for [`crate::kernel::Implies`], preventing external
/// crates from implementing `Implies<LocalT, ForeignW>` or
/// `Implies<ForeignT, LocalW>` on any built-in `Sealed` predicate under
/// RFC 2451 orphan rules.
pub trait SealedImplies<T: Value, W> {}

/// Parameterized seal for [`crate::kernel::ClonePreservingFor`], preventing
/// external crates from forging infallible `Clone` proofs for predicates that
/// may observe representation details not preserved by `Clone`.
pub trait SealedClonePreserving<P: ?Sized> {}
