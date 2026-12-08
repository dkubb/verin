//! Collection predicates for `Vec<T>` and `BTreeMap<K, V>`.
//!
//! Provides length bounds ([`LenItems`], [`LenEntries`]), element/key
//! uniqueness ([`Distinct`], [`DistinctBy`]), and a sealed [`NonEmptyVec`]
//! marker enabling panic-free `.first()` / `.last()` on `Refined<Vec<T>, P>`.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use crate::composition::And;
use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};
use crate::primitive::string::LenGate;

/// Error returned when a collection's item or entry count falls outside
/// `MIN..=MAX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LenError {
    /// Observed collection length.
    pub actual: usize,
}

impl Display for LenError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "collection length {} is out of allowed range", self.actual)
    }
}

impl Error for LenError {}

/// Error returned when a duplicate element or key is encountered in a slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DuplicateError {
    /// Zero-based index of the first duplicate item.
    pub index: usize,
}

impl Display for DuplicateError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "duplicate entry at index {}", self.index)
    }
}

impl Error for DuplicateError {}

/// Compile-time gate enforcing `MIN >= 1` for non-empty collections.
pub struct NonEmptyGate<const MIN: usize>;

impl<const MIN: usize> Sealed for NonEmptyGate<MIN> {}

impl<const MIN: usize> Gate for NonEmptyGate<MIN> {
    const VALID: () = {
        assert!(MIN >= 1, "non-empty collection predicate requires MIN >= 1");
    };
}

/// Sealed marker for `Vec<T>` predicates that statically guarantee at least
/// one element (`len >= 1`).
pub trait NonEmptyVec: Sealed {
    /// Compile-time gate certifying non-emptiness.
    type NonEmptyGate: Gate;
}

/// Predicate requiring `MIN <= vec.len() <= MAX`.
pub struct LenItems<const MIN: usize, const MAX: usize>;

impl<const MIN: usize, const MAX: usize> Sealed for LenItems<MIN, MAX> {}

impl<const MIN: usize, const MAX: usize> NonEmptyVec for LenItems<MIN, MAX> {
    type NonEmptyGate = NonEmptyGate<MIN>;
}

impl<L: NonEmptyVec, R> Sealed for And<L, R> {}

impl<L: NonEmptyVec, R> NonEmptyVec for And<L, R> {
    type NonEmptyGate = L::NonEmptyGate;
}

impl<T, const MIN: usize, const MAX: usize> Predicate<Vec<T>> for LenItems<MIN, MAX> {
    type Error = LenError;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = value.len();
        if actual < MIN || actual > MAX {
            return Err(LenError { actual });
        }
        Ok(())
    }
}

/// Predicate requiring `MIN <= map.len() <= MAX` for a [`BTreeMap`].
pub struct LenEntries<const MIN: usize, const MAX: usize>;

impl<K, V, const MIN: usize, const MAX: usize> Predicate<BTreeMap<K, V>> for LenEntries<MIN, MAX> {
    type Error = LenError;

    #[inline]
    fn check(value: &BTreeMap<K, V>) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = value.len();
        if actual < MIN || actual > MAX {
            return Err(LenError { actual });
        }
        Ok(())
    }
}

/// Strategy trait for checking uniqueness of a slice without naming the
/// projected key type at macro expansion time.
pub trait DistinctChecker<T> {
    /// Verify all items in `items` have distinct keys.
    ///
    /// # Errors
    ///
    /// Returns [`DuplicateError`] pointing to the first duplicate item index.
    fn check_distinct(items: &[T]) -> Result<(), DuplicateError>;
}

/// Check that every item in `items` produces a unique key under `key_fn`.
///
/// Uses an `O(n log n)` [`BTreeSet`] of borrowed key references with zero key
/// cloning.
///
/// # Errors
///
/// Returns [`DuplicateError`] pointing to the first duplicate item index.
pub fn check_distinct_by<T, K: Ord + ?Sized, F>(
    items: &[T],
    key_fn: F,
) -> Result<(), DuplicateError>
where
    F: Fn(&T) -> &K,
{
    let mut seen = BTreeSet::new();
    for (index, item) in items.iter().enumerate() {
        if !seen.insert(key_fn(item)) {
            return Err(DuplicateError { index });
        }
    }
    Ok(())
}

/// Predicate requiring all items in a `Vec<T>` to have distinct keys according
/// to `C: DistinctChecker<T>`.
pub struct DistinctBy<C>(PhantomData<fn() -> C>);

impl<T, C: DistinctChecker<T>> Predicate<Vec<T>> for DistinctBy<C> {
    type Error = DuplicateError;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        C::check_distinct(value.as_slice())
    }
}

/// Predicate requiring all items in a `Vec<T>` (`T: Ord`) to be distinct.
pub struct Distinct;

impl<T: Ord> Predicate<Vec<T>> for Distinct {
    type Error = DuplicateError;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        check_distinct_by(value.as_slice(), |item| item)
    }
}
