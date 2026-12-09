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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Axis {
        X,
        Y,
        Z,
    }

    impl Value for Axis {}

    impl ClosedSet for Axis {
        const COUNT: usize = 3;

        fn index(self) -> usize {
            match self {
                Self::X => 0,
                Self::Y => 1,
                Self::Z => 2,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::X => "x",
                Self::Y => "y",
                Self::Z => "z",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::X, Self::Y, Self::Z]
        }
    }

    mod total_map {
        mod from_fn {
            use super::super::{Axis, ClosedSet, TotalMap};

            #[test]
            fn populates_every_member_in_declaration_order() {
                let map = TotalMap::from_fn(|axis: Axis| (axis.index() * 10, axis.as_str()));
                assert_eq!(*map.get(Axis::X), (0, "x"));
                assert_eq!(*map.get(Axis::Y), (10, "y"));
                assert_eq!(*map.get(Axis::Z), (20, "z"));
            }
        }

        mod get {
            use super::super::{Axis, TotalMap};

            #[test]
            fn returns_value_associated_with_each_key() {
                let map = TotalMap::try_new([(Axis::Z, 3), (Axis::X, 1), (Axis::Y, 2)]).unwrap();
                assert_eq!(*map.get(Axis::X), 1);
                assert_eq!(*map.get(Axis::Y), 2);
                assert_eq!(*map.get(Axis::Z), 3);
            }
        }

        mod index {
            mod k {
                use super::super::super::{Axis, TotalMap};

                #[test]
                fn indexes_every_closed_set_member() {
                    let map =
                        TotalMap::try_new([(Axis::Y, 20), (Axis::Z, 30), (Axis::X, 10)]).unwrap();
                    assert_eq!(map[Axis::X], 10);
                    assert_eq!(map[Axis::Y], 20);
                    assert_eq!(map[Axis::Z], 30);
                }
            }
        }

        mod map {
            use super::super::{Axis, TotalMap};

            #[test]
            fn transforms_every_entry_preserving_keys() {
                let map = TotalMap::try_new([(Axis::X, 2), (Axis::Y, 3), (Axis::Z, 4)]).unwrap();
                let mapped = map.map(|v| v * v);
                assert_eq!(mapped[Axis::X], 4);
                assert_eq!(mapped[Axis::Y], 9);
                assert_eq!(mapped[Axis::Z], 16);
            }
        }

        mod try_new {
            use super::super::{Axis, TotalMap, TotalMapError};

            #[test]
            fn accepts_exact_bijection_and_rejects_duplicate_or_missing() {
                let ok = TotalMap::try_new([(Axis::Z, 3), (Axis::X, 1), (Axis::Y, 2)]).unwrap();
                assert_eq!(ok[Axis::X], 1);
                assert_eq!(ok[Axis::Y], 2);
                assert_eq!(ok[Axis::Z], 3);

                assert_eq!(
                    TotalMap::try_new([(Axis::X, 1), (Axis::X, 2), (Axis::Y, 3)]),
                    Err(TotalMapError::DuplicateKey(Axis::X))
                );
                assert_eq!(
                    TotalMap::try_new([(Axis::X, 1), (Axis::Z, 3)]),
                    Err(TotalMapError::MissingKey(Axis::Y))
                );
                assert_eq!(
                    TotalMap::<Axis, i32>::try_new([]),
                    Err(TotalMapError::MissingKey(Axis::X))
                );
            }
        }
    }

    mod total_map_error {
        mod display {
            mod fmt {
                use super::super::super::{Axis, TotalMapError, format};

                #[test]
                fn formats_duplicate_and_missing_variants() {
                    assert_eq!(
                        format!("{}", TotalMapError::DuplicateKey(Axis::Y)),
                        "duplicate closed-set key Y"
                    );
                    assert_eq!(
                        format!("{}", TotalMapError::MissingKey(Axis::Z)),
                        "missing closed-set key Z"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Axis {
        X,
        Y,
        Z,
    }

    impl Value for Axis {}

    impl ClosedSet for Axis {
        const COUNT: usize = 3;

        fn index(self) -> usize {
            match self {
                Self::X => 0,
                Self::Y => 1,
                Self::Z => 2,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::X => "x",
                Self::Y => "y",
                Self::Z => "z",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::X, Self::Y, Self::Z]
        }
    }

    mod total_map {
        mod from_fn {
            use proptest::prelude::*;

            use super::super::{Axis, ClosedSet, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn evaluates_function_for_each_member(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
                    let map = TotalMap::from_fn(|axis: Axis| match axis {
                        Axis::X => (x, axis.as_str()),
                        Axis::Y => (y, axis.as_str()),
                        Axis::Z => (z, axis.as_str()),
                    });
                    prop_assert_eq!(*map.get(Axis::X), (x, "x"));
                    prop_assert_eq!(*map.get(Axis::Y), (y, "y"));
                    prop_assert_eq!(*map.get(Axis::Z), (z, "z"));
                }
            }
        }

        mod get {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn retrieves_exact_value_per_key(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
                    let map = TotalMap::try_new([(Axis::Z, z), (Axis::X, x), (Axis::Y, y)]).unwrap();
                    prop_assert_eq!(*map.get(Axis::X), x);
                    prop_assert_eq!(*map.get(Axis::Y), y);
                    prop_assert_eq!(*map.get(Axis::Z), z);
                }
            }
        }

        mod index {
            mod k {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMap};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_get_for_all_keys(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
                        let map = TotalMap::try_new([(Axis::X, x), (Axis::Y, y), (Axis::Z, z)]).unwrap();
                        prop_assert_eq!(map[Axis::X], *map.get(Axis::X));
                        prop_assert_eq!(map[Axis::Y], *map.get(Axis::Y));
                        prop_assert_eq!(map[Axis::Z], *map.get(Axis::Z));
                    }
                }
            }
        }

        mod map {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn commutes_with_lookup(
                    x in any::<i32>(),
                    y in any::<i32>(),
                    z in any::<i32>(),
                    delta in any::<i32>(),
                ) {
                    let map = TotalMap::try_new([(Axis::X, x), (Axis::Y, y), (Axis::Z, z)]).unwrap();
                    let shifted = map.map(|v| v.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::X], x.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::Y], y.wrapping_add(delta));
                    prop_assert_eq!(shifted[Axis::Z], z.wrapping_add(delta));
                }
            }
        }

        mod try_new {
            use proptest::prelude::*;

            use super::super::{Axis, TotalMap, TotalMapError};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn validates_completeness_and_uniqueness(
                    x in any::<i32>(),
                    y in any::<i32>(),
                    z in any::<i32>(),
                ) {
                    let ok = TotalMap::try_new([(Axis::Y, y), (Axis::Z, z), (Axis::X, x)]).unwrap();
                    prop_assert_eq!(ok[Axis::X], x);
                    prop_assert_eq!(ok[Axis::Y], y);
                    prop_assert_eq!(ok[Axis::Z], z);

                    prop_assert_eq!(
                        TotalMap::try_new([(Axis::Y, y), (Axis::Y, x)]),
                        Err(TotalMapError::DuplicateKey(Axis::Y))
                    );
                    prop_assert_eq!(
                        TotalMap::try_new([(Axis::X, x), (Axis::Z, z)]),
                        Err(TotalMapError::MissingKey(Axis::Y))
                    );
                    prop_assert_eq!(
                        TotalMap::<Axis, i32>::try_new([]),
                        Err(TotalMapError::MissingKey(Axis::X))
                    );
                }
            }
        }
    }

    mod total_map_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Axis, TotalMapError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_error_variants(key_idx in 0_usize..3) {
                        let key = [Axis::X, Axis::Y, Axis::Z][key_idx];
                        let dup = TotalMapError::DuplicateKey(key);
                        let miss = TotalMapError::MissingKey(key);
                        prop_assert_eq!(format!("{dup}"), format!("duplicate closed-set key {key:?}"));
                        prop_assert_eq!(format!("{miss}"), format!("missing closed-set key {key:?}"));
                    }
                }
            }
        }
    }
}
