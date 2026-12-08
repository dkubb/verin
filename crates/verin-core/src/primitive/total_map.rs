//! Total map [`TotalMap<K, V>`] storing exactly one `V` per member of a
//! [`ClosedSet`] `K` with O(1), panic-free indexing.

use alloc::vec::Vec;
use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;
use core::ops::Index;

use crate::kernel::Value;
use crate::primitive::ClosedSet;

/// Structured rejection error returned by [`TotalMap::try_new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TotalMapError<K> {
    /// Same key appeared more than once in the input iterator.
    DuplicateKey(K),
    /// Required key was missing from the input iterator.
    MissingKey(K),
}

impl<K: Debug> Display for TotalMapError<K> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateKey(key) => write!(f, "duplicate closed-set key {key:?}"),
            Self::MissingKey(key) => write!(f, "missing closed-set key {key:?}"),
        }
    }
}

impl<K: Debug> Error for TotalMapError<K> {}

/// Total mapping from every member of `K: ClosedSet` to a value `V`.
///
/// Guarantees every variant of `K` is present exactly once, enabling O(1)
/// panic-free lookups via [`TotalMap::get`] and `map[key]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TotalMap<K: ClosedSet, V> {
    values: Vec<V>,
    _key: PhantomData<fn() -> K>,
}

impl<K: ClosedSet, V: Value> Value for TotalMap<K, V> {}

impl<K: ClosedSet, V> TotalMap<K, V> {
    /// Construct a total map from an exact set of `(K, V)` pairs.
    ///
    /// Rejects duplicate keys immediately and missing keys after draining
    /// all `K::COUNT` slots.
    ///
    /// # Errors
    ///
    /// Returns [`TotalMapError::DuplicateKey`] or [`TotalMapError::MissingKey`].
    pub fn try_new<I>(entries: I) -> Result<Self, TotalMapError<K>>
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self::try_from_iter(&mut entries.into_iter())
    }

    fn try_from_iter(entries: &mut dyn Iterator<Item = (K, V)>) -> Result<Self, TotalMapError<K>> {
        let mut slots: Vec<Option<V>> = (0..K::COUNT).map(|_| None).collect();

        for (key, value) in entries {
            let idx = key.index();
            if slots[idx].is_some() {
                return Err(TotalMapError::DuplicateKey(key));
            }
            slots[idx] = Some(value);
        }

        let mut values = Vec::with_capacity(K::COUNT);
        for (&member, slot) in K::members().iter().zip(slots) {
            match slot {
                Some(value) => values.push(value),
                None => return Err(TotalMapError::MissingKey(member)),
            }
        }

        Ok(Self { values, _key: PhantomData })
    }

    /// Construct a total map by evaluating `f` once for every member of `K`.
    #[must_use]
    pub fn from_fn<F: FnMut(K) -> V>(mut f: F) -> Self {
        let mut values = Vec::with_capacity(K::COUNT);
        for &member in K::members() {
            values.push(f(member));
        }
        Self { values, _key: PhantomData }
    }

    /// O(1) panic-free shared lookup.
    #[inline]
    #[must_use]
    pub fn get(&self, key: K) -> &V {
        &self.values[key.index()]
    }

    /// Map every value in place while preserving totality.
    #[must_use]
    pub fn map<U, F: FnMut(V) -> U>(self, f: F) -> TotalMap<K, U> {
        TotalMap { values: self.values.into_iter().map(f).collect(), _key: PhantomData }
    }
}

impl<K: ClosedSet, V> Index<K> for TotalMap<K, V> {
    type Output = V;

    #[inline]
    fn index(&self, key: K) -> &Self::Output {
        self.get(key)
    }
}
