//! Quarantined `chrono::NaiveDate` range predicates.
//!
//! Dates are compared via [`chrono::Datelike::num_days_from_ce`] against
//! compile-time validated CE day bounds.

#[cfg(feature = "chrono")]
use chrono::{Datelike, NaiveDate};

#[cfg(feature = "chrono")]
use crate::kernel::sealed::Sealed;
#[cfg(feature = "chrono")]
use crate::kernel::{Gate, Predicate, Value, force_gate};
#[cfg(feature = "chrono")]
use crate::primitive::numeric::{AboveMax, BelowMin, RangeError};

#[cfg(feature = "chrono")]
impl Value for NaiveDate {}

/// Convert a Gregorian `(year, month, day)` triple to `chrono`'s CE day number
/// (`0001-01-01 == 1`). Returns `None` if `month` or `day` is invalid.
#[must_use]
pub const fn ymd_to_ce_days(year: i32, month: u32, day: u32) -> Option<i32> {
    if day < 1 {
        return None;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    // Howard Hinnant's civil-to-days algorithm shifted to CE epoch (0001-01-01 = 1).
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + (day as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468 + 719_163;
    if days < i32::MIN as i64 || days > i32::MAX as i64 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(days as i32)
}

/// Compile-time gate enforcing `MIN_DAYS <= MAX_DAYS` for [`DateInRange`].
#[cfg(feature = "chrono")]
pub struct DateRangeGate<const MIN_DAYS: i32, const MAX_DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Sealed for DateRangeGate<MIN_DAYS, MAX_DAYS> {}

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Gate for DateRangeGate<MIN_DAYS, MAX_DAYS> {
    const VALID: () = {
        assert!(MIN_DAYS <= MAX_DAYS, "date range requires MIN_DAYS <= MAX_DAYS");
    };
}

/// Predicate requiring `MIN_DAYS <= date.num_days_from_ce() <= MAX_DAYS`.
#[cfg(feature = "chrono")]
pub struct DateInRange<const MIN_DAYS: i32, const MAX_DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Predicate<NaiveDate>
    for DateInRange<MIN_DAYS, MAX_DAYS>
{
    type Error = RangeError<NaiveDate>;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        force_gate::<DateRangeGate<MIN_DAYS, MAX_DAYS>>();
        let days = value.num_days_from_ce();
        if days < MIN_DAYS {
            return Err(RangeError::BelowMin { value: *value });
        }
        if days > MAX_DAYS {
            return Err(RangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}

/// Predicate requiring `date.num_days_from_ce() >= MIN_DAYS`.
#[cfg(feature = "chrono")]
pub struct DateAtLeast<const MIN_DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32> Predicate<NaiveDate> for DateAtLeast<MIN_DAYS> {
    type Error = BelowMin<NaiveDate>;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        if value.num_days_from_ce() < MIN_DAYS {
            return Err(BelowMin { value: *value });
        }
        Ok(())
    }
}

/// Predicate requiring `date.num_days_from_ce() <= MAX_DAYS`.
#[cfg(feature = "chrono")]
pub struct DateAtMost<const MAX_DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const MAX_DAYS: i32> Predicate<NaiveDate> for DateAtMost<MAX_DAYS> {
    type Error = AboveMax<NaiveDate>;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        if value.num_days_from_ce() > MAX_DAYS {
            return Err(AboveMax { value: *value });
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "chrono"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod ymd_to_ce_days {
        use chrono::{Datelike, NaiveDate};

        use crate::boundary::date::ymd_to_ce_days;

        #[test]
        fn valid_gregorian_and_leap_dates_match_chrono() {
            for (y, m, d) in [
                (1, 1, 1),
                (1970, 1, 1),
                (2000, 2, 29),
                (2024, 2, 29),
                (2025, 1, 1),
                (2025, 2, 28),
                (2025, 4, 30),
                (2035, 12, 31),
                (-100, 3, 15),
                (-100, 1, 1),
                (0, 2, 29),
            ] {
                let expected = NaiveDate::from_ymd_opt(y, m, d).unwrap().num_days_from_ce();
                assert_eq!(ymd_to_ce_days(y, m, d), Some(expected));
            }
            assert_eq!(ymd_to_ce_days(-5_879_610, 6, 22), Some(i32::MIN));
            assert_eq!(ymd_to_ce_days(5_879_611, 7, 11), Some(i32::MAX));
        }

        #[test]
        fn invalid_calendar_dates_and_i32_overflow_return_none() {
            assert_eq!(ymd_to_ce_days(2025, 1, 0), None);
            assert_eq!(ymd_to_ce_days(2025, 0, 1), None);
            assert_eq!(ymd_to_ce_days(2025, 13, 1), None);
            assert_eq!(ymd_to_ce_days(2025, 2, 29), None);
            assert_eq!(ymd_to_ce_days(1900, 2, 29), None);
            assert_eq!(ymd_to_ce_days(2025, 4, 31), None);
            assert_eq!(ymd_to_ce_days(2025, 1, 32), None);
            assert_eq!(ymd_to_ce_days(-5_879_610, 6, 21), None);
            assert_eq!(ymd_to_ce_days(5_879_611, 7, 12), None);
            assert_eq!(ymd_to_ce_days(i32::MIN, 1, 1), None);
            assert_eq!(ymd_to_ce_days(i32::MAX, 1, 1), None);
        }
    }

    mod date_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;

                    use crate::boundary::date::{DateInRange, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::RangeError;

                    const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
                    const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                    #[test]
                    fn accepts_bounds_and_interior_and_rejects_outside() {
                        let lower = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
                        let interior = NaiveDate::from_ymd_opt(2028, 6, 15).unwrap();
                        let upper = NaiveDate::from_ymd_opt(2035, 12, 31).unwrap();
                        let below = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
                        let above = NaiveDate::from_ymd_opt(2036, 1, 1).unwrap();

                        assert!(DateInRange::<MIN, MAX>::check(&lower).is_ok());
                        assert!(DateInRange::<MIN, MAX>::check(&interior).is_ok());
                        assert!(DateInRange::<MIN, MAX>::check(&upper).is_ok());
                        assert_eq!(
                            DateInRange::<MIN, MAX>::check(&below),
                            Err(RangeError::BelowMin { value: below })
                        );
                        assert_eq!(
                            DateInRange::<MIN, MAX>::check(&above),
                            Err(RangeError::AboveMax { value: above })
                        );
                    }
                }
            }
        }
    }

    mod date_at_least {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;

                    use crate::boundary::date::{DateAtLeast, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::BelowMin;

                    const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        let low = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
                        let exact = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
                        let above = NaiveDate::from_ymd_opt(2026, 7, 4).unwrap();

                        assert_eq!(DateAtLeast::<MIN>::check(&low), Err(BelowMin { value: low }));
                        assert!(DateAtLeast::<MIN>::check(&exact).is_ok());
                        assert!(DateAtLeast::<MIN>::check(&above).is_ok());
                    }
                }
            }
        }
    }

    mod date_at_most {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;

                    use crate::boundary::date::{DateAtMost, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::AboveMax;

                    const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        let below = NaiveDate::from_ymd_opt(2030, 5, 1).unwrap();
                        let exact = NaiveDate::from_ymd_opt(2035, 12, 31).unwrap();
                        let high = NaiveDate::from_ymd_opt(2036, 1, 1).unwrap();

                        assert!(DateAtMost::<MAX>::check(&below).is_ok());
                        assert!(DateAtMost::<MAX>::check(&exact).is_ok());
                        assert_eq!(DateAtMost::<MAX>::check(&high), Err(AboveMax { value: high }));
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "chrono"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod ymd_to_ce_days {
        use chrono::{Datelike, NaiveDate};
        use proptest::prelude::*;

        use crate::boundary::date::ymd_to_ce_days;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_chrono_across_leap_classes_months_and_signs(
                era in -50_i32..=50_i32,
                month in 1_u32..=12_u32,
                day in 1_u32..=31_u32,
            ) {
                let years = [
                    era * 400,       // divisible by 400 (leap)
                    era * 400 + 100, // divisible by 100, not 400 (non-leap)
                    era * 400 + 4,   // divisible by 4, not 100 (leap)
                    era * 400 + 1,   // not divisible by 4 (non-leap)
                    -(era.abs() * 4 + 1), // negative year
                ];
                for year in years {
                    let expected = NaiveDate::from_ymd_opt(year, month, day)
                        .map(|d| d.num_days_from_ce());
                    prop_assert_eq!(ymd_to_ce_days(year, month, day), expected);
                }
                // Ensure day == 1, leap/non-leap Feb 28/29, 30-day, and 31-day boundaries are covered.
                let y400 = era.abs() * 400 + 400;
                for (y, m, d) in [
                    (y400, 1, 1),
                    (y400, 2, 29),
                    (y400 + 100, 2, 29),
                    (y400 + 4, 2, 29),
                    (y400 + 1, 2, 28),
                    (y400 + 1, 4, 30),
                    (y400 + 1, 4, 31),
                    (y400 + 1, 1, 31),
                    (-y400 - 1, 1, 15),
                ] {
                    let expected = NaiveDate::from_ymd_opt(y, m, d)
                        .map(|dt| dt.num_days_from_ce());
                    prop_assert_eq!(ymd_to_ce_days(y, m, d), expected);
                }
            }

            #[test]
            fn rejects_zero_day_invalid_months_and_i32_overflow(
                year in -10_000_i32..=10_000_i32,
                bad_month in 13_u32..=100_u32,
                day in 1_u32..=28_u32,
                under_year in i32::MIN..=-5_879_611_i32,
                over_year in 5_879_612_i32..=i32::MAX,
            ) {
                prop_assert_eq!(ymd_to_ce_days(year, 1, 0), None);
                prop_assert_eq!(ymd_to_ce_days(year, 0, day), None);
                prop_assert_eq!(ymd_to_ce_days(year, bad_month, day), None);
                prop_assert_eq!(ymd_to_ce_days(-5_879_610, 6, 22), Some(i32::MIN));
                prop_assert_eq!(ymd_to_ce_days(-5_879_610, 6, 21), None);
                prop_assert_eq!(ymd_to_ce_days(5_879_611, 7, 11), Some(i32::MAX));
                prop_assert_eq!(ymd_to_ce_days(5_879_611, 7, 12), None);
                prop_assert_eq!(ymd_to_ce_days(under_year, 1, day), None);
                prop_assert_eq!(ymd_to_ce_days(over_year, 1, day), None);
            }
        }
    }

    mod date_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;
                    use proptest::prelude::*;

                    use crate::boundary::date::{DateInRange, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::RangeError;

                    const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
                    const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_below_inside_and_above_bounds(
                            low in crate::boundary::testing::date_range_strategy(MIN - 3_650, MIN - 1),
                            ok in crate::boundary::testing::date_range_strategy(MIN, MAX),
                            high in crate::boundary::testing::date_range_strategy(MAX + 1, MAX + 3_650),
                        ) {
                            let min_date = NaiveDate::from_num_days_from_ce_opt(MIN).unwrap();
                            let max_date = NaiveDate::from_num_days_from_ce_opt(MAX).unwrap();
                            prop_assert!(DateInRange::<MIN, MAX>::check(&min_date).is_ok());
                            prop_assert!(DateInRange::<MIN, MAX>::check(&max_date).is_ok());
                            prop_assert_eq!(
                                DateInRange::<MIN, MAX>::check(&low),
                                Err(RangeError::BelowMin { value: low })
                            );
                            prop_assert!(DateInRange::<MIN, MAX>::check(&ok).is_ok());
                            prop_assert_eq!(
                                DateInRange::<MIN, MAX>::check(&high),
                                Err(RangeError::AboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }
    }

    mod date_at_least {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;
                    use proptest::prelude::*;

                    use crate::boundary::date::{DateAtLeast, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::BelowMin;

                    const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_dates_at_min_boundary(
                            low in crate::boundary::testing::date_range_strategy(MIN - 3_650, MIN - 1),
                            ok in crate::boundary::testing::date_range_strategy(MIN, MIN + 3_650),
                        ) {
                            let min_date = NaiveDate::from_num_days_from_ce_opt(MIN).unwrap();
                            prop_assert!(DateAtLeast::<MIN>::check(&min_date).is_ok());
                            prop_assert_eq!(
                                DateAtLeast::<MIN>::check(&low),
                                Err(BelowMin { value: low })
                            );
                            prop_assert!(DateAtLeast::<MIN>::check(&ok).is_ok());
                        }
                    }
                }
            }
        }
    }

    mod date_at_most {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod naive_date {
                    use chrono::NaiveDate;
                    use proptest::prelude::*;

                    use crate::boundary::date::{DateAtMost, ymd_to_ce_days};
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::AboveMax;

                    const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_dates_at_max_boundary(
                            ok in crate::boundary::testing::date_range_strategy(MAX - 3_650, MAX),
                            high in crate::boundary::testing::date_range_strategy(MAX + 1, MAX + 3_650),
                        ) {
                            let max_date = NaiveDate::from_num_days_from_ce_opt(MAX).unwrap();
                            prop_assert!(DateAtMost::<MAX>::check(&max_date).is_ok());
                            prop_assert!(DateAtMost::<MAX>::check(&ok).is_ok());
                            prop_assert_eq!(
                                DateAtMost::<MAX>::check(&high),
                                Err(AboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }
    }
}
