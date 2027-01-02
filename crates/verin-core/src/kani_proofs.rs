//! Kani (CBMC) bit-precise bounded model checking harnesses.
//!
//! Complements Verus by proving IEEE-754 floating-point (`Finite`, `FloatInRange`),
//! `core::time::Duration` (`DurationInRange`, `DurationAtLeast`,
//! `DurationAtMost`), RFC 9562 `uuid::Uuid` (`UuidVersion`,
//! `parse_uuid_version`), `rust_decimal::Decimal` (`decimal_le` differential
//! parity), and `chrono::NaiveDate` (`ymd_to_ce_days` differential parity)
//! invariants across bit patterns with zero assumptions.

use core::time::Duration;

use crate::algebra::Schema;
use crate::boundary::float::{
    Finite, FiniteError, FloatInRange, FloatRangeError, f32_inward_bounds,
};
use crate::kernel::{Predicate, Refined};
use crate::primitive::{
    DurationAboveMax, DurationAtLeast, DurationAtMost, DurationBelowMin, DurationInRange,
    DurationRangeError,
};

#[kani::proof]
fn kani_finite_f32_all_bit_patterns() {
    let x: f32 = kani::any();
    match Finite::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(!x.is_nan());
            assert!(!x.is_infinite());
            assert!(x.to_bits() != (-0.0_f32).to_bits());
        }
        Err(FiniteError::IsNan) => assert!(x.is_nan()),
        Err(FiniteError::IsInfinite) => assert!(x.is_infinite()),
        Err(FiniteError::IsNegZero) => assert!(x.to_bits() == (-0.0_f32).to_bits()),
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
            assert!(x.to_bits() != (-0.0_f64).to_bits());
        }
        Err(FiniteError::IsNan) => assert!(x.is_nan()),
        Err(FiniteError::IsInfinite) => assert!(x.is_infinite()),
        Err(FiniteError::IsNegZero) => assert!(x.to_bits() == (-0.0_f64).to_bits()),
    }
}

#[kani::proof]
fn kani_float_in_range_f32_unit_interval_all_bit_patterns() {
    let x: f32 = kani::any();
    type UnitF32 = FloatInRange<0, 1, 1, 1>;
    match UnitF32::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x.to_bits() != (-0.0_f32).to_bits());
            assert!(x >= 0.0_f32 && x <= 1.0_f32);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::IsNegZero) => assert!(x.to_bits() == (-0.0_f32).to_bits()),
        Err(FloatRangeError::BelowMin { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && value < 0.0_f32);
            assert!(bound.to_bits() == 0.0_f64.to_bits());
            assert!(effective_f32.is_none());
        }
        Err(FloatRangeError::AboveMax { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && value > 1.0_f32);
            assert!(bound.to_bits() == 1.0_f64.to_bits());
            assert!(effective_f32.is_none());
        }
    }
    // Verify `-0.0` is strictly rejected.
    assert_eq!(UnitF32::check(&-0.0_f32), Err(FloatRangeError::IsNegZero));
}

#[kani::proof]
fn kani_float_in_range_f32_non_dyadic_all_bit_patterns() {
    let x: f32 = kani::any();
    type ZeroToTenth = FloatInRange<0, 1, 1, 10>;
    let hi_tenth: f64 = 1.0_f64 / 10.0_f64;
    match ZeroToTenth::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x.to_bits() != (-0.0_f32).to_bits());
            assert!(f64::from(x) >= 0.0_f64 && f64::from(x) <= hi_tenth);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::IsNegZero) => assert!(x.to_bits() == (-0.0_f32).to_bits()),
        Err(FloatRangeError::BelowMin { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && f64::from(value) < 0.0_f64);
            assert!(bound.to_bits() == 0.0_f64.to_bits());
            assert!(effective_f32.is_none());
        }
        Err(FloatRangeError::AboveMax { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && f64::from(value) > hi_tenth);
            assert!(bound.to_bits() == hi_tenth.to_bits());
            assert!(effective_f32 == Some(0.1_f32.next_down()));
        }
    }

    type TenthToThreeTenths = FloatInRange<1, 10, 3, 10>;
    let lo_tenth: f64 = 1.0_f64 / 10.0_f64;
    let hi_three_tenths: f64 = 3.0_f64 / 10.0_f64;
    match TenthToThreeTenths::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x.to_bits() != (-0.0_f32).to_bits());
            assert!(f64::from(x) >= lo_tenth && f64::from(x) <= hi_three_tenths);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::IsNegZero) => assert!(x.to_bits() == (-0.0_f32).to_bits()),
        Err(FloatRangeError::BelowMin { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && f64::from(value) < lo_tenth);
            assert!(bound.to_bits() == lo_tenth.to_bits());
            assert!(effective_f32 == Some(0.1_f32));
        }
        Err(FloatRangeError::AboveMax { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && f64::from(value) > hi_three_tenths);
            assert!(bound.to_bits() == hi_three_tenths.to_bits());
            assert!(effective_f32 == Some(0.299_999_98_f32));
        }
    }
}

#[kani::proof]
fn kani_float_in_range_f64_signed_rational_all_bit_patterns() {
    let x: f64 = kani::any();
    // [-1.5, 2.25] = [-3/2, 9/4] (exact binary rationals)
    type SignedF64 = FloatInRange<-3, 2, 9, 4>;
    match SignedF64::check(&x) {
        Ok(()) => {
            assert!(x.is_finite());
            assert!(x.to_bits() != (-0.0_f64).to_bits());
            assert!(x >= -1.5_f64 && x <= 2.25_f64);
        }
        Err(FloatRangeError::IsNan) => assert!(x.is_nan()),
        Err(FloatRangeError::IsInfinite) => assert!(x.is_infinite()),
        Err(FloatRangeError::IsNegZero) => assert!(x.to_bits() == (-0.0_f64).to_bits()),
        Err(FloatRangeError::BelowMin { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && value < -1.5_f64);
            assert!(bound.to_bits() == (-1.5_f64).to_bits());
            assert!(effective_f32.is_none());
        }
        Err(FloatRangeError::AboveMax { value, bound, effective_f32 }) => {
            assert!(value.to_bits() == x.to_bits());
            assert!(value.is_finite() && value > 2.25_f64);
            assert!(bound.to_bits() == 2.25_f64.to_bits());
            assert!(effective_f32.is_none());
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
        Err(DurationRangeError::BelowMin { value }) => {
            assert!(value == d && nanos < MIN);
            assert!(
                DurationInRange::<MIN, MAX>::check(&d)
                    == Err(DurationRangeError::BelowMin { value: d })
            );
        }
        Err(DurationRangeError::AboveMax { value }) => {
            assert!(value == d && nanos > MAX);
            assert!(
                DurationInRange::<MIN, MAX>::check(&d)
                    == Err(DurationRangeError::AboveMax { value: d })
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
        Err(DurationBelowMin { value }) => {
            assert!(value == d && nanos < BOUND);
            assert!(DurationAtLeast::<BOUND>::check(&d) == Err(DurationBelowMin { value: d }));
        }
    }

    match Refined::<Duration, DurationAtMost<BOUND>>::const_try_new(d) {
        Ok(r) => {
            assert!(*r.as_inner() == d && nanos <= BOUND);
            assert!(DurationAtMost::<BOUND>::check(&d).is_ok());
        }
        Err(DurationAboveMax { value }) => {
            assert!(value == d && nanos > BOUND);
            assert!(DurationAtMost::<BOUND>::check(&d) == Err(DurationAboveMax { value: d }));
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
fn kani_parse_uuid_version_canonical_all_versions() {
    use crate::boundary::uuid::{UUID_STR_LEN, check_uuid_version_bytes, parse_uuid_version};

    // Every canonical lowercase or uppercase 36-byte hyphenated UUID string
    // (all 2^128 byte patterns) agrees 1:1 with check_uuid_version_bytes
    // across all 7 RFC 9562 versions.
    let bytes: [u8; 16] = kani::any();
    let u = uuid::Uuid::from_bytes(bytes);
    let mut buf = [0u8; UUID_STR_LEN];
    let s: &str = if kani::any() {
        u.hyphenated().encode_lower(&mut buf)
    } else {
        u.hyphenated().encode_upper(&mut buf)
    };
    let ver_sel: u8 = kani::any::<u8>() % 7;
    macro_rules! check_ver {
        ($v:literal) => {
            match (parse_uuid_version::<$v>(s), check_uuid_version_bytes::<$v>(&bytes)) {
                (Ok(refined), Ok(())) => assert!(*refined.as_inner().as_bytes() == bytes),
                (Err(e1), Err(e2)) => assert!(e1 == e2),
                _ => panic!("parse_uuid_version disagreed with check_uuid_version_bytes"),
            }
        };
    }
    match ver_sel {
        0 => check_ver!(1),
        1 => check_ver!(3),
        2 => check_ver!(4),
        3 => check_ver!(5),
        4 => check_ver!(6),
        5 => check_ver!(7),
        _ => check_ver!(8),
    }
}

#[cfg(feature = "uuid")]
#[kani::proof]
#[kani::unwind(34)]
fn kani_parse_uuid_version_symbolic_corruption() {
    use crate::boundary::uuid::{UUID_STR_LEN, UuidVersionError, parse_uuid_version};

    // 1. Any wrong length (0..=35 or 37..=40) always yields InvalidFormat.
    const PAD: &str = "0000000000000000000000000000000000000000";
    let bad_len: usize = usize::from(kani::any::<u8>()) % (PAD.len() + 1);
    if bad_len != UUID_STR_LEN {
        assert!(parse_uuid_version::<7>(&PAD[..bad_len]) == Err(UuidVersionError::InvalidFormat));
    }

    // 2. Any single-byte ASCII corruption at a symbolic slot `0..36` with a
    //    non-hyphen byte at a hyphen slot or a non-hex byte at a hex slot
    //    always yields InvalidFormat.
    const BASE: &str = "0195f1a2-0000-7000-8000-000000000000";
    let pos: usize = usize::from(kani::any::<u8>()) % UUID_STR_LEN;
    let bad_byte: u8 = kani::any::<u8>() & 0x7f;
    let is_hyphen_slot = pos == 8 || pos == 13 || pos == 18 || pos == 23;
    let is_corrupt = if is_hyphen_slot { bad_byte != b'-' } else { !bad_byte.is_ascii_hexdigit() };
    if is_corrupt {
        let mut s = alloc::string::String::with_capacity(UUID_STR_LEN);
        s.push_str(&BASE[..pos]);
        s.push(char::from(bad_byte));
        s.push_str(&BASE[pos + 1..]);
        assert!(parse_uuid_version::<7>(&s) == Err(UuidVersionError::InvalidFormat));
    }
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

#[cfg(feature = "decimal")]
#[kani::proof]
#[kani::unwind(4)]
fn kani_decimal_le_matches_rust_decimal_cmp() {
    use rust_decimal::Decimal;

    use crate::boundary::decimal::{DecimalScale, decimal_le};

    let a_mant = i128::from(kani::any::<i16>());
    let b_mant = i128::from(kani::any::<i16>());
    let a_s: u32 = u32::from(kani::any::<u8>()) % 3;
    let b_s: u32 = u32::from(kani::any::<u8>()) % 3;
    let scales = (DecimalScale::try_new(a_s), DecimalScale::try_new(b_s));
    assert!(matches!(scales, (Ok(_), Ok(_))));
    if let (Ok(a_scale), Ok(b_scale)) = scales {
        let lhs = Decimal::from_i128_with_scale(a_mant, a_s);
        let rhs = Decimal::from_i128_with_scale(b_mant, b_s);
        assert!(decimal_le(a_mant, a_scale, b_mant, b_scale) == (lhs <= rhs));
    }
}

#[cfg(feature = "decimal")]
#[kani::proof]
#[kani::unwind(30)]
fn kani_decimal_le_extreme_96bit_matches_rust_decimal_cmp() {
    use rust_decimal::Decimal;

    use crate::boundary::decimal::{DecimalScale, decimal_le};

    const MAX_96: i128 = (1_i128 << 96) - 1;
    const CORNERS: [i128; 9] = [
        -MAX_96,
        -(MAX_96 - 1),
        -10_000_000_000_000_000_000_000_000_000,
        -1,
        0,
        1,
        10_000_000_000_000_000_000_000_000_000,
        MAX_96 - 1,
        MAX_96,
    ];
    const SCALES: [u32; 4] = [0, 1, 14, 28];
    let a_mant = CORNERS[usize::from(kani::any::<u8>()) % CORNERS.len()];
    let b_mant = CORNERS[usize::from(kani::any::<u8>()) % CORNERS.len()];
    let a_s = SCALES[usize::from(kani::any::<u8>()) % SCALES.len()];
    let b_s = SCALES[usize::from(kani::any::<u8>()) % SCALES.len()];
    let scales = (DecimalScale::try_new(a_s), DecimalScale::try_new(b_s));
    assert!(matches!(scales, (Ok(_), Ok(_))));
    if let (Ok(a_scale), Ok(b_scale)) = scales {
        let lhs = Decimal::from_i128_with_scale(a_mant, a_s);
        let rhs = Decimal::from_i128_with_scale(b_mant, b_s);
        assert!(decimal_le(a_mant, a_scale, b_mant, b_scale) == (lhs <= rhs));
    }
}

#[cfg(feature = "chrono")]
#[kani::proof]
fn kani_ymd_to_ce_days_matches_chrono_naive_date() {
    use chrono::{Datelike, NaiveDate};

    use crate::boundary::date::ymd_to_ce_days;

    let year: i32 = kani::any();
    let month: u32 = u32::from(kani::any::<u8>()) % 16;
    let day: u32 = u32::from(kani::any::<u8>()) % 36;
    if (-400..=400).contains(&year)
        || (-262_143..=-262_142).contains(&year)
        || (262_141..=262_142).contains(&year)
    {
        let ours = ymd_to_ce_days(year, month, day);
        let theirs = NaiveDate::from_ymd_opt(year, month, day).map(|d| d.num_days_from_ce());
        assert!(ours == theirs);
    }
}

#[kani::proof]
fn kani_rational_to_f64_exact_no_double_rounding() {
    use core::num::NonZeroU64;

    use crate::boundary::float::rational_to_f64_exact;

    // 1. Exact agreement on the high-precision dyadic 59031/65536 = 0.9007415771484375.
    let dyadic_den = NonZeroU64::new(10_000_000_000_000_000).unwrap();
    let got = rational_to_f64_exact(9_007_415_771_484_375, dyadic_den);
    assert!(got.to_bits() == 0.900_741_577_148_437_5_f64.to_bits());

    // 2. Exhaustive symbolic bit-for-bit agreement with IEEE-754 single-rounded division
    //    over all signed 4-bit numerators (-15..=15) and non-zero 4-bit denominators (1..=15).
    let num: i64 = kani::any();
    let den_raw: u64 = kani::any();
    if let Some(den) = NonZeroU64::new(den_raw) {
        if num >= -15 && num <= 15 && den_raw <= 15 {
            #[allow(clippy::cast_precision_loss)]
            let reference = (num as f64) / (den_raw as f64);
            assert!(rational_to_f64_exact(num, den).to_bits() == reference.to_bits());
        }
    }
}
