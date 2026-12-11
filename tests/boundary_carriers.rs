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
    assert_eq!("NaN".parse::<FiniteF64>(), Err(verin::ParseError::Domain(FiniteF64Error::IsNan)));
    assert_eq!(
        "inf".parse::<FiniteF64>(),
        Err(verin::ParseError::Domain(FiniteF64Error::IsInfinite))
    );
    assert_eq!(FiniteF64::try_new(f64::NAN), Err(FiniteF64Error::IsNan));
    assert_eq!(FiniteF64::try_new(f64::INFINITY), Err(FiniteF64Error::IsInfinite));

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

    #[cfg(feature = "uuid-serde")]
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
