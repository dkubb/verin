//! Opt-in Kani (CBMC) bit-precise bounded model checking harnesses.
//!
//! Complements Verus by proving IEEE-754 floating-point (`Finite`, `FloatInRange`)
//! and `core::time::Duration` (`DurationInRange`, `DurationAtLeast`,
//! `DurationAtMost`) invariants across **all** bit patterns — including quiet and
//! signaling `NaN` payloads, `-0.0`, `+0.0`, subnormals, `±∞`, and `u128`
//! nanosecond boundaries — with zero assumptions.

use core::time::Duration;

use crate::boundary::float::{Finite, FiniteError, FloatInRange, FloatRangeError};
use crate::kernel::{Predicate, Refined};
use crate::primitive::{
    AboveMax, BelowMin, DurationAtLeast, DurationAtMost, DurationInRange, RangeError,
};

#[kani::proof]
fn kani_finite_f32_all_bit_patterns() {
    let x: f32 = kani::any();
    match Finite::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(!x.is_nan());
            assert!(!x.is_infinite());
        }
        Err(FiniteError::IsNan) => assert!(x.is_nan()),
        Err(FiniteError::IsInfinite) => assert!(x.is_infinite()),
    }
}

#[kani::proof]
fn kani_finite_f64_all_bit_patterns() {
    let x: f64 = kani::any();
    match Finite::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(!x.is_nan());
            assert!(!x.is_infinite());
        }
        Err(FiniteError::IsNan) => assert!(x.is_nan()),
        Err(FiniteError::IsInfinite) => assert!(x.is_infinite()),
    }
}

#[kani::proof]
fn kani_float_in_range_f32_unit_interval_all_bit_patterns() {
    let x: f32 = kani::any();
    type UnitF32 = FloatInRange<0, 1, 1, 1>;
    match UnitF32::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x >= 0.0_f32 && x <= 1.0_f32);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::BelowMin { value }) => {
            assert!(value.is_finite() && value < 0.0_f32);
        }
        Err(FloatRangeError::AboveMax { value }) => {
            assert!(value.is_finite() && value > 1.0_f32);
        }
    }
    // Verify `-0.0` is accepted cleanly as `== 0.0`.
    assert!(UnitF32::check(&-0.0_f32).is_ok());
}

#[kani::proof]
fn kani_float_in_range_f64_signed_rational_all_bit_patterns() {
    let x: f64 = kani::any();
    // [-1.5, 2.25] = [-3/2, 9/4] (exact binary rationals)
    type SignedF64 = FloatInRange<-3, 2, 9, 4>;
    match SignedF64::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x >= -1.5_f64 && x <= 2.25_f64);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::BelowMin { value }) => {
            assert!(value.is_finite() && value < -1.5_f64);
        }
        Err(FloatRangeError::AboveMax { value }) => {
            assert!(value.is_finite() && value > 2.25_f64);
        }
    }
}

#[kani::proof]
fn kani_duration_in_range_all_secs_and_nanos() {
    let secs: u64 = kani::any();
    let subsec_nanos: u32 = kani::any();
    let d = Duration::new(secs, subsec_nanos % 1_000_000_000);
    const MIN: u128 = 250_000_000;
    const MAX: u128 = 30_000_000_000;
    let nanos = d.as_nanos();
    match Refined::<Duration, DurationInRange<MIN, MAX>>::const_try_new(d) {
        Ok(r) => {
            assert!(*r.as_inner() == d);
            assert!(nanos >= MIN && nanos <= MAX);
        }
        Err(RangeError::BelowMin { value }) => {
            assert!(value == d && nanos < MIN);
        }
        Err(RangeError::AboveMax { value }) => {
            assert!(value == d && nanos > MAX);
        }
    }
}

#[kani::proof]
fn kani_duration_one_sided_bounds_all_secs_and_nanos() {
    let secs: u64 = kani::any();
    let subsec_nanos: u32 = kani::any();
    let d = Duration::new(secs, subsec_nanos % 1_000_000_000);
    const BOUND: u128 = 1_000_000_000;
    let nanos = d.as_nanos();

    match Refined::<Duration, DurationAtLeast<BOUND>>::const_try_new(d) {
        Ok(r) => assert!(*r.as_inner() == d && nanos >= BOUND),
        Err(BelowMin { value }) => assert!(value == d && nanos < BOUND),
    }

    match Refined::<Duration, DurationAtMost<BOUND>>::const_try_new(d) {
        Ok(r) => assert!(*r.as_inner() == d && nanos <= BOUND),
        Err(AboveMax { value }) => assert!(value == d && nanos > BOUND),
    }
}
