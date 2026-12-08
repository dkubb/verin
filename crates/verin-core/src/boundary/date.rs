//! Quarantined `chrono::NaiveDate` range predicates.
//!
//! Dates are compared via [`chrono::Datelike::num_days_from_ce`] against
//! compile-time validated CE day bounds.

use chrono::{Datelike, NaiveDate};

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};
use crate::primitive::numeric::{AboveMax, BelowMin, RangeError};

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
pub struct DateRangeGate<const MIN_DAYS: i32, const MAX_DAYS: i32>;

impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Sealed for DateRangeGate<MIN_DAYS, MAX_DAYS> {}

impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Gate for DateRangeGate<MIN_DAYS, MAX_DAYS> {
    const VALID: () = {
        assert!(MIN_DAYS <= MAX_DAYS, "date range requires MIN_DAYS <= MAX_DAYS");
    };
}

/// Predicate requiring `MIN_DAYS <= date.num_days_from_ce() <= MAX_DAYS`.
pub struct DateInRange<const MIN_DAYS: i32, const MAX_DAYS: i32>;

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
pub struct DateAtLeast<const MIN_DAYS: i32>;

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
pub struct DateAtMost<const MAX_DAYS: i32>;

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
