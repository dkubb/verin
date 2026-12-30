//! Finite index predicate [`IndexBelow<N>`] admitting `0..N` with panic-free
//! fixed-array indexing.

use core::error::Error;
use core::fmt::{self, Display, Formatter};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Refined, force_gate};

/// Atomic error returned when an index is `>= N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexOutOfRange {
    /// Rejected index value.
    pub value: usize,
}

impl Display for IndexOutOfRange {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "index {} is out of range", self.value)
    }
}

impl Error for IndexOutOfRange {}

/// Compile-time gate rejecting `IndexBelow<0>`.
pub struct IndexGate<const N: usize>;

impl<const N: usize> Sealed for IndexGate<N> {}

impl<const N: usize> Gate for IndexGate<N> {
    const VALID: () = {
        assert!(N > 0, "IndexBelow<N>: N must be > 0");
    };
}

/// Finite index predicate admitting `0..N` (`N > 0`).
pub struct IndexBelow<const N: usize>;

impl<const N: usize> Predicate<usize> for IndexBelow<N> {
    type Error = IndexOutOfRange;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &usize) -> Result<(), Self::Error> {
        force_gate::<IndexGate<N>>();
        if *value < N { Ok(()) } else { Err(IndexOutOfRange { value: *value }) }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<const N: usize> Refined<usize, IndexBelow<N>> {
    /// Panic-free shared indexing into a fixed-size `[T; N]` array.
    #[inline]
    #[must_use]
    pub const fn get_from<'a, T>(&self, array: &'a [T; N]) -> &'a T {
        &array[*self.as_inner()]
    }

    /// Panic-free mutable indexing into a fixed-size `[T; N]` array.
    #[inline]
    #[must_use]
    pub const fn get_mut_from<'a, T>(&self, array: &'a mut [T; N]) -> &'a mut T {
        &mut array[*self.as_inner()]
    }

    /// Panic-free in-place element update in a fixed-size `[T; N]` array.
    #[inline]
    pub fn set_in<T>(&self, array: &mut [T; N], value: T) {
        array[*self.as_inner()] = value;
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    impl<const N: usize> Refined<usize, IndexBelow<N>> {
        /// Verified panic-free shared indexing into a fixed-size `[T; N]` array.
        #[inline]
        #[must_use]
        pub const fn get_from<'a, T>(&self, array: &'a [T; N]) -> (out: &'a T)
            requires
                (self.spec_inner() as int) < (N as int),
            ensures
                *out == array[self.spec_inner() as int],
        {
            let idx = *self.as_inner();
            &array[idx]
        }

        /// Verified panic-free in-place element update in a fixed-size `[T; N]` array.
        #[inline]
        pub fn set_in<T>(&self, array: &mut [T; N], value: T)
            requires
                (self.spec_inner() as int) < (N as int),
            ensures
                final(array)@ == old(array)@.update(self.spec_inner() as int, value),
        {
            let idx = *self.as_inner();
            array[idx] = value;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;

    use super::*;

    mod index_below {
        mod predicate {
            mod check {
                mod usize {
                    use super::super::super::super::{IndexBelow, IndexOutOfRange, Predicate};

                    #[test]
                    fn accepts_strictly_below_bound_and_rejects_at_or_above() {
                        assert_eq!(IndexBelow::<4>::check(&0), Ok(()));
                        assert_eq!(IndexBelow::<4>::check(&3), Ok(()));
                        assert_eq!(IndexBelow::<4>::check(&4), Err(IndexOutOfRange { value: 4 }));
                        assert_eq!(
                            IndexBelow::<4>::check(&usize::MAX),
                            Err(IndexOutOfRange { value: usize::MAX })
                        );
                    }
                }
            }
        }
    }

    mod index_out_of_range {
        mod display {
            mod fmt {
                use super::super::super::{IndexOutOfRange, format};

                #[test]
                fn formats_rejected_index() {
                    assert_eq!(
                        format!("{}", IndexOutOfRange { value: 0 }),
                        "index 0 is out of range"
                    );
                    assert_eq!(
                        format!("{}", IndexOutOfRange { value: 99 }),
                        "index 99 is out of range"
                    );
                }
            }
        }
    }

    mod refined {
        mod usize {
            mod index_below {
                mod get_from {
                    use super::super::super::super::{IndexBelow, Refined};

                    #[test]
                    fn reads_element_at_verified_index() {
                        let table = [10, 20, 30, 40];
                        for (i, &expected) in table.iter().enumerate() {
                            let idx = Refined::<usize, IndexBelow<4>>::try_new(i).unwrap();
                            assert_eq!(*idx.get_from(&table), expected);
                        }
                    }
                }

                mod get_mut_from {
                    use super::super::super::super::{IndexBelow, Refined};

                    #[test]
                    fn mutates_element_at_verified_index() {
                        let mut table = [10, 20, 30, 40];
                        let idx = Refined::<usize, IndexBelow<4>>::try_new(2).unwrap();
                        *idx.get_mut_from(&mut table) = 99;
                        assert_eq!(table, [10, 20, 99, 40]);
                    }
                }

                mod set_in {
                    use super::super::super::super::{IndexBelow, Refined};

                    #[test]
                    fn updates_element_at_verified_index() {
                        let mut table = [10, 20, 30, 40];
                        let idx = Refined::<usize, IndexBelow<4>>::try_new(1).unwrap();
                        idx.set_in(&mut table, 77);
                        assert_eq!(table, [10, 77, 30, 40]);
                    }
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

    mod index_below {
        mod predicate {
            mod check {
                mod usize {
                    use proptest::prelude::*;

                    use super::super::super::super::{IndexBelow, IndexOutOfRange, Predicate};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_below_and_rejects_at_or_above(
                            valid in 0_usize..8,
                            invalid in 8_usize..1000,
                        ) {
                            prop_assert_eq!(IndexBelow::<8>::check(&7), Ok(()));
                            prop_assert_eq!(
                                IndexBelow::<8>::check(&8),
                                Err(IndexOutOfRange { value: 8 })
                            );
                            prop_assert_eq!(IndexBelow::<8>::check(&valid), Ok(()));
                            prop_assert_eq!(
                                IndexBelow::<8>::check(&invalid),
                                Err(IndexOutOfRange { value: invalid })
                            );
                        }
                    }
                }
            }
        }
    }

    mod index_out_of_range {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{IndexOutOfRange, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn includes_index_value(value in any::<usize>()) {
                        let err = IndexOutOfRange { value };
                        prop_assert_eq!(format!("{err}"), format!("index {value} is out of range"));
                    }
                }
            }
        }
    }

    mod refined {
        mod usize {
            mod index_below {
                mod get_from {
                    use proptest::prelude::*;

                    use super::super::super::super::{IndexBelow, Refined};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn agrees_with_direct_array_indexing(
                            array in any::<[i32; 8]>(),
                            idx in any::<Refined<usize, IndexBelow<8>>>(),
                        ) {
                            prop_assert_eq!(*idx.get_from(&array), array[*idx.as_inner()]);
                        }
                    }
                }

                mod get_mut_from {
                    use proptest::prelude::*;

                    use super::super::super::super::{IndexBelow, Refined};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn updates_only_target_slot(
                            mut array in any::<[i32; 8]>(),
                            idx in any::<Refined<usize, IndexBelow<8>>>(),
                            replacement in any::<i32>(),
                        ) {
                            let original = array;
                            let raw = *idx.as_inner();
                            *idx.get_mut_from(&mut array) = replacement;
                            prop_assert_eq!(array[raw], replacement);
                            for i in 0..8 {
                                if i != raw {
                                    prop_assert_eq!(array[i], original[i]);
                                }
                            }
                        }
                    }
                }

                mod set_in {
                    use proptest::prelude::*;

                    use super::super::super::super::{IndexBelow, Refined};

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn updates_only_target_slot(
                            mut array in any::<[i32; 8]>(),
                            idx in any::<Refined<usize, IndexBelow<8>>>(),
                            replacement in any::<i32>(),
                        ) {
                            let original = array;
                            let raw = *idx.as_inner();
                            idx.set_in(&mut array, replacement);
                            prop_assert_eq!(array[raw], replacement);
                            for i in 0..8 {
                                if i != raw {
                                    prop_assert_eq!(array[i], original[i]);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
