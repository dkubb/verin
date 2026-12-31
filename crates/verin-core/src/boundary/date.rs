//! Quarantined `chrono::NaiveDate` range predicates.
//!
//! Dates are compared with precomputed calendar endpoints from
//! compile-time validated CE day bounds.

#[cfg(feature = "chrono")]
use core::error::Error;
#[cfg(feature = "chrono")]
use core::fmt::{self, Display, Formatter};

#[cfg(feature = "chrono")]
pub use chrono::NaiveDate;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

#[cfg(feature = "chrono")]
use crate::kernel::sealed::Sealed;
#[cfg(feature = "chrono")]
use crate::kernel::{Gate, Predicate, Value, force_gate};
#[cfg(feature = "chrono")]
use crate::primitive::numeric::{AboveMax, BelowMin, RangeError};

#[cfg(feature = "chrono")]
impl crate::kernel::ValueSeal for NaiveDate {}
#[cfg(feature = "chrono")]
impl Value for NaiveDate {
    const __VERIN_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_RAW_CARRIER;
    const __VERIN_JSON_UNIQUE: bool = true;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = true;
    const __VERIN_JSON_KEY_UNIQUE: bool = true;
}

/// Minimum CE day number representable by `chrono::NaiveDate` (`-262143-01-01`).
pub const NAIVE_DATE_MIN_CE_DAYS: i32 = -95_746_129;

/// Maximum CE day number representable by `chrono::NaiveDate` (`+262142-12-31`).
pub const NAIVE_DATE_MAX_CE_DAYS: i32 = 95_745_399;

/// Maximum UTF-8 byte length of a canonical `chrono::NaiveDate` wire string
/// (`-262143-01-01` and `+262142-12-31`).
pub const NAIVE_DATE_MAX_WIRE_LEN: usize = 13;

/// Error returned when a date string is not a valid canonical ISO-8601 /
/// RFC 3339 representation of a `chrono::NaiveDate`.
#[cfg(feature = "chrono")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateParseError;

#[cfg(feature = "chrono")]
impl Display for DateParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("date must be a valid canonical ISO-8601 date string")
    }
}

#[cfg(feature = "chrono")]
impl Error for DateParseError {}

#[cfg(feature = "chrono")]
fn parse_i32_digits(bytes: &[u8]) -> Option<i32> {
    let mut acc: i32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc * 10 + i32::from(b - b'0');
    }
    Some(acc)
}

#[cfg(feature = "chrono")]
fn parse_u32_digits(bytes: &[u8]) -> Option<u32> {
    let mut acc: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc * 10 + u32::from(b - b'0');
    }
    Some(acc)
}

/// Parse a canonical ISO-8601 / RFC 3339 date string matching
/// `chrono::NaiveDate`'s own canonical serialization byte-for-byte
/// (`YYYY-MM-DD`, `-YYYY-MM-DD`, `-YYYYY-MM-DD`, `-YYYYYY-MM-DD`,
/// `+YYYYY-MM-DD`, or `+YYYYYY-MM-DD`).
///
/// Rejects lenient forms such as single-digit months/days (`2024-2-8`),
/// surrounding or internal whitespace, leading `+` on 4-digit years
/// (`+2024-02-28`), redundant leading zeros (`02024-02-28`, `+00001-01-01`,
/// `-0000-01-01`), and trailing time suffixes.
///
/// # Errors
///
/// Returns [`DateParseError`] when `raw` is not a valid canonical date string.
#[cfg(feature = "chrono")]
pub fn parse_canonical_naive_date(raw: &str) -> Result<NaiveDate, DateParseError> {
    let bytes = raw.as_bytes();
    if bytes.len() < 10 || bytes.len() > NAIVE_DATE_MAX_WIRE_LEN {
        return Err(DateParseError);
    }
    let sep_m = bytes.len() - 6;
    let sep_d = bytes.len() - 3;
    if bytes[sep_m] != b'-' || bytes[sep_d] != b'-' {
        return Err(DateParseError);
    }
    let year_bytes = &bytes[..sep_m];
    let year = match year_bytes[0] {
        b'-' => {
            let digits = &year_bytes[1..];
            if digits.len() < 4 || (digits.len() > 4 && digits[0] == b'0') {
                return Err(DateParseError);
            }
            let mag = parse_i32_digits(digits).ok_or(DateParseError)?;
            if mag == 0 {
                return Err(DateParseError);
            }
            -mag
        }
        b'+' => {
            let digits = &year_bytes[1..];
            if digits.len() < 5 || digits[0] == b'0' {
                return Err(DateParseError);
            }
            parse_i32_digits(digits).ok_or(DateParseError)?
        }
        _ => {
            if year_bytes.len() != 4 {
                return Err(DateParseError);
            }
            parse_i32_digits(year_bytes).ok_or(DateParseError)?
        }
    };
    let month = parse_u32_digits(&bytes[sep_m + 1..sep_d]).ok_or(DateParseError)?;
    let day = parse_u32_digits(&bytes[sep_d + 1..]).ok_or(DateParseError)?;
    NaiveDate::from_ymd_opt(year, month, day).ok_or(DateParseError)
}

/// Convert a Gregorian `(year, month, day)` triple to `chrono`'s CE day number
/// (`0001-01-01 == 1`). Returns `None` if `month` or `day` is invalid.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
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

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Proleptic Gregorian leap-year specification.
    pub open spec fn spec_is_leap(year: int) -> bool {
        (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
    }

    /// Number of calendar days in `(year, month)`, or `0` for invalid months.
    pub open spec fn spec_days_in_month(year: int, month: int) -> int {
        if month == 1 || month == 3 || month == 5 || month == 7
            || month == 8 || month == 10 || month == 12
        {
            31
        } else if month == 4 || month == 6 || month == 9 || month == 11 {
            30
        } else if month == 2 {
            if spec_is_leap(year) { 29 } else { 28 }
        } else {
            0
        }
    }

    /// Valid proleptic Gregorian `(year, month, day)` triple.
    pub open spec fn spec_valid_ymd(year: int, month: int, day: int) -> bool {
        1 <= month && month <= 12 && 1 <= day && day <= spec_days_in_month(year, month)
    }

    /// Mathematical CE day number (`0001-01-01 == 1`) using Euclidean floor division.
    pub open spec fn spec_ce_days(year: int, month: int, day: int) -> int {
        let y = year - if month <= 2 { 1int } else { 0int };
        let era = y / 400;
        let yoe = y - era * 400;
        let mp = if month > 2 { month - 3 } else { month + 9 };
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 305
    }

    /// Mathematical inverse of [`spec_ce_days`] (Hinnant's days-to-civil algorithm).
    pub open spec fn spec_ce_days_to_ymd(ce_days: int) -> (int, int, int) {
        let z = ce_days + 305;
        let era = z / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = y + if m <= 2 { 1int } else { 0int };
        (year, m, d)
    }

    proof fn lemma_trunc_rem_zero_const(x: int, k: int)
        requires
            k == 4 || k == 100 || k == 400,
        ensures
            ((if x >= 0 { x % k } else { -((-x) % k) }) == 0) <==> (x % k == 0),
    {
        if k == 4 {
            assert(((if x >= 0 { x % 4 } else { -((-x) % 4) }) == 0) <==> (x % 4 == 0));
        } else if k == 100 {
            assert(((if x >= 0 { x % 100 } else { -((-x) % 100) }) == 0) <==> (x % 100 == 0));
        } else {
            assert(((if x >= 0 { x % 400 } else { -((-x) % 400) }) == 0) <==> (x % 400 == 0));
        }
    }

    proof fn lemma_floor_div_400(y: int, y_adj: int, era: int)
        requires
            y_adj == if y >= 0 { y } else { y - 399 },
            era == if y_adj >= 0 { y_adj / 400 } else { -((-y_adj) / 400) },
        ensures
            era == y / 400,
            0 <= y - era * 400 && y - era * 400 < 400,
    {
        let q = y / 400;
        let r = y % 400;
        assert(y == q * 400 + r && 0 <= r && r < 400);
        if y < 0 {
            assert(-y_adj == (-q) * 400 + (399 - r));
            assert((-y_adj) / 400 == -q);
        }
    }

    /// Verus-verified Gregorian `(year, month, day)` to CE day conversion,
    /// proved overflow-free and exact for all `i32` / `u32` inputs.
    #[must_use]
    pub const fn ymd_to_ce_days(year: i32, month: u32, day: u32) -> (out: Option<i32>)
        ensures
            out.is_some() <==> (
                spec_valid_ymd(year as int, month as int, day as int)
                && i32::MIN as int <= spec_ce_days(year as int, month as int, day as int)
                && spec_ce_days(year as int, month as int, day as int) <= i32::MAX as int
            ),
            out matches Some(d) ==> d as int == spec_ce_days(year as int, month as int, day as int),
    {
        if day < 1 {
            return None;
        }
        let r4 = year % 4i32;
        let r100 = year % 100i32;
        let r400 = year % 400i32;
        let is_leap = (r4 == 0 && r100 != 0) || (r400 == 0);
        proof {
            lemma_trunc_rem_zero_const(year as int, 4);
            lemma_trunc_rem_zero_const(year as int, 100);
            lemma_trunc_rem_zero_const(year as int, 400);
            assert(is_leap == spec_is_leap(year as int));
        }
        let max_day: u32 = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap => 29,
            2 => 28,
            _ => return None,
        };
        if day > max_day {
            return None;
        }
        let y: i64 = (year as i64) - if month <= 2 { 1i64 } else { 0i64 };
        let y_adj: i64 = if y >= 0 { y } else { y - 399i64 };
        let era: i64 = y_adj / 400i64;
        proof {
            lemma_floor_div_400(y as int, y_adj as int, era as int);
        }
        let yoe: i64 = y - era * 400i64;
        let m: i64 = month as i64;
        let mp: i64 = if m > 2 { m - 3i64 } else { m + 9i64 };
        let doy_num: i64 = 153i64 * mp + 2i64;
        let doy_q: i64 = doy_num / 5i64;
        let doy: i64 = doy_q + (day as i64) - 1i64;
        let yoe4: i64 = yoe / 4i64;
        let yoe100: i64 = yoe / 100i64;
        let doe: i64 = yoe * 365i64 + yoe4 - yoe100 + doy;
        let days: i64 = era * 146_097i64 + doe - 719_468i64 + 719_163i64;
        proof {
            assert(days as int == spec_ce_days(year as int, month as int, day as int));
        }
        if days < i32::MIN as i64 || days > i32::MAX as i64 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(days as i32)
    }
}

/// Compile-time gate enforcing representable `chrono::NaiveDate` bounds and
/// `MIN_DAYS <= MAX_DAYS` for [`DateInRange`].
#[cfg(feature = "chrono")]
pub struct DateRangeGate<const MIN_DAYS: i32, const MAX_DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Sealed for DateRangeGate<MIN_DAYS, MAX_DAYS> {}

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> Gate for DateRangeGate<MIN_DAYS, MAX_DAYS> {
    const VALID: () = {
        assert!(MIN_DAYS >= NAIVE_DATE_MIN_CE_DAYS, "date range MIN_DAYS is below NaiveDate::MIN");
        assert!(MAX_DAYS <= NAIVE_DATE_MAX_CE_DAYS, "date range MAX_DAYS exceeds NaiveDate::MAX");
        assert!(MIN_DAYS <= MAX_DAYS, "date range requires MIN_DAYS <= MAX_DAYS");
    };
}

/// Compile-time gate enforcing that a single date bound lies within
/// `chrono::NaiveDate::MIN..=NaiveDate::MAX` for [`DateAtLeast`] and [`DateAtMost`].
#[cfg(feature = "chrono")]
pub struct DateBoundGate<const DAYS: i32>;

#[cfg(feature = "chrono")]
impl<const DAYS: i32> Sealed for DateBoundGate<DAYS> {}

#[cfg(feature = "chrono")]
impl<const DAYS: i32> Gate for DateBoundGate<DAYS> {
    const VALID: () = {
        assert!(DAYS >= NAIVE_DATE_MIN_CE_DAYS, "date bound is below NaiveDate::MIN");
        assert!(DAYS <= NAIVE_DATE_MAX_CE_DAYS, "date bound exceeds NaiveDate::MAX");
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
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        force_gate::<DateRangeGate<MIN_DAYS, MAX_DAYS>>();
        if *value < const { NaiveDate::from_num_days_from_ce_opt(MIN_DAYS).expect("gated date") } {
            return Err(RangeError::BelowMin { value: *value });
        }
        if *value > const { NaiveDate::from_num_days_from_ce_opt(MAX_DAYS).expect("gated date") } {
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
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        force_gate::<DateBoundGate<MIN_DAYS>>();
        if *value < const { NaiveDate::from_num_days_from_ce_opt(MIN_DAYS).expect("gated date") } {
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
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &NaiveDate) -> Result<(), Self::Error> {
        force_gate::<DateBoundGate<MAX_DAYS>>();
        if *value > const { NaiveDate::from_num_days_from_ce_opt(MAX_DAYS).expect("gated date") } {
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

        use crate::boundary::date::{
            NAIVE_DATE_MAX_CE_DAYS, NAIVE_DATE_MIN_CE_DAYS, ymd_to_ce_days,
        };

        #[test]
        fn valid_gregorian_and_leap_dates_match_chrono() {
            assert_eq!(NAIVE_DATE_MIN_CE_DAYS, NaiveDate::MIN.num_days_from_ce());
            assert_eq!(NAIVE_DATE_MAX_CE_DAYS, NaiveDate::MAX.num_days_from_ce());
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

    mod date_parse_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::date::DateParseError;

                #[test]
                fn formats_canonical_date_parse_error_message() {
                    assert_eq!(
                        format!("{DateParseError}"),
                        "date must be a valid canonical ISO-8601 date string"
                    );
                }
            }
        }
    }

    mod parse_canonical_naive_date {
        use alloc::string::ToString;
        use chrono::NaiveDate;

        use crate::boundary::date::{DateParseError, parse_canonical_naive_date};

        #[test]
        fn accepts_canonical_four_digit_negative_and_extended_dates() {
            for (wire, expected) in [
                ("0000-01-01", NaiveDate::from_ymd_opt(0, 1, 1).unwrap()),
                ("0001-01-01", NaiveDate::from_ymd_opt(1, 1, 1).unwrap()),
                ("2000-02-29", NaiveDate::from_ymd_opt(2000, 2, 29).unwrap()),
                ("2024-02-29", NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()),
                ("9999-12-31", NaiveDate::from_ymd_opt(9999, 12, 31).unwrap()),
                ("-0001-12-31", NaiveDate::from_ymd_opt(-1, 12, 31).unwrap()),
                ("-9999-01-01", NaiveDate::from_ymd_opt(-9999, 1, 1).unwrap()),
                ("-10000-01-01", NaiveDate::from_ymd_opt(-10_000, 1, 1).unwrap()),
                ("-262143-01-01", NaiveDate::MIN),
                ("+10000-01-01", NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap()),
                ("+262142-12-31", NaiveDate::MAX),
            ] {
                assert_eq!(expected.to_string(), wire);
                assert_eq!(parse_canonical_naive_date(wire), Ok(expected));
            }
        }

        #[test]
        fn rejects_non_canonical_lenient_and_invalid_calendar_dates() {
            for bad in [
                "",
                "2024-2-28",
                "2024-02-8",
                "2024-2-8",
                " 2024-02-28",
                "2024-02-28 ",
                "  2024-02-28\t",
                "\n2024-02-28",
                "2024- 02-28",
                "2024 -02-28",
                "+2024-02-28",
                "+02024-02-28",
                "+00000-01-01",
                "+010000-01-01",
                "02024-02-28",
                "-001-01-01",
                "-0000-01-01",
                "-00001-01-01",
                "-010000-01-01",
                "-00a1-01-01",
                "+1000a-01-01",
                "202a-02-28",
                "2024-0a-28",
                "2024-02-2a",
                "2024/02-28",
                "2024-02/28",
                "2024-02-28T00:00",
                "2024-02-028",
                "2025-02-29",
                "1900-02-29",
                "2024-00-10",
                "2024-13-10",
                "2024-04-31",
                "-262144-01-01",
                "+262143-01-01",
            ] {
                assert_eq!(
                    parse_canonical_naive_date(bad),
                    Err(DateParseError),
                    "expected rejection for {bad:?}"
                );
            }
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

    mod parse_canonical_naive_date {
        use alloc::format;
        use alloc::string::ToString;
        use chrono::Datelike;
        use proptest::prelude::*;

        use crate::boundary::date::{
            DateParseError, NAIVE_DATE_MAX_CE_DAYS, NAIVE_DATE_MIN_CE_DAYS,
            parse_canonical_naive_date,
        };

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn round_trips_every_canonical_naive_date_string(
                date in crate::boundary::testing::date_range_strategy(
                    NAIVE_DATE_MIN_CE_DAYS,
                    NAIVE_DATE_MAX_CE_DAYS,
                ),
            ) {
                let wire = date.to_string();
                prop_assert_eq!(parse_canonical_naive_date(&wire), Ok(date));
            }

            #[test]
            fn accepts_arbitrary_strings_only_when_canonical_and_rejects_mutations(
                raw in ".{0,20}",
                near in "[+-]?[0-9]{3,6}-[0-9]{1,2}-[0-9]{1,2}",
                date in crate::boundary::testing::date_range_strategy(
                    NAIVE_DATE_MIN_CE_DAYS,
                    NAIVE_DATE_MAX_CE_DAYS,
                ),
                four_digit_year in 0_u16..=9999,
                short_month in 1_u8..=9,
                short_day in 1_u8..=9,
            ) {
                let wire = date.to_string();
                for candidate in ["", wire.as_str(), raw.as_str(), near.as_str()] {
                    if let Ok(parsed) = parse_canonical_naive_date(candidate) {
                        prop_assert_eq!(parsed.to_string(), candidate);
                    }
                }
                let sep_m = wire.len() - 6;
                let year_part = &wire[..sep_m];
                let month = date.month();
                let day = date.day();

                for mutated in [
                    format!(" {wire}"),
                    format!("{wire} "),
                    format!("\t{wire}"),
                    format!("{wire}\n"),
                    format!("{year_part} -{month:02}-{day:02}"),
                    format!("{year_part}- {month:02}-{day:02}"),
                    format!("{wire}T00:00"),
                    format!("{year_part}-{short_month}-{day:02}"),
                    format!("{year_part}-{month:02}-{short_day}"),
                    format!("+{four_digit_year:04}-{short_month:02}-{short_day:02}"),
                    format!("0{four_digit_year:04}-{short_month:02}-{short_day:02}"),
                    format!("-0{four_digit_year:04}-{short_month:02}-{short_day:02}"),
                ] {
                    prop_assert_eq!(
                        parse_canonical_naive_date(&mutated),
                        Err(DateParseError),
                        "expected rejection for mutation {:?}",
                        mutated
                    );
                }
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
