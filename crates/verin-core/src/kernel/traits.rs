//! Core Layer 0 traits: `Gate`, `Predicate`, `Normalize`, `Implies`,
//! and `DomainType`.

use super::carrier::Refined;
use super::sealed::Sealed;
use super::value::Value;

/// Compile-time well-formedness gate sealed to `verin-core`.
///
/// Invalid type-level parameters (such as inverted ranges `Within<20, 10>` or
/// `IndexBelow<0>`) fail to compile when [`force_gate`] evaluates `G::VALID`.
pub trait Gate: Sealed {
    /// Evaluated at compile time; fails compilation if the parameters are invalid.
    const VALID: ();
}

/// Force compile-time evaluation of [`Gate::VALID`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
pub const fn force_gate<G: Gate>() {
    let () = G::VALID;
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Force compile-time evaluation of [`Gate::VALID`].
    #[verifier::external_body]
    #[inline]
    pub const fn force_gate<G: Gate>() {
        let () = G::VALID;
    }
}

/// Trivially valid compile-time gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlwaysValidGate;

impl Sealed for AlwaysValidGate {}

impl Gate for AlwaysValidGate {
    const VALID: () = ();
}

/// Pure, side-effect-free invariant predicate over `&T`.
///
/// Because `check` receives a shared borrow `&T`, every `Predicate` is pure
/// and idempotent by construction (`carried(P) == adm(P)`). Ingress
/// canonicalization (such as trimming or case-folding) belongs in
/// [`Normalize`], which runs once before checking a `Predicate`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a pure `verin::Predicate<{T}>`",
    label = "expected a pure predicate over `&{T}`",
    note = "implement `verin::Predicate<{T}>` for pure checks; put ingress normalizers inside `normalize(...)` or `try_new_normalized`"
)]
pub trait Predicate<T: ?Sized> {
    /// Exact error returned when `value` violates this predicate.
    type Error;

    /// Check whether `value` satisfies this invariant.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when `value` violates the invariant.
    fn check(value: &T) -> Result<(), Self::Error>;
}

/// Ingress canonicalizer that runs once at the untrusted boundary before
/// checking a [`Predicate`].
///
/// `Normalize` types intentionally do **not** implement [`Predicate`], so
/// placing a normalizer inside `And`/`Or` or after a predicate is a compile
/// error.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `verin::Normalize<{T}>` canonicalizer",
    label = "expected an ingress normalizer for `{T}`",
    note = "built-in string normalizers include `trim`, `ascii_uppercase`, and `ascii_lowercase`"
)]
pub trait Normalize<T> {
    /// Canonicalize `raw` idempotently (`normalize(normalize(x)) == normalize(x)`).
    fn normalize(raw: T) -> T;
}

/// Sealed library-proved subtyping edge allowing zero-cost [`Refined::weaken`].
#[diagnostic::on_unimplemented(
    message = "cannot prove `{Self}` implies `{W}` on `{T}`",
    label = "no sealed widening proof exists from `{Self}` to `{W}`",
    note = "check that the target bounds fully enclose the source bounds, or use `try_weaken` for runtime-checked conversion"
)]
pub trait Implies<T: Value, W>: Sealed {
    /// Compile-time gate checked when weakening along this edge.
    type EdgeGate: Gate;
}

/// Uniform interface implemented by nominal domain newtypes (`#[verin::domain]`).
pub trait DomainType: Sized + Value {
    /// Underlying raw carrier type.
    type Raw: Value;

    /// Pure carried predicate satisfied by every value of `Self`.
    type Predicate: Predicate<Self::Raw>;

    /// Flat domain error returned by [`Self::try_new`].
    type Error;

    /// Construct a domain value from a raw carrier, enforcing the domain invariant.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when `raw` violates the domain invariant.
    fn try_new(raw: Self::Raw) -> Result<Self, Self::Error>;

    /// Borrow the underlying raw carrier.
    fn as_inner(&self) -> &Self::Raw;

    /// Consume this domain value and return the raw carrier.
    fn into_inner(self) -> Self::Raw;

    /// Borrow the inner [`Refined`] wrapper.
    fn as_refined(&self) -> &Refined<Self::Raw, Self::Predicate>;

    /// Consume this domain value and return the inner [`Refined`] wrapper.
    fn into_refined(self) -> Refined<Self::Raw, Self::Predicate>;

    /// Wrap an already-verified [`Refined`] value (used by zero-cost `widens_to`).
    fn from_refined(refined: Refined<Self::Raw, Self::Predicate>) -> Self;

    /// Canonical closed-form [`crate::Schema`] describing this domain type's
    /// carried invariant.
    #[must_use]
    fn schema() -> crate::algebra::Schema {
        crate::algebra::Schema::Opaque
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod domain_type {
        mod schema {
            use crate::algebra::Schema;
            use crate::kernel::{DomainType, Refined, Value};
            use crate::primitive::Within;

            struct DefaultSchemaDom(Refined<i32, Within<0, 10>>);

            impl Value for DefaultSchemaDom {}

            impl DomainType for DefaultSchemaDom {
                type Raw = i32;
                type Predicate = Within<0, 10>;
                type Error = crate::primitive::RangeError<i32>;

                fn try_new(raw: i32) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }
                fn as_inner(&self) -> &i32 {
                    self.0.as_inner()
                }
                fn into_inner(self) -> i32 {
                    self.0.into_inner()
                }
                fn as_refined(&self) -> &Refined<i32, Within<0, 10>> {
                    &self.0
                }
                fn into_refined(self) -> Refined<i32, Within<0, 10>> {
                    self.0
                }
                fn from_refined(refined: Refined<i32, Within<0, 10>>) -> Self {
                    Self(refined)
                }
            }

            #[test]
            fn default_schema_returns_opaque() {
                assert_eq!(DefaultSchemaDom::schema(), Schema::Opaque);
                let d = DefaultSchemaDom::try_new(5).unwrap();
                assert_eq!(*d.as_inner(), 5);
                assert_eq!(*d.as_refined().as_inner(), 5);
                let rebuilt = DefaultSchemaDom::from_refined(d.into_refined());
                assert_eq!(rebuilt.into_inner(), 5);
            }
        }
    }

    mod force_gate {
        use crate::kernel::traits::{AlwaysValidGate, force_gate};
        use crate::primitive::WithinGate;

        #[test]
        fn evaluates_valid_gates_in_const_and_runtime_contexts() {
            const _: () = {
                force_gate::<AlwaysValidGate>();
                force_gate::<WithinGate<i32, 0, 10>>();
            };

            force_gate::<AlwaysValidGate>();
            force_gate::<WithinGate<i32, -5, 5>>();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod domain_type {
        mod schema {
            use proptest::prelude::*;

            use crate::algebra::Schema;
            use crate::kernel::{DomainType, Refined, Value};
            use crate::primitive::Within;

            struct PropDefaultSchemaDom(Refined<i32, Within<0, 10>>);

            impl Value for PropDefaultSchemaDom {}

            impl DomainType for PropDefaultSchemaDom {
                type Raw = i32;
                type Predicate = Within<0, 10>;
                type Error = crate::primitive::RangeError<i32>;

                fn try_new(raw: i32) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }
                fn as_inner(&self) -> &i32 {
                    self.0.as_inner()
                }
                fn into_inner(self) -> i32 {
                    self.0.into_inner()
                }
                fn as_refined(&self) -> &Refined<i32, Within<0, 10>> {
                    &self.0
                }
                fn into_refined(self) -> Refined<i32, Within<0, 10>> {
                    self.0
                }
                fn from_refined(refined: Refined<i32, Within<0, 10>>) -> Self {
                    Self(refined)
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn always_defaults_to_opaque_schema(v in 0_i32..=10_i32) {
                    prop_assert_eq!(PropDefaultSchemaDom::schema(), Schema::Opaque);
                    let d = PropDefaultSchemaDom::try_new(v).unwrap();
                    prop_assert_eq!(*d.as_inner(), v);
                    prop_assert_eq!(*d.as_refined().as_inner(), v);
                    let rebuilt = PropDefaultSchemaDom::from_refined(d.into_refined());
                    prop_assert_eq!(rebuilt.into_inner(), v);
                }
            }
        }
    }

    mod force_gate {
        use proptest::prelude::*;

        use crate::kernel::traits::{AlwaysValidGate, force_gate};
        use crate::primitive::WithinGate;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_succeeds_for_well_formed_gates(select in any::<bool>()) {
                if select {
                    force_gate::<AlwaysValidGate>();
                } else {
                    force_gate::<WithinGate<u16, 1, 100>>();
                }
                force_gate::<AlwaysValidGate>();
            }
        }
    }
}
