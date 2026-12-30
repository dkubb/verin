//! Verified `core::time::Duration` range predicates (`DurationInRange`,
//! `DurationAtLeast`, `DurationAtMost`) with compile-time nanosecond gates.

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::time::Duration;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};

/// Atomic error returned when a [`Duration`] falls strictly below an inclusive minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DurationBelowMin {
    /// Rejected duration.
    pub value: Duration,
}

impl Display for DurationBelowMin {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "duration {:?} is below the allowed minimum", self.value)
    }
}

impl Error for DurationBelowMin {}

/// Atomic error returned when a [`Duration`] exceeds an inclusive maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DurationAboveMax {
    /// Rejected duration.
    pub value: Duration,
}

impl Display for DurationAboveMax {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "duration {:?} exceeds the allowed maximum", self.value)
    }
}

impl Error for DurationAboveMax {}

/// Exact two-sided range error returned by [`DurationInRange`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DurationRangeError {
    /// Duration was strictly less than `MIN_NANOS`.
    BelowMin {
        /// Rejected duration.
        value: Duration,
    },
    /// Duration was strictly greater than `MAX_NANOS`.
    AboveMax {
        /// Rejected duration.
        value: Duration,
    },
}

impl Display for DurationRangeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::BelowMin { value } => {
                write!(f, "duration {value:?} is below the allowed minimum")
            }
            Self::AboveMax { value } => {
                write!(f, "duration {value:?} exceeds the allowed maximum")
            }
        }
    }
}

impl Error for DurationRangeError {}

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
    type Error = DurationRangeError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        match check_duration_in_range_nanos::<MIN_NANOS, MAX_NANOS>(value.as_nanos()) {
            DurationRangeCheck::Ok => Ok(()),
            DurationRangeCheck::BelowMin => Err(DurationRangeError::BelowMin { value: *value }),
            DurationRangeCheck::AboveMax => Err(DurationRangeError::AboveMax { value: *value }),
        }
    }
}

/// Lower-bounded duration predicate `MIN_NANOS..`.
pub struct DurationAtLeast<const MIN_NANOS: u128>;

impl<const MIN_NANOS: u128> Predicate<Duration> for DurationAtLeast<MIN_NANOS> {
    type Error = DurationBelowMin;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        if check_duration_at_least_nanos::<MIN_NANOS>(value.as_nanos()) {
            Ok(())
        } else {
            Err(DurationBelowMin { value: *value })
        }
    }
}

/// Upper-bounded duration predicate `..=MAX_NANOS`.
pub struct DurationAtMost<const MAX_NANOS: u128>;

impl<const MAX_NANOS: u128> Predicate<Duration> for DurationAtMost<MAX_NANOS> {
    type Error = DurationAboveMax;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Duration) -> Result<(), Self::Error> {
        if check_duration_at_most_nanos::<MAX_NANOS>(value.as_nanos()) {
            Ok(())
        } else {
            Err(DurationAboveMax { value: *value })
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;
    use core::error::Error;
    use core::time::Duration;

    use super::*;

    mod duration_above_max {
        mod display {
            mod fmt {
                use super::super::super::{Duration, DurationAboveMax, Error, format};

                #[test]
                fn formats_rejected_duration_and_implements_error() {
                    let err = DurationAboveMax { value: Duration::from_secs(6) };
                    assert_eq!(format!("{err}"), "duration 6s exceeds the allowed maximum");
                    let boxed: alloc::boxed::Box<dyn Error> = alloc::boxed::Box::new(err);
                    assert_eq!(format!("{boxed}"), "duration 6s exceeds the allowed maximum");
                }
            }
        }
    }

    mod duration_below_min {
        mod display {
            mod fmt {
                use super::super::super::{Duration, DurationBelowMin, Error, format};

                #[test]
                fn formats_rejected_duration_and_implements_error() {
                    let err = DurationBelowMin { value: Duration::from_millis(250) };
                    assert_eq!(format!("{err}"), "duration 250ms is below the allowed minimum");
                    let boxed: alloc::boxed::Box<dyn Error> = alloc::boxed::Box::new(err);
                    assert_eq!(format!("{boxed}"), "duration 250ms is below the allowed minimum");
                }
            }
        }
    }

    mod duration_range_error {
        mod display {
            mod fmt {
                use super::super::super::{Duration, DurationRangeError, Error, format};

                #[test]
                fn formats_both_variants_and_implements_error() {
                    let low = DurationRangeError::BelowMin { value: Duration::from_nanos(5) };
                    let high = DurationRangeError::AboveMax { value: Duration::from_secs(9) };
                    assert_eq!(format!("{low}"), "duration 5ns is below the allowed minimum");
                    assert_eq!(format!("{high}"), "duration 9s exceeds the allowed maximum");
                    let low_box: alloc::boxed::Box<dyn Error> = alloc::boxed::Box::new(low);
                    let high_box: alloc::boxed::Box<dyn Error> = alloc::boxed::Box::new(high);
                    assert_eq!(format!("{low_box}"), "duration 5ns is below the allowed minimum");
                    assert_eq!(format!("{high_box}"), "duration 9s exceeds the allowed maximum");
                }
            }
        }
    }

    mod duration_at_least {
        mod predicate {
            mod check {
                mod duration {
                    use super::super::super::super::{
                        Duration, DurationAtLeast, DurationBelowMin, Predicate,
                    };

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        const MIN: u128 = 1_000_000_000;
                        let below = Duration::from_nanos(999_999_999);
                        let exact = Duration::from_secs(1);
                        let above = Duration::from_secs(2);

                        assert_eq!(
                            DurationAtLeast::<MIN>::check(&below),
                            Err(DurationBelowMin { value: below })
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
                        Duration, DurationAboveMax, DurationAtMost, Predicate,
                    };

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        type Wide = DurationAtMost<{ 1_u128 << 64 }>;
                        const MAX: u128 = 5_000_000_000;
                        let limit = Duration::new(18_446_744_073, 709_551_616);
                        assert_eq!(Wide::check(&limit), Ok(()));
                        let next = limit + Duration::from_nanos(1);
                        assert_eq!(Wide::check(&next), Err(DurationAboveMax { value: next }));

                        let below = Duration::from_secs(1);
                        let exact = Duration::from_secs(5);
                        let above = Duration::new(5, 1);

                        assert_eq!(DurationAtMost::<MAX>::check(&below), Ok(()));
                        assert_eq!(DurationAtMost::<MAX>::check(&exact), Ok(()));
                        assert_eq!(
                            DurationAtMost::<MAX>::check(&above),
                            Err(DurationAboveMax { value: above })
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
                        Duration, DurationInRange, DurationRangeError, Predicate,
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
                            Err(DurationRangeError::BelowMin { value: below })
                        );
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&min), Ok(()));
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&mid), Ok(()));
                        assert_eq!(DurationInRange::<MIN, MAX>::check(&max), Ok(()));
                        assert_eq!(
                            DurationInRange::<MIN, MAX>::check(&above),
                            Err(DurationRangeError::AboveMax { value: above })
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
    use alloc::format;
    use core::time::Duration;

    use super::*;

    mod duration_above_max {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Duration, DurationAboveMax, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_debug_duration_for_any_value(secs in any::<u64>(), nanos in 0_u32..1_000_000_000) {
                        let d = Duration::new(secs, nanos);
                        let err = DurationAboveMax { value: d };
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("duration {d:?} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod duration_below_min {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Duration, DurationBelowMin, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_debug_duration_for_any_value(secs in any::<u64>(), nanos in 0_u32..1_000_000_000) {
                        let d = Duration::new(secs, nanos);
                        let err = DurationBelowMin { value: d };
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("duration {d:?} is below the allowed minimum")
                        );
                    }
                }
            }
        }
    }

    mod duration_range_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Duration, DurationRangeError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_variants_for_any_duration(secs in any::<u64>(), nanos in 0_u32..1_000_000_000) {
                        let d = Duration::new(secs, nanos);
                        let low = DurationRangeError::BelowMin { value: d };
                        let high = DurationRangeError::AboveMax { value: d };
                        prop_assert_eq!(
                            format!("{low}"),
                            format!("duration {d:?} is below the allowed minimum")
                        );
                        prop_assert_eq!(
                            format!("{high}"),
                            format!("duration {d:?} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod duration_at_least {
        mod predicate {
            mod check {
                mod duration {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        Duration, DurationAtLeast, DurationBelowMin, Predicate,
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
                                Err(DurationBelowMin { value: below })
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
                        Duration, DurationAboveMax, DurationAtMost, Predicate,
                    };

                    #[test]
                    fn matches_upper_bound_nanos() {
                        use proptest::test_runner::{Config, TestRunner};

                        TestRunner::new(Config {
                            cases: 32,
                            max_local_rejects: 0,
                            max_global_rejects: 0,
                            failure_persistence: None,
                            ..Config::default()
                        })
                        .run(
                            &(0_u64..=5_000_000_000, 5_000_000_001_u64..10_000_000_000),
                            |(within_ns, above_ns)| {
                                const MAX: u128 = 5_000_000_000;
                                let wide = Duration::new(18_446_744_073, 709_551_616)
                                    .checked_sub(Duration::from_nanos(within_ns))
                                    .unwrap();
                                prop_assert_eq!(
                                    DurationAtMost::<{ 1_u128 << 64 }>::check(&wide),
                                    Ok(())
                                );
                                let within = Duration::from_nanos(within_ns);
                                let above = Duration::from_nanos(above_ns);
                                prop_assert_eq!(
                                    DurationAtMost::<MAX>::check(&Duration::from_nanos(
                                        5_000_000_000
                                    )),
                                    Ok(())
                                );
                                prop_assert_eq!(DurationAtMost::<MAX>::check(&within), Ok(()));
                                prop_assert_eq!(
                                    DurationAtMost::<MAX>::check(&above),
                                    Err(DurationAboveMax { value: above })
                                );
                                Ok(())
                            },
                        )
                        .unwrap();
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
                        Duration, DurationInRange, DurationRangeError, Predicate,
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
                                Err(DurationRangeError::BelowMin { value: below })
                            );
                            prop_assert_eq!(DurationInRange::<MIN, MAX>::check(&within), Ok(()));
                            prop_assert_eq!(
                                DurationInRange::<MIN, MAX>::check(&above),
                                Err(DurationRangeError::AboveMax { value: above })
                            );
                        }
                    }
                }
            }
        }
    }
}
