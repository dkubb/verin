//! Core Layer 0 traits: `Gate`, `Predicate`, `Normalize`, `Implies`,
//! and `DomainType`.

use super::carrier::Refined;
use super::sealed::{Sealed, SealedClonePreserving, SealedImplies, SealedSameWidenCarrier};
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

/// Invariant predicate over `&T`.
///
/// Implementations must be side-effect-free and return the same result for
/// equal values: [`Refined`] checks a value once and relies on that invariant
/// thereafter. Rust cannot statically prevent reading clocks, counters, or
/// other ambient mutable state, so callers must uphold purity. Ingress
/// canonicalization (such as trimming or case-folding) belongs in
/// [`Normalize`], which runs once before checking a `Predicate`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a pure `verin::Predicate<{T}>`",
    label = "expected a pure predicate over `&{T}`",
    note = "implement `verin::Predicate<{T}>` for pure checks; put ingress normalizers inside `normalize(...)` or `try_new_normalized`"
)]
pub trait Predicate<T: ?Sized> {
    /// Exact error returned when `value` violates this predicate.
    ///
    /// Although the trait itself places no bounds on `Error`, using
    /// `predicate(Custom)` inside `#[verin::domain]` embeds `Error` in the
    /// domain's generated error enum, which requires `Debug`, `Clone`,
    /// `PartialEq`, `Eq`, and `Display` (plus `Copy` and `Hash` when
    /// `error_copy` is enabled; [`core::error::Error`] is not required). Both
    /// the predicate type and `Error` must be at least as visible as the
    /// domain type.
    type Error;

    /// Internal capability flags reported by [`Refined<T, Self>`](crate::Refined).
    ///
    /// Built-in predicates override this to match their exact `serde` and
    /// `proptest` implementations; custom predicates default to omitting only
    /// `schemars::JsonSchema` so custom `SerializeRule`/`DeserializeRule` and
    /// `PredicateSchema` implementations remain usable without spurious
    /// rejections.
    #[doc(hidden)]
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    /// Internal capability flags reported by `Refined<String, StrRule<Self>>`.
    ///
    /// Built-in `Predicate<str>` implementations that also implement the
    /// sealed `StrCapPolicy` and `StrSchemaOf` bridges override this; custom
    /// `Predicate<str>` types omit all three boundary adapters.
    #[doc(hidden)]
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SERDE
        | crate::kernel::VALUE_FLAG_NO_PROPTEST
        | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    /// Whether [`Refined<T, Self>`](crate::Refined) only constrains collection
    /// structure and therefore preserves `VALUE_FLAG_RAW_CARRIER` from inner
    /// elements instead of clearing it (true for collection predicates).
    #[doc(hidden)]
    const __VERIN_PRESERVES_RAW_CARRIER: bool = false;

    /// Check whether `value` satisfies this invariant.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when `value` violates the invariant.
    fn check(value: &T) -> Result<(), Self::Error>;

    /// Optional pre-push length check for `Vec` carriers so pushing onto a
    /// full bounded vector fails before mutating or reallocating storage.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when pushing one more element would already
    /// violate a leading length upper bound.
    #[doc(hidden)]
    #[inline]
    fn __check_vec_len_before_push(_existing: &T, _existing_len: usize) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Optional incremental check run by [`Refined::try_push`] immediately
    /// after appending one element to an already-valid `Vec` carrier.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when the appended element violates the invariant.
    #[doc(hidden)]
    #[inline]
    fn __check_after_push(value: &T) -> Result<(), Self::Error> {
        Self::check(value)
    }
}

/// Input canonicalizer that runs once at the external boundary before
/// checking a [`Predicate`].
///
/// Built-in normalizers do **not** implement [`Predicate`], so placing one
/// inside `And` or `Or` fails to compile:
///
/// ```compile_fail,E0277
/// use verin_core::kernel::Predicate;
/// use verin_core::primitive::{NormalRelativePath, Trim};
///
/// fn assert_predicate<P: Predicate<str>>() {}
///
/// assert_predicate::<verin_core::And<Trim, NormalRelativePath>>();
/// ```
///
/// A user-defined type may implement both traits; `And` and `Or` then invoke
/// only its [`Predicate::check`]:
///
/// ```
/// use verin_core::kernel::{Normalize, Predicate};
///
/// struct Even;
///
/// impl Predicate<u8> for Even {
///     type Error = ();
///     fn check(value: &u8) -> Result<(), ()> {
///         if value % 2 == 0 { Ok(()) } else { Err(()) }
///     }
/// }
///
/// impl Normalize<u8> for Even {
///     fn normalize(raw: u8) -> u8 {
///         raw & !1
///     }
/// }
///
/// assert!(verin_core::And::<Even, Even>::check(&3).is_err());
/// assert_eq!(Even::normalize(3), 2);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `verin::Normalize<{T}>` canonicalizer",
    label = "expected an ingress normalizer for `{T}`",
    note = "built-in string normalizers include `trim`, `ascii_uppercase`, and `ascii_lowercase`"
)]
pub trait Normalize<T> {
    /// Canonicalize `raw`.
    ///
    /// Implementations must be idempotent
    /// (`normalize(normalize(x)) == normalize(x)`); Rust does not enforce this
    /// statically.
    fn normalize(raw: T) -> T;
}

/// Sealed library-proved subtyping edge allowing zero-cost [`Refined::weaken`].
///
/// The soundness condition is enforced by evaluating [`Implies::EdgeGate`] at
/// compile time when [`Refined::weaken`] (or a generated `widens_to` helper) is
/// instantiated; generic trait bounds alone do not evaluate the associated
/// constant until monomorphization.
#[diagnostic::on_unimplemented(
    message = "cannot prove `{Self}` implies `{W}` on `{T}`",
    label = "no sealed widening proof exists from `{Self}` to `{W}`",
    note = "check that the target bounds fully enclose the source bounds, or use `Refined::try_weaken` for runtime-checked conversion"
)]
pub trait Implies<T: Value, W>: SealedImplies<T, W> {
    /// Compile-time gate checked when weakening along this edge.
    type EdgeGate: Gate;
}

/// Sealed helper certifying that a `widens_to` source and target domain share
/// the same integer carrier type so cross-carrier widenings emit a clear
/// diagnostic naming both domain and carrier types instead of an internal
/// `E0308` mismatch on `Refined::weaken`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`widens_to` requires source and target domains to share the same integer carrier (`{Self}` uses `{SrcRaw}`, `{Target}` uses `{TargetRaw}`)",
    label = "cannot widen `{Self}` (`{SrcRaw}`) to `{Target}` (`{TargetRaw}`) across different integer carriers",
    note = "`widens_to(...)` only supports zero-cost widening within a single integer carrier type; convert across integer widths explicitly via `try_new`"
)]
pub trait SameWidenCarrier<Target: DomainType<Raw = TargetRaw>, SrcRaw: Value, TargetRaw: Value>:
    DomainType<Raw = SrcRaw> + SealedSameWidenCarrier<Target, SrcRaw, TargetRaw>
{
    /// Zero-cost proof-preserving widening when source and target share a carrier.
    #[doc(hidden)]
    fn widen_refined(
        refined: Refined<SrcRaw, Self::Predicate>,
    ) -> Refined<TargetRaw, Target::Predicate>
    where
        Self::Predicate: Implies<SrcRaw, Target::Predicate>;
}

impl<Src, Target, Raw> SealedSameWidenCarrier<Target, Raw, Raw> for Src
where
    Src: DomainType<Raw = Raw>,
    Target: DomainType<Raw = Raw>,
    Raw: Value,
{
}

impl<Src, Target, Raw> SameWidenCarrier<Target, Raw, Raw> for Src
where
    Src: DomainType<Raw = Raw>,
    Target: DomainType<Raw = Raw>,
    Raw: Value,
{
    #[inline]
    fn widen_refined(refined: Refined<Raw, Src::Predicate>) -> Refined<Raw, Target::Predicate>
    where
        Src::Predicate: Implies<Raw, Target::Predicate>,
    {
        refined.weaken()
    }
}

/// Sealed marker certifying that cloning carrier `Self` preserves predicate `P`.
///
/// Prevents infallible [`Clone`] on [`Refined<Self, P>`] when `Self::clone` may
/// drop representation details (such as `Vec::capacity`) observed by opaque
/// custom predicates or `distinct_by` projections over non-`Copy` elements.
/// Call [`Refined::try_clone`] when checked cloning is needed instead.
#[diagnostic::on_unimplemented(
    message = "cloning `{Self}` is not statically guaranteed to preserve `{P}`",
    label = "infallible `Clone` requires a clone-preserving carrier/predicate pair",
    note = "use `try_clone()` to clone and re-verify opaque predicates or `distinct_by` projections over non-`Copy` items"
)]
pub trait ClonePreservingFor<P: ?Sized>: SealedClonePreserving<P> {}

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

    /// Clone the underlying carrier and re-verify the domain invariant.
    ///
    /// Use this when infallible `Clone` is not guaranteed (such as
    /// `distinct_by` domains over non-`Copy` items whose key projection may
    /// inspect representation details like `Vec::capacity`).
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] if the cloned carrier violates the domain invariant.
    #[inline]
    fn try_clone(&self) -> Result<Self, Self::Error>
    where
        Self::Raw: Clone,
    {
        Self::try_new(self.as_inner().clone())
    }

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
    fn schema() -> crate::algebra::Schema;

    /// Constructive string sampling hints for `proptest` helpers.
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    #[must_use]
    fn __str_sample_hint() -> crate::algebra::schema::StrSampleHint {
        crate::algebra::schema::StrSampleHint::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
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

    mod domain_type {
        mod try_clone {
            use crate::algebra::{PredicateSchema, Schema};
            use crate::kernel::{DomainType, Refined, Value};
            use crate::primitive::{RangeError, Within};

            #[derive(Debug, PartialEq, Eq)]
            struct Small(Refined<u8, Within<1, 10>>);

            impl crate::kernel::ValueSeal for Small {}
            impl Value for Small {}

            impl DomainType for Small {
                type Raw = u8;
                type Predicate = Within<1, 10>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<1, 10>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<1, 10>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<1, 10>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<1, 10> as PredicateSchema<u8>>::schema()
                }
            }

            #[test]
            fn clones_and_revalidates_domain_value() {
                let s = Small::try_new(5).unwrap();
                assert_eq!(s.try_clone(), Ok(Small::try_new(5).unwrap()));
                drop(Small::schema());
                let r = Small::from_refined(s.into_refined());
                assert_eq!(*r.as_refined().as_inner(), 5);
                assert_eq!(r.into_inner(), 5);
            }
        }
    }

    mod same_widen_carrier {
        mod widen_refined {
            use crate::algebra::{PredicateSchema, Schema};
            use crate::kernel::{DomainType, Refined, SameWidenCarrier, Value};
            use crate::primitive::{RangeError, Within};

            #[derive(Debug, PartialEq, Eq)]
            struct Narrow(Refined<u8, Within<2, 4>>);

            impl crate::kernel::ValueSeal for Narrow {}
            impl Value for Narrow {}

            impl DomainType for Narrow {
                type Raw = u8;
                type Predicate = Within<2, 4>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<2, 4>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<2, 4>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<2, 4>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<2, 4> as PredicateSchema<u8>>::schema()
                }
            }

            #[derive(Debug, PartialEq, Eq)]
            struct Wide(Refined<u8, Within<1, 8>>);

            impl crate::kernel::ValueSeal for Wide {}
            impl Value for Wide {}

            impl DomainType for Wide {
                type Raw = u8;
                type Predicate = Within<1, 8>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<1, 8>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<1, 8>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<1, 8>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<1, 8> as PredicateSchema<u8>>::schema()
                }
            }

            #[test]
            fn widens_refined_value_across_domains_sharing_carrier() {
                let narrow = Narrow::try_new(3).unwrap();
                assert_eq!(*narrow.as_inner(), 3);
                assert_eq!(*narrow.as_refined().as_inner(), 3);
                drop(Narrow::schema());
                let narrow = Narrow::from_refined(narrow.into_refined());
                let widened =
                    Wide::from_refined(<Narrow as SameWidenCarrier<Wide, u8, u8>>::widen_refined(
                        narrow.into_refined(),
                    ));
                assert_eq!(*widened.as_inner(), 3);
                assert_eq!(*widened.as_refined().as_inner(), 3);
                drop(Wide::schema());
                assert_eq!(widened.into_inner(), 3);
                assert_eq!(Wide::try_new(3).unwrap().into_refined().into_inner(), 3);
                assert_eq!(Narrow::try_new(3).unwrap().into_inner(), 3);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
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

    mod domain_type {
        mod try_clone {
            use proptest::prelude::*;

            use crate::algebra::{PredicateSchema, Schema};
            use crate::kernel::{DomainType, Refined, Value};
            use crate::primitive::{RangeError, Within};

            #[derive(Debug, PartialEq, Eq)]
            struct Small(Refined<u8, Within<1, 10>>);

            impl crate::kernel::ValueSeal for Small {}
            impl Value for Small {}

            impl DomainType for Small {
                type Raw = u8;
                type Predicate = Within<1, 10>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<1, 10>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<1, 10>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<1, 10>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<1, 10> as PredicateSchema<u8>>::schema()
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn cloned_domain_matches_original(v in 1_u8..=10_u8) {
                    let s = Small::try_new(v).unwrap();
                    prop_assert_eq!(s.try_clone(), Ok(Small::try_new(v).unwrap()));
                    drop(Small::schema());
                    let r = Small::from_refined(s.into_refined());
                    prop_assert_eq!(*r.as_refined().as_inner(), v);
                    prop_assert_eq!(r.into_inner(), v);
                }
            }
        }
    }

    mod same_widen_carrier {
        mod widen_refined {
            use proptest::prelude::*;

            use crate::algebra::{PredicateSchema, Schema};
            use crate::kernel::{DomainType, Refined, SameWidenCarrier, Value};
            use crate::primitive::{RangeError, Within};

            #[derive(Debug, PartialEq, Eq)]
            struct Narrow(Refined<u8, Within<2, 4>>);

            impl crate::kernel::ValueSeal for Narrow {}
            impl Value for Narrow {}

            impl DomainType for Narrow {
                type Raw = u8;
                type Predicate = Within<2, 4>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<2, 4>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<2, 4>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<2, 4>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<2, 4> as PredicateSchema<u8>>::schema()
                }
            }

            #[derive(Debug, PartialEq, Eq)]
            struct Wide(Refined<u8, Within<1, 8>>);

            impl crate::kernel::ValueSeal for Wide {}
            impl Value for Wide {}

            impl DomainType for Wide {
                type Raw = u8;
                type Predicate = Within<1, 8>;
                type Error = RangeError<u8>;

                fn try_new(raw: u8) -> Result<Self, Self::Error> {
                    Refined::try_new(raw).map(Self)
                }

                fn as_inner(&self) -> &u8 {
                    self.0.as_inner()
                }

                fn into_inner(self) -> u8 {
                    self.0.into_inner()
                }

                fn as_refined(&self) -> &Refined<u8, Within<1, 8>> {
                    &self.0
                }

                fn into_refined(self) -> Refined<u8, Within<1, 8>> {
                    self.0
                }

                fn from_refined(refined: Refined<u8, Within<1, 8>>) -> Self {
                    Self(refined)
                }

                fn schema() -> Schema {
                    <Within<1, 8> as PredicateSchema<u8>>::schema()
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_value_when_widening_same_carrier(v in 2_u8..=4_u8) {
                    let narrow = Narrow::try_new(v).unwrap();
                    prop_assert_eq!(*narrow.as_inner(), v);
                    prop_assert_eq!(*narrow.as_refined().as_inner(), v);
                    drop(Narrow::schema());
                    let narrow = Narrow::from_refined(narrow.into_refined());
                    let widened = Wide::from_refined(
                        <Narrow as SameWidenCarrier<Wide, u8, u8>>::widen_refined(
                            narrow.into_refined(),
                        ),
                    );
                    prop_assert_eq!(*widened.as_inner(), v);
                    prop_assert_eq!(*widened.as_refined().as_inner(), v);
                    drop(Wide::schema());
                    prop_assert_eq!(widened.into_inner(), v);
                    prop_assert_eq!(Wide::try_new(v).unwrap().into_refined().into_inner(), v);
                    prop_assert_eq!(Narrow::try_new(v).unwrap().into_inner(), v);
                }
            }
        }
    }
}
