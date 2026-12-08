//! Zero-cost `#[repr(transparent)]` refinement carrier [`Refined<T, P>`].
//!
//! `Refined::from_proven` is restricted to `pub(in crate::kernel)` so that
//! neither Layer 1–2 primitives, Layer 4 boundary adapters, nor `verin-macros`
//! expansions can ever forge an unvalidated `Refined` value.

use alloc::string::String;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt::{self, Debug, Display, Formatter};
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use super::traits::{Implies, Normalize, Predicate, force_gate};
use super::value::Value;
use crate::primitive::{NonEmptyVec, StrRule};

/// Zero-sized, variance-neutral predicate marker preserving `Send`/`Sync`/
/// `Unpin` and `#[repr(transparent)]` layout while remaining Verus-friendly.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[repr(transparent)]
struct PredMarker<P>(PhantomData<fn() -> P>);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<P> PredMarker<P> {
    #[inline]
    const fn new() -> Self {
        Self(PhantomData)
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<P> Clone for PredMarker<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<P> Copy for PredMarker<P> {}

/// Zero-cost `#[repr(transparent)]` wrapper guaranteeing `inner` satisfies
/// pure predicate `P`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[repr(transparent)]
pub struct Refined<T: Value, P> {
    inner: T,
    pred: PredMarker<P>,
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    #[verifier::external_body]
    #[verifier::reject_recursive_types(P)]
    #[repr(transparent)]
    struct PredMarker<P>(PhantomData<fn() -> P>);

    impl<P> PredMarker<P> {
        #[verifier::external_body]
        #[inline]
        const fn new() -> Self {
            Self(PhantomData)
        }
    }

    impl<P> Clone for PredMarker<P> {
        #[verifier::external_body]
        #[inline]
        fn clone(&self) -> Self {
            *self
        }
    }

    impl<P> Copy for PredMarker<P> {}

    /// Zero-cost `#[repr(transparent)]` wrapper guaranteeing `inner` satisfies
    /// pure predicate `P`.
    #[verifier::reject_recursive_types(P)]
    #[repr(transparent)]
    pub struct Refined<T: Value, P> {
        inner: T,
        pred: PredMarker<P>,
    }

    impl<T: Value, P> Refined<T, P> {
        /// Ghost accessor exposing the wrapped inner value inside Verus specs.
        pub closed spec fn spec_inner(self) -> T {
            self.inner
        }

        /// Verified internal raw constructor inside `crate::kernel`.
        #[inline]
        pub(in crate::kernel) const fn from_proven(inner: T) -> (out: Self)
            ensures
                out.spec_inner() == inner,
        {
            Self { inner, pred: PredMarker::new() }
        }

        /// Zero-cost shared borrow of the inner value with Verus specification.
        #[inline]
        #[must_use]
        pub const fn as_inner(&self) -> (out: &T)
            ensures
                *out == self.spec_inner(),
        {
            &self.inner
        }

        /// Move the inner value out of the refinement carrier with Verus specification.
        #[inline]
        #[must_use]
        pub fn into_inner(self) -> (out: T)
            ensures
                out == self.spec_inner(),
        {
            self.inner
        }

        /// Zero-cost proof-preserving weakening along a sealed [`Implies`] edge.
        #[inline]
        #[must_use]
        pub fn weaken<W>(self) -> (out: Refined<T, W>)
            where
                P: Implies<T, W>,
            ensures
                out.spec_inner() == self.spec_inner(),
        {
            Refined::<T, W>::from_proven(self.inner)
        }
    }
}

impl<T: Value, P> Value for Refined<T, P> {}

impl<T: Value, P> Refined<T, P> {
    /// Sole internal raw constructor, strictly confined to `crate::kernel`.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[inline]
    pub(in crate::kernel) const fn from_proven(inner: T) -> Self {
        Self { inner, pred: PredMarker::new() }
    }

    /// Narrow `raw` according to pure predicate `P` and wrap the validated value.
    ///
    /// # Errors
    ///
    /// Returns `P::Error` when `raw` violates `P`.
    #[inline]
    pub fn try_new(raw: T) -> Result<Self, P::Error>
    where
        P: Predicate<T>,
    {
        P::check(&raw)?;
        Ok(Self::from_proven(raw))
    }

    /// Normalize `raw` once with `N`, then narrow according to pure predicate `P`.
    ///
    /// # Errors
    ///
    /// Returns `P::Error` when the normalized value violates `P`.
    #[inline]
    pub fn try_new_normalized<N: Normalize<T>>(raw: T) -> Result<Self, P::Error>
    where
        P: Predicate<T>,
    {
        let canonical = N::normalize(raw);
        Self::try_new(canonical)
    }

    /// Zero-cost shared borrow of the inner value.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[inline]
    #[must_use]
    pub const fn as_inner(&self) -> &T {
        &self.inner
    }

    /// Move the inner value out of the refinement carrier.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[inline]
    #[must_use]
    pub fn into_inner(self) -> T {
        self.inner
    }

    /// Zero-cost proof-preserving weakening along a sealed [`Implies`] edge.
    ///
    /// Evaluates `P::EdgeGate::VALID` at compile time and moves `inner`
    /// without re-running validation.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[inline]
    #[must_use]
    pub fn weaken<W>(self) -> Refined<T, W>
    where
        P: Implies<T, W>,
    {
        force_gate::<P::EdgeGate>();
        Refined::<T, W>::from_proven(self.inner)
    }

    /// Checked weakening to an arbitrary target predicate `W`.
    ///
    /// # Errors
    ///
    /// Returns `W::Error` if the inner value is not admissible under `W`.
    #[inline]
    pub fn try_weaken<W: Predicate<T>>(self) -> Result<Refined<T, W>, W::Error> {
        Refined::<T, W>::try_new(self.inner)
    }

    /// Transform the inner value with `f` and re-establish target predicate `Q`.
    ///
    /// # Errors
    ///
    /// Returns `Q::Error` if `f(inner)` is not admissible under `Q`.
    #[inline]
    pub fn try_map<U: Value, Q: Predicate<U>, F: FnOnce(T) -> U>(
        self,
        f: F,
    ) -> Result<Refined<U, Q>, Q::Error> {
        Refined::<U, Q>::try_new(f(self.inner))
    }
}

impl<P: Predicate<str>> Refined<String, StrRule<P>> {
    /// Zero-cost, zero-`unsafe` borrowed view preserving the carried predicate `P`.
    #[inline]
    #[must_use]
    pub fn as_str_refined(&self) -> Refined<&str, StrRule<P>> {
        Refined::from_proven(self.inner.as_str())
    }
}

impl<P: Predicate<str>> AsRef<str> for Refined<String, StrRule<P>> {
    #[inline]
    fn as_ref(&self) -> &str {
        self.inner.as_str()
    }
}

impl<P: Predicate<str>> Borrow<str> for Refined<String, StrRule<P>> {
    #[inline]
    fn borrow(&self) -> &str {
        self.inner.as_str()
    }
}

impl<T: Value, P: NonEmptyVec> Refined<Vec<T>, P> {
    /// Return a shared reference to the first item without `Option` or `.unwrap()`.
    ///
    /// Statically guaranteed non-empty by `P::NonEmptyGate`.
    #[inline]
    #[must_use]
    pub fn first(&self) -> &T {
        force_gate::<P::NonEmptyGate>();
        &self.inner[0]
    }

    /// Return a shared reference to the last item without `Option` or `.unwrap()`.
    ///
    /// Statically guaranteed non-empty by `P::NonEmptyGate`.
    #[inline]
    #[must_use]
    pub fn last(&self) -> &T {
        force_gate::<P::NonEmptyGate>();
        &self.inner[self.inner.len() - 1]
    }
}

impl<T: Value, P: Predicate<Vec<T>>> Refined<Vec<T>, P> {
    /// Push `item` onto the underlying `Vec`, rolling back atomically if `P`
    /// fails.
    ///
    /// # Errors
    ///
    /// Returns `P::Error` and leaves `self` unchanged if pushing `item` would
    /// violate `P`.
    #[inline]
    pub fn try_push(&mut self, item: T) -> Result<(), P::Error> {
        self.inner.push(item);
        match P::check(&self.inner) {
            Ok(()) => Ok(()),
            Err(err) => {
                drop(self.inner.pop());
                Err(err)
            }
        }
    }
}

impl<T: Value, P> AsRef<[T]> for Refined<Vec<T>, P> {
    #[inline]
    fn as_ref(&self) -> &[T] {
        self.inner.as_slice()
    }
}

impl<T: Value + Clone, P> Clone for Refined<T, P> {
    #[inline]
    #[allow(clippy::clone_on_copy)]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), pred: self.pred.clone() }
    }
}

impl<T: Value + Copy, P> Copy for Refined<T, P> {}

impl<T: Value, P> AsRef<T> for Refined<T, P> {
    #[inline]
    fn as_ref(&self) -> &T {
        &self.inner
    }
}

impl<T: Value, P> Borrow<T> for Refined<T, P> {
    #[inline]
    fn borrow(&self) -> &T {
        &self.inner
    }
}

impl<T: Value + PartialEq, P> PartialEq for Refined<T, P> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl<T: Value + Eq, P> Eq for Refined<T, P> {}

impl<T: Value + PartialOrd, P> PartialOrd for Refined<T, P> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.inner.partial_cmp(&other.inner)
    }
}

impl<T: Value + Ord, P> Ord for Refined<T, P> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.inner.cmp(&other.inner)
    }
}

impl<T: Value + Debug, P> Debug for Refined<T, P> {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self.inner, f)
    }
}

impl<T: Value + Display, P> Display for Refined<T, P> {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.inner, f)
    }
}

impl<T: Value + Hash, P> Hash for Refined<T, P> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.inner.hash(state);
    }
}
