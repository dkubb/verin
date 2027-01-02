//! Integration tests for S6 quarantined foreign-carrier domain macros.

/// Finite unconstrained float.
#[verin::domain(finite)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FiniteF64(f64);

/// Bounded float in `0.0..=1.0`.
#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitFloat(f64);

#[test]
fn float_domain_macros() {
    let f = FiniteF64::try_from(3.5).unwrap();
    assert_eq!(*f.as_inner(), 3.5);
    assert_eq!(*f.as_ref(), 3.5);
    assert_eq!(*<FiniteF64 as core::borrow::Borrow<f64>>::borrow(&f), 3.5);
    assert_eq!(f.to_string(), "3.5");
    assert_eq!("3.5".parse::<FiniteF64>().unwrap(), f);
    assert!(matches!("not-a-float".parse::<FiniteF64>(), Err(verin::ParseError::Parse(_))));
    assert!(matches!("NaN".parse::<FiniteF64>(), Err(verin::ParseError::Parse(_))));
    assert!(matches!("inf".parse::<FiniteF64>(), Err(verin::ParseError::Parse(_))));
    assert_eq!(FiniteF64::try_new(f64::NAN), Err(FiniteF64Error::IsNan));
    assert_eq!(FiniteF64::try_new(f64::INFINITY), Err(FiniteF64Error::IsInfinite));
    assert_eq!(FiniteF64::try_new(-0.0), Err(FiniteF64Error::IsNegZero));

    let u = UnitFloat::try_new(0.25).unwrap();
    assert_eq!(*u.as_inner(), 0.25);
    assert_eq!(*<UnitFloat as core::borrow::Borrow<f64>>::borrow(&u), 0.25);
    assert_eq!("0.25".parse::<UnitFloat>().unwrap(), u);
    assert!(matches!("oops".parse::<UnitFloat>(), Err(verin::ParseError::Parse(_))));
    assert_eq!(
        "1.5".parse::<UnitFloat>(),
        Err(verin::ParseError::Domain(UnitFloatError::AboveMax { value: 1.5 }))
    );
    assert_eq!(UnitFloat::try_new(-0.1), Err(UnitFloatError::BelowMin { value: -0.1 }));
    assert_eq!(UnitFloat::try_new(1.5), Err(UnitFloatError::AboveMax { value: 1.5 }));

    // High-precision dyadic 59031/65536 = 0.9007415771484375 must not double-round 1 ULP high.
    #[verin::domain(0.0..=0.9007415771484375)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct DyadicCap(f64);

    #[verin::domain(0.9007415771484375..=0.9007415771484375)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct DyadicSingletonF64(f64);

    #[verin::domain(0.9007415771484375..=0.9007415771484375)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct DyadicSingletonF32(f32);

    assert!(DyadicCap::try_new(0.900_741_577_148_437_5).is_ok());
    assert_eq!(
        DyadicCap::try_new(0.900_741_577_148_437_6),
        Err(DyadicCapError::AboveMax { value: 0.900_741_577_148_437_6 })
    );
    assert!(DyadicSingletonF64::try_new(0.900_741_577_148_437_5).is_ok());
    assert_eq!(
        DyadicSingletonF64::try_new(0.900_741_577_148_437_6),
        Err(DyadicSingletonF64Error::AboveMax { value: 0.900_741_577_148_437_6 })
    );
    assert!(DyadicSingletonF32::try_new(59_031.0_f32 / 65_536.0_f32).is_ok());
    assert_eq!(
        <DyadicSingletonF64 as verin::DomainType>::schema(),
        verin::Schema::FloatInterval { min: 0.900_741_577_148_437_5, max: 0.900_741_577_148_437_5 }
    );
    #[cfg(feature = "serde")]
    {
        assert!(serde_json::from_str::<DyadicCap>("0.9007415771484375").is_ok());
        assert!(serde_json::from_str::<DyadicCap>("0.9007415771484376").is_err());
    }

    // Undotted float suffixes (including negative `-1f64`, `1f32`) must classify
    // as float ranges rather than duration literals or invalid integer suffixes.
    #[verin::domain(-1f64..=2.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct NegUndottedF64(f64);

    // Integer-literal bounds on f64 and f32 route directly to `FloatInRange`.
    #[verin::domain(0..=1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct IntBoundF64(f64);

    #[verin::domain(-2..=3)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct IntBoundF32(f32);

    assert_eq!(*IntBoundF64::try_new(0.5).unwrap().as_inner(), 0.5);
    assert_eq!(IntBoundF64::try_new(-0.1), Err(IntBoundF64Error::BelowMin { value: -0.1 }));
    assert_eq!(IntBoundF64::try_new(1.1), Err(IntBoundF64Error::AboveMax { value: 1.1 }));
    assert_eq!(IntBoundF64::try_new(f64::NAN), Err(IntBoundF64Error::IsNan));
    assert_eq!(*IntBoundF32::try_new(-2.0).unwrap().as_inner(), -2.0);
    assert_eq!(*IntBoundF32::try_new(3.0).unwrap().as_inner(), 3.0);
    assert_eq!(IntBoundF32::try_new(3.5), Err(IntBoundF32Error::AboveMax { value: 3.5 }));

    #[verin::domain(1f32..=2.5)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct PosUndottedF32(f32);

    #[verin::domain(-1f32..=1f32)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct BothUndottedF32(f32);

    assert!(NegUndottedF64::try_new(-1.0).is_ok());
    assert!(NegUndottedF64::try_new(2.0).is_ok());
    assert!(NegUndottedF64::try_new(-1.1).is_err());
    assert!(PosUndottedF32::try_new(1.0).is_ok());
    assert!(PosUndottedF32::try_new(0.9).is_err());
    assert!(BothUndottedF32::try_new(0.0).is_ok());
    assert!(BothUndottedF32::try_new(-1.5).is_err());

    // Shadowed `f64 as f32` must be resolved by Rust's FloatCarrierRangeGate, not syntactic `f32`.
    {
        use core::primitive::f64 as f32;

        #[verin::domain(0.1..=0.1)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct ValidF64ViaF32Alias(f32);

        assert!(ValidF64ViaF32Alias::try_new(0.1_f64).is_ok());
    }
}

#[test]
fn suffixed_float_bounds_support_aliases_and_shadowed_primitives() {
    type Real = f64;

    #[deprecated]
    type DepReal = f64;

    #[verin::domain(1.0f64..=5.0f64)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct SuffixedAlias(Real);

    #[allow(deprecated)]
    #[verin::domain(1.0f64..=5.0f64)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct SuffixedDepAlias(DepReal);

    assert!(SuffixedAlias::try_new(3.0).is_ok());
    assert!(SuffixedDepAlias::try_new(3.0).is_ok());

    {
        use core::primitive::f64 as f32;

        #[verin::domain(1.0f64..=5.0f64)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct SuffixedF64ViaF32Alias(f32);

        assert!(SuffixedF64ViaF32Alias::try_new(2.5_f64).is_ok());
    }
}

#[cfg(feature = "decimal")]
#[test]
fn decimal_domain_macros() {
    use rust_decimal::Decimal;

    #[verin::domain(0.01..=100.00, max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(Decimal);

    #[verin::domain(max_scale = 3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Rate(Decimal);

    assert_eq!(*Price::try_new(Decimal::new(999, 2)).unwrap().as_inner(), Decimal::new(999, 2));
    assert_eq!(*"9.99".parse::<Price>().unwrap().as_inner(), Decimal::new(999, 2));
    assert!(matches!("bad-dec".parse::<Price>(), Err(verin::ParseError::Parse(_))));
    assert_eq!(
        "0.00".parse::<Price>(),
        Err(verin::ParseError::Domain(PriceError::BelowMin { value: Decimal::new(0, 2) }))
    );
    assert_eq!(
        "1.234".parse::<Price>(),
        Err(verin::ParseError::Domain(PriceError::ScaleExceedsMax { actual: 3 }))
    );
    assert_eq!(Price::try_new(Decimal::ZERO), Err(PriceError::BelowMin { value: Decimal::ZERO }));
    assert_eq!(
        Price::try_new(Decimal::new(10_001, 2)),
        Err(PriceError::AboveMax { value: Decimal::new(10_001, 2) })
    );
    assert_eq!(
        Price::try_new(Decimal::new(1_005, 3)),
        Err(PriceError::ScaleExceedsMax { actual: 3 })
    );

    assert!(Rate::try_new(Decimal::new(123, 3)).is_ok());
    assert_eq!(Rate::try_new(Decimal::new(1234, 4)), Err(RateError::ScaleExceedsMax { actual: 4 }));
}

#[cfg(feature = "decimal")]
#[test]
fn decimal_max_scale_ignores_trailing_zeros() {
    use rust_decimal::Decimal;

    #[verin::domain(max_scale = 0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WholeDecimal(Decimal);

    #[verin::domain(max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CentsDecimal(Decimal);

    #[verin::domain(0.00..=100.00, max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct BoundedCents(Decimal);

    assert_eq!(WholeDecimal::try_new(Decimal::from(1)).unwrap().into_inner(), Decimal::ONE);
    let one_point_zero = Decimal::new(10, 1);
    let whole_one = WholeDecimal::try_new(one_point_zero).unwrap();
    assert_eq!(*whole_one.as_inner(), Decimal::ONE);
    assert_eq!(whole_one.as_inner().scale(), 1);
    let one_padded_28 =
        WholeDecimal::try_new(Decimal::from_i128_with_scale(10_i128.pow(28), 28)).unwrap();
    assert_eq!(*one_padded_28.as_inner(), Decimal::ONE);
    assert_eq!(one_padded_28.as_inner().scale(), 28);
    assert_eq!(
        WholeDecimal::try_new(Decimal::new(15, 1)),
        Err(WholeDecimalError::ScaleExceedsMax { actual: 1 })
    );
    assert_eq!(
        WholeDecimal::try_new(Decimal::new(150, 2)),
        Err(WholeDecimalError::ScaleExceedsMax { actual: 1 })
    );

    let trailing = "1.230".parse::<Decimal>().unwrap();
    let cents = CentsDecimal::try_new(trailing).unwrap();
    assert_eq!(*cents.as_inner(), Decimal::new(123, 2));
    assert_eq!(cents.as_inner().scale(), 3);
    let bounded = BoundedCents::try_new(trailing).unwrap();
    assert_eq!(*bounded.as_inner(), Decimal::new(123, 2));
    assert_eq!(bounded.as_inner().scale(), 3);
    let one_trailing = CentsDecimal::try_new("1.000".parse().unwrap()).unwrap();
    assert_eq!(*one_trailing.as_inner(), Decimal::ONE);
    assert_eq!(one_trailing.as_inner().scale(), 3);
    let zero_trailing = CentsDecimal::try_new("0.0000".parse().unwrap()).unwrap();
    assert_eq!(*zero_trailing.as_inner(), Decimal::ZERO);
    assert_eq!(zero_trailing.as_inner().scale(), 4);
    let mut neg_zero = Decimal::new(0, 3);
    neg_zero.set_sign_negative(true);
    assert_eq!(CentsDecimal::try_new(neg_zero), Err(CentsDecimalError::IsNegZero));
    assert_eq!(
        CentsDecimal::try_new("1.234".parse().unwrap()),
        Err(CentsDecimalError::ScaleExceedsMax { actual: 3 })
    );
    assert_eq!(
        CentsDecimal::try_new("1.2340".parse().unwrap()),
        Err(CentsDecimalError::ScaleExceedsMax { actual: 3 })
    );
}

#[cfg(all(feature = "decimal", any(feature = "serde", feature = "schemars")))]
#[test]
fn decimal_max_scale_serde_and_schema_ignore_trailing_zeros() {
    use rust_decimal::Decimal;

    #[verin::domain(max_scale = 0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WholeDecimal(Decimal);

    #[verin::domain(max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CentsDecimal(Decimal);

    #[cfg(feature = "serde")]
    {
        let whole_num: WholeDecimal = serde_json::from_str("1").unwrap();
        let whole_dec_num: WholeDecimal = serde_json::from_str("1.0").unwrap();
        let whole_dec_str: WholeDecimal = serde_json::from_str(r#""1.0""#).unwrap();
        assert_eq!(whole_num, whole_dec_num);
        assert_eq!(whole_num, whole_dec_str);
        assert_eq!(whole_dec_str.as_inner().scale(), 1);
        assert_eq!(serde_json::to_string(&whole_dec_str).unwrap(), r#""1.0""#);
        assert_eq!(
            serde_json::from_str::<WholeDecimal>("1.5").unwrap_err().to_string(),
            "decimal scale 1 exceeds allowed maximum"
        );
        assert_eq!(
            serde_json::from_str::<WholeDecimal>(r#""1.5""#).unwrap_err().to_string(),
            "decimal scale 1 exceeds allowed maximum"
        );

        let cents_str: CentsDecimal = serde_json::from_str(r#""1.230""#).unwrap();
        let cents_num: CentsDecimal = serde_json::from_str("1.230").unwrap();
        assert_eq!(cents_str, cents_num);
        assert_eq!(*cents_str.as_inner(), Decimal::new(123, 2));
        assert_eq!(cents_str.as_inner().scale(), 3);
        assert_eq!(cents_num.as_inner().scale(), 2);
        assert_eq!(serde_json::to_string(&cents_str).unwrap(), r#""1.230""#);
        assert_eq!(serde_json::to_string(&cents_num).unwrap(), r#""1.23""#);

        let one_str: CentsDecimal = serde_json::from_str(r#""1.000""#).unwrap();
        let one_num: CentsDecimal = serde_json::from_str("1.000").unwrap();
        assert_eq!(one_str, one_num);
        assert_eq!(*one_str.as_inner(), Decimal::ONE);
        assert_eq!(one_str.as_inner().scale(), 3);
        assert_eq!(serde_json::to_string(&one_str).unwrap(), r#""1.000""#);

        let zero_str: CentsDecimal = serde_json::from_str(r#""0.0000""#).unwrap();
        assert_eq!(*zero_str.as_inner(), Decimal::ZERO);
        assert_eq!(zero_str.as_inner().scale(), 4);
        assert_eq!(serde_json::to_string(&zero_str).unwrap(), r#""0.0000""#);
        assert!(serde_json::from_str::<CentsDecimal>(r#""-0.000""#).is_err());
        assert!(serde_json::from_str::<CentsDecimal>("-0.0").is_err());

        assert_eq!(
            serde_json::from_str::<CentsDecimal>(r#""1.234""#).unwrap_err().to_string(),
            "decimal scale 3 exceeds allowed maximum"
        );
        assert_eq!(
            serde_json::from_str::<CentsDecimal>("1.234").unwrap_err().to_string(),
            "decimal scale 3 exceeds allowed maximum"
        );
    }

    #[cfg(feature = "schemars")]
    {
        let whole_schema_json = serde_json::to_value(schemars::schema_for!(WholeDecimal)).unwrap();
        let whole_validator = jsonschema::validator_for(&whole_schema_json).unwrap();
        assert!(whole_validator.is_valid(&serde_json::json!("1")));
        assert!(whole_validator.is_valid(&serde_json::json!(1)));
        assert!(whole_validator.is_valid(&serde_json::json!("1.0")));
        assert!(whole_validator.is_valid(&serde_json::json!(1.0)));

        let schema_json = serde_json::to_value(schemars::schema_for!(CentsDecimal)).unwrap();
        let validator = jsonschema::validator_for(&schema_json).unwrap();
        assert!(validator.is_valid(&serde_json::json!("1.230")));
        assert!(validator.is_valid(&serde_json::json!(1.230)));
        assert!(validator.is_valid(&serde_json::json!("1.000")));
        assert!(validator.is_valid(&serde_json::json!(1.000)));
    }
}

#[test]
fn float_alias_domain_macros() {
    type Real = f64;
    type Real32 = f32;

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Fraction(Real);

    #[verin::domain(-1.5..=2.5)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Fraction32(Real32);

    assert_eq!(*Fraction::try_new(1.0).unwrap().as_inner(), 1.0);
    assert_eq!("0.5".parse::<Fraction>().unwrap().into_inner(), 0.5);
    assert_eq!(Fraction::try_new(f64::NAN), Err(FractionError::IsNan));
    assert_eq!(
        Fraction::try_new(-0.1),
        Err(FractionError::BelowMin { value: -0.1, bound: 0.0, effective_f32: None })
    );
    assert_eq!(
        Fraction::try_new(-0.1).unwrap_err().to_string(),
        "value -0.1 is below the allowed minimum 0"
    );
    assert_eq!(*Fraction32::try_new(-1.5).unwrap().as_inner(), -1.5);
    assert_eq!(
        Fraction32::try_new(3.0),
        Err(Fraction32Error::AboveMax { value: 3.0, bound: 2.5, effective_f32: None })
    );
    assert_eq!(
        Fraction32::try_new(3.0).unwrap_err().to_string(),
        "value 3 exceeds the allowed maximum 2.5"
    );

    #[cfg(feature = "schemars")]
    {
        let schema = schemars::schema_for!(Fraction);
        assert_eq!(schema.as_value()["type"], "number");
        assert_eq!(schema.as_value()["minimum"], 0.0);
        assert_eq!(schema.as_value()["maximum"], 1.0);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        for _ in 0..16 {
            let f = any::<Fraction>().new_tree(&mut runner).unwrap().current();
            assert!(*f.as_inner() >= 0.0 && *f.as_inner() <= 1.0);
        }
    }

    #[cfg(feature = "serde")]
    {
        let f: Fraction = serde_json::from_str("0.75").unwrap();
        assert_eq!(f.into_inner(), 0.75);
        assert!(serde_json::from_str::<Fraction>("1.5").is_err());
    }
}

#[test]
fn f32_inward_bounds_error_messages() {
    #[verin::domain(0.1..=0.3)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct LowRatio32(f32);

    #[verin::domain(0.7..=0.9)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct HighRatio32(f32);

    #[verin::domain(-0.3..=-0.1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct NegLowRatio32(f32);

    #[verin::domain(-0.9..=-0.7)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct NegHighRatio32(f32);

    #[verin::domain(0.0..=1.0000000596046448)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Midpoint32(f32);

    #[verin::domain(0.25..=0.75)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct DyadicRatio32(f32);

    #[verin::domain(0.1..=0.3)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct LowRatio64(f64);

    assert!(LowRatio32::try_new(0.1_f32).is_ok());
    assert!(LowRatio32::try_new(0.299_999_98_f32).is_ok());
    assert_eq!(
        LowRatio32::try_new(0.3_f32).unwrap_err().to_string(),
        "value 0.3 exceeds the allowed maximum 0.3 (largest representable f32: 0.29999998)"
    );
    assert_eq!(
        LowRatio32::try_new(0.09_f32).unwrap_err().to_string(),
        "value 0.09 is below the allowed minimum 0.1 (smallest representable f32: 0.1)"
    );

    assert!(HighRatio32::try_new(0.700_000_05_f32).is_ok());
    assert!(HighRatio32::try_new(0.9_f32).is_ok());
    assert_eq!(
        HighRatio32::try_new(0.7_f32).unwrap_err().to_string(),
        "value 0.7 is below the allowed minimum 0.7 (smallest representable f32: 0.70000005)"
    );
    assert_eq!(
        HighRatio32::try_new(0.95_f32).unwrap_err().to_string(),
        "value 0.95 exceeds the allowed maximum 0.9 (largest representable f32: 0.9)"
    );

    assert!(NegLowRatio32::try_new(-0.299_999_98_f32).is_ok());
    assert_eq!(
        NegLowRatio32::try_new(-0.3_f32).unwrap_err().to_string(),
        "value -0.3 is below the allowed minimum -0.3 (smallest representable f32: -0.29999998)"
    );
    assert!(NegHighRatio32::try_new(-0.700_000_05_f32).is_ok());
    assert_eq!(
        NegHighRatio32::try_new(-0.7_f32).unwrap_err().to_string(),
        "value -0.7 exceeds the allowed maximum -0.7 (largest representable f32: -0.70000005)"
    );

    assert!(Midpoint32::try_new(1.0_f32).is_ok());
    assert_eq!(
        Midpoint32::try_new(1.0_f32.next_up()).unwrap_err().to_string(),
        "value 1.0000001 exceeds the allowed maximum 1.0000000596046448 \
         (largest representable f32: 1)"
    );
    assert_eq!(
        Midpoint32::try_new(-0.1_f32).unwrap_err().to_string(),
        "value -0.1 is below the allowed minimum 0"
    );

    assert_eq!(
        DyadicRatio32::try_new(0.24_f32).unwrap_err().to_string(),
        "value 0.24 is below the allowed minimum 0.25"
    );
    assert_eq!(
        DyadicRatio32::try_new(0.76_f32).unwrap_err().to_string(),
        "value 0.76 exceeds the allowed maximum 0.75"
    );

    assert!(LowRatio64::try_new(0.3_f64).is_ok());
    assert_eq!(
        LowRatio64::try_new(0.31_f64).unwrap_err().to_string(),
        "value 0.31 exceeds the allowed maximum 0.3"
    );
}

#[test]
fn f32_inward_bounds_error_messages_serde_and_shadowed_primitives() {
    #[cfg(feature = "serde")]
    {
        #[verin::domain(0.1..=0.3)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct LowRatio32(f32);

        #[verin::domain(0.7..=0.9)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct HighRatio32(f32);

        assert_eq!(
            serde_json::from_str::<LowRatio32>("0.3").unwrap_err().to_string(),
            "value 0.3 exceeds the allowed maximum 0.3 (largest representable f32: 0.29999998)"
        );
        assert_eq!(
            serde_json::from_str::<HighRatio32>("0.7").unwrap_err().to_string(),
            "value 0.7 is below the allowed minimum 0.7 (smallest representable f32: 0.70000005)"
        );
    }

    // Shadowed `f64 as f32` resolves to f64 at the carrier level (no f32 hint).
    {
        use core::primitive::f64 as f32;

        #[verin::domain(0.1..=0.3)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct ShadowedF64(f32);

        assert!(ShadowedF64::try_new(0.3_f64).is_ok());
        assert_eq!(
            ShadowedF64::try_new(0.31_f64).unwrap_err().to_string(),
            "value 0.31 exceeds the allowed maximum 0.3"
        );
    }

    // Reverse primitive shadow `f32 as f64` resolves to f32 (emits f32 inward hint).
    {
        use core::primitive::f32 as f64;

        #[verin::domain(0.1..=0.3)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct ShadowedF32(f64);

        assert!(ShadowedF32::try_new(0.299_999_98_f32).is_ok());
        assert_eq!(
            ShadowedF32::try_new(0.3_f32).unwrap_err().to_string(),
            "value 0.3 exceeds the allowed maximum 0.3 (largest representable f32: 0.29999998)"
        );
    }
}

#[cfg(feature = "decimal")]
#[test]
fn decimal_ranges_with_integer_endpoints() {
    use rust_decimal::Decimal;
    type Money = rust_decimal::Decimal;

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Amount(Decimal);

    #[verin::domain(-5..=-1)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Debt(rust_decimal::Decimal);

    #[verin::domain(0.0..=100.0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MoneyAlias(Money);

    for (mantissa, scale) in [(1, 0), (150, 2), (100, 0)] {
        let raw = Decimal::new(mantissa, scale);
        assert_eq!(*Amount::try_new(raw).unwrap().as_inner(), raw);
    }
    let (below, above) = (Decimal::new(99, 2), Decimal::new(10_001, 2));
    assert_eq!(Amount::try_new(below), Err(AmountError::BelowMin { value: below }));
    assert_eq!(Amount::try_new(above), Err(AmountError::AboveMax { value: above }));
    assert_eq!("12.50".parse::<Amount>().unwrap().into_inner(), Decimal::new(1250, 2));

    #[cfg(feature = "schemars")]
    {
        let schema = schemars::schema_for!(Amount);
        assert_eq!(schema.as_value()["type"], serde_json::json!(["string", "number"]));
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        for _ in 0..16 {
            let amt = any::<Amount>().new_tree(&mut runner).unwrap().current();
            assert!(*amt.as_inner() >= Decimal::ONE && *amt.as_inner() <= Decimal::from(100));
        }
    }

    #[cfg(feature = "serde")]
    {
        let amt: Amount = serde_json::from_str("\"42.25\"").unwrap();
        assert_eq!(amt.into_inner(), Decimal::new(4225, 2));
        assert!(serde_json::from_str::<Amount>("\"0.50\"").is_err());
    }

    assert_eq!(
        *MoneyAlias::try_new(Decimal::new(5050, 2)).unwrap().as_inner(),
        Decimal::new(5050, 2)
    );
    assert!(MoneyAlias::try_new(Decimal::new(-1, 2)).is_err());
    #[cfg(feature = "schemars")]
    {
        let schema = schemars::schema_for!(MoneyAlias);
        assert_eq!(schema.as_value()["type"], serde_json::json!(["string", "number"]));
    }
    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        for _ in 0..16 {
            let m = any::<MoneyAlias>().new_tree(&mut runner).unwrap().current();
            assert!(*m.as_inner() >= Decimal::ZERO && *m.as_inner() <= Decimal::from(100));
        }
    }

    for (mantissa, scale) in [(-5, 0), (-15, 1), (-1, 0)] {
        let raw = Decimal::new(mantissa, scale);
        assert_eq!(*Debt::try_new(raw).unwrap().as_inner(), raw);
    }
    let (below, above) = (Decimal::new(-501, 2), Decimal::new(-99, 2));
    assert_eq!(Debt::try_new(below), Err(DebtError::BelowMin { value: below }));
    assert_eq!(Debt::try_new(above), Err(DebtError::AboveMax { value: above }));
}

#[test]
fn canonical_numeric_from_str_rejects_non_canonical_text() {
    use core::num::NonZeroU8;
    use core::str::FromStr;

    #[verin::domain(0..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ByteDom(u8);

    #[verin::domain(-100..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SignedDom(i32);

    #[verin::domain(1..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NzByteDom(NonZeroU8);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitF64Dom(f64);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF32Dom(f32);

    type FloatAlias = f64;
    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct AliasedFloatDom(FloatAlias);

    assert_eq!(ByteDom::from_str("0").unwrap().into_inner(), 0);
    assert_eq!(ByteDom::from_str("5").unwrap().into_inner(), 5);
    assert_eq!(SignedDom::from_str("-5").unwrap().into_inner(), -5);
    assert_eq!(NzByteDom::from_str("5").unwrap().into_inner().get(), 5);
    for bad in ["+5", "05", "005", "00", "+0", "-05", "-0", " 5", "5 ", "1_0", "0x5"] {
        assert!(ByteDom::from_str(bad).is_err(), "u8 accepted {bad:?}");
        assert!(SignedDom::from_str(bad).is_err(), "i32 accepted {bad:?}");
        assert!(NzByteDom::from_str(bad).is_err(), "NonZeroU8 accepted {bad:?}");
    }

    assert_eq!(UnitF64Dom::from_str("0").unwrap().into_inner(), 0.0);
    assert_eq!(UnitF64Dom::from_str("0.2").unwrap().into_inner(), 0.2);
    assert_eq!(UnitF64Dom::from_str("1").unwrap().into_inner(), 1.0);
    assert_eq!(AliasedFloatDom::from_str("0.2").unwrap().into_inner(), 0.2);
    assert_eq!(FiniteF32Dom::from_str("-0.25").unwrap().into_inner(), -0.25);
    for bad in [
        "+0.2", ".2", "1.", "+.2", "00.2", "01.5", "2e-1", "2E-1", "1e0", "0.20", "0.0", "1.0",
        "-0", "-0.0",
    ] {
        assert!(UnitF64Dom::from_str(bad).is_err(), "f64 accepted {bad:?}");
        assert!(AliasedFloatDom::from_str(bad).is_err(), "alias f64 accepted {bad:?}");
        assert!(FiniteF32Dom::from_str(bad).is_err(), "f32 accepted {bad:?}");
    }
    assert!(UnitF64Dom::try_new(-0.0).is_err());
    assert!(FiniteF32Dom::try_new(-0.0).is_err());
    #[cfg(feature = "serde")]
    {
        assert!(serde_json::from_str::<UnitF64Dom>("-0.0").is_err());
        assert!(serde_json::from_str::<FiniteF32Dom>("-0.0").is_err());
    }
}

#[cfg(feature = "decimal")]
#[test]
fn canonical_decimal_from_str_and_wire_reject_non_canonical_text() {
    use core::str::FromStr;
    use rust_decimal::Decimal;

    #[verin::domain(0.00..=100.00, max_scale = 2, no_schemars, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DecDom(Decimal);

    #[verin::domain(0..=100, no_schemars, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WholeDecDom(Decimal);

    type DecAlias = Decimal;
    #[verin::domain(0.0..=100.0, no_schemars, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AliasedDecDom(DecAlias);

    #[verin::model(no_schemars, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct DecHolder {
        d: DecDom,
    }

    #[verin::model(no_schemars, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct PlainDecHolder {
        d: Decimal,
    }

    assert_eq!(DecDom::from_str("0.50").unwrap().as_inner().scale(), 2);
    assert_eq!(DecDom::from_str("0.00").unwrap().as_inner().scale(), 2);
    assert_eq!(DecDom::from_str("5").unwrap().into_inner(), Decimal::from(5));
    assert_eq!(WholeDecDom::from_str("0.50").unwrap().as_inner().scale(), 2);
    assert_eq!(AliasedDecDom::from_str("0.50").unwrap().as_inner().scale(), 2);

    for bad in [
        "00.5",
        "+0.5",
        ".5",
        "5.",
        "+00.50",
        "5e-1",
        "-0",
        "-0.00",
        "-0.00000000000000000000000000001",
    ] {
        assert!(DecDom::from_str(bad).is_err(), "Decimal FromStr accepted {bad:?}");
        assert!(WholeDecDom::from_str(bad).is_err(), "int-bounds Decimal accepted {bad:?}");
        assert!(AliasedDecDom::from_str(bad).is_err(), "alias Decimal accepted {bad:?}");
        #[cfg(feature = "serde")]
        {
            let payload = format!(r#"{{"d":"{bad}"}}"#);
            assert!(
                serde_json::from_str::<DecHolder>(&payload).is_err(),
                "Decimal JSON accepted {payload}"
            );
            assert!(
                serde_json::from_str::<PlainDecHolder>(&payload).is_err(),
                "plain Decimal JSON accepted {payload}"
            );
        }
    }
    #[cfg(feature = "serde")]
    {
        let ok: DecHolder = serde_json::from_str(r#"{"d":"0.50"}"#).unwrap();
        assert_eq!(ok.d().as_inner().scale(), 2);
        assert!(serde_json::from_str::<DecHolder>(r#"{"d":-0.0}"#).is_err());
        assert!(serde_json::from_str::<DecHolder>(r#"{"d":-1e-29}"#).is_err());
        assert!(serde_json::from_str::<PlainDecHolder>(r#"{"d":-0.0}"#).is_err());
        assert!(serde_json::from_str::<PlainDecHolder>(r#"{"d":-1e-29}"#).is_err());
    }
}

#[cfg(feature = "url")]
#[test]
fn url_domain_macro() {
    use url::Url;

    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Hook(Url);

    let h: Hook = "https://example.com/hook".parse().unwrap();
    assert_eq!(h.host_str(), "example.com");
    assert_eq!(<Hook as AsRef<str>>::as_ref(&h), "https://example.com/hook");
    assert_eq!("not-a-url".parse::<Hook>(), Err(HookError::InvalidUrl));
    assert_eq!("ftp://example.com".parse::<Hook>(), Err(HookError::UnsupportedScheme));
    assert_eq!("https://u:p@example.com".parse::<Hook>(), Err(HookError::HasUserinfo));
    assert_eq!("https://example.com#x".parse::<Hook>(), Err(HookError::HasFragment));

    // A hostless file URL switched to https re-parses with a different host.
    let mut changing = Url::parse("file://server/example.com/b").unwrap();
    changing.set_host(None).unwrap();
    changing.set_scheme("https").unwrap();
    assert_eq!(changing.as_str(), "https:///example.com/b");
    let err = Hook::try_new(changing).unwrap_err();
    assert_eq!(err, HookError::NotCanonical);
    assert_eq!(
        err.to_string(),
        "URL must use canonical http/https wire form and round-trip when re-parsed"
    );
    let read: Hook = "https:///example.com/b".parse().unwrap();
    assert_eq!(read.as_inner().as_str(), "https://example.com/b");
}

#[cfg(feature = "uuid")]
#[test]
#[allow(clippy::too_many_lines)]
fn uuid_version_domain_macros_all_seven_rfc9562_versions() {
    use uuid::Uuid;

    #[verin::domain(uuid_v1)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV1(Uuid);
    #[verin::domain(uuid_v3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV3(Uuid);
    #[verin::domain(uuid_v4)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV4(Uuid);
    #[verin::domain(uuid_v5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV5(Uuid);
    #[verin::domain(uuid_v6)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV6(Uuid);
    #[verin::domain(uuid_v7)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV7(Uuid);
    #[verin::domain(uuid_v8, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct IdV8(Uuid);

    let mk = |ver: u8| {
        let mut b = [0x12_u8; 16];
        b[6] = (b[6] & 0x0f) | (ver << 4);
        b[8] = (b[8] & 0x3f) | 0x80;
        Uuid::from_bytes(b)
    };

    assert!(IdV1::try_new(mk(1)).is_ok());
    assert!(IdV3::try_new(mk(3)).is_ok());
    let v4 = IdV4::try_new(mk(4)).unwrap();
    assert!(IdV5::try_new(mk(5)).is_ok());
    assert!(IdV6::try_new(mk(6)).is_ok());
    let v7 = IdV7::try_new(mk(7)).unwrap();
    assert!(IdV8::try_new(mk(8)).is_ok());

    assert_eq!(format!("{v7}"), format!("{}", mk(7)));
    assert_eq!(IdV7::try_from(mk(7)).unwrap(), v7);
    assert_eq!(v7.into_inner(), mk(7));
    assert_eq!(IdV7::try_new(Uuid::nil()), Err(IdV7Error::InvalidVariant));
    assert_eq!(IdV4::try_new(Uuid::max()), Err(IdV4Error::InvalidVariant));
    assert_eq!(
        IdV7::try_new(*v4.as_inner()),
        Err(IdV7Error::WrongVersion { expected: 7, actual: 4 })
    );
    assert_eq!("not-a-uuid".parse::<IdV7>(), Err(IdV7Error::InvalidFormat));
    assert_eq!(
        "{018f6b18-9c44-7e3a-8b11-123456789abc}".parse::<IdV7>(),
        Err(IdV7Error::InvalidFormat)
    );

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&v7).unwrap();
        let back: IdV7 = serde_json::from_str(&json).unwrap();
        assert_eq!(back, v7);
        assert!(serde_json::from_str::<IdV4>(&json).is_err());
        assert!(
            serde_json::from_str::<IdV7>(r#""018f6b18-9c44-7e3a-8b11-123456789abcd""#).is_err()
        );
    }

    #[cfg(feature = "schemars")]
    {
        let root = schemars::schema_for!(IdV7);
        let schema_json = serde_json::to_value(&root).unwrap();
        let validator = jsonschema::validator_for(&schema_json).unwrap();
        assert!(validator.is_valid(&serde_json::json!("018f6b18-9c44-7e3a-8b11-123456789abc")));
        assert!(!validator.is_valid(&serde_json::json!("550e8400-e29b-41d4-a716-446655440000")));
        assert!(!validator.is_valid(&serde_json::json!("00000000-0000-0000-0000-000000000000")));
        assert!(!validator.is_valid(&serde_json::json!("018f6b18-9c44-7e3a-0b11-123456789abc")));
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::arbitrary::any;
        use proptest::test_runner::{Config, TestRunner};

        let cfg = Config { cases: 32, failure_persistence: None, ..Config::default() };
        TestRunner::new(cfg)
            .run(&any::<IdV7>(), |id| {
                assert_eq!(id.as_inner().get_version_num(), 7);
                assert_eq!(id.as_inner().get_variant(), uuid::Variant::RFC4122);
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(feature = "proptest")]
fn assert_zero_rejects_and_valid_shrinks<S, F>(strategy: S, cases: u32, check: F)
where
    S: proptest::strategy::Strategy,
    S::Value: core::fmt::Debug,
    F: Fn(&S::Value),
{
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngSeed, TestRunner};

    let cfg = Config {
        cases,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner = TestRunner::new(cfg.clone());
    runner
        .run(&strategy, |val| {
            check(&val);
            Ok(())
        })
        .unwrap();

    let mut shrink_runner = TestRunner::new(Config { rng_seed: RngSeed::Fixed(42), ..cfg });
    for _ in 0..8 {
        let mut tree = strategy.new_tree(&mut shrink_runner).unwrap();
        check(&tree.current());
        for _ in 0..16 {
            if !tree.simplify() {
                break;
            }
            check(&tree.current());
        }
    }
}

#[cfg(feature = "proptest")]
#[test]
#[allow(clippy::too_many_lines)]
fn all_boundary_strategies_satisfy_zero_rejection_and_shrink_invariants() {
    use core::time::Duration;
    use proptest::arbitrary::any;

    // Floats (non-dyadic f32, finite f32/f64, negative f32, dyadic singletons, Refined<f32|f64>)
    #[verin::domain(0.0..=0.1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32ZeroToTenth(f32);

    #[verin::domain(0.1..=0.3)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32TenthToThreeTenths(f32);

    #[verin::domain(-1.0..=-0.1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32NegRange(f32);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32Finite(f32);

    #[verin::domain(0.9007415771484375..=0.9007415771484375)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F64Singleton(f64);

    #[verin::domain(0.9007415771484375..=0.9007415771484375)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32Singleton(f32);

    assert_zero_rejects_and_valid_shrinks(any::<F32ZeroToTenth>(), 256, |v| {
        let x = f64::from(*v.as_inner());
        assert!((0.0..=0.1).contains(&x));
    });
    assert_zero_rejects_and_valid_shrinks(any::<F32TenthToThreeTenths>(), 256, |v| {
        let x = f64::from(*v.as_inner());
        assert!((0.1..=0.3).contains(&x));
    });
    assert_zero_rejects_and_valid_shrinks(any::<F32NegRange>(), 256, |v| {
        let x = f64::from(*v.as_inner());
        assert!((-1.0..=-0.1).contains(&x));
    });
    assert_zero_rejects_and_valid_shrinks(any::<F32Finite>(), 256, |v| {
        assert!(v.as_inner().is_finite());
    });
    assert_zero_rejects_and_valid_shrinks(any::<FiniteF64>(), 256, |v| {
        assert!(v.as_inner().is_finite());
    });
    assert_zero_rejects_and_valid_shrinks(any::<F64Singleton>(), 256, |v| {
        assert_eq!(*v.as_inner(), 0.900_741_577_148_437_5);
    });
    assert_zero_rejects_and_valid_shrinks(any::<F32Singleton>(), 256, |v| {
        assert_eq!(*v.as_inner(), 59_031.0_f32 / 65_536.0_f32);
    });
    assert_zero_rejects_and_valid_shrinks(
        any::<verin::Refined<f32, verin::FloatInRange<1, 10, 1, 1>>>(),
        256,
        |v| {
            let x = f64::from(*v.as_inner());
            assert!((0.1..=1.0).contains(&x));
        },
    );
    assert_zero_rejects_and_valid_shrinks(any::<verin::Refined<f64, verin::Finite>>(), 256, |v| {
        assert!(v.as_inner().is_finite());
    });

    // Durations (InRange, AtLeast, AtMost)
    #[verin::domain(100ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DurRange(Duration);

    #[verin::domain(250ms..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DurAtLeast(Duration);

    #[verin::domain(..=10s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DurAtMost(Duration);

    assert_zero_rejects_and_valid_shrinks(any::<DurRange>(), 256, |d| {
        assert!((Duration::from_millis(100)..=Duration::from_secs(5)).contains(d.as_inner()));
    });
    assert_zero_rejects_and_valid_shrinks(any::<DurAtLeast>(), 256, |d| {
        assert!(*d.as_inner() >= Duration::from_millis(250));
    });
    assert_zero_rejects_and_valid_shrinks(any::<DurAtMost>(), 256, |d| {
        assert!(*d.as_inner() <= Duration::from_secs(10));
    });

    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;

        #[verin::domain(1.001..=1.010, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct PosHighScaleBound(Decimal);

        #[verin::domain(-1.010..=-1.001, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct NegHighScaleBound(Decimal);

        #[verin::domain(max_scale = 3)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct ScaleOnly3(Decimal);

        assert_zero_rejects_and_valid_shrinks(any::<PosHighScaleBound>(), 256, |d| {
            let v = *d.as_inner();
            assert_eq!(v, Decimal::new(101, 2));
            assert!(v.normalize().scale() <= 2);
        });
        assert_zero_rejects_and_valid_shrinks(any::<NegHighScaleBound>(), 256, |d| {
            let v = *d.as_inner();
            assert_eq!(v, Decimal::new(-101, 2));
            assert!(v.normalize().scale() <= 2);
        });
        let saw_nonzero_scale = std::cell::Cell::new(false);
        assert_zero_rejects_and_valid_shrinks(any::<ScaleOnly3>(), 256, |d| {
            let s = d.as_inner().normalize().scale();
            assert!(s <= 3);
            if s > 0 {
                saw_nonzero_scale.set(true);
            }
        });
        assert!(saw_nonzero_scale.get(), "DecimalScaleOnly must actually sample non-zero scales");

        // `max_scale = 0` admits trailing-zero-padded values, so `distinct_by` observing
        // raw `.scale()` succeeds without exhausting retries.
        #[verin::domain(1..=1, max_scale = 0)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct WholeOne(Decimal);

        const SCALE_TABLE: [u32; 29] = [
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27, 28,
        ];

        impl WholeOne {
            fn raw_scale(&self) -> &u32 {
                &SCALE_TABLE[self.as_inner().scale() as usize]
            }
        }

        #[verin::domain(len(2..=3), distinct_by(WholeOne::raw_scale), no_serde)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DistinctScaleOnes(Vec<WholeOne>);

        assert_zero_rejects_and_valid_shrinks(any::<DistinctScaleOnes>(), 32, |items| {
            let scales: std::collections::BTreeSet<u32> =
                items.as_inner().iter().map(|d| d.as_inner().scale()).collect();
            assert_eq!(scales.len(), items.as_inner().len());
            for d in items.as_inner() {
                assert_eq!(*d.as_inner(), Decimal::ONE);
                assert_eq!(d.as_inner().normalize().scale(), 0);
            }
        });
    }

    #[cfg(feature = "chrono")]
    {
        use chrono::{Datelike, NaiveDate};

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct WindowDateModel {
            #[verin(2025-01-01..=2035-12-31)]
            day: NaiveDate,
        }

        let lo = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let hi = NaiveDate::from_ymd_opt(2035, 12, 31).unwrap();
        assert_zero_rejects_and_valid_shrinks(any::<WindowDateModel>(), 256, |m| {
            assert!((lo..=hi).contains(m.day()));
        });
        assert_zero_rejects_and_valid_shrinks(
            verin::testing::date_range_strategy(lo.num_days_from_ce(), hi.num_days_from_ce()),
            256,
            |d| {
                assert!((lo..=hi).contains(d));
            },
        );
    }

    #[cfg(feature = "url")]
    {
        use url::Url;

        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct ApiHook(Url);

        assert_zero_rejects_and_valid_shrinks(any::<ApiHook>(), 256, |u| {
            assert!(matches!(u.as_inner().scheme(), "http" | "https"));
            assert_eq!(u.as_inner().username(), "");
            assert!(u.as_inner().fragment().is_none());
        });
        assert_zero_rejects_and_valid_shrinks(
            any::<verin::Refined<Url, verin::HttpUrl>>(),
            256,
            |u| {
                assert!(matches!(u.as_inner().scheme(), "http" | "https"));
            },
        );
    }

    #[cfg(feature = "uuid")]
    {
        use uuid::{Uuid, Variant};

        #[verin::domain(uuid_v8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct IdV8Prop(Uuid);

        assert_zero_rejects_and_valid_shrinks(any::<IdV8Prop>(), 256, |id| {
            assert_eq!(id.as_inner().get_variant(), Variant::RFC4122);
            assert_eq!(id.as_inner().get_version_num(), 8);
        });
    }
}

#[cfg(feature = "proptest")]
#[test]
fn subnormal_ranges_keep_samples_and_shrinks_within_bounds() {
    use proptest::prelude::{Just, Strategy, any};
    use verin::testing::FloatSample;

    // Masking out exponent bits yields every subnormal and both signed zeros.
    let cases32 = any::<[u32; 2]>().prop_flat_map(|bits| {
        let [a, b] = bits.map(|w| f32::from_bits(w & !f32::INFINITY.to_bits()));
        let (lo, hi) = (a.min(b), a.max(b));
        (Just(lo..=hi), f32::range_strategy(f64::from(lo), f64::from(hi)))
    });
    let cases64 = any::<[u64; 2]>().prop_flat_map(|bits| {
        let [a, b] = bits.map(|w| f64::from_bits(w & !f64::INFINITY.to_bits()));
        let (lo, hi) = (a.min(b), a.max(b));
        (Just(lo..=hi), f64::range_strategy(lo, hi))
    });
    assert_zero_rejects_and_valid_shrinks(cases32, 64, |(bounds, v)| {
        assert!(bounds.contains(v), "{v:?} outside {bounds:?}");
    });
    assert_zero_rejects_and_valid_shrinks(cases64, 64, |(bounds, v)| {
        assert!(bounds.contains(v), "{v:?} outside {bounds:?}");
    });
}

#[cfg(feature = "proptest")]
fn seeded_numeric_runner() -> proptest::test_runner::TestRunner {
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    TestRunner::new_with_rng(
        Config {
            failure_persistence: None,
            max_local_rejects: 0,
            max_global_rejects: 0,
            ..Config::default()
        },
        TestRng::from_seed(RngAlgorithm::ChaCha, &[42; 32]),
    )
}

#[cfg(feature = "proptest")]
#[test]
fn numeric_strategies_cover_i128_min_singleton_near_zero_and_subnormals() {
    use proptest::arbitrary::any;
    use proptest::strategy::{Strategy, ValueTree};
    use verin::testing::FloatSample;

    #[verin::domain(-170_141_183_460_469_231_731_687_303_715_884_105_728..=-170_141_183_460_469_231_731_687_303_715_884_105_728)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MinI128Only(i128);

    #[verin::domain(-170_141_183_460_469_231_731_687_303_715_884_105_728..=170_141_183_460_469_231_731_687_303_715_884_105_727)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct FullI128(i128);

    #[verin::domain(-1.0..=2.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct SignedF32(f32);

    #[verin::domain(-1.0..=2.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct SignedF64(f64);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitF32(f32);

    fn assert_float_bits<B: Ord + Copy + core::fmt::Debug, const N: usize>(
        strategy: impl Strategy<Value = B>,
        forbidden: B,
        expected: [B; N],
    ) {
        let mut runner = seeded_numeric_runner();
        let mut missing = std::collections::BTreeSet::from(expected);
        for _ in 0..512 {
            let bits = strategy.new_tree(&mut runner).unwrap().current();
            assert_ne!(bits, forbidden, "unexpected forbidden float bits {forbidden:x?}");
            missing.remove(&bits);
            if missing.is_empty() {
                break;
            }
        }
        assert!(missing.is_empty(), "missing float bit patterns {missing:x?}");
    }

    // 1. i128::MIN singleton does not panic across nominal, refined, and direct helpers.
    assert_zero_rejects_and_valid_shrinks(any::<MinI128Only>(), 32, |v| {
        assert_eq!(*v.as_inner(), i128::MIN);
    });
    assert_zero_rejects_and_valid_shrinks(
        any::<verin::Refined<i128, verin::Within<{ i128::MIN }, { i128::MIN }>>>(),
        32,
        |v| assert_eq!(*v.as_inner(), i128::MIN),
    );

    // 2. Full i128 range reliably reaches -1, 0, and 1.
    let mut runner = seeded_numeric_runner();
    let (mut saw_neg1, mut saw_zero, mut saw_pos1) = (false, false, false);
    for _ in 0..512 {
        let v = *any::<FullI128>().new_tree(&mut runner).unwrap().current().as_inner();
        saw_neg1 |= v == -1;
        saw_zero |= v == 0;
        saw_pos1 |= v == 1;
    }
    assert!(saw_neg1 && saw_zero && saw_pos1);

    // 3. Asymmetric -1..=2 keeps midpoint (0.5) distinct from positive zero and subnormals,
    // while never emitting negative zero.
    let tiny32 = f32::from_bits(1);
    let neg_zero32 = (-0.0_f32).to_bits();
    assert_float_bits(
        any::<SignedF32>().prop_map(|v| v.as_inner().to_bits()),
        neg_zero32,
        [-1.0, 2.0, 0.5, 0.0, tiny32, -tiny32].map(f32::to_bits),
    );
    let tiny64 = f64::from_bits(1);
    let neg_zero64 = (-0.0_f64).to_bits();
    assert_float_bits(
        any::<SignedF64>().prop_map(|v| v.as_inner().to_bits()),
        neg_zero64,
        [-1.0, 2.0, 0.5, 0.0, tiny64, -tiny64].map(f64::to_bits),
    );
    assert_float_bits(
        any::<UnitF32>().prop_map(|v| v.as_inner().to_bits()),
        neg_zero32,
        [0.0, tiny32].map(f32::to_bits),
    );
    assert_float_bits(
        any::<UnitFloat>().prop_map(|v| v.as_inner().to_bits()),
        neg_zero64,
        [0.0, tiny64].map(f64::to_bits),
    );
    assert_float_bits(
        f32::range_strategy(-1.0, 0.0).prop_map(f32::to_bits),
        neg_zero32,
        [0.0, -tiny32].map(f32::to_bits),
    );
    assert_float_bits(
        f64::range_strategy(-1.0, 0.0).prop_map(f64::to_bits),
        neg_zero64,
        [0.0, -tiny64].map(f64::to_bits),
    );

    // 4. Decimal zero-only range emits only non-negative zero.
    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;

        #[verin::domain(0..=0, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct ZeroDec(Decimal);

        for _ in 0..128 {
            let v = *any::<ZeroDec>().new_tree(&mut runner).unwrap().current().as_inner();
            assert!(v.is_zero());
            assert!(!v.is_sign_negative());
            assert!(v.normalize().scale() <= 2);
        }
    }
}

#[cfg(all(feature = "proptest", feature = "chrono"))]
mod date_endpoint_models {
    use chrono::NaiveDate;
    use proptest::arbitrary::{Arbitrary, any};
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, Reason, TestRunner};

    #[verin::model]
    #[derive(Debug)]
    struct AtMostMin {
        #[verin(..=-262143-01-01)]
        day: NaiveDate,
    }

    #[verin::model]
    #[derive(Debug)]
    struct AtLeastMax {
        #[verin(+262142-12-31..)]
        day: NaiveDate,
    }

    #[verin::model]
    #[derive(Debug)]
    struct OnlyMin {
        #[verin(-262143-01-01..=-262143-01-01)]
        day: NaiveDate,
    }

    #[verin::model]
    #[derive(Debug)]
    struct OnlyMax {
        #[verin(+262142-12-31..=+262142-12-31)]
        day: NaiveDate,
    }

    fn first_day_and_shrinks<M: Arbitrary>(
        day: fn(&M) -> NaiveDate,
    ) -> Result<(NaiveDate, bool), Reason> {
        let mut runner = TestRunner::new(Config {
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        });
        any::<M>().new_tree(&mut runner).map(|mut tree| (day(&tree.current()), tree.simplify()))
    }

    #[test]
    fn at_most_min_generates_only_min() {
        let draw = first_day_and_shrinks(|m: &AtMostMin| *m.day());

        assert_eq!(draw, Ok((NaiveDate::MIN, false)));
    }

    #[test]
    fn at_least_max_generates_only_max() {
        let draw = first_day_and_shrinks(|m: &AtLeastMax| *m.day());

        assert_eq!(draw, Ok((NaiveDate::MAX, false)));
    }

    #[test]
    fn min_to_min_generates_only_min() {
        let draw = first_day_and_shrinks(|m: &OnlyMin| *m.day());

        assert_eq!(draw, Ok((NaiveDate::MIN, false)));
    }

    #[test]
    fn max_to_max_generates_only_max() {
        let draw = first_day_and_shrinks(|m: &OnlyMax| *m.day());

        assert_eq!(draw, Ok((NaiveDate::MAX, false)));
    }
}

#[cfg(feature = "chrono")]
mod date_domain_macro {
    use std::borrow::Borrow;
    use std::str::FromStr;

    use chrono::NaiveDate;
    use verin::{DateParseError, DomainType, NonNullWire, ParseError, Value, WireInjective};

    #[verin::domain(2025-01-01..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Day(NaiveDate);

    #[verin::domain(2025-01-01..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct FromDay(NaiveDate);

    #[verin::domain(..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct UntilDay(NaiveDate);

    #[verin::domain(2025-06-15..=2025-06-15)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SingleDay(NaiveDate);

    #[verin::domain(-262143-01-01..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CanonAtMost(NaiveDate);

    #[verin::domain(2025-01-01..=+262142-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CanonAtLeast(NaiveDate);

    #[verin::domain(len(0..=3), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctDays(Vec<Day>);

    #[verin::domain(2025-01-01..=2025-12-31, no_serde, no_schemars, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct OptOutDay(NaiveDate);

    #[verin::domain(2025-01-01..=2025-12-31, manual_serde, manual_schemars, manual_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ManualDay(NaiveDate);

    #[cfg(feature = "serde")]
    impl serde::Serialize for ManualDay {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(&self.to_string())
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for ManualDay {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let s = String::deserialize(deserializer)?;
            Self::from_str(&s).map_err(serde::de::Error::custom)
        }
    }

    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for ManualDay {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("ManualDay")
        }

        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({ "type": "string", "format": "date" })
        }
    }

    #[cfg(feature = "proptest")]
    impl proptest::arbitrary::Arbitrary for ManualDay {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): ()) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            proptest::strategy::Just(
                Self::try_new(NaiveDate::from_ymd_opt(2025, 6, 15).unwrap()).unwrap(),
            )
            .boxed()
        }
    }

    const fn assert_wire<T: WireInjective + NonNullWire>() {}

    #[test]
    fn reports_exact_max_cardinality_for_date_domains() {
        #[verin::domain(2026-01-01..=2026-01-02)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct TwoDays(NaiveDate);

        #[verin::domain(+262142-12-30..)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct LastTwoDays(NaiveDate);

        #[verin::domain(..=-262143-01-02)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct FirstTwoDays(NaiveDate);

        #[verin::domain(-262143-01-01..=+262142-12-31)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct AllDays(NaiveDate);

        assert_eq!(<Day as Value>::__VERIN_MAX_CARDINALITY, Some(365));
        assert_eq!(<SingleDay as Value>::__VERIN_MAX_CARDINALITY, Some(1));
        assert_eq!(<TwoDays as Value>::__VERIN_MAX_CARDINALITY, Some(2));
        assert_eq!(<AllDays as Value>::__VERIN_MAX_CARDINALITY, Some(191_491_529));
        assert_eq!(<NaiveDate as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<FromDay as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<UntilDay as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<CanonAtMost as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<CanonAtLeast as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<LastTwoDays as Value>::__VERIN_MAX_CARDINALITY, None);
        assert_eq!(<FirstTwoDays as Value>::__VERIN_MAX_CARDINALITY, None);
    }

    #[test]
    fn validates_bounds_traits_canonical_from_str_and_flags() {
        assert_wire::<Day>();
        assert_wire::<FromDay>();
        assert_wire::<UntilDay>();
        assert_wire::<SingleDay>();
        assert_eq!(<Day as Value>::__VERIN_BOUNDARY_FLAGS, 0);
        assert_eq!(<ManualDay as Value>::__VERIN_BOUNDARY_FLAGS, 0);
        assert_ne!(<OptOutDay as Value>::__VERIN_BOUNDARY_FLAGS, 0);

        let y2024 = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
        let lo = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let mid = NaiveDate::from_ymd_opt(2025, 6, 15).unwrap();
        let hi = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
        let y2026 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();

        let day = Day::try_new(mid).unwrap();
        assert_eq!(*day.as_inner(), mid);
        assert_eq!(<Day as AsRef<NaiveDate>>::as_ref(&day), &mid);
        assert_eq!(<Day as Borrow<NaiveDate>>::borrow(&day), &mid);
        assert_eq!(day.to_string(), "2025-06-15");
        assert_eq!(Day::try_from(mid), Ok(day));
        assert_eq!(day.into_inner(), mid);
        assert_eq!(<Day as DomainType>::from_refined(day.into_refined()), day);
        assert_eq!(Day::try_new(y2024), Err(DayError::BelowMin { value: y2024 }));
        assert_eq!(Day::try_new(y2026), Err(DayError::AboveMax { value: y2026 }));
        assert_eq!(
            DayError::BelowMin { value: y2024 }.to_string(),
            "value 2024-12-31 is below the allowed minimum"
        );
        assert_eq!(
            DayError::AboveMax { value: y2026 }.to_string(),
            "value 2026-01-01 exceeds the allowed maximum"
        );

        assert_eq!(Day::from_str("2025-06-15"), Ok(day));
        assert_eq!(Day::from_str("2025-6-15"), Err(ParseError::Parse(DateParseError)));
        assert_eq!(Day::from_str(" 2025-06-15"), Err(ParseError::Parse(DateParseError)));
        assert_eq!(Day::from_str("+2025-06-15"), Err(ParseError::Parse(DateParseError)));
        assert_eq!(
            Day::from_str("2024-12-31"),
            Err(ParseError::Domain(DayError::BelowMin { value: y2024 }))
        );
        assert_eq!(
            Day::from_str("2026-01-01"),
            Err(ParseError::Domain(DayError::AboveMax { value: y2026 }))
        );

        assert!(FromDay::try_new(lo).is_ok());
        assert_eq!(FromDay::try_new(y2024), Err(FromDayError::BelowMin { value: y2024 }));
        assert_eq!(
            FromDayError::BelowMin { value: y2024 }.to_string(),
            "value 2024-12-31 is below the allowed minimum"
        );
        assert!(UntilDay::try_new(hi).is_ok());
        assert_eq!(UntilDay::try_new(y2026), Err(UntilDayError::AboveMax { value: y2026 }));
        assert_eq!(
            UntilDayError::AboveMax { value: y2026 }.to_string(),
            "value 2026-01-01 exceeds the allowed maximum"
        );
        assert_eq!(SingleDay::from_str("2025-06-15").unwrap().into_inner(), mid);
        assert_eq!(SingleDay::try_new(lo), Err(SingleDayError::BelowMin { value: lo }));
        assert_eq!(SingleDay::try_new(hi), Err(SingleDayError::AboveMax { value: hi }));

        assert_eq!(CanonAtMost::try_new(y2026), Err(CanonAtMostError::AboveMax { value: y2026 }));
        assert_eq!(CanonAtLeast::try_new(y2024), Err(CanonAtLeastError::BelowMin { value: y2024 }));

        let d1 = Day::try_new(lo).unwrap();
        let d2 = Day::try_new(hi).unwrap();
        assert!(DistinctDays::try_new(vec![d1, d2]).is_ok());
        assert_eq!(
            DistinctDays::try_new(vec![d1, d1]).unwrap_err().to_string(),
            "duplicate entry at index 1"
        );

        assert!(OptOutDay::try_new(mid).is_ok());
        assert!(ManualDay::try_new(mid).is_ok());
    }

    #[cfg(feature = "proptest")]
    #[test]
    fn constructive_date_domain_strategies_sample_zero_rejects() {
        use proptest::arbitrary::any;

        let lo = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let hi = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
        let mid = NaiveDate::from_ymd_opt(2025, 6, 15).unwrap();

        super::assert_zero_rejects_and_valid_shrinks(any::<Day>(), 256, |d| {
            assert!((lo..=hi).contains(d.as_inner()));
        });
        super::assert_zero_rejects_and_valid_shrinks(any::<FromDay>(), 128, |d| {
            assert!(*d.as_inner() >= lo);
        });
        super::assert_zero_rejects_and_valid_shrinks(any::<UntilDay>(), 128, |d| {
            assert!(*d.as_inner() <= hi);
        });
        super::assert_zero_rejects_and_valid_shrinks(any::<SingleDay>(), 32, |d| {
            assert_eq!(*d.as_inner(), mid);
        });
    }
}

#[cfg(feature = "url")]
mod parse_http_url {
    use verin::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, Predicate, parse_http_url};

    #[test]
    fn overlapping_url_errors() {
        assert_eq!(parse_http_url("x"), Err(HttpUrlError::InvalidUrl));
        let malformed = "x".repeat(HTTP_URL_MAX_LEN + 1);
        assert_eq!(
            parse_http_url(&malformed),
            Err(HttpUrlError::TooLong { actual: malformed.len() })
        );
        let long = format!("ftp://u:p@example.org/{}#f", "x".repeat(HTTP_URL_MAX_LEN));
        assert_eq!(parse_http_url(&long), Err(HttpUrlError::TooLong { actual: long.len() }));
        assert_eq!(
            HttpUrl::check(&url::Url::parse(&long).unwrap()),
            Err(HttpUrlError::TooLong { actual: long.len() })
        );
        for scheme in ["ftp", "http", "https"] {
            for auth in ["", "u@", ":p@", "u:p@"] {
                for fragment in ["", "#f"] {
                    let raw = format!("{scheme}://{auth}example.org/{fragment}");
                    let expected = if scheme == "ftp" {
                        Err(HttpUrlError::UnsupportedScheme)
                    } else if !auth.is_empty() {
                        Err(HttpUrlError::HasUserinfo)
                    } else if !fragment.is_empty() {
                        Err(HttpUrlError::HasFragment)
                    } else {
                        Ok(())
                    };
                    assert_eq!(parse_http_url(&raw).map(|_| ()), expected, "{raw}");
                }
            }
        }
    }
}

mod bytes_eq {
    use verin::bytes_eq;

    #[test]
    fn interior_difference() {
        assert!(!bytes_eq(b"abc", b"axc"));
        assert!(bytes_eq(b"abc", b"abc"));
    }

    #[test]
    fn one_changed_byte() {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(
            &(prop::collection::vec(any::<u8>(), 3..=128), any::<prop::sample::Index>(), 1..=255u8),
            |(raw, slot, delta)| {
                let mut changed = raw.clone();
                changed[slot.index(raw.len())] ^= delta;
                assert_eq!(bytes_eq(&raw, &changed), raw == changed);
                Ok(())
            },
        )
        .unwrap();
    }
}
