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
use crate::kernel::sealed::{Sealed, SealedMapCarrier, SealedNonEmptyVec, SealedSeqCarrier};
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

/// Sealed carrier trait exposing the resolved element type of `Vec<T>` so
/// macro-generated schemas, samplers, and element methods work identically
/// across explicit, qualified, and type-aliased `Vec` spellings.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Vec<T>` carrier supported by `len(...)`, `distinct`, or `distinct_by(...)`",
    label = "`len(...)`, `distinct`, and `distinct_by(...)` require a `Vec<T>` carrier",
    note = "use `len_entries(...)` for `BTreeMap<K, V>`, or `chars(...)`/`bytes(...)` for `String`"
)]
pub trait SeqCarrier: SealedSeqCarrier {
    /// Resolved sequence element type.
    type Elem;
}

impl<T> SealedSeqCarrier for Vec<T> {}
impl<T> SeqCarrier for Vec<T> {
    type Elem = T;
}

/// Sealed carrier trait exposing the resolved key and value types of
/// `BTreeMap<K, V>` so macro-generated schemas and samplers work identically
/// across explicit, qualified, and type-aliased `BTreeMap` spellings.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `BTreeMap<K, V>` carrier supported by `len_entries(...)`",
    label = "`len_entries(...)` requires a `BTreeMap<K, V>` carrier",
    note = "use `len(...)` for `Vec<T>`, or `chars(...)`/`bytes(...)` for `String`"
)]
pub trait MapCarrier: SealedMapCarrier {
    /// Resolved map key type.
    type Key;
    /// Resolved map value type.
    type Value;
}

impl<K, V> SealedMapCarrier for BTreeMap<K, V> {}
impl<K, V> MapCarrier for BTreeMap<K, V> {
    type Key = K;
    type Value = V;
}

/// Sealed marker for `Vec<T>` predicates whose associated compile-time
/// [`NonEmptyVec::NonEmptyGate`] certifies at least one element (`len >= 1`).
///
/// For hand-written [`crate::composition::And`] conjunctions, place the
/// non-empty length predicate (`LenItems<MIN, MAX>` with `MIN >= 1`) on the
/// left so `NonEmptyVec` applies; `#[verin::domain]` handles both clause orders
/// automatically. Note that Rust evaluates the gate's [`Gate::VALID`] constant
/// when an operation such as [`crate::Refined::first`] or
/// [`crate::Refined::last`] is instantiated (monomorphized), not merely when
/// checking a generic trait bound. Reference [`Gate::VALID`] directly to force
/// the check:
///
/// ```
/// use verin_core::kernel::Gate;
/// use verin_core::primitive::{LenItems, NonEmptyVec};
///
/// const _: () = <<LenItems<1, 3> as NonEmptyVec>::NonEmptyGate as Gate>::VALID;
/// ```
///
/// A minimum of zero fails to compile:
///
/// ```compile_fail,E0080
/// use verin_core::kernel::Gate;
/// use verin_core::primitive::{LenItems, NonEmptyVec};
///
/// const _: () = <<LenItems<0, 3> as NonEmptyVec>::NonEmptyGate as Gate>::VALID;
/// ```
///
/// Downstream crates cannot forge non-emptiness proofs for a local predicate:
///
/// ```compile_fail,E0277
/// use verin_core::kernel::{AlwaysValidGate, Predicate};
/// use verin_core::primitive::NonEmptyVec;
///
/// struct EmptyOk;
/// impl Predicate<Vec<u8>> for EmptyOk {
///     type Error = ();
///     fn check(_: &Vec<u8>) -> Result<(), ()> {
///         Ok(())
///     }
/// }
///
/// impl NonEmptyVec for EmptyOk {
///     type NonEmptyGate = AlwaysValidGate;
/// }
/// ```
pub trait NonEmptyVec: SealedNonEmptyVec {
    /// Compile-time gate certifying non-emptiness.
    type NonEmptyGate: Gate;
}

/// Predicate requiring `MIN <= vec.len() <= MAX`.
pub struct LenItems<const MIN: usize, const MAX: usize>;

impl<const MIN: usize, const MAX: usize> SealedNonEmptyVec for LenItems<MIN, MAX> {}

impl<const MIN: usize, const MAX: usize> NonEmptyVec for LenItems<MIN, MAX> {
    type NonEmptyGate = NonEmptyGate<MIN>;
}

impl<L: NonEmptyVec, R> SealedNonEmptyVec for And<L, R> {}

impl<L: NonEmptyVec, R> NonEmptyVec for And<L, R> {
    type NonEmptyGate = L::NonEmptyGate;
}

impl<T, const MIN: usize, const MAX: usize> Predicate<Vec<T>> for LenItems<MIN, MAX> {
    type Error = LenError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    const __VERIN_PRESERVES_RAW_CARRIER: bool = true;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = value.len();
        if actual < MIN || actual > MAX {
            return Err(LenError { actual });
        }
        Ok(())
    }

    #[inline]
    fn __check_vec_len_before_push(
        _existing: &Vec<T>,
        existing_len: usize,
    ) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        if existing_len >= MAX {
            return Err(LenError { actual: existing_len.saturating_add(1) });
        }
        Ok(())
    }
}

/// Predicate requiring `MIN <= map.len() <= MAX` for a [`BTreeMap`].
pub struct LenEntries<const MIN: usize, const MAX: usize>;

impl<K: Ord, V, const MIN: usize, const MAX: usize> Predicate<BTreeMap<K, V>>
    for LenEntries<MIN, MAX>
{
    type Error = LenError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    const __VERIN_PRESERVES_RAW_CARRIER: bool = true;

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

    /// Verify appending the final element to an already-distinct prefix
    /// preserves uniqueness.
    ///
    /// Defaults to [`Self::check_distinct`]; generated key-projection checkers
    /// override this to compare only the new tail against the existing prefix
    /// without rebuilding a scratch `BTreeSet`.
    ///
    /// # Errors
    ///
    /// Returns [`DuplicateError`] pointing to the duplicate item index.
    #[inline]
    fn check_distinct_last(items: &[T]) -> Result<(), DuplicateError> {
        Self::check_distinct(items)
    }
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

/// Check that the last element in `items` does not collide with any earlier
/// element under `key_fn`, assuming `items[..items.len() - 1]` is already
/// distinct.
///
/// Performs zero heap allocations and runs in `O(n)` comparisons against the
/// newly appended element's key.
///
/// # Errors
///
/// Returns [`DuplicateError`] pointing to `items.len() - 1` when the last
/// element collides with an earlier element.
pub fn check_distinct_last_by<T, K: Ord + ?Sized, F>(
    items: &[T],
    key_fn: F,
) -> Result<(), DuplicateError>
where
    F: Fn(&T) -> &K,
{
    if let Some((tail, prefix)) = items.split_last() {
        let tail_key = key_fn(tail);
        if prefix.iter().any(|existing| key_fn(existing) == tail_key) {
            return Err(DuplicateError { index: prefix.len() });
        }
    }
    Ok(())
}

/// Predicate requiring all items in a `Vec<T>` to have distinct keys according
/// to `C: DistinctChecker<T>`.
pub struct DistinctBy<C>(PhantomData<fn() -> C>);

impl<T, C: DistinctChecker<T>> Predicate<Vec<T>> for DistinctBy<C> {
    type Error = DuplicateError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    const __VERIN_PRESERVES_RAW_CARRIER: bool = true;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        C::check_distinct(value.as_slice())
    }

    #[inline]
    fn __check_vec_len_before_push(
        existing: &Vec<T>,
        existing_len: usize,
    ) -> Result<(), Self::Error> {
        if existing_len == usize::MAX { Self::check(existing) } else { Ok(()) }
    }

    #[inline]
    fn __check_after_push(value: &Vec<T>) -> Result<(), Self::Error> {
        C::check_distinct_last(value.as_slice())
    }
}

/// Predicate requiring all items in a `Vec<T>` (`T: Ord`) to be distinct.
pub struct Distinct;

impl<T: Ord> Predicate<Vec<T>> for Distinct {
    type Error = DuplicateError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    const __VERIN_PRESERVES_RAW_CARRIER: bool = true;

    #[inline]
    fn check(value: &Vec<T>) -> Result<(), Self::Error> {
        check_distinct_by(value.as_slice(), |item| item)
    }

    #[inline]
    fn __check_vec_len_before_push(
        existing: &Vec<T>,
        existing_len: usize,
    ) -> Result<(), Self::Error> {
        if existing_len == usize::MAX { Self::check(existing) } else { Ok(()) }
    }

    #[inline]
    fn __check_after_push(value: &Vec<T>) -> Result<(), Self::Error> {
        check_distinct_last_by(value.as_slice(), |item| item)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::collections::BTreeMap;
    use alloc::format;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    fn first_key(pair: &(u8, u8)) -> &u8 {
        &pair.0
    }

    struct FirstKey;
    impl DistinctChecker<(u8, u8)> for FirstKey {
        fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
            check_distinct_by(items, first_key)
        }
    }

    mod check_distinct_by {
        use super::{DuplicateError, check_distinct_by, first_key};

        #[test]
        fn accepts_empty_and_unique_slices() {
            assert_eq!(check_distinct_by(&[], first_key), Ok(()));
            assert_eq!(check_distinct_by(&[(1, 10), (2, 10), (3, 20)], first_key), Ok(()));
        }

        #[test]
        fn rejects_first_duplicate_index() {
            assert_eq!(check_distinct_by(&[7, 7, 7, 7], |x| x), Err(DuplicateError { index: 1 }));
            assert_eq!(
                check_distinct_by(&[(1, 10), (2, 20), (1, 30), (2, 40)], first_key),
                Err(DuplicateError { index: 2 })
            );
        }
    }

    mod check_distinct_last_by {
        use super::{DuplicateError, check_distinct_last_by, first_key};

        #[test]
        fn checks_tail_against_prefix_only() {
            assert_eq!(check_distinct_last_by(&[], first_key), Ok(()));
            assert_eq!(check_distinct_last_by(&[(1, 10)], first_key), Ok(()));
            assert_eq!(check_distinct_last_by(&[(1, 10), (2, 10), (3, 20)], first_key), Ok(()));
            assert_eq!(
                check_distinct_last_by(&[(1, 10), (2, 20), (1, 30)], first_key),
                Err(DuplicateError { index: 2 })
            );
            assert_eq!(
                check_distinct_last_by(&[(1, 10), (2, 20), (2, 30)], first_key),
                Err(DuplicateError { index: 2 })
            );
        }

        #[test]
        fn rejects_tail_matching_key_after_larger_key() {
            assert_eq!(
                check_distinct_last_by(&[(2, 10), (1, 20), (1, 30)], first_key),
                Err(DuplicateError { index: 2 })
            );
        }

        #[test]
        fn rejects_tail_matching_key_before_smaller_key() {
            assert_eq!(
                check_distinct_last_by(&[(2, 10), (1, 20), (2, 30)], first_key),
                Err(DuplicateError { index: 2 })
            );
        }
    }

    mod distinct {
        mod predicate {
            mod check {
                mod vec {
                    use super::super::super::super::{
                        Distinct, DuplicateError, Predicate, Vec, vec,
                    };

                    #[test]
                    fn accepts_empty_and_unique_vectors() {
                        let empty: Vec<u8> = Vec::new();
                        assert_eq!(Distinct::check(&empty), Ok(()));
                        assert_eq!(Distinct::check(&vec![1_u8, 2, 3]), Ok(()));
                    }

                    #[test]
                    fn rejects_duplicate_element() {
                        struct FirstKey;
                        impl super::super::super::super::DistinctChecker<(u8, u8)> for FirstKey {
                            fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
                                super::super::super::super::check_distinct_by(items, |(k, _)| k)
                            }
                            fn check_distinct_last(
                                items: &[(u8, u8)],
                            ) -> Result<(), DuplicateError> {
                                super::super::super::super::check_distinct_last_by(
                                    items,
                                    |(k, _)| k,
                                )
                            }
                        }
                        assert_eq!(
                            Distinct::check(&vec![1_u8, 2, 1]),
                            Err(DuplicateError { index: 2 })
                        );
                        assert_eq!(
                            Distinct::__check_vec_len_before_push(&vec![1_u8, 2], 2),
                            Ok(())
                        );
                        assert_eq!(
                            Distinct::__check_vec_len_before_push(&vec![1_u8, 2, 1], usize::MAX),
                            Err(DuplicateError { index: 2 })
                        );
                        assert_eq!(
                            <super::super::super::super::DistinctBy<FirstKey> as Predicate<
                                Vec<(u8, u8)>,
                            >>::__check_vec_len_before_push(
                                &vec![(1, 0), (2, 0)], 2
                            ),
                            Ok(())
                        );
                        assert_eq!(
                            <super::super::super::super::DistinctBy<FirstKey> as Predicate<
                                Vec<(u8, u8)>,
                            >>::__check_vec_len_before_push(
                                &vec![(1, 0), (1, 1)], usize::MAX
                            ),
                            Err(DuplicateError { index: 1 })
                        );
                        assert_eq!(
                            <super::super::super::super::DistinctBy<FirstKey> as Predicate<
                                Vec<(u8, u8)>,
                            >>::__check_after_push(&vec![
                                (1, 0),
                                (2, 0)
                            ]),
                            Ok(())
                        );
                    }
                }
            }

            mod check_after_push {
                mod vec {
                    use super::super::super::super::{Distinct, DuplicateError, Predicate, vec};

                    #[test]
                    fn rejects_tail_matching_value_after_larger_value() {
                        assert_eq!(
                            Distinct::__check_after_push(&vec![2_u8, 1, 1]),
                            Err(DuplicateError { index: 2 })
                        );
                    }

                    #[test]
                    fn rejects_tail_matching_value_before_smaller_value() {
                        assert_eq!(
                            Distinct::__check_after_push(&vec![2_u8, 1, 2]),
                            Err(DuplicateError { index: 2 })
                        );
                    }
                }
            }
        }
    }

    mod distinct_by {
        mod predicate {
            mod check {
                mod vec {
                    use super::super::super::super::{
                        DistinctBy, DuplicateError, FirstKey, Predicate, Vec, vec,
                    };

                    #[test]
                    fn accepts_unique_projected_keys() {
                        let empty: Vec<(u8, u8)> = Vec::new();
                        assert_eq!(DistinctBy::<FirstKey>::check(&empty), Ok(()));
                        assert_eq!(DistinctBy::<FirstKey>::check(&vec![(1, 9), (2, 9)]), Ok(()));
                    }

                    #[test]
                    fn rejects_duplicate_projected_key() {
                        assert_eq!(
                            DistinctBy::<FirstKey>::check(&vec![(1, 9), (2, 8), (1, 7)]),
                            Err(DuplicateError { index: 2 })
                        );
                    }
                }
            }
        }
    }

    mod duplicate_error {
        mod display {
            mod fmt {
                use super::super::super::{DuplicateError, format};

                #[test]
                fn formats_duplicate_index() {
                    assert_eq!(
                        format!("{}", DuplicateError { index: 0 }),
                        "duplicate entry at index 0"
                    );
                    assert_eq!(
                        format!("{}", DuplicateError { index: 42 }),
                        "duplicate entry at index 42"
                    );
                }
            }
        }
    }

    mod len_entries {
        mod predicate {
            mod check {
                mod b_tree_map {
                    use super::super::super::super::{BTreeMap, LenEntries, LenError, Predicate};

                    #[test]
                    fn accepts_in_range_and_rejects_below_or_above() {
                        let mut map = BTreeMap::new();
                        assert_eq!(LenEntries::<2, 3>::check(&map), Err(LenError { actual: 0 }));
                        map.insert(1_u8, 10_u8);
                        assert_eq!(LenEntries::<2, 3>::check(&map), Err(LenError { actual: 1 }));
                        map.insert(2, 20);
                        assert_eq!(LenEntries::<2, 3>::check(&map), Ok(()));
                        map.insert(3, 30);
                        assert_eq!(LenEntries::<2, 3>::check(&map), Ok(()));
                        map.insert(4, 40);
                        assert_eq!(LenEntries::<2, 3>::check(&map), Err(LenError { actual: 4 }));
                    }
                }
            }
        }
    }

    mod len_error {
        mod display {
            mod fmt {
                use super::super::super::{LenError, format};

                #[test]
                fn formats_actual_length() {
                    assert_eq!(
                        format!("{}", LenError { actual: 0 }),
                        "collection length 0 is out of allowed range"
                    );
                    assert_eq!(
                        format!("{}", LenError { actual: 17 }),
                        "collection length 17 is out of allowed range"
                    );
                }
            }
        }
    }

    mod len_items {
        mod predicate {
            mod check {
                mod vec {
                    use super::super::super::super::{LenError, LenItems, Predicate, vec};

                    #[test]
                    fn accepts_in_range_and_rejects_below_or_above() {
                        assert_eq!(
                            LenItems::<2, 3>::check(&vec![1_u8]),
                            Err(LenError { actual: 1 })
                        );
                        assert_eq!(LenItems::<2, 3>::check(&vec![1_u8, 2]), Ok(()));
                        assert_eq!(LenItems::<2, 3>::check(&vec![1_u8, 2, 3]), Ok(()));
                        assert_eq!(
                            LenItems::<2, 3>::check(&vec![1_u8, 2, 3, 4]),
                            Err(LenError { actual: 4 })
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::collections::{BTreeMap, BTreeSet};
    use alloc::format;
    use alloc::vec::Vec;

    use proptest::arbitrary::any;
    use proptest::sample::Index;
    use proptest::strategy::{Just, Strategy};

    use super::*;

    fn first_key(pair: &(u8, u8)) -> &u8 {
        &pair.0
    }

    /// Two to seven distinct keys in shuffled draw order plus one tail drawn from
    /// either the prefix or the next unused key, with zero rejections.
    fn draw_order_prefix_and_tail() -> impl Strategy<Value = (Vec<u8>, u8)> {
        (Just((0_u8..16).collect::<Vec<u8>>()).prop_shuffle(), 2_usize..8, any::<Index>())
            .prop_map(|(keys, len, tail)| (keys[..len].to_vec(), keys[tail.index(len + 1)]))
    }

    struct FirstKey;
    impl DistinctChecker<(u8, u8)> for FirstKey {
        fn check_distinct(items: &[(u8, u8)]) -> Result<(), DuplicateError> {
            check_distinct_by(items, first_key)
        }
    }

    mod check_distinct_by {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::{BTreeSet, DuplicateError, Vec, check_distinct_by, first_key};

        #[test]
        fn reports_the_first_repeated_value_even_with_later_duplicates() {
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(
                &(proptest::collection::vec(any::<u8>(), 0..=4), any::<u8>()),
                |(mut items, key)| {
                    let original = items.len();
                    // Four copies distinguish forward and reverse scans even on an empty prefix.
                    items.extend([key, key, key, key]);
                    for values in
                        [&items[..original], core::slice::from_ref(&key), items.as_slice()]
                    {
                        let expected = (1..values.len())
                            .find(|&i| values[..i].contains(&values[i]))
                            .map_or(Ok(()), |index| Err(DuplicateError { index }));
                        prop_assert_eq!(check_distinct_by(values, |value| value), expected);
                    }
                    Ok(())
                },
            )
            .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_first_repeated_key_oracle(
                items in proptest::collection::vec((0_u8..8, any::<u8>()), 0..12),
            ) {
                let mut seen = BTreeSet::new();
                let expected = items
                    .iter()
                    .enumerate()
                    .find_map(|(i, p)| (!seen.insert(p.0)).then_some(DuplicateError { index: i }))
                    .map_or(Ok(()), Err);
                prop_assert_eq!(check_distinct_by(&items, first_key), expected);

                // Deterministically exercise empty, unique, and duplicate paths:
                prop_assert_eq!(check_distinct_by(&[], first_key), Ok(()));
                let unique: Vec<(u8, u8)> = (0_u8..4).map(|k| (k, k)).collect();
                prop_assert_eq!(check_distinct_by(&unique, first_key), Ok(()));
                let mut dup = unique;
                dup.push((0, 99));
                prop_assert_eq!(
                    check_distinct_by(&dup, first_key),
                    Err(DuplicateError { index: 4 })
                );
            }
        }
    }

    mod check_distinct_last_by {
        use proptest::prelude::*;

        use super::{
            BTreeSet, DuplicateError, Vec, check_distinct_last_by, draw_order_prefix_and_tail,
            first_key,
        };

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                max_local_rejects: 0,
                max_global_rejects: 0,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_tail_membership_against_prefix(
                (prefix_keys, tail_key) in draw_order_prefix_and_tail(),
                tail_val in any::<u8>(),
            ) {
                let members: BTreeSet<u8> = prefix_keys.iter().copied().collect();
                let expected = members
                    .contains(&tail_key)
                    .then_some(DuplicateError { index: prefix_keys.len() })
                    .map_or(Ok(()), Err);
                let mut items: Vec<(u8, u8)> = prefix_keys.iter().map(|&k| (k, 0)).collect();
                items.push((tail_key, tail_val));

                let result = check_distinct_last_by(&items, first_key);

                prop_assert_eq!(result, expected);
                prop_assert_eq!(check_distinct_last_by(&[], first_key), Ok(()));
                prop_assert_eq!(check_distinct_last_by(&[(tail_key, tail_val)], first_key), Ok(()));
            }
        }
    }

    mod distinct {
        mod predicate {
            mod check {
                mod vec {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        BTreeSet, Distinct, DuplicateError, Predicate, Vec,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_duplicate_detection(
                            values in proptest::collection::vec(0_u8..8, 0..12),
                        ) {
                            let mut seen = BTreeSet::new();
                            let expected = values
                                .iter()
                                .enumerate()
                                .find_map(|(i, v)| {
                                    (!seen.insert(*v)).then_some(DuplicateError { index: i })
                                })
                                .map_or(Ok(()), Err);
                            prop_assert_eq!(Distinct::check(&values), expected);

                            let distinct: Vec<u8> = (0_u8..4).collect();
                            prop_assert_eq!(Distinct::check(&distinct), Ok(()));
                            let mut with_dup = distinct;
                            with_dup.push(1);
                            prop_assert_eq!(
                                Distinct::check(&with_dup),
                                Err(DuplicateError { index: 4 })
                            );
                        }
                    }
                }
            }

            mod check_after_push {
                mod vec {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        BTreeSet, Distinct, DuplicateError, Predicate, draw_order_prefix_and_tail,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_tail_membership_against_prefix(
                            (prefix, tail) in draw_order_prefix_and_tail(),
                        ) {
                            let members: BTreeSet<u8> = prefix.iter().copied().collect();
                            let expected = members
                                .contains(&tail)
                                .then_some(DuplicateError { index: prefix.len() })
                                .map_or(Ok(()), Err);
                            let mut values = prefix;
                            values.push(tail);

                            let result = Distinct::__check_after_push(&values);

                            prop_assert_eq!(result, expected);
                        }
                    }
                }
            }
        }
    }

    mod distinct_by {
        mod predicate {
            mod check {
                mod vec {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        BTreeSet, DistinctBy, DuplicateError, FirstKey, Predicate, Vec,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn delegates_to_checker(
                            pairs in proptest::collection::vec((0_u8..8, any::<u8>()), 0..12),
                        ) {
                            let mut seen = BTreeSet::new();
                            let expected = pairs
                                .iter()
                                .enumerate()
                                .find_map(|(i, p)| {
                                    (!seen.insert(p.0)).then_some(DuplicateError { index: i })
                                })
                                .map_or(Ok(()), Err);
                            prop_assert_eq!(DistinctBy::<FirstKey>::check(&pairs), expected);

                            let unique: Vec<(u8, u8)> = (0_u8..3).map(|k| (k, 0)).collect();
                            prop_assert_eq!(DistinctBy::<FirstKey>::check(&unique), Ok(()));
                            let mut dup = unique;
                            dup.push((2, 1));
                            prop_assert_eq!(
                                DistinctBy::<FirstKey>::check(&dup),
                                Err(DuplicateError { index: 3 })
                            );
                        }
                    }
                }
            }
        }
    }

    mod duplicate_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{DuplicateError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn includes_index_in_message(index in any::<usize>()) {
                        let err = DuplicateError { index };
                        prop_assert_eq!(format!("{err}"), format!("duplicate entry at index {index}"));
                    }
                }
            }
        }
    }

    mod len_entries {
        mod predicate {
            mod check {
                mod b_tree_map {
                    use proptest::prelude::*;

                    use super::super::super::super::{BTreeMap, LenEntries, LenError, Predicate};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_inclusive_entry_bounds(
                            map in crate::boundary::testing::bounded_map_strategy::<u8, u8>(0, 7),
                            base in 0_u8..200,
                        ) {
                            let expected = if (2..=4).contains(&map.len()) {
                                Ok(())
                            } else {
                                Err(LenError { actual: map.len() })
                            };
                            prop_assert_eq!(LenEntries::<2, 4>::check(&map), expected);

                            // Deterministically cover below, within, and above:
                            let mut m = BTreeMap::new();
                            m.insert(base, 0_u8);
                            prop_assert_eq!(
                                LenEntries::<2, 4>::check(&m),
                                Err(LenError { actual: 1 })
                            );
                            m.insert(base.wrapping_add(1), 1);
                            prop_assert_eq!(LenEntries::<2, 4>::check(&m), Ok(()));
                            m.insert(base.wrapping_add(2), 2);
                            m.insert(base.wrapping_add(3), 3);
                            prop_assert_eq!(LenEntries::<2, 4>::check(&m), Ok(()));
                            m.insert(base.wrapping_add(4), 4);
                            prop_assert_eq!(
                                LenEntries::<2, 4>::check(&m),
                                Err(LenError { actual: 5 })
                            );
                        }
                    }
                }
            }
        }
    }

    mod len_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{LenError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn includes_actual_length_in_message(actual in any::<usize>()) {
                        let err = LenError { actual };
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("collection length {actual} is out of allowed range")
                        );
                    }
                }
            }
        }
    }

    mod len_items {
        mod predicate {
            mod check {
                mod vec {
                    use proptest::prelude::*;

                    use super::super::super::super::{LenError, LenItems, Predicate, Vec};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn enforces_inclusive_item_bounds(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 7),
                            elem in any::<u8>(),
                        ) {
                            let expected = if (2..=4).contains(&items.len()) {
                                Ok(())
                            } else {
                                Err(LenError { actual: items.len() })
                            };
                            prop_assert_eq!(LenItems::<2, 4>::check(&items), expected);

                            let below: Vec<u8> = [elem].into_iter().collect();
                            let at_min: Vec<u8> = [elem, elem].into_iter().collect();
                            let at_max: Vec<u8> = [elem; 4].into_iter().collect();
                            let above: Vec<u8> = [elem; 5].into_iter().collect();
                            prop_assert_eq!(
                                LenItems::<2, 4>::check(&below),
                                Err(LenError { actual: 1 })
                            );
                            prop_assert_eq!(LenItems::<2, 4>::check(&at_min), Ok(()));
                            prop_assert_eq!(LenItems::<2, 4>::check(&at_max), Ok(()));
                            prop_assert_eq!(
                                LenItems::<2, 4>::check(&above),
                                Err(LenError { actual: 5 })
                            );
                        }
                    }
                }
            }
        }
    }
}
