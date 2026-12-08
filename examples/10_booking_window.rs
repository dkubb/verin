//! Cross-field product invariant (`BookingWindow`) with fail-fast and
//! bounded multi-error constructors.
//!
//! Least-power choice: use `#[verin::model]` + `#[verin::invariant]` when an invariant
//! spans multiple fields. Fields stay private, `try_new` fails fast for untrusted
//! wire traffic, and `try_new_all` collects all field/invariant errors (capped)
//! for user-facing API 422 responses.

use chrono::NaiveDate;

/// Flight itinerary window whose return date never precedes departure.
#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookingWindow {
    #[verin(2025-01-01..=2035-12-31)]
    depart: NaiveDate,

    #[verin(2025-01-01..=2035-12-31)]
    return_on: NaiveDate,
}

#[verin::invariant]
impl BookingWindow {
    /// Enforced at construction in plain Rust and elevated to a Z3 proof
    /// obligation under `cargo verus verify`.
    #[verin::check(ReturnBeforeDeparture, "return date must be on or after departure")]
    fn chronological(&self) -> bool {
        self.return_on >= self.depart
    }
}

/// Compute trip length in days without risking negative durations.
fn trip_days(window: &BookingWindow) -> u64 {
    let delta = *window.return_on() - *window.depart();
    u64::try_from(delta.num_days()).expect("invariant guarantees return_on >= depart")
}

fn main() {
    let d1 = NaiveDate::from_ymd_opt(2026, 6, 10).unwrap();
    let d2 = NaiveDate::from_ymd_opt(2026, 6, 17).unwrap();

    let window = BookingWindow::try_new(d1, d2).unwrap();
    assert_eq!(trip_days(&window), 7);

    // Fail-fast constructor rejects inverted dates immediately:
    assert_eq!(
        BookingWindow::try_new(d2, d1).unwrap_err(),
        BookingWindowError::ReturnBeforeDeparture
    );

    // Bounded multi-error constructor reports every failing field at once (for HTTP 422):
    let too_old = NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
    let too_far = NaiveDate::from_ymd_opt(2099, 1, 1).unwrap();
    let report = BookingWindow::try_new_all(too_old, too_far).unwrap_err();
    assert_eq!(report.errors().len(), 2);
}
