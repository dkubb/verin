//! Quarantined IEEE-754 floating-point predicates (`f32` and `f64`).
//!
//! All predicates structurally exclude `NaN` and `±inf` before checking bounds,
//! and encode range bounds as compile-time exact rational pairs `(NUM, DEN)`.

use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, force_gate};

/// Sealed helper trait exposing finite checks and `f64` widening for `f32`/`f64`.
pub trait FloatCarrier: Sealed + Copy + Debug + Display {
    /// Minimum finite value of `Self` widened losslessly into `f64`.
    const FINITE_MIN_F64: f64;

    /// Maximum finite value of `Self` widened losslessly into `f64`.
    const FINITE_MAX_F64: f64;

    /// Returns `true` if `self` is `NaN`.
    fn is_nan(self) -> bool;

    /// Returns `true` if `self` is positive or negative infinity.
    fn is_infinite(self) -> bool;

    /// Convert to `f64` without precision loss.
    fn to_f64(self) -> f64;
}

impl Sealed for f32 {}
impl FloatCarrier for f32 {
    #[allow(clippy::cast_lossless)]
    const FINITE_MIN_F64: f64 = f32::MIN as f64;

    #[allow(clippy::cast_lossless)]
    const FINITE_MAX_F64: f64 = f32::MAX as f64;

    #[inline]
    fn is_nan(self) -> bool {
        f32::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f32::is_infinite(self)
    }

    #[inline]
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
}

impl Sealed for f64 {}
impl FloatCarrier for f64 {
    const FINITE_MIN_F64: f64 = f64::MIN;

    const FINITE_MAX_F64: f64 = f64::MAX;
    #[inline]
    fn is_nan(self) -> bool {
        f64::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f64::is_infinite(self)
    }

    #[inline]
    fn to_f64(self) -> f64 {
        self
    }
}

/// Error returned by [`Finite`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FiniteError {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
}

impl Display for FiniteError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
        }
    }
}

impl Error for FiniteError {}

/// Predicate requiring a finite floating-point value (neither `NaN` nor `±inf`).
pub struct Finite;

impl<T: FloatCarrier> Predicate<T> for Finite {
    type Error = FiniteError;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        if value.is_nan() {
            return Err(FiniteError::IsNan);
        }
        if value.is_infinite() {
            return Err(FiniteError::IsInfinite);
        }
        Ok(())
    }
}

/// Error returned by [`FloatInRange`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatRangeError<T> {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
    /// Finite value fell below the allowed inclusive minimum.
    BelowMin {
        /// Rejected value.
        value: T,
    },
    /// Finite value exceeded the allowed inclusive maximum.
    AboveMax {
        /// Rejected value.
        value: T,
    },
}

impl<T: Display> Display for FloatRangeError<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
            Self::BelowMin { value } => write!(f, "value {value} is below the allowed minimum"),
            Self::AboveMax { value } => write!(f, "value {value} exceeds the allowed maximum"),
        }
    }
}

impl<T: Debug + Display> Error for FloatRangeError<T> {}

/// Compile-time gate enforcing non-zero denominators and `MIN <= MAX` for
/// [`FloatInRange`].
pub struct FloatRangeGate<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Sealed
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
}

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Gate
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    const VALID: () = {
        assert!(MIN_DEN > 0 && MAX_DEN > 0, "float rational denominator must be > 0");
        assert!(
            (MIN_NUM as i128) * (MAX_DEN as i128) <= (MAX_NUM as i128) * (MIN_DEN as i128),
            "float range requires MIN <= MAX"
        );
    };
}

/// Predicate requiring a finite float in `[MIN_NUM / MIN_DEN, MAX_NUM / MAX_DEN]`.
pub struct FloatInRange<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> Predicate<T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    type Error = FloatRangeError<T>;

    #[inline]
    #[allow(clippy::cast_precision_loss)]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>>();
        if value.is_nan() {
            return Err(FloatRangeError::IsNan);
        }
        if value.is_infinite() {
            return Err(FloatRangeError::IsInfinite);
        }
        let v = value.to_f64();
        let min = (MIN_NUM as f64) / (MIN_DEN as f64);
        let max = (MAX_NUM as f64) / (MAX_DEN as f64);
        if v < min {
            return Err(FloatRangeError::BelowMin { value: *value });
        }
        if v > max {
            return Err(FloatRangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod f32 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_nan_from_finite_and_infinite_f32() {
                    assert!(FloatCarrier::is_nan(core::primitive::f32::NAN));
                    assert!(!FloatCarrier::is_nan(0.0_f32));
                    assert!(!FloatCarrier::is_nan(core::primitive::f32::INFINITY));
                    assert!(!FloatCarrier::is_nan(core::primitive::f32::NEG_INFINITY));
                }
            }

            pub(super) mod is_infinite {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_infinities_from_finite_and_nan_f32() {
                    assert!(FloatCarrier::is_infinite(core::primitive::f32::INFINITY));
                    assert!(FloatCarrier::is_infinite(core::primitive::f32::NEG_INFINITY));
                    assert!(!FloatCarrier::is_infinite(0.0_f32));
                    assert!(!FloatCarrier::is_infinite(core::primitive::f32::NAN));
                }
            }

            pub(super) mod to_f64 {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn widens_f32_losslessly_to_f64() {
                    assert_eq!(FloatCarrier::to_f64(0.25_f32).to_bits(), 0.25_f64.to_bits());
                    assert_eq!(FloatCarrier::to_f64(-1.5_f32).to_bits(), (-1.5_f64).to_bits());
                    assert!(FloatCarrier::to_f64(core::primitive::f32::NAN).is_nan());
                }
            }
        }
    }

    mod f64 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_nan_from_finite_and_infinite_f64() {
                    assert!(FloatCarrier::is_nan(core::primitive::f64::NAN));
                    assert!(!FloatCarrier::is_nan(0.0_f64));
                    assert!(!FloatCarrier::is_nan(core::primitive::f64::INFINITY));
                    assert!(!FloatCarrier::is_nan(core::primitive::f64::NEG_INFINITY));
                }
            }

            pub(super) mod is_infinite {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_infinities_from_finite_and_nan_f64() {
                    assert!(FloatCarrier::is_infinite(core::primitive::f64::INFINITY));
                    assert!(FloatCarrier::is_infinite(core::primitive::f64::NEG_INFINITY));
                    assert!(!FloatCarrier::is_infinite(0.0_f64));
                    assert!(!FloatCarrier::is_infinite(core::primitive::f64::NAN));
                }
            }

            pub(super) mod to_f64 {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn returns_f64_identity_bit_for_bit() {
                    assert_eq!(FloatCarrier::to_f64(0.5_f64).to_bits(), 0.5_f64.to_bits());
                    assert_eq!(FloatCarrier::to_f64(-0.0_f64).to_bits(), (-0.0_f64).to_bits());
                    assert!(FloatCarrier::to_f64(core::primitive::f64::NAN).is_nan());
                }
            }
        }
    }

    mod finite_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::float::FiniteError;

                #[test]
                fn formats_nan_and_infinite_messages() {
                    assert_eq!(
                        format!("{}", FiniteError::IsNan),
                        "floating-point value must not be NaN"
                    );
                    assert_eq!(
                        format!("{}", FiniteError::IsInfinite),
                        "floating-point value must be finite"
                    );
                }
            }
        }
    }

    mod finite {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use crate::boundary::float::{Finite, FiniteError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_finite_and_rejects_nan_and_infinities() {
                        assert!(Finite::check(&0.5_f32).is_ok());
                        assert!(Finite::check(&-0.0_f64).is_ok());
                        assert_eq!(
                            Finite::check(&core::primitive::f32::NAN),
                            Err(FiniteError::IsNan)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f64::NAN),
                            Err(FiniteError::IsNan)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f32::INFINITY),
                            Err(FiniteError::IsInfinite)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f64::NEG_INFINITY),
                            Err(FiniteError::IsInfinite)
                        );
                    }
                }
            }
        }
    }

    mod float_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::float::FloatRangeError;

                #[test]
                fn formats_all_four_error_variants() {
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f64>::IsNan),
                        "floating-point value must not be NaN"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f64>::IsInfinite),
                        "floating-point value must be finite"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::BelowMin { value: -1.0_f64 }),
                        "value -1 is below the allowed minimum"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::AboveMax { value: 2.0_f64 }),
                        "value 2 exceeds the allowed maximum"
                    );
                }
            }
        }
    }

    mod float_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use crate::boundary::float::{FloatInRange, FloatRangeError};
                    use crate::kernel::Predicate;

                    type UnitInterval = FloatInRange<0, 1, 1, 1>;
                    type QuarterToThreeQuarters = FloatInRange<1, 4, 3, 4>;

                    #[test]
                    fn accepts_inclusive_bounds_and_rejects_nan_inf_and_out_of_range() {
                        assert!(UnitInterval::check(&0.0_f64).is_ok());
                        assert!(UnitInterval::check(&0.5_f64).is_ok());
                        assert!(UnitInterval::check(&1.0_f64).is_ok());
                        assert!(UnitInterval::check(&0.0_f32).is_ok());
                        assert!(UnitInterval::check(&1.0_f32).is_ok());

                        assert_eq!(
                            UnitInterval::check(&core::primitive::f64::NAN),
                            Err(FloatRangeError::IsNan)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f32::NAN),
                            Err(FloatRangeError::IsNan)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f64::NEG_INFINITY),
                            Err(FloatRangeError::IsInfinite)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f32::INFINITY),
                            Err(FloatRangeError::IsInfinite)
                        );
                        assert_eq!(
                            UnitInterval::check(&-0.1_f64),
                            Err(FloatRangeError::BelowMin { value: -0.1_f64 })
                        );
                        assert_eq!(
                            UnitInterval::check(&1.1_f64),
                            Err(FloatRangeError::AboveMax { value: 1.1_f64 })
                        );
                        assert!(QuarterToThreeQuarters::check(&0.25_f64).is_ok());
                        assert!(QuarterToThreeQuarters::check(&0.75_f64).is_ok());
                        assert_eq!(
                            QuarterToThreeQuarters::check(&0.24_f32),
                            Err(FloatRangeError::BelowMin { value: 0.24_f32 })
                        );
                        assert_eq!(
                            QuarterToThreeQuarters::check(&0.76_f32),
                            Err(FloatRangeError::AboveMax { value: 0.76_f32 })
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
    mod f32 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f32_is_nan(x in any::<core::primitive::f32>()) {
                        prop_assert_eq!(FloatCarrier::is_nan(x), x.is_nan());
                        prop_assert!(FloatCarrier::is_nan(core::primitive::f32::NAN));
                    }
                }
            }

            pub(super) mod is_infinite {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f32_is_infinite(x in any::<core::primitive::f32>()) {
                        prop_assert_eq!(FloatCarrier::is_infinite(x), x.is_infinite());
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f32::INFINITY));
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f32::NEG_INFINITY));
                    }
                }
            }

            pub(super) mod to_f64 {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_f64_from_bit_for_bit(x in any::<core::primitive::f32>()) {
                        let widened = FloatCarrier::to_f64(x);
                        if x.is_nan() {
                            prop_assert!(widened.is_nan());
                        } else {
                            prop_assert_eq!(
                                widened.to_bits(),
                                core::primitive::f64::from(x).to_bits()
                            );
                        }
                    }
                }
            }
        }
    }

    mod f64 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f64_is_nan(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::is_nan(x), x.is_nan());
                        prop_assert!(FloatCarrier::is_nan(core::primitive::f64::NAN));
                    }
                }
            }

            pub(super) mod is_infinite {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f64_is_infinite(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::is_infinite(x), x.is_infinite());
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f64::INFINITY));
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f64::NEG_INFINITY));
                    }
                }
            }

            pub(super) mod to_f64 {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn preserves_exact_bit_pattern(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::to_f64(x).to_bits(), x.to_bits());
                    }
                }
            }
        }
    }

    mod finite_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::float::FiniteError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_variants_deterministically(is_nan in any::<bool>()) {
                        let _ = is_nan;
                        prop_assert_eq!(
                            format!("{}", FiniteError::IsNan),
                            "floating-point value must not be NaN"
                        );
                        prop_assert_eq!(
                            format!("{}", FiniteError::IsInfinite),
                            "floating-point value must be finite"
                        );
                    }
                }
            }
        }
    }

    mod finite {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use proptest::prelude::*;

                    use crate::boundary::float::{Finite, FiniteError};
                    use crate::kernel::Predicate;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_finite_nan_and_infinities_for_f32_and_f64(
                            x32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
                            x64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::finite_strategy(),
                        ) {
                            prop_assert!(Finite::check(&x32).is_ok());
                            prop_assert!(Finite::check(&x64).is_ok());
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f32::NAN),
                                Err(FiniteError::IsNan)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f64::NAN),
                                Err(FiniteError::IsNan)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f32::INFINITY),
                                Err(FiniteError::IsInfinite)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f64::NEG_INFINITY),
                                Err(FiniteError::IsInfinite)
                            );
                        }
                    }
                }
            }
        }
    }

    mod float_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::float::FloatRangeError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn renders_all_four_variants_consistently(
                        low in -1_000.0_f64..=0.0_f64,
                        high in 1.0_f64..=1_000.0_f64,
                    ) {
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f64>::IsNan),
                            "floating-point value must not be NaN"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f64>::IsInfinite),
                            "floating-point value must be finite"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::BelowMin { value: low }),
                            format!("value {low} is below the allowed minimum")
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::AboveMax { value: high }),
                            format!("value {high} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod float_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use proptest::prelude::*;

                    use crate::boundary::float::{FloatInRange, FloatRangeError};
                    use crate::kernel::Predicate;

                    type UnitInterval = FloatInRange<0, 1, 1, 1>;
                    type HalfToFiveHalves = FloatInRange<1, 2, 5, 2>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_nan_inf_below_inside_and_above_for_f32_and_f64(
                            low64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, -0.000_1),
                            in64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(0.0, 1.0),
                            high64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(1.000_1, 1_000.0),
                            low32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, -0.001),
                            in32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(0.0, 1.0),
                            high32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(1.001, 1_000.0),
                        ) {
                            prop_assert!(UnitInterval::check(&0.0_f64).is_ok());
                            prop_assert!(UnitInterval::check(&1.0_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&0.5_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&2.5_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&0.49_f64).is_err());
                            prop_assert!(HalfToFiveHalves::check(&2.51_f64).is_err());
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f64::NAN),
                                Err(FloatRangeError::IsNan)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f64::INFINITY),
                                Err(FloatRangeError::IsInfinite)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&low64),
                                Err(FloatRangeError::BelowMin { value: low64 })
                            );
                            prop_assert!(UnitInterval::check(&in64).is_ok());
                            prop_assert_eq!(
                                UnitInterval::check(&high64),
                                Err(FloatRangeError::AboveMax { value: high64 })
                            );

                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f32::NAN),
                                Err(FloatRangeError::IsNan)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f32::NEG_INFINITY),
                                Err(FloatRangeError::IsInfinite)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&low32),
                                Err(FloatRangeError::BelowMin { value: low32 })
                            );
                            prop_assert!(UnitInterval::check(&in32).is_ok());
                            prop_assert_eq!(
                                UnitInterval::check(&high32),
                                Err(FloatRangeError::AboveMax { value: high32 })
                            );
                        }
                    }
                }
            }
        }
    }
}
