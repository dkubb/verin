//! `MAX + 1` size-limit and strict-serde integration test suite.
//!
//! Proves with custom counting `serde::Deserializer`s that:
//! - `LenItems<MIN, MAX>` reads at most `MAX + 1` elements from a stream that
//!   overstates its `size_hint` or holds more than `MAX` elements.
//! - `LenEntries<MIN, MAX>` reads at most `MAX + 1` entries and rejects duplicate
//!   keys immediately without buffering tail entries.
//! - `LenBytes` / `LenChars` / `HttpUrl` / `ClosedSet` reject oversized strings
//!   handed to them by a deserializer before copying borrowed data.
//! - `#[verin::model]` rejects unknown, duplicate, missing, and oversized-key fields.

#![cfg(feature = "serde")]

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess,
    Visitor,
};
use verin::{
    And, AtLeast, AtMost, CapPolicy, Distinct, DistinctBy, DistinctChecker, DuplicateError,
    DurationAtLeast, DurationAtMost, DurationInRange, Finite, FloatInRange, IndexBelow, LenBytes,
    LenChars, LenEntries, LenItems, NonEmpty, Refined, StrCap, StrRule, Within, check_distinct_by,
    deserialize_normalized_str,
};

#[derive(Debug)]
struct TestErr(String);

impl Display for TestErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TestErr {}

impl de::Error for TestErr {
    fn custom<T: Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// Sequence deserializer that advertises a `size_hint` of `usize::MAX`
/// overstating the input and counts how many elements were actually pulled.
struct CountingSeqDe<'a> {
    total: usize,
    pulled: &'a AtomicUsize,
}

struct CountingSeqAccess<'a> {
    remaining: usize,
    pulled: &'a AtomicUsize,
}

impl<'de> SeqAccess<'de> for CountingSeqAccess<'_> {
    type Error = TestErr;

    fn size_hint(&self) -> Option<usize> {
        Some(usize::MAX)
    }

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        let idx = self.pulled.fetch_add(1, Ordering::SeqCst);
        seed.deserialize(idx.into_deserializer()).map(Some)
    }
}

impl<'de> Deserializer<'de> for CountingSeqDe<'_> {
    type Error = TestErr;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(de::Error::custom("unexpected deserialize_any"))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_seq(CountingSeqAccess { remaining: self.total, pulled: self.pulled })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// Counting map deserializer yielding either distinct keys or duplicate keys,
/// counting exact entry reads.
struct CountingMapDe<'a> {
    total: usize,
    duplicate_key: bool,
    pulled: &'a AtomicUsize,
}

struct CountingMapAccess<'a> {
    remaining: usize,
    duplicate_key: bool,
    pulled: &'a AtomicUsize,
}

impl<'de> MapAccess<'de> for CountingMapAccess<'_> {
    type Error = TestErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        let idx = self.pulled.fetch_add(1, Ordering::SeqCst);
        let key = if self.duplicate_key { 0usize } else { idx };
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        seed.deserialize(1_u8.into_deserializer())
    }
}

impl<'de> Deserializer<'de> for CountingMapDe<'_> {
    type Error = TestErr;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(de::Error::custom("unexpected deserialize_any"))
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_map(CountingMapAccess {
            remaining: self.total,
            duplicate_key: self.duplicate_key,
            pulled: self.pulled,
        })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct struct enum identifier ignored_any
    }
}

/// Deserializer emitting owned `String` (exercising `visit_string`) or wrong type (exercising `expecting`).
struct OwnedStringDe(String);

impl<'de> Deserializer<'de> for OwnedStringDe {
    type Error = TestErr;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_string(self.0)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[test]
fn mixed_or_bytes_chars_cap_accepts_both_branches() {
    type MixedOr = Refined<String, StrRule<verin::Or<LenBytes<0, 4>, LenChars<0, 2>>>>;

    assert_eq!(serde_json::from_str::<MixedOr>(r#""abcd""#).unwrap().as_inner(), "abcd");
    assert_eq!(serde_json::from_str::<MixedOr>(r#""🦀🦀""#).unwrap().as_inner(), "🦀🦀");
    assert!(serde_json::from_str::<MixedOr>(r#""abcde""#).is_err());
}

#[test]
fn counting_deserializer_proves_max_plus_one_stream_abort() {
    type Cap3 = Refined<Vec<usize>, LenItems<1, 3>>;
    type Map4 = Refined<BTreeMap<usize, u8>, LenEntries<0, 4>>;
    type Str4 = Refined<String, StrRule<LenBytes<1, 4>>>;
    type Chars2 = Refined<String, StrRule<LenChars<1, 2>>>;
    type AnyNonEmpty = Refined<String, StrRule<NonEmpty>>;

    let pulled = AtomicUsize::new(0);
    let err = Cap3::deserialize(CountingSeqDe { total: 100_000, pulled: &pulled }).unwrap_err();
    assert_eq!(err.to_string(), "collection length 4 is out of allowed range");
    assert_eq!(pulled.load(Ordering::SeqCst), 4, "must abort at MAX + 1 = 4");

    // Exact MAX and < MAX succeed on CountingSeqDe:
    let pulled_ok = AtomicUsize::new(0);
    let ok = Cap3::deserialize(CountingSeqDe { total: 3, pulled: &pulled_ok }).unwrap();
    assert_eq!(ok.as_inner(), &vec![0, 1, 2]);
    assert_eq!(pulled_ok.load(Ordering::SeqCst), 3);

    let pulled_one = AtomicUsize::new(0);
    let one = Cap3::deserialize(CountingSeqDe { total: 1, pulled: &pulled_one }).unwrap();
    assert_eq!(one.as_inner(), &vec![0]);
    assert_eq!(pulled_one.load(Ordering::SeqCst), 1);

    // Map streaming abort at MAX + 1 (plus < MAX and exact MAX on CountingMapDe):
    let map_pulled = AtomicUsize::new(0);
    let map_err = Map4::deserialize(CountingMapDe {
        total: 100_000,
        duplicate_key: false,
        pulled: &map_pulled,
    });
    assert!(map_err.is_err());
    assert_eq!(map_pulled.load(Ordering::SeqCst), 5, "must abort at MAX + 1 = 5");

    let map_pulled_small = AtomicUsize::new(0);
    assert!(
        Map4::deserialize(CountingMapDe {
            total: 2,
            duplicate_key: false,
            pulled: &map_pulled_small,
        })
        .is_ok()
    );
    let map_pulled_exact = AtomicUsize::new(0);
    assert!(
        Map4::deserialize(CountingMapDe {
            total: 4,
            duplicate_key: false,
            pulled: &map_pulled_exact,
        })
        .is_ok()
    );

    // Repeated-key map rejected immediately on the 2nd entry:
    let dup_pulled = AtomicUsize::new(0);
    let dup_err = Map4::deserialize(CountingMapDe {
        total: 100_000,
        duplicate_key: true,
        pulled: &dup_pulled,
    });
    assert!(dup_err.is_err());
    assert_eq!(dup_pulled.load(Ordering::SeqCst), 2, "must abort immediately on 1st duplicate");

    // Owned `visit_string` path + cap rejection:
    assert_eq!(Str4::deserialize(OwnedStringDe(String::from("ok"))).unwrap().as_inner(), "ok");
    assert!(Str4::deserialize(OwnedStringDe(String::from("12345"))).is_err());

    assert_eq!(Chars2::deserialize(OwnedStringDe(String::from("éé"))).unwrap().as_inner(), "éé");
    assert!(Chars2::deserialize(OwnedStringDe(String::from("abc"))).is_err());
    assert!(Chars2::deserialize(OwnedStringDe(String::from("123456789"))).is_err());

    // Wrong wire types exercise `Visitor::expecting` on string, vec, and map visitors:
    assert!(serde_json::from_str::<Str4>("123").is_err());
    assert!(serde_json::from_str::<Cap3>("123").is_err());
    assert!(serde_json::from_str::<Map4>("123").is_err());

    // Malformed element & post-cap syntax errors in capped seq/map:
    assert!(serde_json::from_str::<Cap3>("[1]").is_ok());
    assert!(serde_json::from_str::<Cap3>("[1,2,3]").is_ok());
    assert!(serde_json::from_str::<Cap3>("[1,2,3,4]").is_err());
    assert!(serde_json::from_str::<Cap3>("[true]").is_err());
    assert!(serde_json::from_str::<Cap3>("[1,2,3,@").is_err());
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(r#"{"a":1}"#)
            .is_ok()
    );
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(r#"{"a":1,"b":2}"#)
            .is_ok()
    );
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(r#"{"a":"bad"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(
            r#"{"a":1,"b":2,@"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(r#"{"a":1,"a":2}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<Refined<BTreeMap<String, u8>, LenEntries<0, 2>>>(
            r#"{"a":1,"b":2,"c":3}"#
        )
        .is_err()
    );

    // Uncapped string + normalized string deserialization (ok + cap violation):
    assert_eq!(serde_json::from_str::<AnyNonEmpty>(r#""hi""#).unwrap().as_inner(), "hi");

    let mut de = serde_json::Deserializer::from_str(r#""  ab  ""#);
    let norm = deserialize_normalized_str::<verin::Trim, LenChars<1, 4>, _>(&mut de).unwrap();
    assert_eq!(norm.as_inner(), "ab");

    let too_long_norm = format!(r#""{}""#, "a".repeat(200));
    let mut de_long = serde_json::Deserializer::from_str(&too_long_norm);
    assert!(deserialize_normalized_str::<verin::Trim, LenChars<1, 4>, _>(&mut de_long).is_err());

    // Domain rejection after wire decode succeeds:
    assert!(serde_json::from_str::<Refined<u8, Within<1, 10>>>("99").is_err());
}

#[test]
#[allow(clippy::too_many_lines)]
fn all_deserialize_rule_impls_and_macro_serde_roundtrip() {
    struct SelfKey;
    impl DistinctChecker<u8> for SelfKey {
        fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
            check_distinct_by(items, |x| x)
        }
    }
    impl verin::WireKeyPreserving<u8> for SelfKey {}

    // Symmetric StrCap Chars / Bytes combinations:
    assert_eq!(StrCap::Chars(4).tightest(StrCap::Bytes(10)), StrCap::Bytes(10));
    assert_eq!(StrCap::Chars(4).widest(StrCap::Bytes(10)), StrCap::Bytes(16));

    // Exercise every DeserializeRule impl on Refined:
    let within_val: Refined<u8, Within<1, 10>> = serde_json::from_str("5").unwrap();
    assert_eq!(serde_json::to_string(&within_val).unwrap(), "5");
    let at_least_val: Refined<u8, AtLeast<2>> = serde_json::from_str("5").unwrap();
    assert_eq!(*at_least_val.as_inner(), 5);
    let at_most_val: Refined<u8, AtMost<10>> = serde_json::from_str("5").unwrap();
    assert_eq!(*at_most_val.as_inner(), 5);
    let idx_val: Refined<usize, IndexBelow<4>> = serde_json::from_str("2").unwrap();
    assert_eq!(*idx_val.as_inner(), 2);

    let dur_json = serde_json::to_string(&Duration::from_secs(2)).unwrap();
    let d1: Refined<Duration, DurationInRange<1_000_000_000, 5_000_000_000>> =
        serde_json::from_str(&dur_json).unwrap();
    let d2: Refined<Duration, DurationAtLeast<1_000_000_000>> =
        serde_json::from_str(&dur_json).unwrap();
    let d3: Refined<Duration, DurationAtMost<5_000_000_000>> =
        serde_json::from_str(&dur_json).unwrap();
    assert_eq!(*d1.as_inner(), Duration::from_secs(2));
    assert_eq!(*d2.as_inner(), Duration::from_secs(2));
    assert_eq!(*d3.as_inner(), Duration::from_secs(2));

    let f1: Refined<f64, Finite> = serde_json::from_str("1.5").unwrap();
    let f2: Refined<f64, FloatInRange<0, 1, 2, 1>> = serde_json::from_str("1.5").unwrap();
    assert!((*f1.as_inner() - 1.5).abs() < f64::EPSILON);
    assert!((*f2.as_inner() - 1.5).abs() < f64::EPSILON);

    let v1: Refined<Vec<u8>, Distinct> = serde_json::from_str("[1,2,3]").unwrap();
    let v2: Refined<Vec<u8>, DistinctBy<SelfKey>> = serde_json::from_str("[1,2,3]").unwrap();
    assert_eq!(v1.as_inner(), &vec![1, 2, 3]);
    assert_eq!(v2.as_inner(), &vec![1, 2, 3]);

    // And<L, R> choosing tighter cap whether on left or right:
    let v_left: Refined<Vec<u8>, And<LenItems<1, 2>, Distinct>> =
        serde_json::from_str("[1,2]").unwrap();
    let v_right: Refined<Vec<u8>, And<Distinct, LenItems<1, 2>>> =
        serde_json::from_str("[1,2]").unwrap();
    assert_eq!(v_left.as_inner(), v_right.as_inner());
    assert!(
        serde_json::from_str::<Refined<Vec<u8>, And<Distinct, LenItems<1, 2>>>>("[1,2,3]").is_err()
    );

    // CapPolicy combinators full matrix:
    assert_eq!(CapPolicy::Uncapped.tightest(CapPolicy::StrBytes(8)), CapPolicy::StrBytes(8));
    assert_eq!(CapPolicy::StrBytes(8).tightest(CapPolicy::Uncapped), CapPolicy::StrBytes(8));
    assert_eq!(CapPolicy::StrBytes(4).tightest(CapPolicy::StrBytes(8)), CapPolicy::StrBytes(4));
    assert_eq!(CapPolicy::StrBytes(8).tightest(CapPolicy::StrBytes(4)), CapPolicy::StrBytes(4));
    assert_eq!(CapPolicy::StrChars(4).tightest(CapPolicy::StrChars(8)), CapPolicy::StrChars(4));
    assert_eq!(CapPolicy::StrChars(8).tightest(CapPolicy::StrChars(4)), CapPolicy::StrChars(4));
    assert_eq!(CapPolicy::StrBytes(4).tightest(CapPolicy::StrChars(8)), CapPolicy::StrBytes(4));
    assert_eq!(CapPolicy::StrBytes(40).tightest(CapPolicy::StrChars(4)), CapPolicy::StrChars(4));
    assert_eq!(CapPolicy::SeqItems(2).tightest(CapPolicy::SeqItems(5)), CapPolicy::SeqItems(2));
    assert_eq!(CapPolicy::SeqItems(5).tightest(CapPolicy::SeqItems(2)), CapPolicy::SeqItems(2));
    assert_eq!(
        CapPolicy::MapEntries(2).tightest(CapPolicy::MapEntries(5)),
        CapPolicy::MapEntries(2)
    );
    assert_eq!(
        CapPolicy::MapEntries(5).tightest(CapPolicy::MapEntries(2)),
        CapPolicy::MapEntries(2)
    );
    assert_eq!(CapPolicy::SeqItems(2).tightest(CapPolicy::StrBytes(5)), CapPolicy::SeqItems(2));

    assert_eq!(StrCap::Bytes(4).widest(StrCap::Bytes(8)), StrCap::Bytes(8));
    assert_eq!(StrCap::Bytes(8).widest(StrCap::Bytes(4)), StrCap::Bytes(8));
    assert_eq!(StrCap::Chars(4).widest(StrCap::Chars(8)), StrCap::Chars(8));
    assert_eq!(StrCap::Chars(8).widest(StrCap::Chars(4)), StrCap::Chars(8));
    assert_eq!(StrCap::Bytes(40).widest(StrCap::Chars(4)), StrCap::Bytes(40));
    assert_eq!(StrCap::Bytes(4).widest(StrCap::Chars(8)), StrCap::Bytes(32));
    assert_eq!(StrCap::Bytes(4).widest(StrCap::Uncapped), StrCap::Uncapped);

    assert_eq!(StrCap::Bytes(4).with_normalization_slack(), StrCap::Bytes(68));
    assert_eq!(StrCap::Chars(4).with_normalization_slack(), StrCap::Chars(68));
    assert_eq!(StrCap::Uncapped.with_normalization_slack(), StrCap::Uncapped);

    // Feature-gated foreign carriers:
    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;
        use verin::{DateAtLeast, DateAtMost, DateInRange, DateParseError, ymd_to_ce_days};
        const MIN: i32 = ymd_to_ce_days(1, 1, 1).unwrap();
        const MAX: i32 = ymd_to_ce_days(9999, 12, 31).unwrap();

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct DateEnvelope {
            #[verin(0001-01-01..=9999-12-31)]
            day: NaiveDate,
        }

        let _: Refined<NaiveDate, DateInRange<MIN, MAX>> =
            serde_json::from_str(r#""2024-02-29""#).unwrap();
        let _: Refined<NaiveDate, DateAtLeast<MIN>> =
            serde_json::from_str(r#""+10000-01-01""#).unwrap();
        let _: Refined<NaiveDate, DateAtMost<MAX>> =
            serde_json::from_str(r#""-0001-12-31""#).unwrap();

        for (non_canonical, raw_col, labeled_col) in [
            ("2024-2-28", 11, 18),
            ("2024-02-8", 11, 18),
            ("2024-2-8", 10, 17),
            (" 2024-02-28", 13, 20),
            ("2024-02-28 ", 13, 20),
            ("  2024-02-28\t", 16, 23),
            ("\n2024-02-28", 14, 21),
            ("2024- 02-28", 13, 20),
            ("2024 -02-28", 13, 20),
            ("+2024-02-28", 13, 20),
            ("02024-02-28", 13, 20),
            ("2024-02-028", 13, 20),
            ("-0000-01-01", 13, 20),
            ("+00000-01-01", 14, 21),
            ("-00001-01-01", 14, 21),
            ("2025-02-29", 12, 19),
            // Exactly 13 UTF-8 bytes (12 chars): passes the 13-byte cap and fails canonical parsing.
            ("2024-02-28\u{00E9}a", 15, 22),
        ] {
            let wire = serde_json::to_string(non_canonical).unwrap();
            let raw_err = serde_json::from_str::<Refined<NaiveDate, DateInRange<MIN, MAX>>>(&wire)
                .unwrap_err()
                .to_string();
            assert_eq!(
                raw_err,
                format!("{DateParseError} at line 1 column {raw_col}"),
                "unexpected canonical date error for {non_canonical:?}"
            );
            let labeled_json = format!(r#"{{"day":{wire}}}"#);
            let labeled =
                serde_json::from_str::<DateEnvelope>(&labeled_json).unwrap_err().to_string();
            assert_eq!(
                labeled,
                format!("field `day`: {DateParseError} at line 1 column {labeled_col}"),
                "unexpected labeled canonical date error for {non_canonical:?}"
            );
        }

        for (oversized, raw_col, labeled_col) in [
            ("2024-02-28T00:00", 18, 25),
            ("2024-02-28T00:00:00", 21, 28),
            ("2024-02-28    ", 16, 23),
            // 14 UTF-8 bytes (12 chars): exceeds the 13-byte decode limit even though char count <= 13.
            ("2024-02-28\u{00E9}\u{00E9}", 16, 23),
        ] {
            let wire = serde_json::to_string(oversized).unwrap();
            let raw_err = serde_json::from_str::<Refined<NaiveDate, DateInRange<MIN, MAX>>>(&wire)
                .unwrap_err()
                .to_string();
            assert_eq!(
                raw_err,
                format!("string byte length exceeds ingress cap at line 1 column {raw_col}"),
                "unexpected cap error for {oversized:?}"
            );
            let labeled_json = format!(r#"{{"day":{wire}}}"#);
            let labeled =
                serde_json::from_str::<DateEnvelope>(&labeled_json).unwrap_err().to_string();
            assert_eq!(
                labeled,
                format!(
                    "field `day`: string byte length exceeds ingress cap at line 1 column {labeled_col}"
                ),
                "unexpected labeled cap error for {oversized:?}"
            );
        }
    }

    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;
        use verin::{DecimalInRange, DecimalMaxScale};
        let _: Refined<Decimal, DecimalInRange<1, 2, 100, 0>> =
            serde_json::from_str(r#""12.34""#).unwrap();
        let _: Refined<Decimal, DecimalMaxScale<2>> = serde_json::from_str(r#""12.34""#).unwrap();
    }

    #[cfg(feature = "url")]
    {
        use url::Url;
        use verin::{HttpUrl, HttpUrlError};

        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct HookUrl(Url);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct HookModel {
            endpoint: HookUrl,
        }

        let url_val: Refined<Url, HttpUrl> =
            serde_json::from_str(r#""https://example.com/hook""#).unwrap();
        assert_eq!(url_val.as_inner().host_str(), Some("example.com"));
        for (input, expected) in [
            (r#""not a valid url""#, HttpUrlError::InvalidUrl),
            (r#""ftp://example.com""#, HttpUrlError::UnsupportedScheme),
            (r#""https://user:pass@example.com/""#, HttpUrlError::HasUserinfo),
            (r#""https://example.com/#frag""#, HttpUrlError::HasFragment),
        ] {
            let err = serde_json::from_str::<Refined<Url, HttpUrl>>(input).unwrap_err().to_string();
            assert!(err.contains(&expected.to_string()), "unexpected error {err:?} for {input}");
            let labeled_json = format!(r#"{{"endpoint":{input}}}"#);
            let labeled = serde_json::from_str::<HookModel>(&labeled_json).unwrap_err().to_string();
            assert!(
                labeled.contains(&format!("field `endpoint`: {expected}")),
                "unexpected labeled error {labeled:?} for {input}"
            );
        }
        for non_canonical in [
            r#""HTTP://A""#,
            r#""Https://h/""#,
            r#""http:h""#,
            r#""http:/h""#,
            r#""http:\\\\h""#,
            r#""  http://h""#,
            r#""\thttp://h""#,
            r#""http://h  ""#,
            r#""\u0001http://h""#,
            r#""http://a\tb/""#,
            r#""http://a\nb/""#,
        ] {
            let err = serde_json::from_str::<Refined<Url, HttpUrl>>(non_canonical)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(&HttpUrlError::NotCanonical.to_string()),
                "expected NotCanonical error for {non_canonical}, got {err:?}"
            );
            let labeled_json = format!(r#"{{"endpoint":{non_canonical}}}"#);
            let labeled = serde_json::from_str::<HookModel>(&labeled_json).unwrap_err().to_string();
            assert!(
                labeled.contains(&format!("field `endpoint`: {}", HttpUrlError::NotCanonical)),
                "expected labeled NotCanonical for {non_canonical}, got {labeled:?}"
            );
        }
        let huge_url = format!(r#""https://example.com/{}""#, "a".repeat(2_100));
        let err = serde_json::from_str::<Refined<Url, HttpUrl>>(&huge_url).unwrap_err().to_string();
        assert!(
            err.contains("string byte length exceeds ingress cap"),
            "unexpected cap error {err:?}"
        );
        let labeled_huge = format!(r#"{{"endpoint":{huge_url}}}"#);
        let labeled = serde_json::from_str::<HookModel>(&labeled_huge).unwrap_err().to_string();
        assert!(
            labeled.contains("field `endpoint`: string byte length exceeds ingress cap"),
            "unexpected labeled cap error {labeled:?}"
        );
    }
}

#[test]
fn strict_model_serde_rejects_unknown_duplicate_missing_and_roundtrips() {
    #[verin::domain(bytes(1..=8), each_char(ascii_lowercase | ascii_digit))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Tag(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Mode {
        #[verin(wire = "fast")]
        Fast,
        #[verin(wire = "safe")]
        Safe,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Payload {
        tag: Tag,
        mode: Mode,
        #[verin(len(1..=2))]
        items: Vec<u8>,
    }

    let ok: Payload = serde_json::from_str(r#"{"tag":"abc","mode":"fast","items":[1,2]}"#).unwrap();
    let roundtrip: Payload = serde_json::from_str(&serde_json::to_string(&ok).unwrap()).unwrap();
    assert_eq!(ok, roundtrip);

    // Unknown field:
    assert!(
        serde_json::from_str::<Payload>(r#"{"tag":"abc","mode":"fast","items":[1],"extra":1}"#)
            .is_err()
    );
    // Duplicate field:
    assert!(
        serde_json::from_str::<Payload>(r#"{"tag":"abc","tag":"def","mode":"fast","items":[1]}"#)
            .is_err()
    );
    // Missing field:
    assert!(serde_json::from_str::<Payload>(r#"{"tag":"abc","mode":"fast"}"#).is_err());
    // Oversized unknown field key (> 64 bytes) reports bounded unknown_field:
    let huge_key = format!(r#"{{"{}":1}}"#, "k".repeat(200));
    let huge_err = serde_json::from_str::<Payload>(&huge_key).unwrap_err().to_string();
    assert!(huge_err.starts_with(&format!("unknown field `{}...`, expected", "k".repeat(61))));
    // ClosedSet unrecognized wire values (both short and over max_wire_bytes) report ClosedSetError:
    let mode_long_err =
        serde_json::from_str::<Mode>(r#""way-too-long-variant""#).unwrap_err().to_string();
    assert!(
        mode_long_err.starts_with(r#"unrecognized closed-set wire value "way-too-long-variant""#),
        "unexpected error: {mode_long_err}"
    );
    let mode_huge_err = serde_json::from_str::<Mode>(&format!(r#""{}""#, "z".repeat(10_000)))
        .unwrap_err()
        .to_string();
    assert!(
        mode_huge_err.starts_with(&format!(
            "unrecognized closed-set wire value {:?}... (truncated)",
            "z".repeat(verin::CLOSED_SET_ERROR_MAX_CHARS)
        )),
        "unexpected error: {mode_huge_err}"
    );

    // Exact StrChars UTF-8 byte-ceiling boundary (3 × 4-byte emoji == 12 bytes == max * 4):
    #[verin::domain(chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThreeChars(String);

    let emoji_ok: ThreeChars = serde_json::from_str(r#""😀😀😀""#).unwrap();
    assert_eq!(emoji_ok.as_ref(), "😀😀😀");
    let ascii_over = serde_json::from_str::<ThreeChars>(r#""abcd""#).unwrap_err();
    assert!(ascii_over.to_string().starts_with("character count 4 is out of allowed range"));

    // And<L, R> selects the tighter cap regardless of whether L or R carries it:
    {
        type LeftCapped = Refined<Vec<usize>, And<LenItems<1, 2>, Distinct>>;
        type RightCapped = Refined<Vec<usize>, And<Distinct, LenItems<1, 2>>>;
        let pulled_l = AtomicUsize::new(0);
        assert!(LeftCapped::deserialize(CountingSeqDe { total: 100, pulled: &pulled_l }).is_err());
        assert_eq!(pulled_l.load(Ordering::SeqCst), 3);
        let pulled_r = AtomicUsize::new(0);
        assert!(RightCapped::deserialize(CountingSeqDe { total: 100, pulled: &pulled_r }).is_err());
        assert_eq!(pulled_r.load(Ordering::SeqCst), 3);
    }
}

#[test]
fn duration_model_field_preserves_labels_and_bounds_unknown_fields() {
    #[verin::domain(250ms..=30s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Timeout(Duration);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Job {
        du: Timeout,
    }

    assert_eq!(
        serde_json::from_str::<Job>(r#"{"du":{"secs":1,"nanos":0}}"#).unwrap().du().as_inner(),
        &Duration::from_secs(1)
    );
    for (input, expected_prefix) in [
        (r#"{"du":{"secs":1}}"#, "field `du`: missing field `nanos`"),
        (r#"{"du":{"secs":1,"secs":2,"nanos":0}}"#, "field `du`: duplicate field `secs`"),
        (
            r#"{"du":{"secs":1,"nanos":0,"extra":1}}"#,
            "field `du`: unknown field `extra`, expected `secs` or `nanos`",
        ),
        (
            r#"{"du":{"secs":18446744073709551615,"nanos":1000000000}}"#,
            "field `du`: duration nanos must be < 1_000_000_000",
        ),
        (
            r#"{"du":{"secs":0,"nanos":1000000000}}"#,
            "field `du`: duration nanos must be < 1_000_000_000",
        ),
        (
            r#"{"du":{"secs":0,"nanos":2500000000}}"#,
            "field `du`: duration nanos must be < 1_000_000_000",
        ),
        (r#"{"du":[1,0]}"#, "field `du`: invalid type: sequence"),
        (r#"{"du":[0,1500000000]}"#, "field `du`: invalid type: sequence"),
        (r#"{"du":{"secs":0,"nanos":0}}"#, "field `du`: duration 0ns is below the allowed minimum"),
        (r#"{"du":{"secs":"bad","nanos":0}}"#, "field `du`: invalid type: string \"bad\""),
    ] {
        let err = serde_json::from_str::<Job>(input).unwrap_err().to_string();
        assert!(err.starts_with(expected_prefix), "input {input}: got `{err}`");
    }
    let ok_max_nanos: Job = serde_json::from_str(r#"{"du":{"secs":1,"nanos":999999999}}"#).unwrap();
    assert_eq!(*ok_max_nanos.du().as_inner(), Duration::new(1, 999_999_999));

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PlainDurJob {
        du: Duration,
    }
    let plain_ok: PlainDurJob =
        serde_json::from_str(r#"{"du":{"secs":0,"nanos":999999999}}"#).unwrap();
    assert_eq!(*plain_ok.du(), Duration::new(0, 999_999_999));
    for bad in [
        r#"{"du":{"secs":0,"nanos":1000000000}}"#,
        r#"{"du":{"secs":0,"nanos":2500000000}}"#,
        r#"{"du":[1,0]}"#,
        r#"{"du":[0,1500000000]}"#,
    ] {
        assert!(
            serde_json::from_str::<PlainDurJob>(bad).is_err(),
            "plain Duration model accepted non-canonical payload: {bad}"
        );
    }
    let dur_eof = serde_json::from_str::<Job>(r#"{"du":{"secs":1"#).unwrap_err();
    assert!(dur_eof.is_eof(), "expected EOF error, got `{dur_eof}`");
    let dur_huge = serde_json::from_str::<Job>(&format!(
        r#"{{"du":{{"secs":1,"nanos":0,"{}":1}}}}"#,
        "x".repeat(5000)
    ))
    .unwrap_err()
    .to_string();
    assert!(
        dur_huge.starts_with(&format!(
            "field `du`: unknown field `{}...`, expected `secs` or `nanos`",
            "x".repeat(253)
        )),
        "got `{dur_huge}`"
    );
}

fn from_compact_non_human_readable<T: serde::de::DeserializeOwned>(
    json: &str,
) -> Result<T, serde_json::Error> {
    struct CompactNonHumanReadable<D>(D);
    struct CompactVisitor<V>(V);
    struct CompactSeq<A>(A);
    struct CompactSeed<T>(T);

    impl<'de, T: serde::de::DeserializeSeed<'de>> serde::de::DeserializeSeed<'de> for CompactSeed<T> {
        type Value = T::Value;

        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            self.0.deserialize(CompactNonHumanReadable(deserializer))
        }
    }

    impl<'de, A: serde::de::SeqAccess<'de>> serde::de::SeqAccess<'de> for CompactSeq<A> {
        type Error = A::Error;

        fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Self::Error> {
            self.0.next_element_seed(CompactSeed(seed))
        }
    }

    impl<'de, V: serde::de::Visitor<'de>> serde::de::Visitor<'de> for CompactVisitor<V> {
        type Value = V::Value;

        fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            self.0.expecting(f)
        }

        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            self.0.visit_u64(v)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            self.0.visit_seq(CompactSeq(seq))
        }
    }

    impl<'de, D: serde::Deserializer<'de>> serde::Deserializer<'de> for CompactNonHumanReadable<D> {
        type Error = D::Error;

        fn is_human_readable(&self) -> bool {
            false
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }

        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.deserialize_any(CompactVisitor(visitor))
        }
    }

    let mut de = serde_json::Deserializer::from_str(json);
    let value = T::deserialize(CompactNonHumanReadable(&mut de))?;
    de.end()?;
    Ok(value)
}

#[test]
fn duration_compact_sequence_round_trips_for_non_human_readable_codecs() {
    use core::time::Duration;

    #[verin::domain(1s..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Timeout(Duration);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Job {
        du: Timeout,
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PlainDurJob {
        du: Duration,
    }

    assert_eq!(
        from_compact_non_human_readable::<Timeout>("[1,999999999]").unwrap().into_inner(),
        Duration::new(1, 999_999_999)
    );
    for bad in ["[]", "[1]", "[1,0,2]", "[0,1000000000]", "[0,0]"] {
        assert!(
            from_compact_non_human_readable::<Timeout>(bad).is_err(),
            "compact Timeout accepted {bad}"
        );
    }

    let job: Job = from_compact_non_human_readable("[[1,500]]").unwrap();
    assert_eq!(*job.du().as_inner(), Duration::new(1, 500));
    let plain: PlainDurJob = from_compact_non_human_readable("[[0,999999999]]").unwrap();
    assert_eq!(*plain.du(), Duration::new(0, 999_999_999));

    let err =
        from_compact_non_human_readable::<PlainDurJob>("[[0,1000000000]]").unwrap_err().to_string();
    assert!(
        err.starts_with("field `du`: duration nanos must be < 1_000_000_000"),
        "expected labeled overflow error, got: {err}"
    );
}

#[test]
fn sequence_domains_report_domain_length_error_past_max_without_decoding_excess() {
    #[verin::domain(3..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Num(u8);

    #[verin::domain(len(0..=5))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedSeq(Vec<Num>);

    #[verin::domain(len(3..=5), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctSeq(Vec<Num>);

    #[verin::domain(len(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericSeq<T>(Vec<T>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SeqModel {
        #[verin(len(1..=3))]
        items: Vec<Num>,
    }

    let n = |x| Num::try_new(x).unwrap();
    let want_6 = BoundedSeq::try_new(vec![n(3); 6]).unwrap_err().to_string();
    assert_eq!(want_6, "collection length 6 is out of allowed range");

    assert!(
        serde_json::from_str::<BoundedSeq>("[3,3,3,3,3,3]")
            .unwrap_err()
            .to_string()
            .starts_with(&want_6)
    );
    assert!(
        serde_json::from_str::<BoundedSeq>("[3,3,3,3,3,3,3,3,3]")
            .unwrap_err()
            .to_string()
            .starts_with(&want_6)
    );
    assert!(
        serde_json::from_str::<DistinctSeq>("[3,4,5,6,7,8]")
            .unwrap_err()
            .to_string()
            .starts_with(&want_6)
    );
    assert!(
        serde_json::from_str::<GenericSeq<Num>>("[3,4,5,6]")
            .unwrap_err()
            .to_string()
            .starts_with("collection length 4 is out of allowed range")
    );
    assert!(
        serde_json::from_str::<SeqModel>(r#"{"items":[3,4,5,6]}"#)
            .unwrap_err()
            .to_string()
            .starts_with("field `items`: collection length 4 is out of allowed range")
    );

    // Oversized stream still aborts at MAX + 1 without decoding tail elements:
    let pulled = AtomicUsize::new(0);
    let err = GenericSeq::<usize>::deserialize(CountingSeqDe { total: 100_000, pulled: &pulled })
        .unwrap_err();
    assert_eq!(err.to_string(), "collection length 4 is out of allowed range");
    assert_eq!(pulled.load(Ordering::SeqCst), 4);
}

#[test]
fn non_normalizing_string_domains_report_domain_length_errors_in_predicate_order() {
    #[verin::domain(chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CharsOnly(String);

    #[verin::domain(chars(1..=3), bytes(3..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CharsThenBytes(String);

    #[verin::domain(bytes(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BytesOnly(String);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct StrModel {
        #[verin(chars(1..=3))]
        inline_chars: String,
        #[verin(bytes(1..=3))]
        inline_bytes: Box<str>,
        #[verin(bytes(1..=3))]
        inline_cow: std::borrow::Cow<'static, str>,
    }

    assert_eq!(
        serde_json::from_str::<CharsOnly>(r#""abcd""#).unwrap_err().to_string(),
        format!("{} at line 1 column 6", CharsOnly::try_new("abcd".into()).unwrap_err())
    );
    assert_eq!(
        serde_json::from_str::<CharsThenBytes>(r#""abcd""#).unwrap_err().to_string(),
        format!("{} at line 1 column 6", CharsThenBytes::try_new("abcd".into()).unwrap_err())
    );
    assert_eq!(
        serde_json::from_str::<CharsThenBytes>(r#""éé""#).unwrap_err().to_string(),
        format!("{} at line 1 column 6", CharsThenBytes::try_new("éé".into()).unwrap_err())
    );
    assert_eq!(
        serde_json::from_str::<BytesOnly>(r#""abcd""#).unwrap_err().to_string(),
        format!("{} at line 1 column 6", BytesOnly::try_new("abcd".into()).unwrap_err())
    );
    assert!(
        serde_json::from_str::<CharsOnly>(&format!(r#""{}""#, "a".repeat(200)))
            .unwrap_err()
            .to_string()
            .starts_with("string character count exceeds ingress cap")
    );
    assert!(
        serde_json::from_str::<BytesOnly>(&format!(r#""{}""#, "a".repeat(200)))
            .unwrap_err()
            .to_string()
            .starts_with("string byte length exceeds ingress cap")
    );
    assert!(
        serde_json::from_str::<StrModel>(
            r#"{"inline_chars":"abcd","inline_bytes":"ok","inline_cow":"ok"}"#
        )
        .unwrap_err()
        .to_string()
        .starts_with("field `inline_chars`: character count 4 is out of allowed range")
    );
    assert!(
        serde_json::from_str::<StrModel>(
            r#"{"inline_chars":"ok","inline_bytes":"abcd","inline_cow":"ok"}"#
        )
        .unwrap_err()
        .to_string()
        .starts_with("field `inline_bytes`: byte length 4 is out of allowed range")
    );
    assert!(
        serde_json::from_str::<StrModel>(
            r#"{"inline_chars":"ok","inline_bytes":"ok","inline_cow":"abcd"}"#
        )
        .unwrap_err()
        .to_string()
        .starts_with("field `inline_cow`: byte length 4 is out of allowed range")
    );
    let huge = "a".repeat(200);
    assert!(
        serde_json::from_str::<StrModel>(&format!(
            r#"{{"inline_chars":"ok","inline_bytes":"{huge}","inline_cow":"ok"}}"#
        ))
        .unwrap_err()
        .to_string()
        .starts_with("field `inline_bytes`: string byte length exceeds ingress cap")
    );
    assert!(
        serde_json::from_str::<StrModel>(&format!(
            r#"{{"inline_chars":"ok","inline_bytes":"ok","inline_cow":"{huge}"}}"#
        ))
        .unwrap_err()
        .to_string()
        .starts_with("field `inline_cow`: string byte length exceeds ingress cap")
    );
}

#[test]
fn model_unknown_key_past_field_name_cap_reports_bounded_unknown_field() {
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LongFieldModel {
        a: u8,
        fxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx:
            u8,
    }

    let long_field = "fxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";
    let ok_long = format!(r#"{{"a":1,"{long_field}":2}}"#);
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<LongFieldModel>(&ok_long).unwrap()).unwrap(),
        ok_long
    );

    let near_err =
        serde_json::from_str::<LongFieldModel>(&format!(r#"{{"a":1,"{long_field}y":2}}"#))
            .unwrap_err()
            .to_string();
    assert!(
        near_err.starts_with(&format!("unknown field `{}...`, expected", &long_field[..97])),
        "unexpected near-key error: {near_err}"
    );

    let huge_long_err = serde_json::from_str::<LongFieldModel>(&format!(
        r#"{{"a":1,"{long_field}":2,"{}":3}}"#,
        "z".repeat(5000)
    ))
    .unwrap_err()
    .to_string();
    assert!(
        huge_long_err.starts_with(&format!("unknown field `{}...`, expected", "z".repeat(97))),
        "unexpected huge-key error: {huge_long_err}"
    );
    assert!(huge_long_err.len() < 300, "error must stay bounded: len={}", huge_long_err.len());
}

/// Non-human-readable binary deserializer emitting raw `&[u8]`.
#[cfg(feature = "uuid")]
struct BinaryBytesDe<'a>(&'a [u8]);

#[cfg(feature = "uuid")]
impl<'de> Deserializer<'de> for BinaryBytesDe<'de> {
    type Error = TestErr;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_bytes(self.0)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// Non-human-readable byte-sequence deserializer advertising an overstated
/// `size_hint = usize::MAX` and counting exact element reads.
#[cfg(feature = "uuid")]
struct CountingBinarySeqDe<'a> {
    total: usize,
    pulled: &'a AtomicUsize,
}

#[cfg(feature = "uuid")]
struct CountingBinarySeqAccess<'a> {
    remaining: usize,
    pulled: &'a AtomicUsize,
}

#[cfg(feature = "uuid")]
impl<'de> SeqAccess<'de> for CountingBinarySeqAccess<'_> {
    type Error = TestErr;

    fn size_hint(&self) -> Option<usize> {
        Some(usize::MAX)
    }

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        let idx = self.pulled.fetch_add(1, Ordering::SeqCst);
        let byte: u8 = match idx {
            6 => 0x70,
            8 => 0x80,
            _ => 0x11,
        };
        seed.deserialize(byte.into_deserializer()).map(Some)
    }
}

#[cfg(feature = "uuid")]
impl<'de> Deserializer<'de> for CountingBinarySeqDe<'_> {
    type Error = TestErr;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_seq(CountingBinarySeqAccess { remaining: self.total, pulled: self.pulled })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[cfg(feature = "uuid")]
struct CountingUuidSeqDe<'a> {
    total: usize,
    pulled: &'a AtomicUsize,
    val: &'a str,
}

#[cfg(feature = "uuid")]
struct CountingUuidSeqAccess<'a> {
    remaining: usize,
    pulled: &'a AtomicUsize,
    val: &'a str,
}

#[cfg(feature = "uuid")]
impl<'de> SeqAccess<'de> for CountingUuidSeqAccess<'de> {
    type Error = TestErr;

    fn size_hint(&self) -> Option<usize> {
        Some(usize::MAX)
    }

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        self.pulled.fetch_add(1, Ordering::SeqCst);
        seed.deserialize(self.val.into_deserializer()).map(Some)
    }
}

#[cfg(feature = "uuid")]
impl<'de> Deserializer<'de> for CountingUuidSeqDe<'de> {
    type Error = TestErr;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(de::Error::custom("unexpected deserialize_any"))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_seq(CountingUuidSeqAccess {
            remaining: self.total,
            pulled: self.pulled,
            val: self.val,
        })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[cfg(feature = "uuid")]
#[test]
fn uuid_serde_binary_wire_parity() {
    use uuid::Uuid;
    use verin::UuidVersion;

    #[verin::domain(uuid_v7)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EventId(Uuid);

    let valid_v7 = Uuid::parse_str("0195f1a2-0000-7000-8000-000000000007").unwrap();
    let valid_bytes = *valid_v7.as_bytes();

    // Binary wire deserialization parity between Refined<Uuid, UuidVersion<7>> and EventId:
    let from_bin =
        Refined::<Uuid, UuidVersion<7>>::deserialize(BinaryBytesDe(&valid_bytes)).unwrap();
    let domain_from_bin = EventId::deserialize(BinaryBytesDe(&valid_bytes)).unwrap();
    assert_eq!(*from_bin.as_inner(), valid_v7);
    assert_eq!(*domain_from_bin.as_inner(), valid_v7);

    // Reject nil, max, truncated (15B), and oversized (17B) binary inputs on both:
    let mut over_bin = [0u8; 17];
    over_bin[..16].copy_from_slice(&valid_bytes);
    for bad in [&[0u8; 16][..], &[0xffu8; 16][..], &valid_bytes[..15], &over_bin[..]] {
        assert!(Refined::<Uuid, UuidVersion<7>>::deserialize(BinaryBytesDe(bad)).is_err());
        assert!(EventId::deserialize(BinaryBytesDe(bad)).is_err());
    }

    // Oversized binary sequence rejected with 0 elements read on both:
    let pulled_seq = AtomicUsize::new(0);
    assert!(
        Refined::<Uuid, UuidVersion<7>>::deserialize(CountingBinarySeqDe {
            total: 100_000,
            pulled: &pulled_seq,
        })
        .is_err()
    );
    assert!(
        EventId::deserialize(CountingBinarySeqDe { total: 100_000, pulled: &pulled_seq }).is_err()
    );
    assert_eq!(
        pulled_seq.load(Ordering::SeqCst),
        0,
        "binary UUID visitor must reject byte sequences before reading any element"
    );
}

#[cfg(feature = "uuid")]
#[test]
fn uuid_serde_size_limits_binary_wire_and_strict_model() {
    use uuid::Uuid;
    use verin::UUID_STR_LEN;

    #[verin::domain(uuid_v7)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EventId(Uuid);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EventEnvelope {
        id: EventId,
        #[verin(1..=100)]
        count: u16,
    }

    let valid_v7_str = "0195f1a2-0000-7000-8000-000000000007";
    let valid_v4_str = "550e8400-e29b-41d4-a716-446655440000";

    // 1. Human-readable OwnedStringDe accepts canonical v7 and rejects non-canonical or >36B inputs in O(1).
    let parsed_owned = EventId::deserialize(OwnedStringDe(valid_v7_str.to_owned())).unwrap();
    assert_eq!(parsed_owned.as_inner().to_string(), valid_v7_str);

    let want_fmt = "input is not a canonical 36-byte hyphenated UUID";
    let over_37 = format!("{valid_v7_str}x");
    assert_eq!(over_37.len(), UUID_STR_LEN + 1);
    let huge = "a".repeat(10_000);
    for non_canonical in [
        over_37.as_str(),
        huge.as_str(),
        "0195f1a2000070008000000000000007",
        "{0195f1a2-0000-7000-8000-000000000007}",
        "urn:uuid:0195f1a2-0000-7000-8000-000000000007",
        " 0195f1a2-0000-7000-8000-000000000007 ",
    ] {
        let from_str_err = non_canonical.parse::<EventId>().unwrap_err().to_string();
        assert_eq!(from_str_err, want_fmt);
        let de_err = EventId::deserialize(OwnedStringDe(non_canonical.to_owned())).unwrap_err();
        assert_eq!(de_err.to_string(), want_fmt, "input: {non_canonical:?}");
    }

    // Wrong-version and nil/max UUIDs rejected:
    for bad in [
        valid_v4_str,
        "00000000-0000-0000-0000-000000000000",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
    ] {
        assert!(
            EventId::deserialize(OwnedStringDe(bad.to_owned())).is_err(),
            "should reject {bad}"
        );
    }

    // 2. Oversized sequence of EventId values under LenItems<1, 3> aborts at MAX + 1 = 4:
    let pulled_vec = AtomicUsize::new(0);
    assert!(
        Refined::<Vec<EventId>, LenItems<1, 3>>::deserialize(CountingUuidSeqDe {
            total: 100_000,
            pulled: &pulled_vec,
            val: valid_v7_str,
        })
        .is_err()
    );
    assert_eq!(pulled_vec.load(Ordering::SeqCst), 4, "must abort at MAX + 1 = 4");

    // 3. Strict #[verin::model] containing EventId:
    let json_ok = format!(r#"{{"id":"{valid_v7_str}","count":3}}"#);
    let env: EventEnvelope = serde_json::from_str(&json_ok).unwrap();
    let roundtrip: EventEnvelope =
        serde_json::from_str(&serde_json::to_string(&env).unwrap()).unwrap();
    assert_eq!(env, roundtrip);

    // Unknown, duplicate, missing, wrong-version, and oversized id rejected:
    assert!(
        serde_json::from_str::<EventEnvelope>(&format!(
            r#"{{"id":"{valid_v7_str}","count":3,"extra":1}}"#
        ))
        .is_err()
    );
    assert!(
        serde_json::from_str::<EventEnvelope>(&format!(
            r#"{{"id":"{valid_v7_str}","id":"{valid_v7_str}","count":3}}"#
        ))
        .is_err()
    );
    assert!(serde_json::from_str::<EventEnvelope>(r#"{"count":3}"#).is_err());
    assert!(
        serde_json::from_str::<EventEnvelope>(&format!(r#"{{"id":"{valid_v4_str}","count":3}}"#))
            .is_err()
    );
    assert!(
        serde_json::from_str::<EventEnvelope>(&format!(
            r#"{{"id":"{}","count":3}}"#,
            "a".repeat(1_000)
        ))
        .is_err()
    );
}

#[test]
fn capped_map_rejects_duplicate_keys_before_decoding_second_value() {
    static VALUE_DECODES: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, PartialEq, Eq, verin::Value)]
    struct CountingVal(u8);
    impl<'de> Deserialize<'de> for CountingVal {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            VALUE_DECODES.fetch_add(1, Ordering::SeqCst);
            u8::deserialize(deserializer).map(Self)
        }
    }

    #[verin::domain(normalize(trim, ascii_uppercase), chars(1..=8), each_char(ascii_uppercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct NormKey(String);

    VALUE_DECODES.store(0, Ordering::SeqCst);
    let err = serde_json::from_str::<Refined<BTreeMap<NormKey, CountingVal>, LenEntries<0, 4>>>(
        r#"{"ab":1," AB ":"bad"}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("duplicate map key"), "unexpected error: {err}");
    assert_eq!(VALUE_DECODES.load(Ordering::SeqCst), 1, "second value must never be decoded");
    assert!(
        serde_json::from_str::<Refined<BTreeMap<NormKey, CountingVal>, LenEntries<0, 4>>>(
            r#"{"ab":"bad"}"#,
        )
        .is_err()
    );
}

mod map_keys {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize, de::DeserializeOwned};
    use serde_json::{from_str, from_value, to_string, to_value};
    use verin::{LenEntries, Refined};

    #[derive(
        Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value, Serialize, Deserialize,
    )]
    #[serde(transparent)]
    struct Key {
        id: u8,
        #[serde(skip)]
        tag: u8,
    }

    #[derive(
        Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value, Serialize, Deserialize,
    )]
    #[serde(transparent)]
    struct Packed(u16);

    type Raw = BTreeMap<Key, u8>;
    type Checked = Refined<Raw, LenEntries<1, 2>>;

    #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct Map<K>(BTreeMap<K, u8>);

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct Record {
        #[verin(len_entries(1..=2))]
        entries: BTreeMap<Key, u8>,
    }

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct Envelope {
        #[verin(1..=2)]
        row: u8,
        entries: BTreeMap<Key, u8>,
    }

    fn duplicate<T: DeserializeOwned + std::fmt::Debug>(text: &str, message: &str) {
        let error = from_str::<T>(text).unwrap_err().to_string();
        assert!(error.starts_with(message), "{error}");
    }

    fn check_pair(id: u8, first: u8, last: u8) {
        let key = Key { id, tag: 0 };
        let raw = Raw::from([(key, first), (Key { id, tag: 1 }, last)]);
        let merged = Raw::from([(key, last)]);
        let text = format!(r#"{{"{id}":{first},"{id}":{last}}}"#);
        let single = format!(r#"{{"{id}":{last}}}"#);
        let map = Map::try_new(raw.clone()).unwrap();
        assert_eq!(to_string(&Checked::try_new(raw.clone()).unwrap()).unwrap(), text);
        duplicate::<Checked>(&text, "duplicate map key");

        let record = format!(r#"{{"entries":{text}}}"#);
        assert_eq!(to_string(&Record::try_new(raw.clone()).unwrap()).unwrap(), record);
        duplicate::<Record>(&record, "field `entries`: duplicate map key");

        let envelope = format!(r#"{{"row":1,"entries":{text}}}"#);
        assert_eq!(to_string(&Envelope::try_new(1, raw).unwrap()).unwrap(), envelope);
        assert_eq!(
            from_str::<Envelope>(&envelope).unwrap(),
            Envelope::try_new(1, merged.clone()).unwrap()
        );

        assert_eq!(to_string(&map).unwrap(), text);
        duplicate::<Map<Key>>(&text, "duplicate map key");
        assert_eq!(from_str::<Raw>(&text).unwrap(), merged);

        let value = to_value(&map).unwrap();
        assert_eq!(value, from_str::<serde_json::Value>(&text).unwrap());
        assert_eq!(value.to_string(), single);
        assert_eq!(from_value::<Map<Key>>(value).unwrap(), Map::try_new(merged).unwrap());

        let low = u16::from_be_bytes([id, 0]);
        let high = u16::from_be_bytes([id, 1]);
        let packed =
            Map::try_new(BTreeMap::from([(Packed(low), first), (Packed(high), last)])).unwrap();
        let lossless = format!(r#"{{"{low}":{first},"{high}":{last}}}"#);
        assert_eq!(to_string(&packed).unwrap(), lossless);
        assert_eq!(from_str::<Map<Packed>>(&lossless).unwrap(), packed);
    }

    mod tests {
        mod deserialize {
            use super::super::{
                Checked, Key, Map, Raw, Record, check_pair, duplicate, from_str, to_string,
            };

            #[test]
            fn skipped_tag_merges_names_in_either_value_order() {
                for (first, last) in [(2, 3), (3, 2)] {
                    check_pair(1, first, last);
                }
            }

            #[test]
            fn duplicate_precedes_bad_value() {
                let text = r#"{"1":2,"1":"bad"}"#;
                duplicate::<Checked>(text, "duplicate map key");
                duplicate::<Map<Key>>(text, "duplicate map key");
                duplicate::<Record>(
                    r#"{"entries":{"1":2,"1":"bad"}}"#,
                    "field `entries`: duplicate map key",
                );
            }

            #[test]
            fn distinct_names_round_trip_without_marker() {
                let raw = Raw::from([(Key { id: 1, tag: 0 }, 2), (Key { id: 2, tag: 0 }, 3)]);
                let text = r#"{"1":2,"2":3}"#;
                let checked = Checked::try_new(raw.clone()).unwrap();
                assert_eq!(to_string(&checked).unwrap(), text);
                assert_eq!(from_str::<Checked>(text).unwrap(), checked);
                let map = Map::try_new(raw.clone()).unwrap();
                assert_eq!(to_string(&map).unwrap(), text);
                assert_eq!(from_str::<Map<Key>>(text).unwrap(), map);
                let record = Record::try_new(raw).unwrap();
                let nested = r#"{"entries":{"1":2,"2":3}}"#;
                assert_eq!(to_string(&record).unwrap(), nested);
                assert_eq!(from_str::<Record>(nested).unwrap(), record);
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn only_packed_key_preserves_both_tags() {
                let config = Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(config)
                    .run(&(0..=u8::MAX, 0..=u8::MAX, 1..=u8::MAX), |(id, first, delta)| {
                        super::super::check_pair(id, first, first.wrapping_add(delta));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

/// Deserializing text passed as UTF-8 bytes (e.g. CSV header rows).
mod text_as_bytes {
    use serde::de::DeserializeOwned;
    use serde::de::value::{BytesDeserializer, Error, MapDeserializer};
    use std::collections::BTreeMap;

    #[verin::domain(normalize(trim), chars(1..=3), no_proptest)]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Code(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cabin {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
    }

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Columns(BTreeMap<Code, u8>);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Row {
        #[verin(1..=100)]
        seats: u8,
        rows: u8,
    }

    fn read_row<T: DeserializeOwned>(row: &[(&str, u8)]) -> Result<T, String> {
        let entries =
            row.iter().map(|&(name, n)| (BytesDeserializer::<Error>::new(name.as_bytes()), n));
        T::deserialize(MapDeserializer::new(entries)).map_err(|err| err.to_string())
    }

    fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
        T::deserialize(BytesDeserializer::<Error>::new(bytes)).map_err(|err| err.to_string())
    }

    #[test]
    fn model_field_names_can_be_bytes() {
        let row = read_row::<Row>(&[("seats", 7), ("rows", 2)]);

        assert_eq!(row, Ok(Row::try_new(7, 2).unwrap()));
        let unknown = read_row::<Row>(&[("seats", 7), ("aisles", 2)]).unwrap_err();
        assert!(unknown.starts_with("unknown field `aisles`"), "{unknown}");
        let long = read_row::<Row>(&[(&"x".repeat(65), 7)]).unwrap_err();
        assert_eq!(
            long,
            format!("unknown field `{}...`, expected `seats` or `rows`", "x".repeat(61))
        );
    }

    #[test]
    fn string_domains_closed_sets_and_map_keys_can_be_bytes() {
        let code = |text: &str| Code::try_new(text.to_owned()).unwrap();

        assert_eq!(read(b" ab "), Ok(code("ab")));
        assert_eq!(read(b"business"), Ok(Cabin::Business));

        #[cfg(feature = "uuid")]
        {
            #[verin::domain(uuid_v7, no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct EntityId(uuid::Uuid);

            let text = "e0e0e0e0-e0e0-7ae0-8be0-e0e0e0e0e0e0";
            let raw = uuid::Uuid::parse_str(text).unwrap();
            let expected = EntityId::try_new(raw).unwrap();
            assert_eq!(read(text.as_bytes()), Ok(expected));
            assert_eq!(read(raw.as_bytes()), Ok(EntityId::try_new(raw).unwrap()));
            assert!(read::<EntityId>(&[0xff; 36]).is_err());
            assert!(read::<EntityId>(b"e0e0e0e0-e0e0-4ae0-8be0-e0e0e0e0e0e0").is_err());
        }
        assert_eq!(
            read_row(&[("ab", 1), ("cd", 2)]),
            Ok(Columns::try_new(BTreeMap::from([(code("ab"), 1), (code("cd"), 2)])).unwrap())
        );
        for error in [read::<Code>(b"\xff").unwrap_err(), read::<Cabin>(b"\xff").unwrap_err()] {
            assert_eq!(error, "invalid value: byte array, expected a bounded UTF-8 string");
        }
    }

    #[test]
    fn total_map_rejects_oversized_key_and_excess_entries_at_ingress() {
        #[verin::closed_set(no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Mode {
            #[verin(wire = "fast")]
            Fast,
            #[verin(wire = "safe")]
            Safe,
        }

        let ok = read_row::<verin::TotalMap<Mode, u8>>(&[("safe", 2), ("fast", 1)]).unwrap();
        assert_eq!(ok[Mode::Fast], 1);
        assert_eq!(ok[Mode::Safe], 2);

        let long_key = "x".repeat(65);
        let long_err = read_row::<verin::TotalMap<Mode, u8>>(&[(&long_key, 1)]).unwrap_err();
        assert_eq!(
            long_err,
            format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "x".repeat(verin::CLOSED_SET_ERROR_MAX_CHARS)
            )
        );

        let late_dup_err =
            read_row::<verin::TotalMap<Mode, u8>>(&[("fast", 1), ("safe", 2), ("fast", 3)])
                .unwrap_err();
        assert_eq!(late_dup_err, "duplicate field `fast`");

        let late_unknown_err =
            read_row::<verin::TotalMap<Mode, u8>>(&[("fast", 1), ("safe", 2), ("extra", 3)])
                .unwrap_err();
        assert_eq!(late_unknown_err, "unrecognized closed-set wire value \"extra\"");
    }

    #[test]
    fn map_key_capture_preserves_ingress_caps_bounds_length_and_escapes_keys() {
        #[verin::domain(bytes(1..=4), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        struct ShortKey(String);

        #[verin::domain(1..=10, no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Small(u8);

        #[verin::closed_set(no_proptest)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum ClosedKey {
            #[verin(wire = "economy")]
            Economy,
            #[verin(wire = "business")]
            Business,
        }

        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct BoxedMaps {
            capped: BTreeMap<ShortKey, u8>,
            closed: BTreeMap<ClosedKey, u8>,
            open: BTreeMap<String, Small>,
        }

        // Oversized borrowed string and byte keys in capped and closed-set maps reject at
        // ingress before decoding any value.
        let huge = "x".repeat(100_000);
        let capped_str_err =
            serde_json::from_str::<BTreeMap<ShortKey, u8>>(&format!(r#"{{"{huge}":1}}"#))
                .unwrap_err()
                .to_string();
        assert!(capped_str_err.starts_with("string byte length exceeds ingress cap"));

        let capped_bytes_err = read_row::<BTreeMap<ShortKey, u8>>(&[(&huge, 1)]).unwrap_err();
        assert_eq!(capped_bytes_err, "string byte length exceeds ingress cap");

        let closed_bytes_err = read_row::<BTreeMap<ClosedKey, u8>>(&[(&huge, 1)]).unwrap_err();
        assert_eq!(
            closed_bytes_err,
            format!(
                "unrecognized closed-set wire value {:?}... (truncated)",
                "x".repeat(verin::CLOSED_SET_ERROR_MAX_CHARS)
            )
        );

        let model_capped_err = serde_json::from_str::<BoxedMaps>(&format!(
            r#"{{"capped":{{"{huge}":1}},"closed":{{}},"open":{{}}}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(model_capped_err.starts_with("field `capped`: string byte length exceeds ingress"));

        // Huge uncapped String keys truncate cleanly at <= 64 bytes on a UTF-8 boundary.
        let long_ascii = "a".repeat(4096);
        let ascii_err = serde_json::from_str::<BoxedMaps>(&format!(
            r#"{{"capped":{{}},"closed":{{}},"open":{{"{long_ascii}":0}}}}"#
        ))
        .unwrap_err()
        .to_string();
        let expected_ascii = format!(
            "field `open`: key `{}...`: value 0 is below the allowed minimum",
            "a".repeat(61)
        );
        assert!(ascii_err.starts_with(&expected_ascii), "unexpected error: {ascii_err}");

        let long_utf8 = "é".repeat(40);
        let utf8_err = serde_json::from_str::<BoxedMaps>(&format!(
            r#"{{"capped":{{}},"closed":{{}},"open":{{"{long_utf8}":0}}}}"#
        ))
        .unwrap_err()
        .to_string();
        let expected_utf8 = format!(
            "field `open`: key `{}...`: value 0 is below the allowed minimum",
            "é".repeat(30)
        );
        assert!(utf8_err.starts_with(&expected_utf8), "unexpected error: {utf8_err}");

        // Keys with backslashes, backticks, or control characters are escaped
        // injectively in error labels.
        let escaped_key_err =
            serde_json::from_str::<BoxedMaps>(r#"{"capped":{},"closed":{},"open":{"a`b\nc":0}}"#)
                .unwrap_err()
                .to_string();
        assert!(
            escaped_key_err
                .starts_with("field `open`: key `a\\`b\\nc`: value 0 is below the allowed minimum"),
            "unexpected error: {escaped_key_err}"
        );
        let trailing_bs_err =
            serde_json::from_str::<BoxedMaps>(r#"{"capped":{},"closed":{},"open":{"a\\":0}}"#)
                .unwrap_err()
                .to_string();
        assert!(
            trailing_bs_err
                .starts_with(r"field `open`: key `a\\`: value 0 is below the allowed minimum"),
            "unexpected error: {trailing_bs_err}"
        );
        let bs_tick_err =
            serde_json::from_str::<BoxedMaps>(r#"{"capped":{},"closed":{},"open":{"a\\`b":0}}"#)
                .unwrap_err()
                .to_string();
        assert!(
            bs_tick_err
                .starts_with(r"field `open`: key `a\\\`b`: value 0 is below the allowed minimum"),
            "unexpected error: {bs_tick_err}"
        );
    }
}

/// `BTreeSet` deserialization across models and concrete collection domains
/// rejects duplicate elements immediately with labeled errors, matching (and
/// for nested sets exceeding) the exported `uniqueItems: true` JSON Schema.
mod btree_set_duplicates {
    use std::collections::{BTreeMap, BTreeSet};

    #[verin::domain(3..=200)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Num(u8);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct DirectSet {
        s: BTreeSet<Num>,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct NestedSets {
        opt: Option<BTreeSet<Num>>,
        vec: Vec<BTreeSet<Num>>,
        map: BTreeMap<u8, BTreeSet<Num>>,
        #[verin(len(0..=3))]
        bounded_vec: Vec<BTreeSet<Num>>,
        #[verin(len_entries(0..=3))]
        bounded_map: BTreeMap<u8, BTreeSet<Num>>,
        nested: BTreeSet<BTreeSet<Num>>,
    }

    #[verin::domain(len(0..=3), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct SetListDomain(Vec<BTreeSet<Num>>);

    #[verin::domain(len_entries(0..=3), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct SetMapDomain(BTreeMap<u8, BTreeSet<Num>>);

    #[test]
    fn direct_and_nested_set_fields_reject_duplicates_with_field_labels() {
        // Unique elements decode cleanly and round-trip.
        let ok: DirectSet = serde_json::from_str(r#"{"s":[3,4,5]}"#).unwrap();
        assert_eq!(ok.s().len(), 3);
        assert_eq!(serde_json::to_string(&ok).unwrap(), r#"{"s":[3,4,5]}"#);

        // Duplicate element fails immediately before decoding invalid tail items.
        let dup =
            serde_json::from_str::<DirectSet>(r#"{"s":[3,3,"bad"]}"#).unwrap_err().to_string();
        assert!(dup.starts_with("field `s`: duplicate set element at index 1"), "{dup}");

        let opt_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":[4,5,4],"vec":[],"map":{},"bounded_vec":[],"bounded_map":{},"nested":[]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(opt_dup.starts_with("field `opt`: duplicate set element at index 2"), "{opt_dup}");

        let vec_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":null,"vec":[[3],[5,5]],"map":{},"bounded_vec":[],"bounded_map":{},"nested":[]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            vec_dup.starts_with("field `vec`: index 1: duplicate set element at index 1"),
            "{vec_dup}"
        );

        let map_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":null,"vec":[],"map":{"7":[6,6]},"bounded_vec":[],"bounded_map":{},"nested":[]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            map_dup.starts_with("field `map`: key `7`: duplicate set element at index 1"),
            "{map_dup}"
        );

        let bvec_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":null,"vec":[],"map":{},"bounded_vec":[[8,9,8]],"bounded_map":{},"nested":[]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            bvec_dup.starts_with("field `bounded_vec`: index 0: duplicate set element at index 2"),
            "{bvec_dup}"
        );

        let bmap_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":null,"vec":[],"map":{},"bounded_vec":[],"bounded_map":{"2":[10,10]},"nested":[]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            bmap_dup.starts_with("field `bounded_map`: key `2`: duplicate set element at index 1"),
            "{bmap_dup}"
        );

        // Nested sets decoding to equal sets reject duplicates even when raw JSON arrays differ.
        let outer_set_dup = serde_json::from_str::<NestedSets>(
            r#"{"opt":null,"vec":[],"map":{},"bounded_vec":[],"bounded_map":{},"nested":[[3,4],[4,3]]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            outer_set_dup.starts_with("field `nested`: duplicate set element at index 1"),
            "{outer_set_dup}"
        );

        let list_dom_dup =
            serde_json::from_str::<SetListDomain>("[[3,4],[5,5]]").unwrap_err().to_string();
        assert!(
            list_dom_dup.starts_with("index 1: duplicate set element at index 1"),
            "{list_dom_dup}"
        );

        let map_dom_dup =
            serde_json::from_str::<SetMapDomain>(r#"{"1":[3,3]}"#).unwrap_err().to_string();
        assert!(
            map_dom_dup.starts_with("key `1`: duplicate set element at index 1"),
            "{map_dom_dup}"
        );
    }

    #[derive(
        Debug,
        Clone,
        Copy,
        PartialEq,
        Eq,
        PartialOrd,
        Ord,
        serde::Serialize,
        serde::Deserialize,
        verin::Value,
    )]
    #[serde(transparent)]
    struct CustomId(u8);

    type AliasSet = BTreeSet<CustomId>;

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct PlainCustomSets {
        direct: BTreeSet<CustomId>,
        alias: AliasSet,
        pair: (u8, BTreeSet<CustomId>),
    }

    #[test]
    fn plain_and_aliased_third_party_sets_reject_duplicates() {
        let valid = serde_json::json!({
            "direct": [1, 2],
            "alias": [3, 4],
            "pair": [7, [5, 6]]
        });
        let parsed: PlainCustomSets = serde_json::from_value(valid.clone()).unwrap();
        assert_eq!(parsed.direct().len(), 2);

        for (field, val, prefix) in [
            (
                "direct",
                serde_json::json!([1, 1]),
                "field `direct`: duplicate set element at index 1",
            ),
            ("alias", serde_json::json!([2, 2]), "field `alias`: duplicate set element at index 1"),
            (
                "pair",
                serde_json::json!([7, [3, 3]]),
                "field `pair`: index 1: duplicate set element at index 1",
            ),
        ] {
            let mut doc = valid.clone();
            doc[field] = val;
            let err = serde_json::from_value::<PlainCustomSets>(doc).unwrap_err().to_string();
            assert!(err.starts_with(prefix), "field `{field}`: got `{err}`, expected `{prefix}`");
        }
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Slot {
        #[verin(wire = "a")]
        A,
        #[verin(wire = "b")]
        B,
    }

    use std::collections::BTreeSet as RenamedSet;

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct WrappedCustomSets {
        opt: Option<BTreeSet<CustomId>>,
        opt_alias: Option<AliasSet>,
        vec_alias: Vec<AliasSet>,
        vec_renamed: Vec<RenamedSet<CustomId>>,
        map_alias: BTreeMap<u8, AliasSet>,
        boxed: Box<(u8, BTreeSet<CustomId>)>,
        boxed_str: Box<str>,
        box_slice: Box<[BTreeSet<CustomId>]>,
        cow_owned: std::borrow::Cow<'static, BTreeSet<CustomId>>,
        cow_slice: std::borrow::Cow<'static, [BTreeSet<CustomId>]>,
        arr: [BTreeSet<CustomId>; 2],
        total: verin::TotalMap<Slot, BTreeSet<CustomId>>,
        deep3: BTreeSet<BTreeSet<BTreeSet<CustomId>>>,
        res_mixed: Result<verin::Refined<Vec<BTreeSet<u8>>, verin::LenItems<0, 3>>, BTreeSet<u8>>,
        prelude_ref: verin::prelude::Refined<Vec<BTreeSet<u8>>, verin::LenItems<0, 3>>,
        map_res: BTreeMap<String, Result<u8, BTreeSet<CustomId>>>,
        map_pair: BTreeMap<u8, (u8, BTreeSet<CustomId>)>,
        res_vec_pair: Result<u8, Vec<(BTreeSet<CustomId>, u8)>>,
        ref_vec_pair: verin::Refined<Vec<(u8, BTreeSet<CustomId>)>, verin::LenItems<0, 3>>,
        ref_map: verin::Refined<BTreeMap<String, BTreeSet<CustomId>>, verin::LenEntries<0, 3>>,
        vec_triple: Vec<(u8, u8, BTreeSet<CustomId>)>,
        tup_nested: (u8, Option<BTreeSet<CustomId>>),
        #[verin(len(0..=3))]
        bounded_vec_triple: Vec<(u8, u8, BTreeSet<CustomId>)>,
        #[verin(len_entries(0..=3))]
        bounded_map: BTreeMap<String, BTreeSet<CustomId>>,
    }

    fn valid_wrapped_custom_sets_doc() -> serde_json::Value {
        serde_json::json!({
            "opt": [1],
            "opt_alias": [1],
            "vec_alias": [[1]],
            "vec_renamed": [[1]],
            "map_alias": {"1": [1]},
            "boxed": [1, [1]],
            "boxed_str": "ok",
            "box_slice": [[1]],
            "cow_owned": [1],
            "cow_slice": [[1]],
            "arr": [[1], [2]],
            "total": {"a": [1], "b": [2]},
            "deep3": [[[1, 2]]],
            "res_mixed": {"Ok": [[1, 2]]},
            "prelude_ref": [[1, 2]],
            "map_res": {"k": {"Err": [1, 2]}},
            "map_pair": {"1": [7, [1, 2]]},
            "res_vec_pair": {"Err": [[[1, 2], 9]]},
            "ref_vec_pair": [[1, [1, 2]]],
            "ref_map": {"a": [1, 2]},
            "vec_triple": [[1, 2, [3, 4]]],
            "tup_nested": [1, [2, 3]],
            "bounded_vec_triple": [[1, 2, [3, 4]]],
            "bounded_map": {"k": [1, 2]}
        })
    }

    fn assert_wrapped_set_rejections(cases: &[(&str, serde_json::Value, &str)]) {
        let base = valid_wrapped_custom_sets_doc();
        for (field, val, expected_prefix) in cases {
            let mut doc = base.clone();
            doc[*field] = val.clone();
            let err = serde_json::from_value::<WrappedCustomSets>(doc).unwrap_err().to_string();
            assert!(
                err.starts_with(expected_prefix),
                "field `{field}`: got `{err}`, expected prefix `{expected_prefix}`"
            );
        }
    }

    #[test]
    fn wrapped_third_party_sets_reject_duplicates_across_single_carriers() {
        let base = valid_wrapped_custom_sets_doc();
        let parsed: WrappedCustomSets = serde_json::from_value(base).unwrap();
        assert_eq!(parsed.deep3().len(), 1);
        assert_eq!(&**parsed.boxed_str(), "ok");

        assert_wrapped_set_rejections(&[
            ("opt", serde_json::json!([2, 2]), "field `opt`: duplicate set element at index 1"),
            (
                "opt_alias",
                serde_json::json!([2, 2]),
                "field `opt_alias`: duplicate set element at index 1",
            ),
            (
                "vec_alias",
                serde_json::json!([[2, 2]]),
                "field `vec_alias`: index 0: duplicate set element at index 1",
            ),
            (
                "vec_renamed",
                serde_json::json!([[2, 2]]),
                "field `vec_renamed`: index 0: duplicate set element at index 1",
            ),
            (
                "map_alias",
                serde_json::json!({"1": [2, 2]}),
                "field `map_alias`: key `1`: duplicate set element at index 1",
            ),
            (
                "boxed",
                serde_json::json!([1, [3, 3]]),
                "field `boxed`: index 1: duplicate set element at index 1",
            ),
            (
                "box_slice",
                serde_json::json!([[4, 4]]),
                "field `box_slice`: index 0: duplicate set element at index 1",
            ),
            (
                "cow_owned",
                serde_json::json!([5, 5]),
                "field `cow_owned`: duplicate set element at index 1",
            ),
            (
                "cow_slice",
                serde_json::json!([[6, 6]]),
                "field `cow_slice`: index 0: duplicate set element at index 1",
            ),
            (
                "arr",
                serde_json::json!([[1], [7, 7]]),
                "field `arr`: index 1: duplicate set element at index 1",
            ),
            (
                "total",
                serde_json::json!({"a": [1], "b": [8, 8]}),
                "field `total`: key `b`: duplicate set element at index 1",
            ),
            (
                "deep3",
                serde_json::json!([[[9, 9]]]),
                "field `deep3`: index 0: index 0: duplicate set element at index 1",
            ),
        ]);
    }

    #[test]
    fn nested_map_result_tuple_and_domain_third_party_sets_reject_duplicates() {
        assert_wrapped_set_rejections(&[
            (
                "res_mixed",
                serde_json::json!({"Ok": [[1, 1]]}),
                "field `res_mixed`: index 0: duplicate set element at index 1",
            ),
            (
                "res_mixed",
                serde_json::json!({"Err": [1, 1]}),
                "field `res_mixed`: duplicate set element at index 1",
            ),
            (
                "prelude_ref",
                serde_json::json!([[1, 1]]),
                "field `prelude_ref`: index 0: duplicate set element at index 1",
            ),
            (
                "map_res",
                serde_json::json!({"k": {"Err": [2, 2]}}),
                "field `map_res`: key `k`: duplicate set element at index 1",
            ),
            (
                "map_pair",
                serde_json::json!({"1": [7, [3, 3]]}),
                "field `map_pair`: key `1`: index 1: duplicate set element at index 1",
            ),
            (
                "res_vec_pair",
                serde_json::json!({"Err": [[[4, 4], 9]]}),
                "field `res_vec_pair`: index 0: index 0: duplicate set element at index 1",
            ),
            (
                "ref_vec_pair",
                serde_json::json!([[1, [5, 5]]]),
                "field `ref_vec_pair`: index 0: index 1: duplicate set element at index 1",
            ),
            (
                "ref_map",
                serde_json::json!({"a": [6, 6]}),
                "field `ref_map`: key `a`: duplicate set element at index 1",
            ),
            (
                "vec_triple",
                serde_json::json!([[1, 2, [7, 7]]]),
                "field `vec_triple`: index 0: index 2: duplicate set element at index 1",
            ),
            (
                "tup_nested",
                serde_json::json!([1, [7, 7]]),
                "field `tup_nested`: index 1: duplicate set element at index 1",
            ),
            (
                "bounded_vec_triple",
                serde_json::json!([[1, 2, [8, 8]]]),
                "field `bounded_vec_triple`: index 0: index 2: duplicate set element at index 1",
            ),
            (
                "bounded_map",
                serde_json::json!({"k": [9, 9]}),
                "field `bounded_map`: key `k`: duplicate set element at index 1",
            ),
        ]);
    }

    #[test]
    fn collection_domains_reject_wrapped_third_party_set_duplicates() {
        #[verin::domain(len(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct CustomSetListDomain(Vec<BTreeSet<CustomId>>);

        #[verin::domain(len_entries(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct CustomSetMapDomain(BTreeMap<String, BTreeSet<CustomId>>);

        #[verin::domain(len(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct WrappedSetVecDomain(Vec<Option<BTreeSet<CustomId>>>);

        #[verin::domain(len_entries(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct WrappedSetMapDomain(BTreeMap<String, Option<BTreeSet<CustomId>>>);

        #[verin::domain(1..=9)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct SmallKey(u8);

        #[verin::domain(len_entries(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct WrappedKeyMapDomain(BTreeMap<Box<SmallKey>, u8>);

        let dom_list = serde_json::from_str::<CustomSetListDomain>("[[1,1]]").unwrap_err();
        assert!(
            dom_list.to_string().starts_with("index 0: duplicate set element at index 1"),
            "{dom_list}"
        );

        let dom_map = serde_json::from_str::<CustomSetMapDomain>(r#"{"a":[2,2]}"#).unwrap_err();
        assert!(
            dom_map.to_string().starts_with("key `a`: duplicate set element at index 1"),
            "{dom_map}"
        );

        let ok_wrapped_vec: WrappedSetVecDomain = serde_json::from_str("[[1,2],null]").unwrap();
        assert_eq!(ok_wrapped_vec.as_inner().len(), 2);
        let err_wrapped_vec =
            serde_json::from_str::<WrappedSetVecDomain>("[[1,1]]").unwrap_err().to_string();
        assert_eq!(err_wrapped_vec, "index 0: duplicate set element at index 1 at line 1 column 6");

        let ok_wrapped_map: WrappedSetMapDomain =
            serde_json::from_str(r#"{"a":[1,2],"b":null}"#).unwrap();
        assert_eq!(ok_wrapped_map.as_inner().len(), 2);
        let err_wrapped_map =
            serde_json::from_str::<WrappedSetMapDomain>(r#"{"a":[1,1]}"#).unwrap_err().to_string();
        assert_eq!(
            err_wrapped_map,
            "key `a`: duplicate set element at index 1 at line 1 column 10"
        );

        // Exercise composed key-seed decoding on a map domain whose key uses a
        // transparent `Box` container around a refined JSON-encodable key.
        let ok_key_map: WrappedKeyMapDomain = serde_json::from_str(r#"{"5":7}"#).unwrap();
        assert_eq!(ok_key_map.as_inner().len(), 1);

        let err_key_map =
            serde_json::from_str::<WrappedKeyMapDomain>(r#"{"99":7}"#).unwrap_err().to_string();
        assert_eq!(err_key_map, "value 99 exceeds the allowed maximum at line 1 column 5");
    }

    mod shadowed_serde_containers {
        use super::CustomId;

        type Vec<T> = std::vec::Vec<Option<T>>;
        type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;
        type Result<E, T> = std::result::Result<T, E>;

        #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, verin::Value)]
        #[serde(transparent)]
        struct Box<T>(T);

        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct ShadowedModel {
            vec_opt: Vec<std::collections::BTreeSet<u8>>,
            swapped_map: BTreeMap<std::collections::BTreeSet<CustomId>, String>,
            swapped_res: Result<std::collections::BTreeSet<CustomId>, u8>,
            custom_box: Box<std::collections::BTreeSet<CustomId>>,
        }

        #[verin::domain(len(0..=3), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct ShadowedVecDomain(std::vec::Vec<Vec<std::collections::BTreeSet<u8>>>);

        #[test]
        fn shadowed_container_names_compile_and_preserve_labeled_checks() {
            let ok: ShadowedModel = serde_json::from_value(serde_json::json!({
                "vec_opt": [[1, 2], null],
                "swapped_map": {},
                "swapped_res": {"Ok": 7},
                "custom_box": [1, 2]
            }))
            .unwrap();
            assert_eq!(ok.vec_opt().len(), 2);

            let dup_vec = serde_json::from_value::<ShadowedModel>(serde_json::json!({
                "vec_opt": [[1, 1]],
                "swapped_map": {},
                "swapped_res": {"Ok": 7},
                "custom_box": [1]
            }))
            .unwrap_err()
            .to_string();
            assert!(
                dup_vec.starts_with("field `vec_opt`: index 0: duplicate set element at index 1"),
                "{dup_vec}"
            );

            let dup_res = serde_json::from_value::<ShadowedModel>(serde_json::json!({
                "vec_opt": [],
                "swapped_map": {},
                "swapped_res": {"Err": [3, 3]},
                "custom_box": [1]
            }))
            .unwrap_err()
            .to_string();
            assert!(
                dup_res.starts_with("field `swapped_res`: duplicate set element at index 1"),
                "{dup_res}"
            );

            let ok_dom: ShadowedVecDomain = serde_json::from_str("[[[1,2],null]]").unwrap();
            assert_eq!(ok_dom.as_inner().len(), 1);
            let dup_dom =
                serde_json::from_str::<ShadowedVecDomain>("[[[4,4]]]").unwrap_err().to_string();
            assert!(
                dup_dom.starts_with("index 0: index 0: duplicate set element at index 1"),
                "{dup_dom}"
            );
        }
    }

    mod custom_refined_rule_and_opaque_alias {
        use std::collections::BTreeSet;

        use super::CustomId;

        struct Joined;

        impl verin::Predicate<Vec<BTreeSet<u8>>> for Joined {
            type Error = &'static str;

            fn check(_: &Vec<BTreeSet<u8>>) -> Result<(), Self::Error> {
                Ok(())
            }
        }

        impl<'de> verin::DeserializeRule<'de, Vec<BTreeSet<u8>>> for Joined {
            const CAP_POLICY: verin::CapPolicy = verin::CapPolicy::Uncapped;

            fn deserialize_raw<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Vec<BTreeSet<u8>>, D::Error> {
                let s: String = serde::Deserialize::deserialize(deserializer)?;
                let mut set = BTreeSet::new();
                for part in s.split(',') {
                    let n: u8 = part.parse().map_err(serde::de::Error::custom)?;
                    set.insert(n);
                }
                Ok(vec![set])
            }
        }

        impl verin::SerializeRule<Vec<BTreeSet<u8>>> for Joined {}

        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct CustomRefinedModel {
            joined: verin::Refined<Vec<BTreeSet<u8>>, Joined>,
        }

        type OptIds = Option<BTreeSet<CustomId>>;

        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct OpaqueAliasBoundary {
            opt_ids: OptIds,
        }

        #[test]
        fn custom_refined_rule_preserves_custom_deserializer_and_pins_opaque_alias_boundary() {
            let model: CustomRefinedModel = serde_json::from_str(r#"{"joined":"1,2"}"#).unwrap();
            assert_eq!(model.joined().as_inner().len(), 1);
            assert_eq!(model.joined().as_inner()[0].len(), 2);

            // Documented boundary: an opaque alias wrapping both an outer container and a
            // third-party non-`DeserializeLabeled` `BTreeSet` falls through to plain serde.
            let opaque: OpaqueAliasBoundary = serde_json::from_str(r#"{"opt_ids":[1,1]}"#).unwrap();
            assert_eq!(opaque.opt_ids().as_ref().map(BTreeSet::len), Some(1));
        }
    }
}
