//! Cross-field product invariant (`BookingWindow`) with fail-fast and
//! bounded multi-error constructors.
//!
//! Least-power choice: use `#[verin::model]` + `#[verin::check(...)]` when an
//! invariant spans multiple fields. Fields stay private, `try_new` fails fast
//! for untrusted wire traffic, and `try_new_all` collects errors in two phases
//! (field errors first, then cross-field checks only if all fields pass,
//! retaining the first 64 failures by default) for user-facing API 422 responses.

use chrono::NaiveDate;

/// Flight itinerary window whose return date never precedes departure.
#[verin::model]
#[verin::check(
    ReturnBeforeDeparture,
    "return date must be on or after departure",
    exec = Self::chronological
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookingWindow {
    #[verin(2025-01-01..=2035-12-31)]
    depart: NaiveDate,

    #[verin(2025-01-01..=2035-12-31)]
    return_on: NaiveDate,
}

impl BookingWindow {
    /// Enforced against borrowed fields before `Self` is constructed by both
    /// `try_new` and `try_new_all` (for Z3 elevation on Verus-eligible models,
    /// add `spec = ...`).
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn chronological(depart: &NaiveDate, return_on: &NaiveDate) -> bool {
        return_on >= depart
    }
}

/// Compute trip length in days without risking negative durations.
fn trip_days(window: BookingWindow) -> u64 {
    let delta = *window.return_on() - *window.depart();
    delta.num_days().unsigned_abs()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let d1 = NaiveDate::from_ymd_opt(2026, 6, 10).ok_or("valid depart date")?;
    let d2 = NaiveDate::from_ymd_opt(2026, 6, 17).ok_or("valid return date")?;

    let window = BookingWindow::try_new(d1, d2)?;
    assert_eq!(trip_days(window), 7);

    // Fail-fast constructor rejects inverted dates immediately:
    assert_eq!(BookingWindow::try_new(d2, d1), Err(BookingWindowError::ReturnBeforeDeparture));

    // Bounded multi-error constructor reports every failing field at once (for HTTP 422):
    let too_old = NaiveDate::from_ymd_opt(2020, 1, 1).ok_or("valid date")?;
    let too_far = NaiveDate::from_ymd_opt(2099, 1, 1).ok_or("valid date")?;
    let Err(report) = BookingWindow::try_new_all(too_old, too_far) else {
        return Err("expected both dates to fail validation".into());
    };
    assert_eq!(report.errors().len(), 2);
    Ok(())
}
