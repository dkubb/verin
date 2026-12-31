//! Sealed trait module preventing external crates from forging kernel proofs.

use super::value::Value;

pub trait Sealed {}

/// Parameterized seal for [`crate::kernel::Implies`], preventing external
/// crates from implementing `Implies<LocalT, ForeignW>` or
/// `Implies<ForeignT, LocalW>` on any built-in `Sealed` predicate under
/// RFC 2451 orphan rules.
pub trait SealedImplies<T: Value, W> {}

/// Parameterized seal for [`crate::kernel::SameWidenCarrier`], preventing
/// external crates from forging cross-carrier widening conversions.
pub trait SealedSameWidenCarrier<Target, SrcRaw, TargetRaw> {}

/// Parameterized seal for [`crate::kernel::ClonePreservingFor`], preventing
/// external crates from forging infallible `Clone` proofs for predicates that
/// may observe representation details not preserved by `Clone`.
pub trait SealedClonePreserving<P: ?Sized> {}

/// Parameterized seal for [`crate::primitive::NormalizedPostcondition`],
/// preventing external crates from certifying incompatible
/// `(Normalizer, Postcondition)` pairs under RFC 2451 orphan rules.
pub trait SealedNormalizedPostcondition<N: ?Sized> {}

/// Dedicated seal for [`crate::primitive::NonEmptyVec`], preventing external
/// crates from forging non-emptiness proofs on generic `Sealed` wrappers such
/// as `And<LocalA, LocalB>` or `Vec<Local>`.
pub trait SealedNonEmptyVec {}

/// Dedicated seal for [`crate::primitive::SeqCarrier`].
pub trait SealedSeqCarrier {}

/// Dedicated seal for [`crate::primitive::MapCarrier`].
pub trait SealedMapCarrier {}
