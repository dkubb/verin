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
