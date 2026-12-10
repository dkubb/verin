//! Quarantined `rust_decimal::Decimal` range and scale predicates.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

use rust_decimal::Decimal;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};
use crate::primitive::numeric::RangeError;

impl Value for Decimal {}

/// Maximum unsigned 96-bit mantissa supported by `rust_decimal::Decimal`.
pub use crate::DECIMAL_MAX_MANTISSA;
/// Maximum scale supported by `rust_decimal::Decimal`.
pub use crate::DECIMAL_MAX_SCALE;

pub(crate) const fn pow10(exp: u32) -> i128 {
    let mut acc: i128 = 1;
    let mut i = 0;
    while i < exp {
        acc *= 10;
        i += 1;
    }
    acc
}

pub(crate) const fn decimal_le(a_mant: i128, a_scale: u32, b_mant: i128, b_scale: u32) -> bool {
    let a_div = pow10(a_scale);
    let b_div = pow10(b_scale);
    let a_int = a_mant / a_div;
    let b_int = b_mant / b_div;
    let a_frac = (a_mant % a_div) * pow10(DECIMAL_MAX_SCALE - a_scale);
    let b_frac = (b_mant % b_div) * pow10(DECIMAL_MAX_SCALE - b_scale);
    a_int < b_int || (a_int == b_int && a_frac <= b_frac)
}

/// Return `true` iff at least one `rust_decimal::Decimal` with
/// `scale <= max_allowed_scale` lies in the inclusive range
/// `[min_mant / 10^min_scale, max_mant / 10^max_scale]`.
pub(crate) const fn decimal_range_has_scale_witness(
    min_mant: i128,
    min_scale: u32,
    max_mant: i128,
    max_scale: u32,
    max_allowed_scale: u32,
) -> bool {
    if !decimal_le(min_mant, min_scale, max_mant, max_scale) {
        return false;
    }
    if min_scale <= max_allowed_scale || max_scale <= max_allowed_scale {
        return true;
    }
    let min_div = pow10(min_scale - max_allowed_scale);
    let min_q = min_mant / min_div;
    let lo = if min_mant % min_div > 0 { min_q + 1 } else { min_q };

    let max_div = pow10(max_scale - max_allowed_scale);
    let max_q = max_mant / max_div;
    let hi = if max_mant % max_div < 0 { max_q - 1 } else { max_q };

    lo <= hi
}

/// Compile-time gate validating that a `DecimalInRange` + `DecimalMaxScale`
/// combination is inhabited by at least one `Decimal` value.
pub struct DecimalRangeScaleGate<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
>;

impl<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
> Sealed for DecimalRangeScaleGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE, MAX_ALLOWED_SCALE>
{
}

impl<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
> Gate for DecimalRangeScaleGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE, MAX_ALLOWED_SCALE>
{
    const VALID: () = {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        force_gate::<DecimalScaleGate<MAX_ALLOWED_SCALE>>();
        assert!(
            decimal_range_has_scale_witness(
                MIN_MANT,
                MIN_SCALE,
                MAX_MANT,
                MAX_SCALE,
                MAX_ALLOWED_SCALE,
            ),
            "decimal range has no representable value within max_scale"
        );
    };
}

/// Compile-time gate validating `DecimalInRange` scales and ordering.
pub struct DecimalRangeGate<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Sealed
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
}

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Gate
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    const VALID: () = {
        assert!(
            MIN_MANT.unsigned_abs() <= DECIMAL_MAX_MANTISSA
                && MAX_MANT.unsigned_abs() <= DECIMAL_MAX_MANTISSA,
            "decimal mantissa must fit in 96 bits"
        );
        assert!(
            MIN_SCALE <= DECIMAL_MAX_SCALE && MAX_SCALE <= DECIMAL_MAX_SCALE,
            "decimal scale must be <= 28"
        );
        assert!(
            decimal_le(MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE),
            "decimal range requires MIN <= MAX"
        );
    };
}

/// Predicate requiring `min <= decimal <= max` using exact fixed-point bounds.
pub struct DecimalInRange<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    Predicate<Decimal> for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    type Error = RangeError<Decimal>;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        let min = Decimal::from_i128_with_scale(MIN_MANT, MIN_SCALE);
        let max = Decimal::from_i128_with_scale(MAX_MANT, MAX_SCALE);
        if *value < min {
            return Err(RangeError::BelowMin { value: *value });
        }
        if *value > max {
            return Err(RangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}

/// Error returned when a [`Decimal`] exceeds the allowed fractional scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecimalScaleError {
    /// Observed decimal scale (number of fractional digits).
    pub actual: u32,
}

impl Display for DecimalScaleError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "decimal scale {} exceeds allowed maximum", self.actual)
    }
}

impl Error for DecimalScaleError {}

/// Compile-time gate enforcing `MAX_SCALE <= 28`.
pub struct DecimalScaleGate<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Sealed for DecimalScaleGate<MAX_SCALE> {}

impl<const MAX_SCALE: u32> Gate for DecimalScaleGate<MAX_SCALE> {
    const VALID: () = {
        assert!(MAX_SCALE <= DECIMAL_MAX_SCALE, "decimal max_scale must be <= 28");
    };
}

/// Predicate requiring `value.scale() <= MAX_SCALE`.
pub struct DecimalMaxScale<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Predicate<Decimal> for DecimalMaxScale<MAX_SCALE> {
    type Error = DecimalScaleError;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalScaleGate<MAX_SCALE>>();
        let actual = value.scale();
        if actual > MAX_SCALE {
            return Err(DecimalScaleError { actual });
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod pow10 {
        use crate::boundary::decimal::pow10;

        #[test]
        fn computes_exact_powers_of_ten_from_zero_to_max_scale() {
            assert_eq!(pow10(0), 1);
            assert_eq!(pow10(1), 10);
            assert_eq!(pow10(2), 100);
            assert_eq!(pow10(9), 1_000_000_000);
            assert_eq!(pow10(28), 10_i128.pow(28));
        }
    }

    mod decimal_le {
        use crate::boundary::decimal::decimal_le;

        #[test]
        fn compares_same_and_cross_scale_decimals_across_all_ordering_branches() {
            // a_int < b_int
            assert!(decimal_le(1, 0, 2, 0));
            assert!(decimal_le(99, 2, 1, 0));
            // a_int > b_int
            assert!(!decimal_le(2, 0, 1, 0));
            assert!(!decimal_le(1, 0, 99, 2));
            // a_int == b_int && a_frac <= b_frac (equal and strictly less, cross-scale)
            assert!(decimal_le(1, 2, 10, 2));
            assert!(decimal_le(15, 1, 150, 2));
            assert!(decimal_le(150, 2, 15, 1));
            assert!(decimal_le(100, 2, 1, 0));
            // a_int == b_int && a_frac > b_frac
            assert!(!decimal_le(151, 2, 15, 1));
            assert!(!decimal_le(15, 1, 149, 2));
            assert!(!decimal_le(101, 2, 1, 0));
            assert!(!decimal_le(5, 1, 1, 1));
        }
    }

    mod decimal_range_has_scale_witness {
        use crate::boundary::decimal::{
            DECIMAL_MAX_MANTISSA, DecimalRangeScaleGate, decimal_range_has_scale_witness,
        };
        use crate::kernel::force_gate;

        #[test]
        fn detects_inhabited_and_uninhabited_range_scale_combinations() {
            // Inverted range is always uninhabited.
            assert!(!decimal_range_has_scale_witness(2, 0, 1, 0, 2));
            // Endpoint scale already within max_allowed_scale (both left and right).
            assert!(decimal_range_has_scale_witness(1, 2, 25, 3, 2));
            assert!(decimal_range_has_scale_witness(1, 3, 2, 2, 2));
            // Positive uninhabited range between consecutive scale-2 grid points: 0.001..=0.002.
            assert!(!decimal_range_has_scale_witness(1, 3, 2, 3, 2));
            // Positive inhabited range containing 0.01: 0.001..=0.010, and exact 0.010..=0.015.
            assert!(decimal_range_has_scale_witness(1, 3, 10, 3, 2));
            assert!(decimal_range_has_scale_witness(10, 3, 15, 3, 2));
            // Negative uninhabited range: -0.002..=-0.001 with max_scale = 2.
            assert!(!decimal_range_has_scale_witness(-2, 3, -1, 3, 2));
            // Negative inhabited range containing -0.01: -0.015..=-0.010 and -0.010..=-0.001.
            assert!(decimal_range_has_scale_witness(-15, 3, -10, 3, 2));
            assert!(decimal_range_has_scale_witness(-10, 3, -1, 3, 2));
            // Zero-crossing range containing 0: -0.001..=0.001 with max_scale = 0.
            assert!(decimal_range_has_scale_witness(-1, 3, 1, 3, 0));
            // Full 96-bit Decimal::MAX at scale 0 with max_scale = 2.
            let max_m = i128::try_from(DECIMAL_MAX_MANTISSA).unwrap();
            assert!(decimal_range_has_scale_witness(max_m, 0, max_m, 0, 2));
            // High-scale 96-bit singleton without a scale-2 witness.
            assert!(!decimal_range_has_scale_witness(max_m, 28, max_m, 28, 2));

            // Compile-time gate accepts valid inhabited combinations.
            force_gate::<DecimalRangeScaleGate<1, 3, 10, 3, 2>>();
            force_gate::<DecimalRangeScaleGate<-1, 3, 1, 3, 0>>();
        }
    }

    mod decimal_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::DecimalInRange;
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::RangeError;

                    type PriceRange = DecimalInRange<1, 2, 99_999_999, 2>;
                    type Full96BitRange = DecimalInRange<
                        -79_228_162_514_264_337_593_543_950_335,
                        0,
                        79_228_162_514_264_337_593_543_950_335,
                        0,
                    >;

                    #[test]
                    fn accepts_bounds_and_interior_and_rejects_outside() {
                        assert!(Full96BitRange::check(&Decimal::MIN).is_ok());
                        assert!(Full96BitRange::check(&Decimal::MAX).is_ok());
                        assert!(PriceRange::check(&Decimal::new(1, 2)).is_ok());
                        assert!(PriceRange::check(&Decimal::new(1_999, 2)).is_ok());
                        assert!(PriceRange::check(&Decimal::new(99_999_999, 2)).is_ok());
                        assert_eq!(
                            PriceRange::check(&Decimal::ZERO),
                            Err(RangeError::BelowMin { value: Decimal::ZERO })
                        );
                        let too_big = Decimal::new(100_000_000, 2);
                        assert_eq!(
                            PriceRange::check(&too_big),
                            Err(RangeError::AboveMax { value: too_big })
                        );
                    }
                }
            }
        }
    }

    mod decimal_scale_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::decimal::DecimalScaleError;

                #[test]
                fn formats_actual_scale_message() {
                    let err = DecimalScaleError { actual: 3 };
                    assert_eq!(format!("{err}"), "decimal scale 3 exceeds allowed maximum");
                }
            }
        }
    }

    mod decimal_max_scale {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{DecimalMaxScale, DecimalScaleError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_scale_within_limit_and_rejects_excess() {
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(19, 0)).is_ok());
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(1_999, 2)).is_ok());
                        assert_eq!(
                            DecimalMaxScale::<2>::check(&Decimal::new(19_995, 3)),
                            Err(DecimalScaleError { actual: 3 })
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
    mod pow10 {
        use proptest::prelude::*;

        use crate::boundary::decimal::{DECIMAL_MAX_SCALE, pow10};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_checked_i128_pow_including_zero(exp in 1_u32..=DECIMAL_MAX_SCALE) {
                prop_assert_eq!(pow10(0), 1);
                prop_assert_eq!(pow10(exp), 10_i128.pow(exp));
            }
        }
    }

    mod decimal_le {
        use proptest::prelude::*;
        use rust_decimal::Decimal;

        use crate::boundary::decimal::{DECIMAL_MAX_SCALE, decimal_le};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_rust_decimal_ordering_across_all_branches(
                a_mant in -1_000_000_i64..=1_000_000_i64,
                b_mant in -1_000_000_i64..=1_000_000_i64,
                a_scale in 0_u32..=6_u32,
                b_scale in 0_u32..=6_u32,
                base in 0_i64..=10_000_i64,
            ) {
                let da = Decimal::new(a_mant, a_scale);
                let db = Decimal::new(b_mant, b_scale);
                prop_assert_eq!(
                    decimal_le(i128::from(a_mant), a_scale, i128::from(b_mant), b_scale),
                    da <= db
                );
                // Deterministically hit all four comparison branches every case:
                let base128 = i128::from(base);
                prop_assert!(decimal_le(base128, 0, base128 + 1, 0));
                prop_assert!(!decimal_le(base128 + 1, 0, base128, 0));
                prop_assert!(decimal_le(base128 * 10 + 5, 1, base128 * 100 + 50, 2));
                prop_assert!(!decimal_le(base128 * 100 + 51, 2, base128 * 10 + 5, 1));
                prop_assert!(decimal_le(0, DECIMAL_MAX_SCALE, 0, 0));
            }
        }
    }

    mod decimal_range_has_scale_witness {
        use proptest::prelude::*;
        use rust_decimal::Decimal;

        use crate::boundary::decimal::{decimal_le, decimal_range_has_scale_witness};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_brute_force_grid_search_over_bounded_ranges(
                min_m in -500_i64..=500_i64,
                max_m in -500_i64..=500_i64,
                min_s in 0_u32..=3_u32,
                max_s in 0_u32..=3_u32,
                allowed in 0_u32..=2_u32,
            ) {
                let d_min = Decimal::new(min_m, min_s);
                let d_max = Decimal::new(max_m, max_s);
                let got = decimal_range_has_scale_witness(
                    i128::from(min_m),
                    min_s,
                    i128::from(max_m),
                    max_s,
                    allowed,
                );
                let expected = if decimal_le(i128::from(min_m), min_s, i128::from(max_m), max_s) {
                    // Brute-force check over all grid points k / 10^allowed in [-50_000, 50_000]:
                    let mut found = false;
                    let scale_factor = 10_i64.pow(allowed);
                    let lo_k = (min_m / 10_i64.pow(min_s)).saturating_sub(1) * scale_factor;
                    let hi_k = (max_m / 10_i64.pow(max_s)).saturating_add(1) * scale_factor;
                    for k in lo_k..=hi_k {
                        let candidate = Decimal::new(k, allowed);
                        if candidate >= d_min && candidate <= d_max {
                            found = true;
                            break;
                        }
                    }
                    found
                } else {
                    false
                };
                prop_assert_eq!(got, expected);

                // Deterministically hit all branches every case:
                prop_assert!(!decimal_range_has_scale_witness(2, 0, 1, 0, 2));
                prop_assert!(decimal_range_has_scale_witness(1, 2, 25, 3, 2));
                prop_assert!(decimal_range_has_scale_witness(1, 3, 2, 2, 2));
                prop_assert!(!decimal_range_has_scale_witness(1, 3, 2, 3, 2));
                prop_assert!(decimal_range_has_scale_witness(1, 3, 10, 3, 2));
                prop_assert!(!decimal_range_has_scale_witness(-2, 3, -1, 3, 2));
                prop_assert!(decimal_range_has_scale_witness(-10, 3, -1, 3, 2));
            }
        }
    }

    mod decimal_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use proptest::prelude::*;
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::DecimalInRange;
                    use crate::kernel::Predicate;
                    use crate::primitive::numeric::RangeError;

                    type PriceRange = DecimalInRange<100, 2, 10_000, 2>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_below_inside_and_above_fixed_point_bounds(
                            below_cents in -10_000_i64..=99_i64,
                            in_cents in 100_i64..=10_000_i64,
                            above_cents in 10_001_i64..=100_000_i64,
                        ) {
                            let low = Decimal::new(below_cents, 2);
                            let mid = Decimal::new(in_cents, 2);
                            let high = Decimal::new(above_cents, 2);

                            prop_assert!(PriceRange::check(&Decimal::new(100, 2)).is_ok());
                            prop_assert!(PriceRange::check(&Decimal::new(10_000, 2)).is_ok());
                            prop_assert_eq!(
                                PriceRange::check(&low),
                                Err(RangeError::BelowMin { value: low })
                            );
                            prop_assert!(PriceRange::check(&mid).is_ok());
                            prop_assert_eq!(
                                PriceRange::check(&high),
                                Err(RangeError::AboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }
    }

    mod decimal_scale_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::decimal::DecimalScaleError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn embeds_actual_scale_in_display_output(actual in 0_u32..=100_u32) {
                        let rendered = format!("{}", DecimalScaleError { actual });
                        prop_assert_eq!(
                            rendered,
                            format!("decimal scale {actual} exceeds allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod decimal_max_scale {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use proptest::prelude::*;
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{
                        DECIMAL_MAX_SCALE, DecimalMaxScale, DecimalScaleError,
                    };
                    use crate::kernel::Predicate;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_scales_up_to_limit_and_rejects_above(
                            mant in -10_000_i64..=10_000_i64,
                            ok_scale in 0_u32..=2_u32,
                            bad_scale in 3_u32..=DECIMAL_MAX_SCALE,
                        ) {
                            let ok_val = Decimal::new(mant, ok_scale);
                            let bad_val = Decimal::new(mant, bad_scale);
                            prop_assert!(DecimalMaxScale::<2>::check(&Decimal::new(mant, 2)).is_ok());
                            prop_assert!(DecimalMaxScale::<2>::check(&ok_val).is_ok());
                            prop_assert_eq!(
                                DecimalMaxScale::<2>::check(&bad_val),
                                Err(DecimalScaleError { actual: bad_scale })
                            );
                        }
                    }
                }
            }
        }
    }
}
