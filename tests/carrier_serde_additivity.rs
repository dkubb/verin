//! Feature-additivity regressions verifying that enabling `serde` alongside
//! `chrono`, `decimal`, `url`, or `uuid` automatically provides full `serde`
//! support without requiring the legacy `*-serde` companion features.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[cfg(all(
    feature = "serde",
    any(feature = "chrono", feature = "decimal", feature = "url", feature = "uuid")
))]
fn assert_json_roundtrip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + core::fmt::Debug,
{
    let wire = serde_json::to_string(value).unwrap();
    let decoded: T = serde_json::from_str(&wire).unwrap();
    assert_eq!(&decoded, value);
    decoded
}

#[cfg(feature = "url")]
mod url_additivity {
    use url::Url;

    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Webhook(Url);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Delivery {
        target: Webhook,
    }

    #[test]
    fn url_domain_and_model_work_with_or_without_serde() {
        let hook: Webhook = "https://example.com/hook".parse().unwrap();
        let delivery = Delivery::new(hook);
        assert_eq!(delivery.target().host_str(), "example.com");

        #[cfg(feature = "serde")]
        {
            super::assert_json_roundtrip(&delivery);
            assert!(
                serde_json::from_str::<Delivery>(r#"{"target":"ftp://example.com/hook"}"#).is_err()
            );
        }
    }
}

#[cfg(feature = "decimal")]
mod decimal_additivity {
    use rust_decimal::Decimal;

    type Real = f64;
    type Money = Decimal;
    type Count = u16;

    #[verin::domain(0.01..=100.00, max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(Decimal);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Ratio(Real);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DecimalRatio(Money);

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SmallCount(Count);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Quote {
        price: Price,
        ratio: Ratio,
        decimal_ratio: DecimalRatio,
        count: SmallCount,
    }

    #[test]
    fn decimal_and_alias_range_domains_work_with_or_without_serde() {
        let price = Price::try_new(Decimal::new(1999, 2)).unwrap();
        let ratio = Ratio::try_new(0.25).unwrap();
        let decimal_ratio = DecimalRatio::try_new(Decimal::new(5, 1)).unwrap();
        let count = SmallCount::try_new(3).unwrap();
        let quote = Quote::new(price, ratio, decimal_ratio, count);
        assert_eq!(*quote.price().as_inner(), Decimal::new(1999, 2));

        #[cfg(feature = "serde")]
        {
            super::assert_json_roundtrip(&quote);
            assert!(
                serde_json::from_str::<Quote>(
                    r#"{"price":"19.995","ratio":0.25,"decimal_ratio":"0.5","count":3}"#
                )
                .is_err()
            );
            assert!(
                serde_json::from_str::<Quote>(
                    r#"{"price":"19.99","ratio":1.5,"decimal_ratio":"0.5","count":3}"#
                )
                .is_err()
            );
        }
    }
}

#[cfg(feature = "uuid")]
mod uuid_additivity {
    use uuid::Uuid;

    #[verin::domain(uuid_v7)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EventId(Uuid);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AuditRecord {
        id: EventId,
    }

    #[test]
    fn uuid_domain_and_model_work_with_or_without_serde() {
        let raw = Uuid::from_bytes([
            0x01, 0x94, 0xf3, 0xa0, 0x12, 0x34, 0x70, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x01,
        ]);
        let record = AuditRecord::new(EventId::try_new(raw).unwrap());
        assert_eq!(*record.id().as_inner(), raw);

        #[cfg(feature = "serde")]
        {
            super::assert_json_roundtrip(&record);
            assert!(
                serde_json::from_str::<AuditRecord>(
                    r#"{"id":"00000000-0000-4000-8000-000000000001"}"#
                )
                .is_err()
            );
        }
    }
}

#[cfg(feature = "chrono")]
mod chrono_additivity {
    use chrono::NaiveDate;

    #[verin::domain(2025-01-01..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Day(NaiveDate);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct InlineBooking {
        #[verin(2025-01-01..=2025-12-31)]
        date: NaiveDate,
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NestedBooking {
        booking: InlineBooking,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Schedule {
        day: Option<Day>,
        #[verin(len(0..=2))]
        days: Vec<Day>,
    }

    #[test]
    fn chrono_inline_nested_and_domain_models_work_with_or_without_serde() {
        let raw = NaiveDate::from_ymd_opt(2025, 6, 15).unwrap();
        let day = Day::try_new(raw).unwrap();
        let inline = InlineBooking::try_new(raw).unwrap();
        let nested = NestedBooking::new(inline);
        let schedule = Schedule::try_new(Some(day), vec![day]).unwrap();
        let empty = Schedule::try_new(None, vec![]).unwrap();
        assert_eq!(*nested.booking().date(), raw);
        assert_eq!(schedule.day(), &Some(day));
        assert_eq!(empty.day(), &None);

        #[cfg(feature = "serde")]
        {
            super::assert_json_roundtrip(&day);
            super::assert_json_roundtrip(&inline);
            super::assert_json_roundtrip(&nested);
            super::assert_json_roundtrip(&schedule);
            super::assert_json_roundtrip(&empty);
            assert!(serde_json::from_str::<InlineBooking>(r#"{"date":"2026-01-01"}"#).is_err());
            assert!(
                serde_json::from_str::<NestedBooking>(r#"{"booking":{"date":"2025-6-15"}}"#)
                    .is_err()
            );
            assert!(serde_json::from_str::<Schedule>(r#"{"day":"2026-01-01","days":[]}"#).is_err());
        }
    }
}
