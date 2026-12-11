//! Verified `core::time::Duration` range predicates (`DurationInRange`,
//! `DurationAtLeast`, `DurationAtMost`) with compile-time nanosecond gates.

use core::time::Duration;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};
use crate::primitive::{AboveMax, BelowMin, RangeError};

/// Maximum representable `Duration` expressed in nanoseconds (`u64::MAX * 1e9 + 999_999_999`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub const DURATION_MAX_NANOS: u128 = (u64::MAX as u128) * 1_000_000_000 + 999_999_999;

/// Compile-time gate validating `MIN_NANOS <= MAX_NANOS <= DURATION_MAX_NANOS`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct DurationRangeGate<const MIN_NANOS: u128, const MAX_NANOS: u128>;

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> Sealed
    for DurationRangeGate<MIN_NANOS, MAX_NANOS>
{
}

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> Gate
    for DurationRangeGate<MIN_NANOS, MAX_NANOS>
{
    const VALID: () = {
        assert!(MIN_NANOS <= MAX_NANOS, "DurationInRange: MIN_NANOS must be <= MAX_NANOS");
        assert!(
            MAX_NANOS <= DURATION_MAX_NANOS,
            "DurationInRange: MAX_NANOS exceeds Duration::MAX"
        );
    };
}

/// Compile-time gate validating `BOUND_NANOS <= DURATION_MAX_NANOS`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct DurationBoundGate<const BOUND_NANOS: u128>;

impl<const BOUND_NANOS: u128> Sealed for DurationBoundGate<BOUND_NANOS> {}

impl<const BOUND_NANOS: u128> Gate for DurationBoundGate<BOUND_NANOS> {
    const VALID: () = {
        assert!(BOUND_NANOS <= DURATION_MAX_NANOS, "Duration bound exceeds Duration::MAX");
    };
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DurationRangeCheck {
    Ok,
    BelowMin,
    AboveMax,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
const fn check_duration_in_range_nanos<const MIN_NANOS: u128, const MAX_NANOS: u128>(
    nanos: u128,
) -> DurationRangeCheck {
    force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
    if nanos < MIN_NANOS {
        DurationRangeCheck::BelowMin
    } else if nanos > MAX_NANOS {
        DurationRangeCheck::AboveMax
    } else {
        DurationRangeCheck::Ok
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
const fn check_duration_at_least_nanos<const MIN_NANOS: u128>(nanos: u128) -> bool {
    force_gate::<DurationBoundGate<MIN_NANOS>>();
    nanos >= MIN_NANOS
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[inline]
const fn check_duration_at_most_nanos<const MAX_NANOS: u128>(nanos: u128) -> bool {
    force_gate::<DurationBoundGate<MAX_NANOS>>();
    nanos <= MAX_NANOS
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
mod verus_duration {
    use vstd::prelude::*;

    use crate::kernel::force_gate;

    verus! {
        /// Maximum representable `Duration` expressed in nanoseconds (`u64::MAX * 1e9 + 999_999_999`).
        pub const DURATION_MAX_NANOS: u128 = (u64::MAX as u128) * 1_000_000_000u128 + 999_999_999u128;

        /// Compile-time gate validating `MIN_NANOS <= MAX_NANOS <= DURATION_MAX_NANOS`.
        pub struct DurationRangeGate<const MIN_NANOS: u128, const MAX_NANOS: u128>;

        /// Compile-time gate validating `BOUND_NANOS <= DURATION_MAX_NANOS`.
        pub struct DurationBoundGate<const BOUND_NANOS: u128>;

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum DurationRangeCheck {
            Ok,
            BelowMin,
            AboveMax,
        }

        /// Mathematical specification of `Duration::as_nanos` for `(secs, subsec_nanos)`.
        pub open spec fn spec_duration_nanos(secs: u64, subsec_nanos: u32) -> int {
            (secs as int) * 1_000_000_000 + (subsec_nanos as int)
        }

        /// Proof that every valid `Duration` `(secs, subsec_nanos < 1_000_000_000)`
        /// fits within `0..=DURATION_MAX_NANOS`, with exact maximum at
        /// `(u64::MAX, 999_999_999)`.
        pub proof fn lemma_duration_max_nanos_sound(secs: u64, subsec_nanos: u32)
            requires
                subsec_nanos < 1_000_000_000u32,
            ensures
                0 <= spec_duration_nanos(secs, subsec_nanos),
                spec_duration_nanos(secs, subsec_nanos) <= (DURATION_MAX_NANOS as int),
                spec_duration_nanos(u64::MAX, 999_999_999u32) == (DURATION_MAX_NANOS as int),
        {
        }

        /// Pure Verus-verified `u128` nanosecond range classifier.
        #[inline]
        pub(super) const fn check_duration_in_range_nanos<
            const MIN_NANOS: u128,
            const MAX_NANOS: u128,
        >(
            nanos: u128,
        ) -> (out: DurationRangeCheck)
            requires
                MIN_NANOS <= MAX_NANOS,
            ensures
                (out == DurationRangeCheck::Ok) <==> (MIN_NANOS <= nanos && nanos <= MAX_NANOS),
                (out == DurationRangeCheck::BelowMin) <==> (nanos < MIN_NANOS),
                (out == DurationRangeCheck::AboveMax) <==> (nanos > MAX_NANOS),
        {
            force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
            if nanos < MIN_NANOS {
                DurationRangeCheck::BelowMin
            } else if nanos > MAX_NANOS {
                DurationRangeCheck::AboveMax
            } else {
                DurationRangeCheck::Ok
            }
        }

        /// Pure Verus-verified `u128` lower-bound nanosecond predicate.
        #[inline]
        pub(super) const fn check_duration_at_least_nanos<const MIN_NANOS: u128>(
            nanos: u128,
        ) -> (out: bool)
            ensures
                out <==> (nanos >= MIN_NANOS),
        {
            force_gate::<DurationBoundGate<MIN_NANOS>>();
            nanos >= MIN_NANOS
        }

        /// Pure Verus-verified `u128` upper-bound nanosecond predicate.
        #[inline]
        pub(super) const fn check_duration_at_most_nanos<const MAX_NANOS: u128>(
            nanos: u128,
        ) -> (out: bool)
            ensures
                out <==> (nanos <= MAX_NANOS),
        {
            force_gate::<DurationBoundGate<MAX_NANOS>>();
            nanos <= MAX_NANOS
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use verus_duration::{
    DURATION_MAX_NANOS, DurationBoundGate, DurationRangeGate, lemma_duration_max_nanos_sound,
    spec_duration_nanos,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use verus_duration::{
    DurationRangeCheck, check_duration_at_least_nanos, check_duration_at_most_nanos,
    check_duration_in_range_nanos,
};

/// Inclusive duration range predicate `MIN_NANOS..=MAX_NANOS`.
pub struct DurationInRange<const MIN_NANOS: u128, const MAX_NANOS: u128>;

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> Predicate<Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    type Error = RangeError<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        match check_duration_in_range_nanos::<MIN_NANOS, MAX_NANOS>(value.as_nanos()) {
            DurationRangeCheck::Ok => Ok(()),
            DurationRangeCheck::BelowMin => Err(RangeError::BelowMin { value: *value }),
            DurationRangeCheck::AboveMax => Err(RangeError::AboveMax { value: *value }),
        }
    }
}

/// Lower-bounded duration predicate `MIN_NANOS..`.
pub struct DurationAtLeast<const MIN_NANOS: u128>;

impl<const MIN_NANOS: u128> Predicate<Duration> for DurationAtLeast<MIN_NANOS> {
    type Error = BelowMin<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        if check_duration_at_least_nanos::<MIN_NANOS>(value.as_nanos()) {
            Ok(())
        } else {
            Err(BelowMin { value: *value })
        }
    }
}

/// Upper-bounded duration predicate `..=MAX_NANOS`.
pub struct DurationAtMost<const MAX_NANOS: u128>;

impl<const MAX_NANOS: u128> Predicate<Duration> for DurationAtMost<MAX_NANOS> {
    type Error = AboveMax<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        if check_duration_at_most_nanos::<MAX_NANOS>(value.as_nanos()) {
            Ok(())
        } else {
            Err(AboveMax { value: *value })
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use core::time::Duration;

    use super::*;

    mod duration_at_least {
        mod predicate {
            mod check {
                mod duration {
                    use super::super::super::super::{
                        BelowMin, Duration, DurationAtLeast, Predicate,
                    };

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        const MIN: u128 = 1_000_000_000;
                        let below = Duration::from_nanos(999_999_999);
                        let exact = Duration::from_secs(1);
                        let above = Duration::from_secs(2);

                        assert_eq!(
                            DurationAtLeast::<MIN>::check(&below),
                            Err(BelowMin { value: below })
                        );
                        assert_eq!(DurationAtLeast::<MIN>::check(&exact), Ok(()));
                        assert_eq!(DurationAtLeast::<MIN>::check(&above), Ok(()));
                    }
                }
            }
        }
    }

    mod duration_at_most {
        mod predicate {
            mod check {
                mod duration {
                    use super::super::super::super::{
                        AboveMax, Duration, DurationAtMost, Predicate,
                    };

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        const MAX: u128 = 5_000_000_000;
                        let below = Duration::from_secs(1);
                        let exact = Duration::from_secs(5);
                        let above = Duration::new(5, 1);

                        assert_eq!(DurationAtMost::<MAX>::check(&below), Ok(()));
                        assert_eq!(DurationAtMost::<MAX>::check(&exact), Ok(()));
                        assert_eq!(
                            DurationAtMost::<MAX>::check(&above),
                            Err(AboveMax { value: above })
                        );
                    }
                }
            }
        }
    }

    mod duration_in_range {
        mod predicate {
            mod check {
                mod duration {
                    use super::super::super::super::{
                        Duration, DurationInRange, Predicate, RangeError,
                    };

                    #[test]
                    fn accepts_inclusive_range_and_rejects_outside() {
                        const MIN: u128 = 1_000_000_000;
                        const MAX: u128 = 5_000_000_000;
                        let below = Duration::from_nanos(999_999_999);
                        let min = Duration::from_secs(1);
                        let mid = Duration::from_secs(3);
                        let max = Duration::from_secs(5);
                        let above = Duration::new(5, 1);

                        assert_eq!(
                            DurationInRange::<MIN, MAX>::check(&below),
                            Err(RangeError::BelowMin { value: below })
                        );
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&min), Ok(()));
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&mid), Ok(()));
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&max), Ok(()));
                        assert_eq!(
                            DurationInRange::<MIN, MAX>::check(&above),
                            Err(RangeError::AboveMax { value: above })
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
    use core::time::Duration;

    use super::*;

    mod duration_at_least {
        mod predicate {
            mod check {
                mod duration {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        BelowMin, Duration, DurationAtLeast, Predicate,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_lower_bound_nanos(
                            below_ns in 0_u64..1_000_000_000,
                            above_ns in 1_000_000_000_u64..10_000_000_000,
                        ) {
                            const MIN: u128 = 1_000_000_000;
                            let below = Duration::from_nanos(below_ns);
                            let above = Duration::from_nanos(above_ns);
                            prop_assert_eq!(
                                DurationAtLeast::<MIN>::check(&Duration::from_nanos(1_000_000_000)),
                                Ok(())
                            );
                            prop_assert_eq!(
                                DurationAtLeast::<MIN>::check(&below),
                                Err(BelowMin { value: below })
                            );
                            prop_assert_eq!(DurationAtLeast::<MIN>::check(&above), Ok(()));
                        }
                    }
                }
            }
        }
    }

    mod duration_at_most {
        mod predicate {
            mod check {
                mod duration {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        AboveMax, Duration, DurationAtMost, Predicate,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_upper_bound_nanos(
                            within_ns in 0_u64..=5_000_000_000,
                            above_ns in 5_000_000_001_u64..10_000_000_000,
                        ) {
                            const MAX: u128 = 5_000_000_000;
                            let within = Duration::from_nanos(within_ns);
                            let above = Duration::from_nanos(above_ns);
                            prop_assert_eq!(
                                DurationAtMost::<MAX>::check(&Duration::from_nanos(5_000_000_000)),
                                Ok(())
                            );
                            prop_assert_eq!(DurationAtMost::<MAX>::check(&within), Ok(()));
                            prop_assert_eq!(
                                DurationAtMost::<MAX>::check(&above),
                                Err(AboveMax { value: above })
                            );
                        }
                    }
                }
            }
        }
    }

    mod duration_in_range {
        mod predicate {
            mod check {
                mod duration {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        Duration, DurationInRange, Predicate, RangeError,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_inclusive_nanos_range(
                            below_ns in 0_u64..1_000_000_000,
                            within_ns in 1_000_000_000_u64..=5_000_000_000,
                            above_ns in 5_000_000_001_u64..10_000_000_000,
                        ) {
                            const MIN: u128 = 1_000_000_000;
                            const MAX: u128 = 5_000_000_000;
                            let below = Duration::from_nanos(below_ns);
                            let within = Duration::from_nanos(within_ns);
                            let above = Duration::from_nanos(above_ns);
                            prop_assert_eq!(
                                DurationInRange::<MIN, MAX>::check(&Duration::from_nanos(1_000_000_000)),
                                Ok(())
                            );
                            prop_assert_eq!(
                                DurationInRange::<MIN, MAX>::check(&Duration::from_nanos(5_000_000_000)),
                                Ok(())
                            );
                            prop_assert_eq!(
                                DurationInRange::<MIN, MAX>::check(&below),
                                Err(RangeError::BelowMin { value: below })
                            );
                            prop_assert_eq!(DurationInRange::<MIN, MAX>::check(&within), Ok(()));
                            prop_assert_eq!(
                                DurationInRange::<MIN, MAX>::check(&above),
                                Err(RangeError::AboveMax { value: above })
                            );
                        }
                    }
                }
            }
        }
    }
}
