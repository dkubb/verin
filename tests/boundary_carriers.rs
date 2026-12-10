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
