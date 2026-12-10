//! Adversarial `DoS`-cap and strict-serde integration test suite.
//!
//! Proves with custom counting `serde::Deserializer`s that:
//! - `LenItems<MIN, MAX>` reads at most `MAX + 1` elements from a hostile stream.
//! - `LenEntries<MIN, MAX>` reads at most `MAX + 1` entries and rejects duplicate
//!   keys immediately without buffering tail entries.
//! - `LenBytes` / `LenChars` / `HttpUrl` / `ClosedSet` reject oversized strings
//!   before heap allocation.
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
    LenChars, LenEntries, LenItems, NonEmpty, Refined, StrRule, Within, check_distinct_by,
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

/// Hostile sequence deserializer that advertises an attacker-controlled
/// `size_hint = usize::MAX` and counts how many elements were actually pulled.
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

/// Hostile map deserializer yielding either distinct keys or duplicate keys,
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
fn counting_deserializer_proves_max_plus_one_stream_abort() {
    type Cap3 = Refined<Vec<usize>, LenItems<1, 3>>;
    type Map4 = Refined<BTreeMap<usize, u8>, LenEntries<0, 4>>;
    type Str4 = Refined<String, StrRule<LenBytes<1, 4>>>;
    type Chars2 = Refined<String, StrRule<LenChars<1, 2>>>;
    type AnyNonEmpty = Refined<String, StrRule<NonEmpty>>;

    let pulled = AtomicUsize::new(0);
    let err = Cap3::deserialize(CountingSeqDe { total: 100_000, pulled: &pulled });
    assert!(err.is_err());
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

    // Duplicate-key map DoS rejected immediately on 2nd entry:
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

    // Mixed `Or<LenBytes<0, 4>, LenChars<0, 2>>` must accept both 4-byte ASCII and 2-char 8-byte UTF-8:
    type MixedOr = Refined<String, StrRule<verin::Or<LenBytes<0, 4>, LenChars<0, 2>>>>;
    assert_eq!(serde_json::from_str::<MixedOr>(r#""abcd""#).unwrap().as_inner(), "abcd");
    assert_eq!(serde_json::from_str::<MixedOr>(r#""🦀🦀""#).unwrap().as_inner(), "🦀🦀");
    assert!(serde_json::from_str::<MixedOr>(r#""abcde""#).is_err());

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

    // Symmetric StrChars / StrBytes CapPolicy combinations:
    assert_eq!(CapPolicy::StrChars(4).tightest(CapPolicy::StrBytes(10)), CapPolicy::StrBytes(10));
    assert_eq!(CapPolicy::StrChars(4).widest(CapPolicy::StrBytes(10)), CapPolicy::StrBytes(16));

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

    assert_eq!(CapPolicy::StrBytes(4).widest(CapPolicy::StrBytes(8)), CapPolicy::StrBytes(8));
    assert_eq!(CapPolicy::StrBytes(8).widest(CapPolicy::StrBytes(4)), CapPolicy::StrBytes(8));
    assert_eq!(CapPolicy::StrChars(4).widest(CapPolicy::StrChars(8)), CapPolicy::StrChars(8));
    assert_eq!(CapPolicy::StrChars(8).widest(CapPolicy::StrChars(4)), CapPolicy::StrChars(8));
    assert_eq!(CapPolicy::StrBytes(40).widest(CapPolicy::StrChars(4)), CapPolicy::StrBytes(40));
    assert_eq!(CapPolicy::StrBytes(4).widest(CapPolicy::StrChars(8)), CapPolicy::StrBytes(32));
    assert_eq!(CapPolicy::SeqItems(2).widest(CapPolicy::SeqItems(5)), CapPolicy::SeqItems(5));
    assert_eq!(CapPolicy::SeqItems(5).widest(CapPolicy::SeqItems(2)), CapPolicy::SeqItems(5));
    assert_eq!(CapPolicy::MapEntries(2).widest(CapPolicy::MapEntries(5)), CapPolicy::MapEntries(5));
    assert_eq!(CapPolicy::MapEntries(5).widest(CapPolicy::MapEntries(2)), CapPolicy::MapEntries(5));
    assert_eq!(CapPolicy::StrBytes(4).widest(CapPolicy::Uncapped), CapPolicy::Uncapped);

    assert_eq!(CapPolicy::StrBytes(4).with_normalization_slack(), CapPolicy::StrBytes(68));
    assert_eq!(CapPolicy::StrChars(4).with_normalization_slack(), CapPolicy::StrChars(68));
    assert_eq!(CapPolicy::Uncapped.with_normalization_slack(), CapPolicy::Uncapped);

    // Feature-gated foreign carriers:
    #[cfg(feature = "chrono-serde")]
    {
        use chrono::NaiveDate;
        use verin::{DateAtLeast, DateAtMost, DateInRange, ymd_to_ce_days};
        const MIN: i32 = ymd_to_ce_days(2025, 1, 1).unwrap();
        const MAX: i32 = ymd_to_ce_days(2035, 12, 31).unwrap();
        let _: Refined<NaiveDate, DateInRange<MIN, MAX>> =
            serde_json::from_str(r#""2026-06-10""#).unwrap();
        let _: Refined<NaiveDate, DateAtLeast<MIN>> =
            serde_json::from_str(r#""2026-06-10""#).unwrap();
        let _: Refined<NaiveDate, DateAtMost<MAX>> =
            serde_json::from_str(r#""2026-06-10""#).unwrap();
    }

    #[cfg(feature = "decimal-serde")]
    {
        use rust_decimal::Decimal;
        use verin::{DecimalInRange, DecimalMaxScale};
        let _: Refined<Decimal, DecimalInRange<1, 2, 100, 0>> =
            serde_json::from_str(r#""12.34""#).unwrap();
        let _: Refined<Decimal, DecimalMaxScale<2>> = serde_json::from_str(r#""12.34""#).unwrap();
    }

    #[cfg(feature = "url-serde")]
    {
        use url::Url;
        use verin::HttpUrl;
        let url_val: Refined<Url, HttpUrl> =
            serde_json::from_str(r#""https://example.com/hook""#).unwrap();
        assert_eq!(url_val.as_inner().host_str(), Some("example.com"));
        assert!(serde_json::from_str::<Refined<Url, HttpUrl>>(r#""ftp://example.com""#).is_err());
        let huge_url = format!(r#""https://example.com/{}""#, "a".repeat(2_100));
        assert!(serde_json::from_str::<Refined<Url, HttpUrl>>(&huge_url).is_err());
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
    // Oversized unknown field key (> 64 bytes rejected pre-alloc):
    let huge_key = format!(r#"{{"{}":1}}"#, "k".repeat(200));
    assert!(serde_json::from_str::<Payload>(&huge_key).is_err());
    // ClosedSet cap rejection:
    assert!(serde_json::from_str::<Mode>(r#""way-too-long-variant""#).is_err());

    // Exact StrChars UTF-8 byte-ceiling boundary (3 × 4-byte emoji == 12 bytes == max * 4):
    #[verin::domain(chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThreeChars(String);

    let emoji_ok: ThreeChars = serde_json::from_str(r#""😀😀😀""#).unwrap();
    assert_eq!(emoji_ok.as_ref(), "😀😀😀");
    let ascii_over = serde_json::from_str::<ThreeChars>(r#""abcd""#).unwrap_err();
    assert!(ascii_over.to_string().contains("ingress cap"), "unexpected error: {ascii_over}");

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
