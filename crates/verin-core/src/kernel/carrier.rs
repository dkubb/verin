//! Zero-cost `#[repr(transparent)]` refinement carrier [`Refined<T, P>`].
//!
//! `Refined::from_proven` is restricted to `pub(in crate::kernel)` so that
//! neither Layer 1–2 primitives, Layer 4 boundary adapters, nor `verin-macros`
//! expansions can ever forge an unvalidated `Refined` value.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt::{self, Debug, Display, Formatter};
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use super::sealed::SealedClonePreserving;
use super::traits::{ClonePreservingFor, Implies, Normalize, Predicate, force_gate};
use super::value::Value;
use crate::composition::And;
use crate::primitive::{
    Distinct, DistinctBy, DistinctChecker, LenEntries, LenItems, NonEmptyVec,
    NormalizedPostcondition, StrRule,
};

/// Zero-sized, invariant predicate marker preserving `Send`/`Sync`/
/// `Unpin` and `#[repr(transparent)]` layout while remaining Verus-friendly.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[repr(transparent)]
struct PredMarker<P>(PhantomData<fn(P) -> P>);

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
    pred: PredMarker<(T, P)>,
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    #[verifier::external_body]
    #[verifier::reject_recursive_types(P)]
    #[repr(transparent)]
    pub(crate) struct PredMarker<P>(PhantomData<fn(P) -> P>);

    impl<P> PredMarker<P> {
        #[verifier::external_body]
        #[inline]
        pub(crate) const fn new() -> Self {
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
    #[verifier::reject_recursive_types(T)]
    #[verifier::reject_recursive_types(P)]
    #[repr(transparent)]
    pub struct Refined<T: Value, P> {
        inner: T,
        pred: PredMarker<(T, P)>,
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
            force_gate::<P::EdgeGate>();
            Refined::<T, W>::from_proven(self.inner)
        }
    }

    /// Two refined values are equal when their inner values are equal.
    impl<T: Value + PartialEq, P> vstd::std_specs::cmp::PartialEqSpecImpl for Refined<T, P> {
        open spec fn obeys_eq_spec() -> bool {
            <T as vstd::std_specs::cmp::PartialEqSpec>::obeys_eq_spec()
        }

        open spec fn eq_spec(&self, other: &Self) -> bool {
            vstd::std_specs::cmp::PartialEqSpec::eq_spec(&self.spec_inner(), &other.spec_inner())
        }
    }

    impl<T: Value + PartialEq, P> PartialEq for Refined<T, P> {
        #[inline]
        fn eq(&self, other: &Self) -> bool {
            self.inner == other.inner
        }
    }

    impl<T: Value, P> Refined<Vec<T>, P> {
        /// Internal kernel-only `Vec::push` preserving exact sequence model.
        #[inline]
        pub(in crate::kernel) fn verus_push_inner(&mut self, item: T)
            ensures
                final(self).spec_inner()@ == old(self).spec_inner()@.push(item),
        {
            self.inner.push(item);
        }
    }
}

macro_rules! emit_refined_boundary_flag {
    ($level:ident) => {
        const $level: u8 = (if P::__VERIN_PRESERVES_RAW_CARRIER {
            T::$level
        } else {
            T::$level & !crate::kernel::VALUE_FLAG_RAW_CARRIER
        }) | P::__VERIN_REFINED_BOUNDARY_FLAGS
            | crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    };
}

impl<T: Value, P: Predicate<T>> crate::kernel::ValueSeal for Refined<T, P> {}
impl<T: Value, P: Predicate<T>> Value for Refined<T, P> {
    crate::kernel::for_all_boundary_flag_levels!(emit_refined_boundary_flag);
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_NON_NULL_JSON_UNIQUE;
    const __VERIN_JSON_KEY_UNIQUE: bool = T::__VERIN_JSON_KEY_UNIQUE;
    const __VERIN_NON_JSON_MAP_KEY: bool = T::__VERIN_NON_JSON_MAP_KEY;
    const __VERIN_MAX_CARDINALITY: Option<u128> = T::__VERIN_MAX_CARDINALITY;
}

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
}

impl<U: Predicate<str>, Post: Predicate<str>> Refined<String, StrRule<And<U, Post>>> {
    /// Normalize `raw` once with `N`, carry `Post` (guaranteed by `N`'s
    /// idempotent postcondition), and check `U`, returning only `U::Error`.
    ///
    /// # Errors
    ///
    /// Returns `U::Error` when the normalized string violates `U`.
    #[inline]
    pub fn try_new_normalized_post<N>(raw: String) -> Result<Self, U::Error>
    where
        N: Normalize<String>,
        Post: NormalizedPostcondition<N>,
    {
        let canonical = N::normalize(raw);
        U::check(&canonical)?;
        Ok(Self::from_proven(canonical))
    }

    /// Validate a borrowed `&str` against `U` before copying it when `raw`
    /// already satisfies postcondition `Post`; otherwise normalize once into an
    /// owned `String` and validate `U`. The predicates themselves may still
    /// allocate (for example, to construct an error value).
    ///
    /// # Errors
    ///
    /// Returns `U::Error` when the normalized string violates `U`.
    #[inline]
    pub fn try_from_str_normalized_post<N>(raw: &str) -> Result<Self, U::Error>
    where
        N: Normalize<String>,
        Post: NormalizedPostcondition<N>,
    {
        if Post::check(raw).is_ok() {
            U::check(raw)?;
            return Ok(Self::from_proven(String::from(raw)));
        }
        Self::try_new_normalized_post::<N>(String::from(raw))
    }
}

impl<'a, U: Predicate<str>, Post: Predicate<str>> Refined<&'a str, StrRule<And<U, Post>>> {
    /// Validate a borrowed `&str` against `U` and lift directly into
    /// `StrRule<And<U, Post>>` using the compile-time sealed implication
    /// witness `U: StrImpliesPost<Post, W>`, returning only `U::Error`.
    ///
    /// # Errors
    ///
    /// Returns `U::Error` when `raw` violates `U`.
    #[doc(hidden)]
    #[inline]
    pub fn try_new_implied_post<W>(raw: &'a str) -> Result<Self, U::Error>
    where
        U: crate::primitive::StrImpliesPost<Post, W>,
    {
        let () = <U as crate::primitive::StrImpliesPost<Post, W>>::GATE;
        U::check(raw)?;
        Ok(Self::from_proven(raw))
    }
}

impl<T: Value, P> Refined<T, P> {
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

    /// Clone the inner carrier and re-verify predicate `P`.
    ///
    /// Use this when `(T, P)` does not implement [`ClonePreservingFor`] (for
    /// example, custom `Predicate<Vec<T>>` checks or `distinct_by` projections
    /// over non-`Copy` elements that may observe allocation capacity).
    ///
    /// # Errors
    ///
    /// Returns `P::Error` if cloning drops a representation property required
    /// by `P`.
    #[inline]
    pub fn try_clone(&self) -> Result<Self, P::Error>
    where
        T: Clone,
        P: Predicate<T>,
    {
        Self::try_new(self.inner.clone())
    }
}

impl<P: Predicate<str>> Refined<String, StrRule<P>> {
    /// Validate `raw` on `&str` first and allocate the owned `String` only on
    /// success.
    ///
    /// # Errors
    ///
    /// Returns `P::Error` when `raw` violates `P`. The owned `String` is not
    /// allocated on failure, though `P` itself may allocate (for example, to
    /// build its error).
    #[inline]
    pub fn try_from_str(raw: &str) -> Result<Self, P::Error> {
        P::check(raw)?;
        Ok(Self::from_proven(String::from(raw)))
    }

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
    /// Push `item` onto the underlying `Vec`, rolling back both the pushed
    /// element and any growth allocation atomically if `P` fails or panics.
    ///
    /// # Errors
    ///
    /// Returns `P::Error` and restores `self` (both elements and capacity) if
    /// pushing `item` would violate `P`.
    #[inline]
    pub fn try_push(&mut self, item: T) -> Result<(), P::Error> {
        struct RestoreOnDrop<'a, U>(&'a mut Vec<U>, usize);
        impl<U> Drop for RestoreOnDrop<'_, U> {
            fn drop(&mut self) {
                let popped = self.0.pop();
                if self.0.capacity() != self.1 {
                    let mut restored = Vec::with_capacity(self.1);
                    restored.append(self.0);
                    *self.0 = restored;
                }
                drop(popped);
            }
        }

        P::__check_vec_len_before_push(&self.inner, self.inner.len())?;
        let old_cap = self.inner.capacity();
        self.inner.push(item);
        let guard = RestoreOnDrop(&mut self.inner, old_cap);
        match P::__check_after_push(guard.0) {
            Ok(()) => {
                core::mem::forget(guard);
                Ok(())
            }
            Err(err) => {
                drop(guard);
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

macro_rules! impl_copy_clone_preserving {
    ($($ty:ty),* $(,)?) => {
        $(
            impl<P: ?Sized> SealedClonePreserving<P> for $ty {}
            impl<P: ?Sized> ClonePreservingFor<P> for $ty {}
        )*
    };
}

impl_copy_clone_preserving!(
    (),
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
    Duration,
);

impl<T: ?Sized, P: ?Sized> SealedClonePreserving<P> for &T {}
impl<T: ?Sized, P: ?Sized> ClonePreservingFor<P> for &T {}

#[cfg(feature = "chrono")]
impl<P: ?Sized> SealedClonePreserving<P> for chrono::NaiveDate {}
#[cfg(feature = "chrono")]
impl<P: ?Sized> ClonePreservingFor<P> for chrono::NaiveDate {}

#[cfg(feature = "decimal")]
impl<P: ?Sized> SealedClonePreserving<P> for rust_decimal::Decimal {}
#[cfg(feature = "decimal")]
impl<P: ?Sized> ClonePreservingFor<P> for rust_decimal::Decimal {}

#[cfg(feature = "uuid")]
impl<P: ?Sized> SealedClonePreserving<P> for uuid::Uuid {}
#[cfg(feature = "uuid")]
impl<P: ?Sized> ClonePreservingFor<P> for uuid::Uuid {}

impl<P: Predicate<str>> SealedClonePreserving<StrRule<P>> for String {}
impl<P: Predicate<str>> ClonePreservingFor<StrRule<P>> for String {}

#[cfg(feature = "url")]
impl SealedClonePreserving<crate::boundary::url::HttpUrl> for url::Url {}
#[cfg(feature = "url")]
impl ClonePreservingFor<crate::boundary::url::HttpUrl> for url::Url {}

impl<T, const MIN: usize, const MAX: usize> SealedClonePreserving<LenItems<MIN, MAX>> for Vec<T> {}
impl<T, const MIN: usize, const MAX: usize> ClonePreservingFor<LenItems<MIN, MAX>> for Vec<T> {}

impl<T: Ord> SealedClonePreserving<Distinct> for Vec<T> {}
impl<T: Ord> ClonePreservingFor<Distinct> for Vec<T> {}

#[diagnostic::do_not_recommend]
impl<T: Copy, C: DistinctChecker<T>> SealedClonePreserving<DistinctBy<C>> for Vec<T> {}
#[diagnostic::do_not_recommend]
impl<T: Copy, C: DistinctChecker<T>> ClonePreservingFor<DistinctBy<C>> for Vec<T> {}

impl<T, L, R> SealedClonePreserving<And<L, R>> for Vec<T> where
    Self: ClonePreservingFor<L> + ClonePreservingFor<R>
{
}
impl<T, L, R> ClonePreservingFor<And<L, R>> for Vec<T> where
    Self: ClonePreservingFor<L> + ClonePreservingFor<R>
{
}

impl<K, V, const MIN: usize, const MAX: usize> SealedClonePreserving<LenEntries<MIN, MAX>>
    for BTreeMap<K, V>
{
}
impl<K, V, const MIN: usize, const MAX: usize> ClonePreservingFor<LenEntries<MIN, MAX>>
    for BTreeMap<K, V>
{
}

impl<K, V, L, R> SealedClonePreserving<And<L, R>> for BTreeMap<K, V> where
    Self: ClonePreservingFor<L> + ClonePreservingFor<R>
{
}
impl<K, V, L, R> ClonePreservingFor<And<L, R>> for BTreeMap<K, V> where
    Self: ClonePreservingFor<L> + ClonePreservingFor<R>
{
}

impl<T: Value + Clone + ClonePreservingFor<P>, P> Clone for Refined<T, P> {
    #[inline]
    #[allow(clippy::clone_on_copy)]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), pred: self.pred.clone() }
    }
}

impl<T: Value + Copy + ClonePreservingFor<P>, P> Copy for Refined<T, P> {}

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

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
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

#[cfg(test)]
fn compare_implied_posts(raw: &str) {
    use crate::composition::Either;
    use crate::primitive::{
        AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiDigit, AsciiHexDigit, AsciiHexLower,
        AsciiHexUpper, AsciiLowercase, AsciiUppercase, CharLiteral, CharOr, EachChar,
        IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, StrImpliesHere,
    };

    macro_rules! compare {
        ($atom:ty, $($post:ty),+) => {$({
            type Word<'a> = Refined<&'a str, StrRule<And<EachChar<$atom>, $post>>>;
            let implied = Word::try_new_implied_post::<StrImpliesHere>(raw);
            assert_eq!(implied.map_err(Either::Left), Word::try_new(raw));
        })+};
    }

    type EitherPrintable = CharOr<AsciiDigit, CharLiteral<'!'>>;
    type EitherChar = CharOr<AsciiDigit, CharLiteral<'é'>>;
    compare!(AsciiAlphabetic, IsTrimmed, IsAsciiTrimmed);
    compare!(AsciiAlphanumeric, IsTrimmed, IsAsciiTrimmed);
    compare!(AsciiHexDigit, IsTrimmed, IsAsciiTrimmed);
    compare!(AsciiUppercase, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase);
    compare!(AsciiHexUpper, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase);
    compare!(AsciiLowercase, IsTrimmed, IsAsciiTrimmed, IsAsciiLowercase);
    compare!(AsciiHexLower, IsTrimmed, IsAsciiTrimmed, IsAsciiLowercase);
    compare!(AsciiDigit, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase, IsAsciiLowercase);
    compare!(AsciiByte<b'-'>, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase, IsAsciiLowercase);
    compare!(CharLiteral<'!'>, IsTrimmed);
    compare!(CharLiteral<'é'>, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase, IsAsciiLowercase);
    compare!(EitherPrintable, IsTrimmed);
    compare!(EitherChar, IsTrimmed, IsAsciiTrimmed, IsAsciiUppercase, IsAsciiLowercase);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod try_new_implied_post {
        #[test]
        fn agrees_with_ordinary_construction() {
            for raw in ["", "F", "f", "Z", "z", "7", "-", "!", "7!", "é", "7é", "é!", "F\n", " "]
            {
                super::super::compare_implied_posts(raw);
            }
        }
    }

    mod pred_marker {
        pub(super) mod clone {
            use crate::kernel::carrier::PredMarker;
            use crate::primitive::Within;

            #[test]
            #[allow(clippy::clone_on_copy)]
            fn clones_zero_sized_marker() {
                let marker = PredMarker::<Within<0, 10>>(core::marker::PhantomData);
                let cloned = marker.clone();
                assert_eq!(core::mem::size_of_val(&cloned), 0);
            }
        }
    }

    mod refined {
        pub(super) mod from_proven {
            use crate::kernel::Refined;
            use crate::primitive::Within;

            #[test]
            fn wraps_proven_inner_value() {
                const R: Refined<i32, Within<0, 10>> = Refined::from_proven(7);
                let runtime = Refined::<i32, Within<0, 10>>::from_proven(core::hint::black_box(7));
                assert_eq!(*R.as_inner(), 7);
                assert_eq!(*runtime.as_inner(), 7);
            }
        }

        pub(super) mod try_new {
            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            #[test]
            fn accepts_valid_and_rejects_invalid_values() {
                assert_eq!(*Refined::<i32, Within<0, 10>>::try_new(5).unwrap().as_inner(), 5);
                assert_eq!(
                    Refined::<i32, Within<0, 10>>::try_new(-1),
                    Err(RangeError::BelowMin { value: -1 })
                );
                assert_eq!(
                    Refined::<i32, Within<0, 10>>::try_new(11),
                    Err(RangeError::AboveMax { value: 11 })
                );
            }
        }

        pub(super) mod try_new_normalized {
            use alloc::string::String;

            use crate::kernel::Refined;
            use crate::primitive::{EmptyError, NonEmpty, StrRule, Trim};

            #[test]
            fn normalizes_before_checking_predicate_on_ok_and_err() {
                let ok = Refined::<String, StrRule<NonEmpty>>::try_new_normalized::<Trim>(
                    String::from("  hi  "),
                )
                .unwrap();
                assert_eq!(ok.as_inner(), "hi");

                let err = Refined::<String, StrRule<NonEmpty>>::try_new_normalized::<Trim>(
                    String::from("   "),
                )
                .unwrap_err();
                assert_eq!(err, EmptyError);
            }
        }

        pub(super) mod as_inner {
            use crate::kernel::Refined;
            use crate::primitive::Within;

            #[test]
            fn borrows_underlying_value() {
                let r = Refined::<i32, Within<0, 10>>::try_new(4).unwrap();
                assert_eq!(*r.as_inner(), 4);
            }
        }

        pub(super) mod into_inner {
            use alloc::string::String;

            use crate::kernel::Refined;
            use crate::primitive::{NonEmpty, StrRule};

            #[test]
            fn unwraps_owned_inner_value() {
                let r =
                    Refined::<String, StrRule<NonEmpty>>::try_new(String::from("hello")).unwrap();
                assert_eq!(r.into_inner(), "hello");
            }
        }

        pub(super) mod weaken {
            use crate::kernel::Refined;
            use crate::primitive::{AtLeast, Within};

            #[test]
            fn widens_along_sealed_implies_edge_preserving_inner() {
                let tight = Refined::<u32, Within<1, 10>>::try_new(7).unwrap();
                let wide: Refined<u32, Within<0, 100>> = tight.weaken();
                let ge: Refined<u32, AtLeast<0>> = wide.weaken();
                assert_eq!(*ge.as_inner(), 7);
            }
        }

        pub(super) mod try_weaken {
            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            #[test]
            fn succeeds_when_target_holds_and_errors_otherwise() {
                let small = Refined::<i32, Within<0, 20>>::try_new(8).unwrap();
                let narrowed: Refined<i32, Within<0, 10>> = small.try_weaken().unwrap();
                assert_eq!(*narrowed.as_inner(), 8);

                let large = Refined::<i32, Within<0, 20>>::try_new(15).unwrap();
                assert_eq!(
                    large.try_weaken::<Within<0, 10>>(),
                    Err(RangeError::AboveMax { value: 15 })
                );
            }
        }

        pub(super) mod try_map {
            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            #[test]
            fn maps_and_revalidates_for_ok_and_err_paths() {
                let r = Refined::<i32, Within<0, 10>>::try_new(4).unwrap();
                let doubled: Refined<i32, Within<0, 10>> = r.try_map(|v| v * 2).unwrap();
                assert_eq!(*doubled.as_inner(), 8);

                assert_eq!(
                    doubled.try_map::<i32, Within<0, 10>, _>(|v| v + 5),
                    Err(RangeError::AboveMax { value: 13 })
                );
            }
        }

        pub(super) mod try_clone {
            use alloc::vec;
            use alloc::vec::Vec;

            use crate::kernel::{Predicate, Refined};
            use crate::primitive::LenItems;

            struct SpareCap;
            impl Predicate<Vec<u8>> for SpareCap {
                type Error = (usize, usize);

                fn check(v: &Vec<u8>) -> Result<(), Self::Error> {
                    if v.len() < v.capacity() { Ok(()) } else { Err((v.len(), v.capacity())) }
                }
            }

            #[test]
            fn clones_and_rechecks_predicate() {
                let ok = Refined::<Vec<u8>, LenItems<1, 2>>::try_new(vec![7]).unwrap();
                assert_eq!(ok.try_clone(), Ok(ok.clone()));

                let mut raw = Vec::with_capacity(2);
                raw.push(7);
                let spare = Refined::<Vec<u8>, SpareCap>::try_new(raw).unwrap();
                assert_eq!(spare.try_clone(), Err((1, 1)));
            }
        }

        pub(super) mod str {
            pub(super) mod str_rule {
                pub(super) mod and {
                    pub(super) mod try_new_implied_post {
                        use crate::composition::{And, Either};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            AsciiByte, AsciiDigit, AsciiLowercase, AsciiUppercase, CharLiteral,
                            CharOr, EachChar, EmptyError, InvalidCharError, IsAsciiLowercase,
                            IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, NonEmpty, StrImpliesHere,
                            StrImpliesLeft, StrImpliesPair, StrImpliesRight, StrRule,
                        };

                        #[test]
                        fn checks_user_predicate_and_carries_implied_postconditions() {
                            type UpperRef<'a> = Refined<
                                &'a str,
                                StrRule<
                                    And<
                                        And<
                                            NonEmpty,
                                            EachChar<CharOr<AsciiUppercase, AsciiByte<b'-'>>>,
                                        >,
                                        And<IsTrimmed, IsAsciiUppercase>,
                                    >,
                                >,
                            >;
                            type W = StrImpliesPair<
                                StrImpliesRight<StrImpliesHere>,
                                StrImpliesRight<StrImpliesHere>,
                            >;
                            type LowerRef<'a> = Refined<
                                &'a str,
                                StrRule<
                                    And<
                                        And<
                                            EachChar<CharOr<AsciiLowercase, CharLiteral<'-'>>>,
                                            EachChar<
                                                CharOr<
                                                    AsciiDigit,
                                                    CharOr<AsciiLowercase, CharLiteral<'-'>>,
                                                >,
                                            >,
                                        >,
                                        And<IsAsciiTrimmed, IsAsciiLowercase>,
                                    >,
                                >,
                            >;
                            type WL = StrImpliesPair<
                                StrImpliesLeft<StrImpliesHere>,
                                StrImpliesLeft<StrImpliesHere>,
                            >;

                            let ok = UpperRef::try_new_implied_post::<W>("AB-C").unwrap();
                            assert_eq!(*ok.as_inner(), "AB-C");
                            assert_eq!(
                                UpperRef::try_new_implied_post::<W>(""),
                                Err(Either::Left(EmptyError))
                            );
                            assert_eq!(
                                UpperRef::try_new_implied_post::<W>("ab"),
                                Err(Either::Right(InvalidCharError { byte_offset: 0, ch: 'a' }))
                            );

                            let low = LowerRef::try_new_implied_post::<WL>("a-z").unwrap();
                            assert_eq!(*low.as_inner(), "a-z");
                            assert!(LowerRef::try_new_implied_post::<WL>("A").is_err());
                        }
                    }
                }
            }
        }

        pub(super) mod string {
            pub(super) mod str_rule {
                pub(super) mod try_from_str {
                    use alloc::string::String;

                    use crate::kernel::Refined;
                    use crate::primitive::{EmptyError, NonEmpty, StrRule};

                    #[test]
                    fn validates_borrowed_str_before_allocating() {
                        let ok = Refined::<String, StrRule<NonEmpty>>::try_from_str("ok").unwrap();
                        assert_eq!(ok.as_inner(), "ok");
                        let err =
                            Refined::<String, StrRule<NonEmpty>>::try_from_str("").unwrap_err();
                        assert_eq!(err, EmptyError);
                    }
                }

                pub(super) mod and {
                    pub(super) mod try_new_normalized_post {
                        use alloc::string::String;

                        use crate::composition::{And, Chain};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            EmptyError, IsAsciiUppercase, IsTrimmed, NonEmpty, StrRule,
                            ToAsciiUppercase, Trim,
                        };

                        #[test]
                        fn normalizes_and_checks_user_predicate_with_carried_postcondition() {
                            type NormStr = Refined<
                                String,
                                StrRule<And<NonEmpty, And<IsTrimmed, IsAsciiUppercase>>>,
                            >;
                            let ok = NormStr::try_new_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >(String::from("  ab  "))
                            .unwrap();
                            assert_eq!(ok.as_inner(), "AB");

                            let err = NormStr::try_new_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >(String::from("   "))
                            .unwrap_err();
                            assert_eq!(err, EmptyError);
                        }
                    }

                    pub(super) mod try_from_str_normalized_post {
                        use alloc::string::String;

                        use crate::composition::{And, Chain};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            EmptyError, IsAsciiUppercase, IsTrimmed, NonEmpty, StrRule,
                            ToAsciiUppercase, Trim,
                        };

                        #[test]
                        fn skips_allocation_for_rejected_canonical_str_and_normalizes_noncanonical()
                        {
                            type NormStr = Refined<
                                String,
                                StrRule<And<NonEmpty, And<IsTrimmed, IsAsciiUppercase>>>,
                            >;
                            let canonical = NormStr::try_from_str_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >("AB")
                            .unwrap();
                            assert_eq!(canonical.as_inner(), "AB");
                            let err_canonical = NormStr::try_from_str_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >("")
                            .unwrap_err();
                            assert_eq!(err_canonical, EmptyError);
                            let folded = NormStr::try_from_str_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >("  ab  ")
                            .unwrap();
                            assert_eq!(folded.as_inner(), "AB");
                            let err_blank = NormStr::try_from_str_normalized_post::<
                                Chain<Trim, ToAsciiUppercase>,
                            >("   ")
                            .unwrap_err();
                            assert_eq!(err_blank, EmptyError);
                        }
                    }
                }

                pub(super) mod as_str_refined {
                    use alloc::string::String;

                    use crate::kernel::Refined;
                    use crate::primitive::{NonEmpty, StrRule};

                    #[test]
                    fn returns_borrowed_str_view_preserving_predicate() {
                        let owned =
                            Refined::<String, StrRule<NonEmpty>>::try_new(String::from("verin"))
                                .unwrap();
                        let view: Refined<&core::primitive::str, StrRule<NonEmpty>> =
                            owned.as_str_refined();
                        assert_eq!(*view.as_inner(), "verin");
                    }
                }

                pub(super) mod as_ref {
                    pub(super) mod str {
                        use alloc::string::String;

                        use crate::kernel::Refined;
                        use crate::primitive::{NonEmpty, StrRule};

                        #[test]
                        fn returns_str_slice_reference() {
                            let owned =
                                Refined::<String, StrRule<NonEmpty>>::try_new(String::from("abc"))
                                    .unwrap();
                            let s: &core::primitive::str = owned.as_ref();
                            assert_eq!(s, "abc");
                        }
                    }
                }

                pub(super) mod borrow {
                    pub(super) mod str {
                        use alloc::string::String;
                        use core::borrow::Borrow;

                        use crate::kernel::Refined;
                        use crate::primitive::{NonEmpty, StrRule};

                        #[test]
                        fn borrows_str_slice() {
                            let owned =
                                Refined::<String, StrRule<NonEmpty>>::try_new(String::from("xyz"))
                                    .unwrap();
                            let s: &core::primitive::str = owned.borrow();
                            assert_eq!(s, "xyz");
                        }
                    }
                }
            }
        }

        pub(super) mod vec {
            pub(super) mod first {
                use alloc::vec;
                use alloc::vec::Vec;

                use crate::kernel::Refined;
                use crate::primitive::LenItems;

                #[test]
                fn returns_first_element_of_non_empty_vec() {
                    let v = Refined::<Vec<i32>, LenItems<1, 4>>::try_new(vec![10, 20, 30]).unwrap();
                    assert_eq!(*v.first(), 10);
                }
            }

            pub(super) mod last {
                use alloc::vec;
                use alloc::vec::Vec;

                use crate::kernel::Refined;
                use crate::primitive::LenItems;

                #[test]
                fn returns_last_element_of_non_empty_vec() {
                    let v = Refined::<Vec<i32>, LenItems<1, 4>>::try_new(vec![10, 20, 30]).unwrap();
                    assert_eq!(*v.last(), 30);
                }
            }

            pub(super) mod try_push {
                use alloc::vec;
                use alloc::vec::Vec;

                use crate::composition::{And, Either};
                use crate::kernel::{Predicate, Refined};
                use crate::primitive::{
                    Distinct, DistinctBy, DistinctChecker, DuplicateError, LenError, LenItems,
                    check_distinct_by,
                };

                struct ExactCap1;
                impl Predicate<Vec<u8>> for ExactCap1 {
                    type Error = (usize, usize);

                    fn check(v: &Vec<u8>) -> Result<(), Self::Error> {
                        if v.len() <= 1 && v.capacity() <= 1 {
                            Ok(())
                        } else {
                            Err((v.len(), v.capacity()))
                        }
                    }
                }

                struct FirstByte;
                impl DistinctChecker<(u8, u8)> for FirstByte {
                    fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
                        check_distinct_by(items, |p| &p.0)
                    }
                }

                #[test]
                fn pushes_when_valid_and_rolls_back_atomically_on_error() {
                    let mut v = Refined::<Vec<i32>, LenItems<1, 2>>::try_new(vec![1]).unwrap();
                    assert!(v.try_push(2).is_ok());
                    assert_eq!(v.as_inner(), &vec![1, 2]);

                    // Full exact-capacity bounded vector rejects before reallocating (`as_ptr` unchanged).
                    let mut exact_full =
                        Refined::<Vec<i32>, LenItems<1, 2>>::try_new(vec![1, 2]).unwrap();
                    let ptr_before = exact_full.as_inner().as_ptr();
                    let cap_before = exact_full.as_inner().capacity();
                    assert_eq!(exact_full.try_push(3), Err(LenError { actual: 3 }));
                    assert_eq!(exact_full.as_inner().as_ptr(), ptr_before);
                    assert_eq!(exact_full.as_inner().capacity(), cap_before);
                    assert_eq!(exact_full.as_inner(), &vec![1, 2]);

                    assert_eq!(v.try_push(3), Err(LenError { actual: 3 }));
                    assert_eq!(v.as_inner(), &vec![1, 2]);

                    let mut tight = Refined::<Vec<u8>, ExactCap1>::try_new(vec![7]).unwrap();
                    assert!(tight.try_push(8).is_err());
                    assert_eq!(tight.as_inner(), &vec![7]);
                    assert_eq!(ExactCap1::check(tight.as_inner()), Ok(()));
                    assert!(ExactCap1::check(&Vec::with_capacity(2)).is_err());

                    let mut spare = Vec::with_capacity(4);
                    spare.push(1_i32);
                    spare.push(2_i32);
                    let mut with_spare =
                        Refined::<Vec<i32>, LenItems<1, 2>>::try_new(spare).unwrap();
                    assert_eq!(with_spare.try_push(3), Err(LenError { actual: 3 }));
                    assert_eq!(with_spare.as_inner().capacity(), 4);

                    // Distinct incremental push with spare capacity exercises rollback without realloc.
                    let mut spare_d = Vec::with_capacity(4);
                    spare_d.push(10_u8);
                    let mut distinct_v =
                        Refined::<Vec<u8>, And<LenItems<1, 2>, Distinct>>::try_new(spare_d)
                            .unwrap();
                    assert_eq!(
                        distinct_v.try_push(10),
                        Err(Either::Right(DuplicateError { index: 1 }))
                    );
                    assert_eq!(distinct_v.as_inner().capacity(), 4);
                    assert!(distinct_v.try_push(20).is_ok());
                    // At full length, length cap takes priority over duplicate check before pushing.
                    assert_eq!(distinct_v.try_push(10), Err(Either::Left(LenError { actual: 3 })));

                    // DistinctBy default check_distinct_last path.
                    let mut by_v =
                        Refined::<Vec<(u8, u8)>, DistinctBy<FirstByte>>::try_new(vec![(1, 10)])
                            .unwrap();
                    assert!(by_v.try_push((2, 10)).is_ok());
                    assert_eq!(by_v.try_push((1, 99)), Err(DuplicateError { index: 2 }));

                    // And<ExactCap1, Distinct> exercises both Ok and Err(Left) on post-push check.
                    let mut left_err = Refined::<Vec<u8>, And<ExactCap1, Distinct>>::try_new(
                        Vec::with_capacity(1),
                    )
                    .unwrap();
                    assert!(left_err.try_push(7).is_ok());
                    assert!(matches!(left_err.try_push(8), Err(Either::Left(_))));
                    assert_eq!(left_err.as_inner(), &vec![7]);
                }
            }

            pub(super) mod as_ref {
                pub(super) mod t {
                    use alloc::vec;
                    use alloc::vec::Vec;

                    use crate::kernel::Refined;
                    use crate::primitive::LenItems;

                    #[test]
                    fn exposes_inner_vec_as_slice() {
                        let v = Refined::<Vec<u8>, LenItems<1, 4>>::try_new(vec![1, 2, 3]).unwrap();
                        let slice: &[u8] = v.as_ref();
                        assert_eq!(slice, &[1, 2, 3]);
                    }
                }
            }
        }

        pub(super) mod clone {
            use alloc::string::String;

            use crate::kernel::Refined;
            use crate::primitive::{NonEmpty, StrRule};

            #[test]
            fn clones_refined_carrier_value() {
                let orig =
                    Refined::<String, StrRule<NonEmpty>>::try_new(String::from("clone")).unwrap();
                let cloned = orig.clone();
                assert_eq!(orig, cloned);
            }
        }

        pub(super) mod as_ref {
            pub(super) mod t {
                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn exposes_inner_reference_via_as_ref() {
                    let r = Refined::<i32, Within<0, 10>>::try_new(6).unwrap();
                    let inner: &i32 = r.as_ref();
                    assert_eq!(*inner, 6);
                }
            }
        }

        pub(super) mod borrow {
            pub(super) mod t {
                use core::borrow::Borrow;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn exposes_inner_reference_via_borrow() {
                    let r = Refined::<i32, Within<0, 10>>::try_new(6).unwrap();
                    let inner: &i32 = r.borrow();
                    assert_eq!(*inner, 6);
                }
            }
        }

        pub(super) mod partial_eq {
            pub(super) mod eq {
                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn compares_inner_values_for_equality_and_inequality() {
                    let a = Refined::<i32, Within<0, 10>>::try_new(4).unwrap();
                    let b = Refined::<i32, Within<0, 10>>::try_new(4).unwrap();
                    let c = Refined::<i32, Within<0, 10>>::try_new(7).unwrap();
                    assert_eq!(a, b);
                    assert_ne!(a, c);
                }
            }
        }

        pub(super) mod partial_ord {
            pub(super) mod partial_cmp {
                use core::cmp::Ordering;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn delegates_partial_ordering_to_inner_value() {
                    type One = Refined<alloc::vec::Vec<f32>, crate::primitive::LenItems<1, 1>>;
                    let a = Refined::<i32, Within<0, 10>>::try_new(2).unwrap();
                    let b = Refined::<i32, Within<0, 10>>::try_new(5).unwrap();
                    assert_eq!(a.partial_cmp(&b), Some(Ordering::Less));
                    assert_eq!(a.partial_cmp(&a), Some(Ordering::Equal));
                    assert_eq!(b.partial_cmp(&a), Some(Ordering::Greater));

                    let nan = One::try_new(alloc::vec![f32::NAN]).unwrap();
                    let finite = One::try_new(alloc::vec![1.0]).unwrap();
                    assert_eq!(nan.partial_cmp(&finite), None);
                    assert_eq!(finite.partial_cmp(&nan), None);
                    assert_eq!(nan.partial_cmp(&nan), None);
                }
            }
        }

        pub(super) mod ord {
            pub(super) mod cmp {
                use core::cmp::Ordering;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn delegates_total_ordering_to_inner_value() {
                    let a = Refined::<i32, Within<0, 10>>::try_new(2).unwrap();
                    let b = Refined::<i32, Within<0, 10>>::try_new(5).unwrap();
                    assert_eq!(a.cmp(&b), Ordering::Less);
                    assert_eq!(a.cmp(&a), Ordering::Equal);
                    assert_eq!(b.cmp(&a), Ordering::Greater);
                }
            }
        }

        pub(super) mod debug {
            pub(super) mod fmt {
                use alloc::format;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn formats_transparently_like_inner_debug() {
                    let r = Refined::<i32, Within<0, 10>>::try_new(9).unwrap();
                    assert_eq!(format!("{r:?}"), "9");
                }
            }
        }

        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn formats_transparently_like_inner_display() {
                    let r = Refined::<i32, Within<0, 10>>::try_new(9).unwrap();
                    assert_eq!(format!("{r}"), "9");
                }
            }
        }

        pub(super) mod hash {
            use core::hash::{Hash, Hasher};

            use crate::kernel::Refined;
            use crate::primitive::Within;

            struct SumHasher(u64);
            impl Hasher for SumHasher {
                fn finish(&self) -> u64 {
                    self.0
                }
                fn write(&mut self, bytes: &[u8]) {
                    for &b in bytes {
                        self.0 = self.0.wrapping_mul(31).wrapping_add(u64::from(b));
                    }
                }
            }

            #[test]
            fn hashes_identically_to_inner_value() {
                let r = Refined::<i32, Within<0, 10>>::try_new(7).unwrap();
                let mut h1 = SumHasher(0);
                let mut h2 = SumHasher(0);
                r.hash(&mut h1);
                7_i32.hash(&mut h2);
                assert_eq!(h1.finish(), h2.finish());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod try_new_implied_post {
        use proptest::test_runner::{Config, TestRunner};

        #[test]
        fn agrees_with_ordinary_construction() {
            let mut runner = TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&"[FfZz7é! \n-]{0,8}", |text| {
                    super::super::compare_implied_posts(&text);
                    Ok(())
                })
                .unwrap();
        }
    }

    mod pred_marker {
        pub(super) mod clone {
            use proptest::prelude::*;

            use crate::kernel::carrier::PredMarker;
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                #[allow(clippy::clone_on_copy)]
                fn cloned_marker_remains_zero_sized(_seed in any::<u8>()) {
                    let marker = PredMarker::<Within<0, 10>>(core::marker::PhantomData);
                    let cloned = marker.clone();
                    prop_assert_eq!(core::mem::size_of_val(&cloned), 0);
                }
            }
        }
    }

    mod refined {
        pub(super) mod from_proven {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_any_valid_proven_value(v in 0_i32..=100_i32) {
                    let r = Refined::<i32, Within<0, 100>>::from_proven(v);
                    prop_assert_eq!(*r.as_inner(), v);
                }
            }
        }

        pub(super) mod try_new {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_in_range_and_rejects_out_of_range(
                    low in -1_000_i32..0_i32,
                    ok in 0_i32..=100_i32,
                    high in 101_i32..=1_000_i32,
                ) {
                    prop_assert_eq!(
                        Refined::<i32, Within<0, 100>>::try_new(low),
                        Err(RangeError::BelowMin { value: low })
                    );
                    prop_assert_eq!(
                        *Refined::<i32, Within<0, 100>>::try_new(ok).unwrap().as_inner(),
                        ok
                    );
                    prop_assert_eq!(
                        Refined::<i32, Within<0, 100>>::try_new(high),
                        Err(RangeError::AboveMax { value: high })
                    );
                }
            }
        }

        pub(super) mod try_new_normalized {
            use alloc::format;

            use proptest::prelude::*;
            use proptest::string::string_regex;

            use crate::composition::And;
            use crate::kernel::Refined;
            use crate::primitive::{
                AsciiAlphanumeric, EachChar, EmptyError, LenChars, NonEmpty, StrRule, Trim,
            };

            type CoreAlnum = Refined<
                alloc::string::String,
                StrRule<And<LenChars<1, 8>, EachChar<AsciiAlphanumeric>>>,
            >;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn trims_then_checks_for_both_non_empty_and_blank_inputs(
                    pad_left in string_regex("[ \t]{0,4}").expect("valid pattern"),
                    core_str in any::<CoreAlnum>(),
                    pad_right in string_regex("[ \t]{0,4}").expect("valid pattern"),
                    blank in string_regex("[ \t\n]{0,6}").expect("valid pattern"),
                ) {
                    let core_str = core_str.into_inner();
                    let padded = format!("{pad_left}{core_str}{pad_right}");
                    let ok =
                        Refined::<alloc::string::String, StrRule<NonEmpty>>::try_new_normalized::<
                            Trim,
                        >(padded)
                        .unwrap();
                    prop_assert_eq!(ok.as_inner(), &core_str);

                    let err =
                        Refined::<alloc::string::String, StrRule<NonEmpty>>::try_new_normalized::<
                            Trim,
                        >(blank)
                        .unwrap_err();
                    prop_assert_eq!(err, EmptyError);
                }
            }
        }

        pub(super) mod as_inner {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn borrows_exact_inner_value(r in any::<Refined<i32, Within<-500, 500>>>()) {
                    prop_assert_eq!(*r.as_inner(), r.into_inner());
                }
            }
        }

        pub(super) mod into_inner {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn round_trips_inner_value(r in any::<Refined<i32, Within<-500, 500>>>()) {
                    let expected = *r.as_inner();
                    prop_assert_eq!(r.into_inner(), expected);
                }
            }
        }

        pub(super) mod weaken {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_value_across_sealed_widening(
                    tight in any::<Refined<u32, Within<1, 50>>>(),
                ) {
                    let expected = *tight.as_inner();
                    let wide: Refined<u32, Within<0, 100>> = tight.weaken();
                    prop_assert_eq!(wide.into_inner(), expected);
                }
            }
        }

        pub(super) mod try_weaken {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn succeeds_when_within_target_and_fails_outside(
                    in_src in any::<Refined<i32, Within<0, 50>>>(),
                    out_src in any::<Refined<i32, Within<51, 100>>>(),
                ) {
                    let in_target = *in_src.as_inner();
                    let ok_src: Refined<i32, Within<0, 100>> = in_src.weaken();
                    let ok_dst: Refined<i32, Within<0, 50>> = ok_src.try_weaken().unwrap();
                    prop_assert_eq!(ok_dst.into_inner(), in_target);

                    let out_target = *out_src.as_inner();
                    let bad_src: Refined<i32, Within<0, 100>> = out_src.weaken();
                    prop_assert_eq!(
                        bad_src.try_weaken::<Within<0, 50>>(),
                        Err(RangeError::AboveMax { value: out_target })
                    );
                }
            }
        }

        pub(super) mod try_map {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::{RangeError, Within};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn revalidates_mapped_output_for_ok_and_err_cases(
                    src in any::<Refined<i32, Within<0, 25>>>(),
                ) {
                    let v = *src.as_inner();
                    let ok: Refined<i32, Within<0, 50>> = src.try_map(|x| x * 2).unwrap();
                    prop_assert_eq!(ok.into_inner(), v * 2);

                    let over = src.try_map::<i32, Within<0, 50>, _>(|x| x + 51);
                    prop_assert_eq!(over, Err(RangeError::AboveMax { value: v + 51 }));
                }
            }
        }

        pub(super) mod try_clone {
            use alloc::vec;
            use alloc::vec::Vec;

            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::LenItems;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn cloned_refined_value_preserves_inner_and_predicate(a in any::<u8>()) {
                    let v = Refined::<Vec<u8>, LenItems<1, 2>>::try_new(vec![a]).unwrap();
                    prop_assert_eq!(v.try_clone(), Ok(v.clone()));
                }
            }
        }

        pub(super) mod str {
            pub(super) mod str_rule {
                pub(super) mod and {
                    pub(super) mod try_new_implied_post {
                        use proptest::prelude::*;
                        use proptest::string::string_regex;

                        use crate::composition::{And, Either};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            AsciiByte, AsciiUppercase, CharLiteral, CharOr, EachChar, EmptyError,
                            IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed,
                            NonEmpty, StrImpliesHere, StrImpliesLeft, StrImpliesPair,
                            StrImpliesRight, StrRule,
                        };

                        type UpperRef<'a> = Refined<
                            &'a str,
                            StrRule<
                                And<
                                    And<
                                        NonEmpty,
                                        EachChar<CharOr<AsciiUppercase, AsciiByte<b'-'>>>,
                                    >,
                                    And<IsTrimmed, IsAsciiUppercase>,
                                >,
                            >,
                        >;
                        type WUpper = StrImpliesPair<
                            StrImpliesRight<StrImpliesHere>,
                            StrImpliesRight<StrImpliesHere>,
                        >;

                        type LitRef<'a> = Refined<
                            &'a str,
                            StrRule<
                                And<
                                    And<EachChar<CharLiteral<'-'>>, NonEmpty>,
                                    And<IsAsciiTrimmed, IsAsciiLowercase>,
                                >,
                            >,
                        >;
                        type WLit = StrImpliesPair<
                            StrImpliesLeft<StrImpliesHere>,
                            StrImpliesLeft<StrImpliesHere>,
                        >;

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn accepts_matching_slices_and_rejects_violations(
                                good in string_regex("[A-Z-]{1,8}").expect("valid pattern"),
                                bad in string_regex("[a-z ]{1,4}").expect("valid pattern"),
                                dashes in string_regex("-{1,6}").expect("valid pattern"),
                            ) {
                                let ok = UpperRef::try_new_implied_post::<WUpper>(&good).unwrap();
                                prop_assert_eq!(*ok.as_inner(), good.as_str());
                                prop_assert_eq!(
                                    UpperRef::try_new_implied_post::<WUpper>(""),
                                    Err(Either::Left(EmptyError))
                                );
                                prop_assert!(UpperRef::try_new_implied_post::<WUpper>(&bad).is_err());

                                let lit = LitRef::try_new_implied_post::<WLit>(&dashes).unwrap();
                                prop_assert_eq!(*lit.as_inner(), dashes.as_str());
                                prop_assert!(LitRef::try_new_implied_post::<WLit>(&bad).is_err());
                            }
                        }
                    }
                }
            }
        }

        pub(super) mod string {
            pub(super) mod str_rule {
                pub(super) mod try_from_str {
                    use alloc::string::String;

                    use proptest::prelude::*;
                    use proptest::string::string_regex;

                    use crate::kernel::Refined;
                    use crate::primitive::{EmptyError, NonEmpty, StrRule};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn agrees_with_try_new_for_arbitrary_strings(
                            raw in string_regex(".*").expect("valid pattern"),
                        ) {
                            let from_str =
                                Refined::<String, StrRule<NonEmpty>>::try_from_str(&raw);
                            let from_owned =
                                Refined::<String, StrRule<NonEmpty>>::try_new(raw.clone());
                            prop_assert_eq!(from_str, from_owned);
                            prop_assert_eq!(
                                Refined::<String, StrRule<NonEmpty>>::try_from_str(""),
                                Err(EmptyError)
                            );
                        }
                    }
                }

                pub(super) mod and {
                    pub(super) mod try_new_normalized_post {
                        use alloc::format;
                        use alloc::string::String;

                        use proptest::prelude::*;
                        use proptest::string::string_regex;

                        use crate::composition::{And, Chain};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            AsciiAlphanumeric, EachChar, EmptyError, IsAsciiUppercase, IsTrimmed,
                            LenChars, NonEmpty, StrRule, ToAsciiUppercase, Trim,
                        };

                        type CoreAlnum = Refined<
                            String,
                            StrRule<And<LenChars<1, 8>, EachChar<AsciiAlphanumeric>>>,
                        >;

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn normalizes_and_carries_postcondition_without_extra_error_arm(
                                pad_left in string_regex("[ \t]{0,3}").expect("valid pattern"),
                                core_str in any::<CoreAlnum>(),
                                pad_right in string_regex("[ \t]{0,3}").expect("valid pattern"),
                                blank in string_regex("[ \t\n]{0,5}").expect("valid pattern"),
                            ) {
                                type NormStr = Refined<
                                    String,
                                    StrRule<And<NonEmpty, And<IsTrimmed, IsAsciiUppercase>>>,
                                >;
                                let core_str = core_str.into_inner();
                                let expected = core_str.to_ascii_uppercase();
                                let ok = NormStr::try_new_normalized_post::<
                                    Chain<Trim, ToAsciiUppercase>,
                                >(format!("{pad_left}{core_str}{pad_right}"))
                                .unwrap();
                                prop_assert_eq!(ok.as_inner(), &expected);
                                prop_assert_eq!(
                                    NormStr::try_new_normalized_post::<
                                        Chain<Trim, ToAsciiUppercase>,
                                    >(blank),
                                    Err(EmptyError)
                                );
                            }
                        }
                    }

                    pub(super) mod try_from_str_normalized_post {
                        use alloc::format;
                        use alloc::string::String;

                        use proptest::prelude::*;
                        use proptest::string::string_regex;

                        use crate::composition::{And, Chain};
                        use crate::kernel::Refined;
                        use crate::primitive::{
                            AsciiAlphanumeric, EachChar, EmptyError, IsAsciiUppercase, IsTrimmed,
                            LenChars, NonEmpty, StrRule, ToAsciiUppercase, Trim,
                        };

                        type CoreAlnum = Refined<
                            String,
                            StrRule<And<LenChars<1, 8>, EachChar<AsciiAlphanumeric>>>,
                        >;

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn agrees_with_try_new_normalized_post_for_canonical_and_noncanonical(
                                pad_left in string_regex("[ \t]{0,3}").expect("valid pattern"),
                                core_str in any::<CoreAlnum>(),
                                pad_right in string_regex("[ \t]{0,3}").expect("valid pattern"),
                            ) {
                                type NormStr = Refined<
                                    String,
                                    StrRule<And<NonEmpty, And<IsTrimmed, IsAsciiUppercase>>>,
                                >;
                                let core_str = core_str.into_inner();
                                let upper = core_str.to_ascii_uppercase();
                                let padded = format!("{pad_left}{core_str}{pad_right}");
                                prop_assert_eq!(
                                    NormStr::try_from_str_normalized_post::<
                                        Chain<Trim, ToAsciiUppercase>,
                                    >(&upper),
                                    NormStr::try_new_normalized_post::<Chain<Trim, ToAsciiUppercase>>(
                                        upper.clone()
                                    )
                                );
                                prop_assert_eq!(
                                    NormStr::try_from_str_normalized_post::<
                                        Chain<Trim, ToAsciiUppercase>,
                                    >(&padded),
                                    NormStr::try_new_normalized_post::<Chain<Trim, ToAsciiUppercase>>(
                                        padded
                                    )
                                );
                                prop_assert_eq!(
                                    NormStr::try_from_str_normalized_post::<
                                        Chain<Trim, ToAsciiUppercase>,
                                    >(""),
                                    Err(EmptyError)
                                );
                                prop_assert_eq!(
                                    NormStr::try_from_str_normalized_post::<
                                        Chain<Trim, ToAsciiUppercase>,
                                    >("   "),
                                    Err(EmptyError)
                                );
                            }
                        }
                    }
                }

                pub(super) mod as_str_refined {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{NonEmpty, StrRule};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_owned_inner_slice(
                            owned in any::<Refined<alloc::string::String, StrRule<NonEmpty>>>(),
                        ) {
                            prop_assert_eq!(*owned.as_str_refined().as_inner(), owned.as_inner().as_str());
                        }
                    }
                }

                pub(super) mod as_ref {
                    pub(super) mod str {
                        use proptest::prelude::*;

                        use crate::kernel::Refined;
                        use crate::primitive::{NonEmpty, StrRule};

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn returns_same_slice_as_inner(
                                owned in any::<Refined<alloc::string::String, StrRule<NonEmpty>>>(),
                            ) {
                                let view: &core::primitive::str = owned.as_ref();
                                prop_assert_eq!(view, owned.as_inner().as_str());
                            }
                        }
                    }
                }

                pub(super) mod borrow {
                    pub(super) mod str {
                        use core::borrow::Borrow;

                        use proptest::prelude::*;

                        use crate::kernel::Refined;
                        use crate::primitive::{NonEmpty, StrRule};

                        proptest! {
                            #![proptest_config(proptest::test_runner::Config {
                                cases: 32,
                                failure_persistence: None,
                                ..proptest::test_runner::Config::default()
                            })]

                            #[test]
                            fn borrows_same_slice_as_inner(
                                owned in any::<Refined<alloc::string::String, StrRule<NonEmpty>>>(),
                            ) {
                                let view: &core::primitive::str = owned.borrow();
                                prop_assert_eq!(view, owned.as_inner().as_str());
                            }
                        }
                    }
                }
            }
        }

        pub(super) mod vec {
            pub(super) mod first {
                use alloc::vec::Vec;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::LenItems;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_slice_first_element(
                        refined in any::<Refined<Vec<i32>, LenItems<1, 8>>>(),
                    ) {
                        prop_assert_eq!(*refined.first(), refined.as_inner()[0]);
                    }
                }
            }

            pub(super) mod last {
                use alloc::vec::Vec;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::LenItems;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_slice_last_element(
                        refined in any::<Refined<Vec<i32>, LenItems<1, 8>>>(),
                    ) {
                        let expected = refined.as_inner()[refined.as_inner().len() - 1];
                        prop_assert_eq!(*refined.last(), expected);
                    }
                }
            }

            pub(super) mod try_push {
                use alloc::vec;
                use alloc::vec::Vec;

                use proptest::prelude::*;

                use crate::composition::{And, Either};
                use crate::kernel::{Predicate, Refined};
                use crate::primitive::{
                    Distinct, DistinctBy, DistinctChecker, DuplicateError, LenError, LenItems,
                    check_distinct_by,
                };

                struct ExactCap1;
                impl Predicate<Vec<u8>> for ExactCap1 {
                    type Error = (usize, usize);

                    fn check(v: &Vec<u8>) -> Result<(), Self::Error> {
                        if v.len() <= 1 && v.capacity() <= 1 {
                            Ok(())
                        } else {
                            Err((v.len(), v.capacity()))
                        }
                    }
                }

                struct FirstByte;
                impl DistinctChecker<(u8, u8)> for FirstByte {
                    fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
                        check_distinct_by(items, |p| &p.0)
                    }
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn accepts_within_capacity_and_rolls_back_at_limit(
                        a in any::<i32>(),
                        b in any::<i32>(),
                        c in any::<i32>(),
                    ) {
                        let mut v = Refined::<Vec<i32>, LenItems<1, 2>>::try_new(vec![a]).unwrap();
                        prop_assert!(v.try_push(b).is_ok());
                        prop_assert_eq!(v.as_inner(), &vec![a, b]);

                        let ptr_before = v.as_inner().as_ptr();
                        let cap_before = v.as_inner().capacity();
                        prop_assert_eq!(v.try_push(c), Err(LenError { actual: 3 }));
                        prop_assert_eq!(v.as_inner(), &vec![a, b]);
                        prop_assert_eq!(v.as_inner().as_ptr(), ptr_before);
                        prop_assert_eq!(v.as_inner().capacity(), cap_before);

                        let mut tight = Refined::<Vec<u8>, ExactCap1>::try_new(vec![1]).unwrap();
                        prop_assert!(tight.try_push(2).is_err());
                        prop_assert_eq!(tight.as_inner().capacity(), 1);
                        prop_assert!(ExactCap1::check(&Vec::with_capacity(2)).is_err());

                        let mut left_err = Refined::<Vec<u8>, And<ExactCap1, Distinct>>::try_new(
                            Vec::with_capacity(1),
                        )
                        .unwrap();
                        prop_assert!(left_err.try_push(1).is_ok());
                        prop_assert!(matches!(left_err.try_push(2), Err(Either::Left(_))));
                        prop_assert_eq!(left_err.as_inner().capacity(), 1);

                        let mut spare = Vec::with_capacity(4);
                        spare.push(a);
                        spare.push(b);
                        let mut with_spare =
                            Refined::<Vec<i32>, LenItems<1, 2>>::try_new(spare).unwrap();
                        prop_assert_eq!(with_spare.try_push(c), Err(LenError { actual: 3 }));
                        prop_assert_eq!(with_spare.as_inner().capacity(), 4);

                        let mut spare_d = Vec::with_capacity(4);
                        spare_d.push(a);
                        let mut distinct_v =
                            Refined::<Vec<i32>, And<LenItems<1, 2>, Distinct>>::try_new(spare_d)
                                .unwrap();
                        prop_assert_eq!(
                            distinct_v.try_push(a),
                            Err(Either::Right(DuplicateError { index: 1 }))
                        );
                        prop_assert_eq!(distinct_v.as_inner().capacity(), 4);
                        let other = a.wrapping_add(1);
                        prop_assert!(distinct_v.try_push(other).is_ok());
                        prop_assert_eq!(
                            distinct_v.try_push(a),
                            Err(Either::Left(LenError { actual: 3 }))
                        );

                        let mut by_v = Refined::<Vec<(u8, u8)>, DistinctBy<FirstByte>>::try_new(
                            vec![(1, 0)],
                        )
                        .unwrap();
                        prop_assert!(by_v.try_push((2, 0)).is_ok());
                        prop_assert_eq!(by_v.try_push((1, 1)), Err(DuplicateError { index: 2 }));
                    }
                }
            }

            pub(super) mod as_ref {
                pub(super) mod t {
                    use alloc::vec::Vec;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::LenItems;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_inner_vec_slice(
                            refined in any::<Refined<Vec<u8>, LenItems<1, 8>>>(),
                        ) {
                            let slice: &[u8] = refined.as_ref();
                            prop_assert_eq!(slice, refined.as_inner().as_slice());
                        }
                    }
                }
            }
        }

        pub(super) mod clone {
            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::{NonEmpty, StrRule};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn cloned_carrier_equals_original(
                    orig in any::<Refined<alloc::string::String, StrRule<NonEmpty>>>(),
                ) {
                    let cloned = orig.clone();
                    prop_assert_eq!(cloned, orig);
                }
            }
        }

        pub(super) mod as_ref {
            pub(super) mod t {
                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn returns_reference_equal_to_as_inner(
                        r in any::<Refined<i32, Within<-100, 100>>>(),
                    ) {
                        let inner: &i32 = r.as_ref();
                        prop_assert_eq!(inner, r.as_inner());
                    }
                }
            }
        }

        pub(super) mod borrow {
            pub(super) mod t {
                use core::borrow::Borrow;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn borrows_reference_equal_to_as_inner(
                        r in any::<Refined<i32, Within<-100, 100>>>(),
                    ) {
                        let inner: &i32 = r.borrow();
                        prop_assert_eq!(inner, r.as_inner());
                    }
                }
            }
        }

        pub(super) mod partial_eq {
            pub(super) mod eq {
                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_inner_equality(
                        ra in any::<Refined<i32, Within<-100, 100>>>(),
                        rb in any::<Refined<i32, Within<-100, 100>>>(),
                    ) {
                        prop_assert_eq!(ra == rb, ra.as_inner() == rb.as_inner());
                        prop_assert_eq!(ra, ra);
                    }
                }
            }
        }

        pub(super) mod partial_ord {
            pub(super) mod partial_cmp {
                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                #[test]
                fn agrees_with_inner_partial_cmp() {
                    use proptest::test_runner::{Config, TestRunner};

                    TestRunner::new(Config {
                        cases: 32,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    })
                    .run(
                        &(
                            any::<Refined<i32, Within<-100, 100>>>(),
                            any::<Refined<i32, Within<-100, 100>>>(),
                        ),
                        |(ra, rb)| {
                            type One =
                                Refined<alloc::vec::Vec<f64>, crate::primitive::LenItems<1, 1>>;
                            prop_assert_eq!(
                                ra.partial_cmp(&rb),
                                ra.as_inner().partial_cmp(rb.as_inner())
                            );
                            let left = One::try_new(alloc::vec![f64::NAN]).unwrap();
                            let right =
                                One::try_new(alloc::vec![f64::from(*rb.as_inner())]).unwrap();
                            prop_assert_eq!(
                                left.partial_cmp(&right),
                                left.as_inner().partial_cmp(right.as_inner())
                            );
                            Ok(())
                        },
                    )
                    .unwrap();
                }
            }
        }

        pub(super) mod ord {
            pub(super) mod cmp {
                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_inner_cmp(
                        ra in any::<Refined<i32, Within<-100, 100>>>(),
                        rb in any::<Refined<i32, Within<-100, 100>>>(),
                    ) {
                        prop_assert_eq!(ra.cmp(&rb), ra.as_inner().cmp(rb.as_inner()));
                    }
                }
            }
        }

        pub(super) mod debug {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_inner_debug_formatting(
                        r in any::<Refined<i32, Within<-1_000, 1_000>>>(),
                    ) {
                        let v = *r.as_inner();
                        prop_assert_eq!(format!("{r:?}"), format!("{v:?}"));
                    }
                }
            }
        }

        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::kernel::Refined;
                use crate::primitive::Within;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_inner_display_formatting(
                        r in any::<Refined<i32, Within<-1_000, 1_000>>>(),
                    ) {
                        let v = *r.as_inner();
                        prop_assert_eq!(format!("{r}"), format!("{v}"));
                    }
                }
            }
        }

        pub(super) mod hash {
            use core::hash::{Hash, Hasher};

            use proptest::prelude::*;

            use crate::kernel::Refined;
            use crate::primitive::Within;

            struct SumHasher(u64);
            impl Hasher for SumHasher {
                fn finish(&self) -> u64 {
                    self.0
                }
                fn write(&mut self, bytes: &[u8]) {
                    for &b in bytes {
                        self.0 = self.0.wrapping_mul(31).wrapping_add(u64::from(b));
                    }
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn matches_inner_hash_digest(
                    r in any::<Refined<i32, Within<-1_000, 1_000>>>(),
                ) {
                    let v = *r.as_inner();
                    let mut h1 = SumHasher(0);
                    let mut h2 = SumHasher(0);
                    r.hash(&mut h1);
                    v.hash(&mut h2);
                    prop_assert_eq!(h1.finish(), h2.finish());
                }
            }
        }
    }
}
