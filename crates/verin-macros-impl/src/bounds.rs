//! Proof-carrying bound primitives shared across macro parsers and emitters.

/// Inclusive range `[min, max]` guaranteed to satisfy `min <= max` by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OrderedRange<T> {
    min: T,
    max: T,
}

impl<T: PartialOrd> OrderedRange<T> {
    /// Construct an ordered inclusive range, returning `None` when `min > max`
    /// or the endpoints are incomparable.
    pub(crate) fn try_new(min: T, max: T) -> Option<Self> {
        (min <= max).then_some(Self { min, max })
    }
}

impl<T: Copy> OrderedRange<T> {
    /// Lower inclusive bound.
    pub(crate) const fn min(self) -> T {
        self.min
    }

    /// Upper inclusive bound.
    pub(crate) const fn max(self) -> T {
        self.max
    }
}

/// Pair of distinct values `(first, second)` guaranteed to satisfy `first != second`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DistinctPair<T> {
    first: T,
    second: T,
}

impl<T: PartialEq> DistinctPair<T> {
    /// Construct a distinct pair, returning `None` when `first == second`.
    pub(crate) fn try_new(first: T, second: T) -> Option<Self> {
        (first != second).then_some(Self { first, second })
    }
}

impl<T: Copy> DistinctPair<T> {
    /// First value.
    pub(crate) const fn first(self) -> T {
        self.first
    }

    /// Second value.
    pub(crate) const fn second(self) -> T {
        self.second
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod ordered_range {
        pub(super) mod try_new {
            use super::super::super::OrderedRange;

            #[test]
            fn accepts_ordered_bounds_and_rejects_inverted_ones() {
                assert_eq!(
                    OrderedRange::try_new(0_usize, 0),
                    Some(OrderedRange { min: 0, max: 0 })
                );
                assert_eq!(
                    OrderedRange::try_new(-5_i128, 10),
                    Some(OrderedRange { min: -5, max: 10 })
                );
                assert_eq!(OrderedRange::try_new(8_usize, 3), None);
            }
        }

        pub(super) mod min {
            use super::super::super::OrderedRange;

            #[test]
            fn returns_lower_bound() {
                let range = OrderedRange::try_new(3_usize, 9).unwrap();
                assert_eq!(range.min(), 3);
            }
        }

        pub(super) mod max {
            use super::super::super::OrderedRange;

            #[test]
            fn returns_upper_bound() {
                let range = OrderedRange::try_new(3_usize, 9).unwrap();
                assert_eq!(range.max(), 9);
            }
        }
    }

    mod distinct_pair {
        pub(super) mod try_new {
            use super::super::super::DistinctPair;

            #[test]
            fn accepts_distinct_values_and_rejects_equal_ones() {
                assert_eq!(
                    DistinctPair::try_new(40_usize, 64),
                    Some(DistinctPair { first: 40, second: 64 })
                );
                assert_eq!(
                    DistinctPair::try_new(64_usize, 40),
                    Some(DistinctPair { first: 64, second: 40 })
                );
                assert_eq!(DistinctPair::try_new(40_usize, 40), None);
            }
        }

        pub(super) mod first {
            use super::super::super::DistinctPair;

            #[test]
            fn returns_first_value() {
                let pair = DistinctPair::try_new(40_usize, 64).unwrap();
                assert_eq!(pair.first(), 40);
            }
        }

        pub(super) mod second {
            use super::super::super::DistinctPair;

            #[test]
            fn returns_second_value() {
                let pair = DistinctPair::try_new(40_usize, 64).unwrap();
                assert_eq!(pair.second(), 64);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod ordered_range {
        pub(super) mod try_new {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_iff_min_le_max(a in any::<i128>(), b in any::<i128>()) {
                    let built = OrderedRange::try_new(a, b);
                    prop_assert_eq!(built.is_some(), a <= b);
                    if let Some(range) = built {
                        prop_assert_eq!(range.min(), a);
                        prop_assert_eq!(range.max(), b);
                    }
                    // Ensure equal and inverted cases are hit every run.
                    prop_assert!(OrderedRange::try_new(0_usize, 0).is_some());
                    prop_assert!(OrderedRange::try_new(2_usize, 1).is_none());
                }
            }
        }

        pub(super) mod min {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_lower_bound_for_any_ordered_range(lo in 0_usize..10_000, span in 0_usize..10_000) {
                    let range = OrderedRange::try_new(lo, lo + span).unwrap();
                    prop_assert_eq!(range.min(), lo);
                }
            }
        }

        pub(super) mod max {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_upper_bound_for_any_ordered_range(lo in 0_usize..10_000, span in 0_usize..10_000) {
                    let range = OrderedRange::try_new(lo, lo + span).unwrap();
                    prop_assert_eq!(range.max(), lo + span);
                }
            }
        }
    }

    mod distinct_pair {
        pub(super) mod try_new {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_iff_values_are_distinct(a in 0_usize..10_000, b in 0_usize..10_000) {
                    let built = DistinctPair::try_new(a, b);
                    prop_assert_eq!(built.is_some(), a != b);
                    if let Some(pair) = built {
                        prop_assert_eq!(pair.first(), a);
                        prop_assert_eq!(pair.second(), b);
                    }
                    prop_assert!(DistinctPair::try_new(a, a).is_none());
                    prop_assert!(DistinctPair::try_new(a, a + 1).is_some());
                }
            }
        }

        pub(super) mod first {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_first_value_for_any_distinct_pair(a in 0_usize..10_000, delta in 1_usize..10_000) {
                    let pair = DistinctPair::try_new(a, a + delta).unwrap();
                    prop_assert_eq!(pair.first(), a);
                }
            }
        }

        pub(super) mod second {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_second_value_for_any_distinct_pair(a in 0_usize..10_000, delta in 1_usize..10_000) {
                    let pair = DistinctPair::try_new(a, a + delta).unwrap();
                    prop_assert_eq!(pair.second(), a + delta);
                }
            }
        }
    }
}
