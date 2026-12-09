//! Verified `core::time::Duration` range predicates (`DurationInRange`,
//! `DurationAtLeast`, `DurationAtMost`) with compile-time nanosecond gates.

use core::time::Duration;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};
use crate::primitive::{AboveMax, BelowMin, RangeError};

/// Maximum representable `Duration` expressed in nanoseconds (`u64::MAX * 1e9 + 999_999_999`).
pub const DURATION_MAX_NANOS: u128 = (u64::MAX as u128) * 1_000_000_000 + 999_999_999;

/// Compile-time gate validating `MIN_NANOS <= MAX_NANOS <= DURATION_MAX_NANOS`.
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
pub struct DurationBoundGate<const BOUND_NANOS: u128>;

impl<const BOUND_NANOS: u128> Sealed for DurationBoundGate<BOUND_NANOS> {}

impl<const BOUND_NANOS: u128> Gate for DurationBoundGate<BOUND_NANOS> {
    const VALID: () = {
        assert!(BOUND_NANOS <= DURATION_MAX_NANOS, "Duration bound exceeds Duration::MAX");
    };
}

/// Inclusive duration range predicate `MIN_NANOS..=MAX_NANOS`.
pub struct DurationInRange<const MIN_NANOS: u128, const MAX_NANOS: u128>;

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> Predicate<Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    type Error = RangeError<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
        let nanos = value.as_nanos();
        if nanos < MIN_NANOS {
            Err(RangeError::BelowMin { value: *value })
        } else if nanos > MAX_NANOS {
            Err(RangeError::AboveMax { value: *value })
        } else {
            Ok(())
        }
    }
}

/// Lower-bounded duration predicate `MIN_NANOS..`.
pub struct DurationAtLeast<const MIN_NANOS: u128>;

impl<const MIN_NANOS: u128> Predicate<Duration> for DurationAtLeast<MIN_NANOS> {
    type Error = BelowMin<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        force_gate::<DurationBoundGate<MIN_NANOS>>();
        if value.as_nanos() < MIN_NANOS { Err(BelowMin { value: *value }) } else { Ok(()) }
    }
}

/// Upper-bounded duration predicate `..=MAX_NANOS`.
pub struct DurationAtMost<const MAX_NANOS: u128>;

impl<const MAX_NANOS: u128> Predicate<Duration> for DurationAtMost<MAX_NANOS> {
    type Error = AboveMax<Duration>;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        force_gate::<DurationBoundGate<MAX_NANOS>>();
        if value.as_nanos() > MAX_NANOS { Err(AboveMax { value: *value }) } else { Ok(()) }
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
