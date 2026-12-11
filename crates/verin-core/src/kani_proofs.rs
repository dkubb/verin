//! Kani (CBMC) bit-precise bounded model checking harnesses.
//!
//! Complements Verus by proving IEEE-754 floating-point (`Finite`, `FloatInRange`),
//! `core::time::Duration` (`DurationInRange`, `DurationAtLeast`,
//! `DurationAtMost`), and RFC 9562 `uuid::Uuid` (`UuidVersion`,
//! `parse_uuid_version`) invariants across bit patterns — including quiet and
//! signaling `NaN` payloads, `-0.0`, `+0.0`, subnormals, `±∞`, `u128`
//! nanosecond boundaries, and all 128-bit UUID patterns — with zero assumptions.

use core::time::Duration;

use crate::algebra::Schema;
use crate::boundary::float::{
    Finite, FiniteError, FloatInRange, FloatRangeError, f32_inward_bounds,
};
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
            assert!(DurationInRange::<MIN, MAX>::check(&d).is_ok());
        }
        Err(RangeError::BelowMin { value }) => {
            assert!(value == d && nanos < MIN);
            assert!(
                DurationInRange::<MIN, MAX>::check(&d) == Err(RangeError::BelowMin { value: d })
            );
        }
        Err(RangeError::AboveMax { value }) => {
            assert!(value == d && nanos > MAX);
            assert!(
                DurationInRange::<MIN, MAX>::check(&d) == Err(RangeError::AboveMax { value: d })
            );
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
        Ok(r) => {
            assert!(*r.as_inner() == d && nanos >= BOUND);
            assert!(DurationAtLeast::<BOUND>::check(&d).is_ok());
        }
        Err(BelowMin { value }) => {
            assert!(value == d && nanos < BOUND);
            assert!(DurationAtLeast::<BOUND>::check(&d) == Err(BelowMin { value: d }));
        }
    }

    match Refined::<Duration, DurationAtMost<BOUND>>::const_try_new(d) {
        Ok(r) => {
            assert!(*r.as_inner() == d && nanos <= BOUND);
            assert!(DurationAtMost::<BOUND>::check(&d).is_ok());
        }
        Err(AboveMax { value }) => {
            assert!(value == d && nanos > BOUND);
            assert!(DurationAtMost::<BOUND>::check(&d) == Err(AboveMax { value: d }));
        }
    }
}

#[cfg(feature = "uuid")]
#[kani::proof]
fn kani_uuid_version_all_128_bit_patterns() {
    use crate::boundary::uuid::{UuidVersion, UuidVersionError, check_uuid_version_bytes};

    let bytes: [u8; 16] = kani::any();
    let u = uuid::Uuid::from_bytes(bytes);
    let is_rfc4122 = u.get_variant() == uuid::Variant::RFC4122;
    let ver_num = u.get_version_num();

    macro_rules! verify_version {
        ($v:literal) => {
            match UuidVersion::<$v>::check(&u) {
                Ok(()) => {
                    assert!(is_rfc4122);
                    assert!(ver_num == usize::from($v));
                    assert!(u != uuid::Uuid::nil());
                    assert!(u != uuid::Uuid::max());
                }
                Err(UuidVersionError::InvalidVariant) => {
                    assert!(!is_rfc4122);
                }
                Err(UuidVersionError::WrongVersion { expected, actual }) => {
                    assert!(is_rfc4122);
                    assert!(expected == $v);
                    assert!(usize::from(actual) == ver_num);
                    assert!(actual != $v);
                }
                Err(UuidVersionError::InvalidFormat) => unreachable!(),
            }
            let mut stamped = bytes;
            stamped[6] = (stamped[6] & 0x0f) | ($v << 4);
            stamped[8] = (stamped[8] & 0x3f) | 0x80;
            assert!(check_uuid_version_bytes::<$v>(&stamped).is_ok());
        };
    }

    verify_version!(1_u8);
    verify_version!(3_u8);
    verify_version!(4_u8);
    verify_version!(5_u8);
    verify_version!(6_u8);
    verify_version!(7_u8);
    verify_version!(8_u8);
}

#[cfg(feature = "uuid")]
#[kani::proof]
#[kani::unwind(38)]
fn kani_parse_uuid_version_canonical_and_rejection() {
    use crate::boundary::uuid::{
        UUID_STR_LEN, UuidVersionError, check_uuid_version_bytes, parse_uuid_version,
    };

    // 1. Every canonical lowercase or uppercase 36-byte hyphenated UUID string
    //    (all 2^128 byte patterns) agrees 1:1 with check_uuid_version_bytes.
    let bytes: [u8; 16] = kani::any();
    let u = uuid::Uuid::from_bytes(bytes);
    let mut buf = [0u8; UUID_STR_LEN];
    let s: &str = if kani::any() {
        u.hyphenated().encode_lower(&mut buf)
    } else {
        u.hyphenated().encode_upper(&mut buf)
    };
    match (parse_uuid_version::<7>(s), check_uuid_version_bytes::<7>(&bytes)) {
        (Ok(refined), Ok(())) => assert!(*refined.as_inner().as_bytes() == bytes),
        (Err(e1), Err(e2)) => assert!(e1 == e2),
        _ => panic!("parse_uuid_version disagreed with check_uuid_version_bytes"),
    }

    // 2. Any wrong length (0..=35 or 37..=40) always yields InvalidFormat.
    const PAD: &str = "0000000000000000000000000000000000000000";
    let bad_len: usize = usize::from(kani::any::<u8>()) % (PAD.len() + 1);
    if bad_len != UUID_STR_LEN {
        assert!(parse_uuid_version::<7>(&PAD[..bad_len]) == Err(UuidVersionError::InvalidFormat));
    }

    // 3. Any canonical-length non-hyphenated string (e.g. missing any of the 4 hyphens)
    //    always yields InvalidFormat.
    const BROKEN_HYPHENS: [&str; 4] = [
        "0195f1a200000-7000-8000-000000000000",
        "0195f1a2-000007000-8000-000000000000",
        "0195f1a2-0000-700008000-000000000000",
        "0195f1a2-0000-7000-80000000000000000",
    ];
    let idx: usize = usize::from(kani::any::<u8>()) % 4;
    assert!(parse_uuid_version::<7>(BROKEN_HYPHENS[idx]) == Err(UuidVersionError::InvalidFormat));
}

#[kani::proof]
fn kani_f32_inward_bounds_exact_equivalence() {
    let min: f64 = kani::any();
    let max: f64 = kani::any();
    if min.is_finite()
        && max.is_finite()
        && min <= max
        && min >= f64::from(f32::MIN)
        && max <= f64::from(f32::MAX)
    {
        let (lo, hi) = f32_inward_bounds(min, max);
        let x: f32 = kani::any();
        let in_inward = x.is_finite() && x >= lo && x <= hi;
        let in_f64 = x.is_finite() && f64::from(x) >= min && f64::from(x) <= max;
        assert!(in_inward == in_f64);
    }
}

#[kani::proof]
fn kani_schema_intersect_float_interval_all_bit_patterns() {
    let a1: f64 = kani::any();
    let b1: f64 = kani::any();
    let a2: f64 = kani::any();
    let b2: f64 = kani::any();
    let x: f64 = kani::any();
    let s1 = Schema::FloatInterval { min: a1, max: b1 };
    let s2 = Schema::FloatInterval { min: a2, max: b2 };
    let inter = s1.intersect(&s2);
    assert!(inter.denotes_f64(x) == (s1.denotes_f64(x) && s2.denotes_f64(x)));
    match inter {
        Schema::FloatInterval { min, max } => {
            assert!(min.is_finite());
            assert!(max.is_finite());
            assert!(min <= max);
            assert!(s1.denotes_f64(min) && s2.denotes_f64(min));
        }
        Schema::Empty => {
            assert!(!(s1.denotes_f64(x) && s2.denotes_f64(x)));
        }
        other => assert!(matches!(other, Schema::Empty)),
    }
}
