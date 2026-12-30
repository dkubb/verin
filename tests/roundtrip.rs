//! Bidirectional round-trip tests across every serializer/deserializer pair in `verin`.
//!
//! For every wire and text codec pair, verifies BOTH directions:
//! - `data -> string -> data`
//! - `string -> data -> string` (exact for canonical inputs, idempotent canonical
//!   equivalence for normalizing ingress codecs).

#![allow(missing_docs)]

use core::str::FromStr;

#[cfg(feature = "serde")]
fn assert_json_bidirectional<T>(value: &T)
where
    T: core::fmt::Debug + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    // data -> string -> data
    let wire_1 = serde_json::to_string(value).expect("serialize data -> string");
    let decoded_1: T = serde_json::from_str(&wire_1).expect("deserialize string -> data");
    assert_eq!(&decoded_1, value);

    // string -> data -> string
    let wire_2 = serde_json::to_string(&decoded_1).expect("re-serialize data -> string");
    assert_eq!(wire_2, wire_1);
}

#[cfg(feature = "serde")]
fn assert_json_wire_bidirectional<T>(canonical_wire: &str)
where
    T: core::fmt::Debug + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    // string -> data -> string
    let decoded_1: T = serde_json::from_str(canonical_wire).expect("deserialize canonical wire");
    let wire_1 = serde_json::to_string(&decoded_1).expect("serialize decoded value");
    assert_eq!(wire_1, canonical_wire);

    // data -> string -> data
    let decoded_2: T = serde_json::from_str(&wire_1).expect("re-deserialize wire");
    assert_eq!(decoded_2, decoded_1);
}

fn assert_display_from_str_bidirectional<T>(value: &T)
where
    T: core::fmt::Debug + core::fmt::Display + PartialEq + FromStr,
    <T as FromStr>::Err: core::fmt::Debug,
{
    // data -> string -> data
    let text_1 = value.to_string();
    let parsed_from_str = T::from_str(&text_1).expect("FromStr parse");
    assert_eq!(&parsed_from_str, value);

    // string -> data -> string
    let text_2 = parsed_from_str.to_string();
    assert_eq!(text_2, text_1);
}

fn assert_display_from_str_wire_bidirectional<T>(canonical_text: &str)
where
    T: core::fmt::Debug + core::fmt::Display + PartialEq + FromStr,
    <T as FromStr>::Err: core::fmt::Debug,
{
    // string -> data -> string
    let decoded_1 = T::from_str(canonical_text).expect("FromStr canonical text");
    let text_1 = decoded_1.to_string();
    assert_eq!(text_1, canonical_text);

    // data -> string -> data
    let decoded_2 = T::from_str(&text_1).expect("re-parse canonical text");
    assert_eq!(decoded_2, decoded_1);
}

fn assert_str_bidirectional<T>(value: &T)
where
    T: core::fmt::Debug + core::fmt::Display + PartialEq + FromStr + for<'a> TryFrom<&'a str>,
    <T as FromStr>::Err: core::fmt::Debug,
    for<'a> <T as TryFrom<&'a str>>::Error: core::fmt::Debug,
{
    assert_display_from_str_bidirectional(value);
    let text = value.to_string();
    assert_eq!(&T::try_from(text.as_str()).expect("TryFrom<&str> parse"), value);
}

fn assert_str_wire_bidirectional<T>(canonical_text: &str)
where
    T: core::fmt::Debug + core::fmt::Display + PartialEq + FromStr + for<'a> TryFrom<&'a str>,
    <T as FromStr>::Err: core::fmt::Debug,
    for<'a> <T as TryFrom<&'a str>>::Error: core::fmt::Debug,
{
    assert_display_from_str_wire_bidirectional::<T>(canonical_text);
    let decoded = T::try_from(canonical_text).expect("TryFrom<&str> canonical text");
    assert_eq!(decoded.to_string(), canonical_text);
}

#[test]
fn string_normalized_path_and_closed_set_text_round_trips() {
    #[verin::domain(chars(1..=16), each_char(ascii_alphanumeric | '-'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Slug(String);

    #[verin::domain(
        normalize(trim, ascii_uppercase),
        chars(2..=3),
        each_char(ascii_uppercase | ascii_digit),
        borrowed = CarrierRef
    )]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Carrier(String);

    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RelPath(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Cabin {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
        First,
    }

    for s in ["a", "hello-42", "Z-0"] {
        assert_str_wire_bidirectional::<Slug>(s);
        assert_str_bidirectional(&Slug::try_from(s).unwrap());
    }

    // Canonical strings satisfy exact bidirectional string <-> data identity.
    for canonical in ["LH", "BA9", "00"] {
        assert_str_wire_bidirectional::<Carrier>(canonical);
        let owned = Carrier::try_from(canonical).unwrap();
        let borrowed = CarrierRef::try_new(canonical).unwrap();
        assert_eq!(borrowed.as_str(), canonical);
        assert_eq!(owned.as_domain_ref().as_str(), canonical);
        assert_eq!(Carrier::try_from(borrowed.as_str()).unwrap(), owned);
    }

    // Non-canonical ingress normalizes once and then satisfies exact canonical round-trip.
    for (raw, canonical) in [(" lh ", "LH"), ("\tba9\n", "BA9"), ("  a1 ", "A1")] {
        let decoded = Carrier::from_str(raw).unwrap();
        let rendered = decoded.to_string();
        assert_eq!(rendered, canonical);
        assert_eq!(Carrier::from_str(&rendered).unwrap(), decoded);
        assert!(CarrierRef::try_new(raw).is_err());
    }

    for path in ["a", "docs/readme.md", "é/🦀.txt"] {
        assert_str_wire_bidirectional::<RelPath>(path);
        assert_str_bidirectional(&RelPath::try_from(path).unwrap());
    }

    for &member in Cabin::members() {
        assert_str_bidirectional(&member);
        assert_str_wire_bidirectional::<Cabin>(member.as_str());
    }
}

#[test]
fn numeric_float_index_and_decimal_text_round_trips() {
    #[verin::domain(0..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Pct(u8);

    #[verin::domain(-128..=127)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SignedByte(i8);

    #[verin::domain(-170141183460469231731687303715884105728..=170141183460469231731687303715884105727)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WideI128(i128);

    #[verin::domain(index_below(16))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Index(usize);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitF32(f32);

    #[verin::domain(-1000.0..=1000.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct BoundedF64(f64);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF32(f32);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF64(f64);

    for raw in [0_u8, 42, 100] {
        assert_display_from_str_bidirectional(&Pct::try_new(raw).unwrap());
        assert_display_from_str_wire_bidirectional::<Pct>(&raw.to_string());
    }
    for raw in [i8::MIN, -1, 0, 1, i8::MAX] {
        assert_display_from_str_bidirectional(&SignedByte::try_new(raw).unwrap());
        assert_display_from_str_wire_bidirectional::<SignedByte>(&raw.to_string());
    }
    for raw in [i128::MIN, -(1_i128 << 64), -1, 0, 1, 1_i128 << 64, i128::MAX] {
        assert_display_from_str_bidirectional(&WideI128::try_new(raw).unwrap());
        assert_display_from_str_wire_bidirectional::<WideI128>(&raw.to_string());
    }
    for raw in [0_usize, 7, 15] {
        assert_display_from_str_bidirectional(&Index::try_new(raw).unwrap());
        assert_display_from_str_wire_bidirectional::<Index>(&raw.to_string());
    }
    for raw in [0.0_f32, -0.0_f32, 0.25, 0.5, 1.0] {
        assert_display_from_str_bidirectional(&UnitF32::try_new(raw).unwrap());
    }
    for text in ["0", "-0", "0.25", "0.5", "1"] {
        assert_display_from_str_wire_bidirectional::<UnitF32>(text);
    }
    for raw in [-1000.0_f64, -0.125, -0.0, 0.0, 42.5, 1000.0] {
        assert_display_from_str_bidirectional(&BoundedF64::try_new(raw).unwrap());
    }
    for text in ["-1000", "-0", "0", "42.5", "1000"] {
        assert_display_from_str_wire_bidirectional::<BoundedF64>(text);
    }
    for raw in [f32::MIN, -0.0_f32, 0.0_f32, f32::from_bits(1), f32::MAX] {
        assert_display_from_str_bidirectional(&FiniteF32::try_new(raw).unwrap());
    }
    for text in ["-0", "0", "1.5"] {
        assert_display_from_str_wire_bidirectional::<FiniteF32>(text);
    }
    for raw in [f64::MIN, -0.0_f64, 0.0_f64, f64::from_bits(1), f64::MAX] {
        assert_display_from_str_bidirectional(&FiniteF64::try_new(raw).unwrap());
    }
    for text in ["-0", "0", "3.25"] {
        assert_display_from_str_wire_bidirectional::<FiniteF64>(text);
    }

    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;

        #[verin::domain(0.00..=10000.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct Price(Decimal);

        for raw in
            [Decimal::new(0, 0), Decimal::new(0, 2), Decimal::new(1234, 2), Decimal::new(100, 0)]
        {
            assert_display_from_str_bidirectional(&Price::try_new(raw).unwrap());
        }
        for text in ["0", "0.00", "12.34", "100", "10000.00"] {
            assert_display_from_str_wire_bidirectional::<Price>(text);
        }
    }
}

#[test]
fn all_integer_widths_index_and_float_json_and_display_round_trips() {
    macro_rules! check_int_width {
        ($name:ident, $ty:ty, $lo:literal, $hi:literal, $samples:expr) => {{
            #[verin::domain($lo..=$hi)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct $name($ty);

            for raw in $samples {
                let val = $name::try_new(raw).unwrap();
                let rendered = val.to_string();
                assert_eq!(rendered, raw.to_string());
                assert_eq!(rendered.parse::<$name>().unwrap(), val);
                #[cfg(feature = "serde")]
                {
                    let wire = serde_json::to_string(&val).unwrap();
                    assert_eq!(wire, raw.to_string());
                    assert_eq!(serde_json::from_str::<$name>(&wire).unwrap(), val);
                }
            }
        }};
    }

    check_int_width!(W8, u8, 1, 200, [1_u8, 42, 200]);
    check_int_width!(W16, u16, 1, 50000, [1_u16, 1024, 50_000]);
    check_int_width!(W32, u32, 1, 3000000000, [1_u32, 70_000, 3_000_000_000]);
    check_int_width!(W64, u64, 1, 9007199254740993, [1_u64, 42, 9_007_199_254_740_993]);
    check_int_width!(WSize, usize, 1, 10000, [1_usize, 512, 10_000]);
    check_int_width!(SI8, i8, -100, 100, [-100_i8, 0, 100]);
    check_int_width!(SI16, i16, -20000, 20000, [-20_000_i16, 0, 20_000]);
    check_int_width!(SI32, i32, -2000000000, 2000000000, [-2_000_000_000_i32, 0, 2_000_000_000]);
    check_int_width!(
        SI64,
        i64,
        -9007199254740993,
        9007199254740993,
        [-9_007_199_254_740_993_i64, 0, 9_007_199_254_740_993]
    );
    check_int_width!(
        SI128,
        i128,
        -100000000000000000000,
        100000000000000000000,
        [-100_000_000_000_000_000_000_i128, 0, 100_000_000_000_000_000_000]
    );
    check_int_width!(SISize, isize, -10000, 10000, [-10_000_isize, 0, 10_000]);

    #[verin::domain(index_below(16))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Slot(usize);
    for raw in [0_usize, 7, 15] {
        let slot = Slot::try_new(raw).unwrap();
        assert_eq!(slot.to_string(), raw.to_string());
        assert_eq!(slot.to_string().parse::<Slot>().unwrap(), slot);
        #[cfg(feature = "serde")]
        {
            let wire = serde_json::to_string(&slot).unwrap();
            assert_eq!(wire, raw.to_string());
            assert_eq!(serde_json::from_str::<Slot>(&wire).unwrap(), slot);
        }
    }

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F32Dom(f32);
    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct F64Dom(f64);
    for raw in [-0.0_f32, 0.0_f32, -12.5_f32, 12.5_f32] {
        let val = F32Dom::try_new(raw).unwrap();
        let parsed: F32Dom = val.to_string().parse().unwrap();
        assert_eq!(parsed.as_inner().to_bits(), raw.to_bits());
        #[cfg(feature = "serde")]
        {
            let wire = serde_json::to_string(&val).unwrap();
            let decoded: F32Dom = serde_json::from_str(&wire).unwrap();
            assert_eq!(decoded.as_inner().to_bits(), raw.to_bits());
        }
    }
    for raw in [-0.0_f64, 0.0_f64, -12.5_f64, 12.5_f64] {
        let val = F64Dom::try_new(raw).unwrap();
        let parsed: F64Dom = val.to_string().parse().unwrap();
        assert_eq!(parsed.as_inner().to_bits(), raw.to_bits());
        #[cfg(feature = "serde")]
        {
            let wire = serde_json::to_string(&val).unwrap();
            let decoded: F64Dom = serde_json::from_str(&wire).unwrap();
            assert_eq!(decoded.as_inner().to_bits(), raw.to_bits());
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn numeric_float_and_duration_json_round_trips() {
    #[verin::domain(0..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Pct(u8);

    #[verin::domain(-128..=127)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SignedByte(i8);

    #[verin::domain(-170141183460469231731687303715884105728..=170141183460469231731687303715884105727)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct WideI128(i128);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitF32(f32);

    #[verin::domain(-1000.0..=1000.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct BoundedF64(f64);

    #[verin::domain(250ms..=30s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Backoff(core::time::Duration);

    // Integers including i128 extremes and 2^64.
    for raw in [0_u8, 42, 100] {
        assert_json_bidirectional(&Pct::try_new(raw).unwrap());
        assert_json_wire_bidirectional::<Pct>(&raw.to_string());
    }
    for raw in [i8::MIN, -1, 0, 1, i8::MAX] {
        assert_json_bidirectional(&SignedByte::try_new(raw).unwrap());
        assert_json_wire_bidirectional::<SignedByte>(&raw.to_string());
    }
    for raw in [i128::MIN, -(1_i128 << 64), -1, 0, 1, 1_i128 << 64, i128::MAX] {
        assert_json_bidirectional(&WideI128::try_new(raw).unwrap());
        assert_json_wire_bidirectional::<WideI128>(&raw.to_string());
    }

    // Floats.
    for raw in [0.0_f32, 0.25, 0.5, 1.0] {
        assert_json_bidirectional(&UnitF32::try_new(raw).unwrap());
    }
    for wire in ["0.0", "0.5", "1.0"] {
        assert_json_wire_bidirectional::<UnitF32>(wire);
    }
    for raw in [-1000.0_f64, -0.125, 0.0, 42.5, 1000.0] {
        assert_json_bidirectional(&BoundedF64::try_new(raw).unwrap());
    }
    for wire in ["-1000.0", "0.0", "42.5", "1000.0"] {
        assert_json_wire_bidirectional::<BoundedF64>(wire);
    }

    // Durations.
    for dur in [
        core::time::Duration::from_millis(250),
        core::time::Duration::from_secs(5),
        core::time::Duration::from_secs(30),
    ] {
        assert_json_bidirectional(&Backoff::try_new(dur).unwrap());
    }
    assert_json_wire_bidirectional::<Backoff>(r#"{"secs":1,"nanos":500000000}"#);
}

#[cfg(feature = "serde")]
#[test]
fn string_collection_and_closed_set_json_round_trips() {
    use std::collections::BTreeMap;

    use verin::{DomainType, TotalMap};

    #[verin::domain(0..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Pct(u8);

    #[verin::domain(
        normalize(trim, ascii_uppercase),
        chars(2..=3),
        each_char(ascii_uppercase | ascii_digit)
    )]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Carrier(String);

    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RelPath(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Tier {
        #[verin(wire = "gold")]
        Gold,
        #[verin(wire = "silver")]
        Silver,
        Bronze,
    }

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueBytes(Vec<u8>);

    #[verin::domain(len_entries(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TierQuotas(BTreeMap<Tier, Pct>);

    // Normalized strings & maps with normalized keys.
    assert_json_wire_bidirectional::<Carrier>(r#""LH""#);
    let normalized_from_wire: Carrier = serde_json::from_str(r#"" lh ""#).unwrap();
    assert_eq!(serde_json::to_string(&normalized_from_wire).unwrap(), r#""LH""#);
    assert_eq!(
        serde_json::from_str::<Carrier>(&serde_json::to_string(&normalized_from_wire).unwrap())
            .unwrap(),
        normalized_from_wire,
    );
    let mut carrier_map = BTreeMap::new();
    carrier_map.insert(Carrier::try_from("lh").unwrap(), 1_u8);
    carrier_map.insert(Carrier::try_from("ba9").unwrap(), 2_u8);
    assert_json_bidirectional(&carrier_map);

    // Paths.
    for path in ["a", "dir/file.txt", "é/🦀"] {
        assert_json_bidirectional(&RelPath::try_from(path).unwrap());
    }
    assert_json_wire_bidirectional::<RelPath>(r#""dir/file.txt""#);

    // ClosedSet JSON & TotalMap entries bidirectional round-trip (independent JSON quoting).
    for &tier in Tier::members() {
        assert_json_bidirectional(&tier);
        let wire = serde_json::to_string(tier.as_str()).unwrap();
        assert_eq!(serde_json::from_str::<Tier>(&wire).unwrap(), tier);
        assert_json_wire_bidirectional::<Tier>(&wire);
    }

    // Escaped closed-set labels: independent JSON quoting distinguishes `\n` from `\\n` and `\` from `\\`.
    #[allow(clippy::items_after_statements)]
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum EscapedLabel {
        #[verin(wire = "\n")]
        Newline,
        #[verin(wire = "\\n")]
        BackslashN,
        #[verin(wire = "\\")]
        Backslash,
        #[verin(wire = "\\\\")]
        DoubleBackslash,
        #[verin(wire = "\"")]
        Quote,
    }
    for &member in EscapedLabel::members() {
        assert_json_bidirectional(&member);
        let wire = serde_json::to_string(member.as_str()).unwrap();
        let decoded: EscapedLabel = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded, member);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), wire);
    }
    let total = TotalMap::<Tier, u16>::from_fn(|t| match t {
        Tier::Gold => 100,
        Tier::Silver => 50,
        Tier::Bronze => 10,
    });
    let pairs: Vec<(Tier, u16)> = Tier::members().iter().map(|&k| (k, *total.get(k))).collect();
    let rebuilt = TotalMap::try_new(pairs.iter().copied().rev()).unwrap();
    assert_eq!(rebuilt, total);
    let pairs_2: Vec<(Tier, u16)> = Tier::members().iter().map(|&k| (k, *rebuilt.get(k))).collect();
    assert_eq!(pairs_2, pairs);

    // Collections + try_clone round-trip.
    let bytes = UniqueBytes::try_new(vec![1, 2, 3]).unwrap();
    assert_json_bidirectional(&bytes);
    assert_json_wire_bidirectional::<UniqueBytes>("[1,2,3]");
    assert_eq!(bytes.try_clone().unwrap(), bytes);

    let mut quotas_raw = BTreeMap::new();
    quotas_raw.insert(Tier::Gold, Pct::try_new(80).unwrap());
    quotas_raw.insert(Tier::Bronze, Pct::try_new(20).unwrap());
    let quotas = TierQuotas::try_new(quotas_raw).unwrap();
    assert_json_bidirectional(&quotas);
    assert_eq!(quotas.try_clone().unwrap(), quotas);
}

#[cfg(feature = "serde")]
#[test]
fn refined_normalized_string_predicates_round_trip_and_enforce_caps() {
    use verin::{DomainType, Refined};

    macro_rules! check_norm_refined {
        ($name:ident, $value:literal, $($norm:ident),+) => {{
            #[verin::domain(normalize($($norm),+), bytes(1..=8))]
            #[derive(Debug, PartialEq, Eq)]
            struct $name(String);

            type Inner = Refined<String, <$name as DomainType>::Predicate>;
            let val: Inner = $name::try_from($value).unwrap().into_refined();
            assert_json_bidirectional(&val);
            let wire = serde_json::to_string($value).unwrap();
            assert_eq!(serde_json::from_str::<Inner>(&wire).unwrap(), val);
            assert_json_wire_bidirectional::<Inner>(&wire);
            assert!(serde_json::from_str::<Inner>(r#""123456789""#).is_err());
        }};
    }

    check_norm_refined!(UnicodeTrim, "a", trim);
    check_norm_refined!(AsciiTrim, "a", trim_ascii);
    check_norm_refined!(Upper, "A", ascii_uppercase);
    check_norm_refined!(Lower, "a", ascii_lowercase);
    check_norm_refined!(TrimUpper, "A", trim, ascii_uppercase);
    check_norm_refined!(AsciiTrimUpper, "A", trim_ascii, ascii_uppercase);
    check_norm_refined!(TrimLower, "a", trim, ascii_lowercase);
    check_norm_refined!(AsciiTrimLower, "a", trim_ascii, ascii_lowercase);
}

#[cfg(all(feature = "serde", feature = "decimal"))]
#[test]
fn decimal_json_validates_the_value_delivered_by_the_parser() {
    use rust_decimal::Decimal;

    #[verin::domain(-9007199254740992.0..=9007199254740992.0, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct TwoTo53Limit(Decimal);

    for sign in [-1_i64, 1] {
        let edge = sign * (1_i64 << 53);
        let past_edge = edge + sign;
        let expected_edge = TwoTo53Limit::try_new(Decimal::from(edge)).unwrap();
        for suffix in ["", ".0", "e0"] {
            let wire = format!("{edge}{suffix}");
            assert_eq!(
                serde_json::from_str::<TwoTo53Limit>(&wire).unwrap(),
                expected_edge,
                "{wire}"
            );
        }

        // Unquoted i64 and quoted strings preserve exact 2^53 + 1 and fail validation.
        for wire in [past_edge.to_string(), format!(r#""{past_edge}""#)] {
            assert_eq!(serde_json::from_str::<Decimal>(&wire).unwrap(), Decimal::from(past_edge));
            assert!(serde_json::from_str::<TwoTo53Limit>(&wire).is_err(), "{wire}");
        }

        // Fractional / exponent spellings route through f64 (direction depends on float_roundtrip).
        for suffix in [".0", "e0"] {
            let wire = format!("{past_edge}{suffix}");
            let as_f64 = serde_json::from_str::<f64>(&wire).unwrap();
            let rounded = Decimal::from_str(&as_f64.to_string()).unwrap();
            assert_ne!(rounded, Decimal::from(past_edge), "{wire}");
            assert_eq!(serde_json::from_str::<Decimal>(&wire).unwrap(), rounded, "{wire}");
            assert_eq!(
                serde_json::from_str::<TwoTo53Limit>(&wire).ok(),
                TwoTo53Limit::try_new(rounded).ok()
            );
        }
    }
}

#[cfg(all(feature = "serde", feature = "decimal"))]
#[test]
fn decimal_text_and_json_round_trips() {
    use rust_decimal::Decimal;

    #[verin::domain(0.00..=1000000.00, max_scale = 2)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(Decimal);

    for raw_str in ["0", "0.05", "42.50", "1000000.00"] {
        let dec = Decimal::from_str(raw_str).unwrap();
        let price = Price::try_new(dec).unwrap();
        assert_json_bidirectional(&price);
        assert_eq!(
            Price::try_new(Decimal::from_str(&price.as_inner().to_string()).unwrap()).unwrap(),
            price
        );
    }

    // String wire -> data -> string wire (exact) and numeric wire -> semantic equivalent.
    assert_json_wire_bidirectional::<Price>(r#""12.34""#);
    let from_num: Price = serde_json::from_str("12.34").unwrap();
    assert_eq!(*from_num.as_inner(), Decimal::new(1234, 2));
    let canonical = serde_json::to_string(&from_num).unwrap();
    assert_eq!(serde_json::from_str::<Price>(&canonical).unwrap(), from_num);
}

#[cfg(all(feature = "serde", feature = "decimal"))]
mod decimal_codec {
    use rust_decimal::Decimal;
    use serde::de::{DeserializeOwned, Deserializer, IntoDeserializer, Visitor, value};

    #[verin::domain(0.00..=100.00, max_scale = 2, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(Decimal);

    #[verin::domain(0.00..=1.00, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Ratio(Decimal);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Bill {
        price: Price,
    }

    struct Compact;

    impl IntoDeserializer<'_, value::Error> for Compact {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self {
            self
        }
    }

    macro_rules! report {
        ($($method:ident $(( $($arg:ty),* ))?),*) => {$(
            fn $method<V: Visitor<'de>>(self, $($(_: $arg,)*)? _: V) -> Result<V::Value, Self::Error> {
                Err(serde::de::Error::custom(stringify!($method)))
            }
        )*};
    }

    impl<'de> Deserializer<'de> for Compact {
        type Error = value::Error;

        fn is_human_readable(&self) -> bool {
            false
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            _: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(value::SeqDeserializer::new(std::iter::once(self)))
        }

        fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            visitor.visit_u16(1234)
        }

        report! {
            deserialize_any, deserialize_bool, deserialize_i8, deserialize_i16, deserialize_i32,
            deserialize_i64, deserialize_u8, deserialize_u32, deserialize_u64, deserialize_f32,
            deserialize_f64, deserialize_char, deserialize_str, deserialize_string, deserialize_bytes,
            deserialize_byte_buf, deserialize_option, deserialize_unit, deserialize_unit_struct(&'static str),
            deserialize_newtype_struct(&'static str), deserialize_seq, deserialize_tuple(usize),
            deserialize_tuple_struct(&'static str, usize), deserialize_map,
            deserialize_enum(&'static str, &'static [&'static str]), deserialize_identifier,
            deserialize_ignored_any
        }
    }

    fn check<T: DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug>(
        value: &T,
        quoted: &str,
        number: &str,
    ) {
        assert_eq!(serde_json::to_string(value).unwrap(), quoted);
        let decoded = serde_json::from_str::<T>(quoted).unwrap();
        assert_eq!(&decoded, value);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), quoted);
        let numeric = serde_json::from_str::<T>(number).unwrap();
        assert_eq!(&numeric, value);
        super::assert_json_bidirectional(&numeric);
        assert_eq!(T::deserialize(Compact).unwrap_err().to_string(), "deserialize_any");
    }

    fn check_cents(cents: i64) {
        let number = format!("{}.{:02}", cents / 100, cents % 100);
        let quoted = format!(r#""{number}""#);
        let raw = Decimal::new(cents, 2);
        let price = Price::try_new(raw).unwrap();
        check(&raw, &quoted, &number);
        check(&price, &quoted, &number);
        let bill = Bill::new(price);
        check(&bill, &format!(r#"{{"price":{quoted}}}"#), &format!(r#"{{"price":{number}}}"#));
        assert_eq!(super::compact_seq_codec::to_compact_seq(&bill), format!("[{quoted}]"));
    }

    mod tests {
        mod deserialize {
            use serde::Deserialize;

            #[test]
            fn json_numbers_lose_digits_that_strings_keep() {
                let text = "0.1234567890123456789012345678";
                let raw: rust_decimal::Decimal = text.parse().unwrap();
                let ratio = super::super::Ratio::try_new(raw).unwrap();
                let quoted = format!(r#""{text}""#);
                assert_eq!(serde_json::to_string(&ratio).unwrap(), quoted);
                assert_eq!(serde_json::from_str::<super::super::Ratio>(&quoted).unwrap(), ratio);
                let rounded = serde_json::from_str::<super::super::Ratio>(text).unwrap();
                assert_ne!(rounded, ratio);
                let raw: rust_decimal::Decimal = serde_json::from_str(text).unwrap();
                assert_eq!(*rounded.as_inner(), raw);
            }

            #[test]
            fn decimal_requests_any_even_in_compact_mode() {
                assert_eq!(u16::deserialize(super::super::Compact).unwrap(), 1234);
                for cents in [0, 1, 1234, 4250, 10000] {
                    super::super::check_cents(cents);
                }
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn decimal_wire_forms_match_carrier() {
                TestRunner::new(Config {
                    cases: 128,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(0..=10000_i64), |cents| {
                    super::super::check_cents(cents);
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

#[cfg(all(feature = "serde", feature = "decimal"))]
mod decimal_zero {
    use rust_decimal::Decimal;

    #[verin::domain(-1.00..=1.00, max_scale = 28, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(Decimal);

    mod tests {
        mod deserialize {
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

            use super::super::{Decimal, Price};

            impl Price {
                fn sign_key(&self) -> &bool {
                    if self.as_inner().is_sign_negative() { &true } else { &false }
                }
            }

            #[verin::domain(
                len(1..=2),
                distinct_by(Price::sign_key, wire_key_preserving),
                no_proptest
            )]
            #[derive(Debug, PartialEq, Eq)]
            struct Pair(Vec<Price>);

            #[verin::model(no_proptest)]
            #[verin::check(Debit, "debit must be marked negative", |m: &Self| m.price().as_inner().is_sign_negative())]
            #[derive(Debug, PartialEq, Eq)]
            struct Debit {
                price: Price,
            }

            #[test]
            fn negative_zero_compares_equal_but_changes_text() {
                let zero = Decimal::new(0, 2);
                let mut negative = zero;
                negative.set_sign_negative(true);
                assert_eq!(negative, zero);
                assert_eq!(negative.cmp(&zero), std::cmp::Ordering::Equal);
                let hash = BuildHasherDefault::<DefaultHasher>::default();
                assert_eq!(hash.hash_one(negative), hash.hash_one(zero));
                assert_eq!(negative.to_string(), "-0.00");
                assert!(!"-0.00".parse::<Decimal>().unwrap().is_sign_negative());

                let price = Price::try_new(negative).unwrap();
                assert!(price.as_inner().is_sign_negative());
                assert_eq!(price.to_string(), "-0.00");
                let parsed = price.to_string().parse::<Price>().unwrap();
                assert!(!parsed.as_inner().is_sign_negative());
                assert_eq!(parsed.to_string(), "0.00");

                let wire = serde_json::to_string(&price).unwrap();
                assert_eq!(wire, r#""-0.00""#);
                let decoded: Price = serde_json::from_str(&wire).unwrap();
                assert_eq!(decoded, price);
                assert!(!decoded.as_inner().is_sign_negative());
                assert_eq!(serde_json::to_string(&decoded).unwrap(), r#""0.00""#);
            }

            #[test]
            fn only_negative_cent_survives_sign_dependent_checks() {
                for cents in [0, 1] {
                    let positive = Decimal::new(cents, 2);
                    let mut negative = positive;
                    negative.set_sign_negative(true);
                    let price = Price::try_new(negative).unwrap();
                    let pair =
                        Pair::try_new(vec![price, Price::try_new(positive).unwrap()]).unwrap();
                    let debit = Debit::try_new(price).unwrap();
                    let pair_wire = serde_json::to_string(&pair).unwrap();
                    let debit_wire = serde_json::to_string(&debit).unwrap();
                    assert_eq!(pair_wire, format!(r#"["-0.0{cents}","0.0{cents}"]"#));
                    assert_eq!(debit_wire, format!(r#"{{"price":"-0.0{cents}"}}"#));
                    let prices = serde_json::from_str::<Pair>(&pair_wire);
                    let model = serde_json::from_str::<Debit>(&debit_wire);
                    if cents == 0 {
                        assert!(
                            prices.unwrap_err().to_string().contains("duplicate entry at index 1")
                        );
                        assert!(
                            model
                                .unwrap_err()
                                .to_string()
                                .contains("debit must be marked negative")
                        );
                    } else {
                        assert_eq!(prices.unwrap(), pair);
                        assert_eq!(model.unwrap(), debit);
                    }
                }
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use proptest::test_runner::{Config, TestRunner};

            use super::super::{Decimal, Price};

            #[test]
            fn zero_keeps_scale_and_decodes_positive() {
                let mut runner = TestRunner::new(Config {
                    cases: 128,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0..=28_u32), |scale| {
                        let text = format!("{:.*}", scale as usize, 0.0_f64);
                        for sign in [false, true] {
                            let mut zero = Decimal::new(0, scale);
                            zero.set_sign_negative(sign);
                            let price = Price::try_new(zero).unwrap();
                            assert_eq!(price.as_inner().is_sign_negative(), sign);
                            let prefix = if sign { "-" } else { "" };
                            let wire = serde_json::to_string(&price).unwrap();
                            assert_eq!(wire, format!(r#""{prefix}{text}""#));
                            let decoded: Price = serde_json::from_str(&wire).unwrap();
                            assert!(!decoded.as_inner().is_sign_negative());
                            assert_eq!(decoded.as_inner().scale(), scale);
                            assert_eq!(
                                serde_json::to_string(&decoded).unwrap(),
                                format!(r#""{text}""#)
                            );
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[cfg(all(feature = "serde", feature = "chrono"))]
#[test]
fn chrono_date_four_digit_and_extended_year_json_round_trips() {
    use chrono::NaiveDate;

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FourDigitDateModel {
        #[verin(0000-01-01..=9999-12-31)]
        date: NaiveDate,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ExtendedDateModel {
        #[verin(..=10000-01-01)]
        date: NaiveDate,
    }

    for (y, m, d, wire) in [
        (0, 1, 1, r#"{"date":"0000-01-01"}"#),
        (2024, 2, 29, r#"{"date":"2024-02-29"}"#),
        (9999, 12, 31, r#"{"date":"9999-12-31"}"#),
    ] {
        let model = FourDigitDateModel::try_new(NaiveDate::from_ymd_opt(y, m, d).unwrap()).unwrap();
        assert_json_bidirectional(&model);
        assert_json_wire_bidirectional::<FourDigitDateModel>(wire);
    }

    for (date, wire) in [
        (NaiveDate::from_ymd_opt(-1, 12, 31).unwrap(), r#"{"date":"-0001-12-31"}"#),
        (NaiveDate::from_ymd_opt(2025, 6, 15).unwrap(), r#"{"date":"2025-06-15"}"#),
        (NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap(), r#"{"date":"+10000-01-01"}"#),
        (NaiveDate::MIN, r#"{"date":"-262143-01-01"}"#),
    ] {
        let model = ExtendedDateModel::try_new(date).unwrap();
        assert_json_bidirectional(&model);
        assert_json_wire_bidirectional::<ExtendedDateModel>(wire);
    }

    #[verin::domain(2025-01-01..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Day(NaiveDate);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Schedule {
        day: Option<Day>,
        #[verin(len(0..=2))]
        days: Vec<Day>,
    }

    let d1 = Day::try_new(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()).unwrap();
    let d2 = Day::try_new(NaiveDate::from_ymd_opt(2025, 12, 31).unwrap()).unwrap();
    assert_json_wire_bidirectional::<Day>(r#""2025-06-15""#);
    assert_json_bidirectional(&Schedule::try_new(Some(d1), vec![d1, d2]).unwrap());
    assert_json_wire_bidirectional::<Schedule>(
        r#"{"day":"2025-01-01","days":["2025-01-01","2025-12-31"]}"#,
    );
    assert_json_wire_bidirectional::<Schedule>(r#"{"day":null,"days":[]}"#);

    let err = serde_json::from_str::<Schedule>(r#"{"day":"2025-6-15","days":[]}"#)
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        "field `day`: date must be a valid canonical ISO-8601 date string at line 1 column 18"
    );
    let elem_err = serde_json::from_str::<Schedule>(r#"{"day":null,"days":[" 2025-06-15"]}"#)
        .unwrap_err()
        .to_string();
    assert_eq!(
        elem_err,
        "field `days`: index 0: date must be a valid canonical ISO-8601 date string at line 1 column 33"
    );
}

#[cfg(all(feature = "serde", feature = "chrono", feature = "proptest"))]
mod date_domain_roundtrip_proptests {
    use chrono::NaiveDate;
    use proptest::prelude::*;

    use super::assert_json_bidirectional;

    #[verin::domain(2020-01-01..=2030-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct WindowDay(NaiveDate);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DateBatch {
        primary: Option<WindowDay>,
        #[verin(len(0..=3))]
        items: Vec<WindowDay>,
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 64,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn generated_date_domain_values_round_trip_text_and_json(
            day in any::<WindowDay>(),
            batch in any::<DateBatch>(),
        ) {
            prop_assert_eq!(day.to_string().parse::<WindowDay>(), Ok(day));
            assert_json_bidirectional(&day);
            assert_json_bidirectional(&batch);
        }
    }
}

#[cfg(all(feature = "serde", feature = "url"))]
#[test]
fn http_url_text_and_json_round_trips() {
    use url::Url;

    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Webhook(Url);

    for canonical in ["https://example.com/", "http://api.example.org:8080/hooks/v1?active=1"] {
        assert_display_from_str_wire_bidirectional::<Webhook>(canonical);
        let hook = Webhook::from_str(canonical).unwrap();
        assert_display_from_str_bidirectional(&hook);
        assert_json_bidirectional(&hook);
        let wire = serde_json::to_string(canonical).unwrap();
        assert_eq!(serde_json::from_str::<Webhook>(&wire).unwrap(), hook);
        assert_json_wire_bidirectional::<Webhook>(&wire);
    }

    // Uppercase schemes violate the `^https?://` wire schema and are rejected,
    // while lowercase `https://` with an uppercase host normalizes once via `url::Url`.
    assert!(serde_json::from_str::<Webhook>(r#""HTTPS://EXAMPLE.COM""#).is_err());
    let from_upper_host: Webhook = serde_json::from_str(r#""https://EXAMPLE.COM""#).unwrap();
    let canonical = serde_json::to_string(&from_upper_host).unwrap();
    assert_eq!(canonical, r#""https://example.com/""#);
    assert_eq!(serde_json::from_str::<Webhook>(&canonical).unwrap(), from_upper_host);
}

#[cfg(all(feature = "serde", feature = "uuid"))]
#[test]
fn all_seven_rfc9562_uuid_versions_text_and_json_round_trips() {
    use uuid::Uuid;

    #[verin::domain(uuid_v1)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV1(Uuid);
    #[verin::domain(uuid_v3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV3(Uuid);
    #[verin::domain(uuid_v4)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV4(Uuid);
    #[verin::domain(uuid_v5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV5(Uuid);
    #[verin::domain(uuid_v6)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV6(Uuid);
    #[verin::domain(uuid_v7)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV7(Uuid);
    #[verin::domain(uuid_v8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct IdV8(Uuid);

    fn make_rfc9562(version: u8) -> Uuid {
        let mut bytes = [0x12_u8; 16];
        bytes[6] = (bytes[6] & 0x0f) | (version << 4);
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Uuid::from_bytes(bytes)
    }

    macro_rules! check_uuid {
        ($ty:ty, $ver:expr) => {{
            let raw = make_rfc9562($ver);
            let val = <$ty>::try_new(raw).unwrap();
            assert_display_from_str_bidirectional(&val);
            assert_display_from_str_wire_bidirectional::<$ty>(&raw.to_string());
            assert_json_bidirectional(&val);
            let wire = serde_json::to_string(&raw.to_string()).unwrap();
            assert_eq!(serde_json::from_str::<$ty>(&wire).unwrap(), val);
            assert_json_wire_bidirectional::<$ty>(&wire);
        }};
    }

    check_uuid!(IdV1, 1);
    check_uuid!(IdV3, 3);
    check_uuid!(IdV4, 4);
    check_uuid!(IdV5, 5);
    check_uuid!(IdV6, 6);
    check_uuid!(IdV7, 7);
    check_uuid!(IdV8, 8);
}

#[cfg(feature = "serde")]
mod compact_seq_codec {
    use serde::de::Deserializer;
    use serde::ser::{SerializeStruct, Serializer};

    // Minimal compact non-human-readable JSON-array codec exercising the exact
    // `is_human_readable() == false` struct-as-sequence path used by MessagePack/bincode.
    struct CompactSeqDe<'a, 'de>(&'a mut serde_json::Deserializer<serde_json::de::StrRead<'de>>);
    impl<'de> Deserializer<'de> for CompactSeqDe<'_, 'de> {
        type Error = serde_json::Error;

        fn is_human_readable(&self) -> bool {
            false
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }

        fn deserialize_bytes<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            let bytes: Vec<u8> = serde::Deserialize::deserialize(self.0)?;
            visitor.visit_bytes(&bytes)
        }

        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.deserialize_any(visitor)
        }
    }

    struct CompactStructSer<'a>(&'a mut Vec<serde_json::Value>, usize);
    impl SerializeStruct for CompactStructSer<'_> {
        type Ok = ();
        type Error = serde_json::Error;

        fn serialize_field<T: ?Sized + serde::Serialize>(
            &mut self,
            _key: &'static str,
            value: &T,
        ) -> Result<(), Self::Error> {
            self.0.push(serde_json::to_value(value)?);
            Ok(())
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            assert_eq!(self.1, self.0.len());
            Ok(())
        }
    }

    struct CompactSeqSer<'a>(&'a mut Vec<serde_json::Value>);
    impl<'a> Serializer for CompactSeqSer<'a> {
        type Ok = ();
        type Error = serde_json::Error;
        type SerializeSeq = serde::ser::Impossible<(), Self::Error>;
        type SerializeTuple = serde::ser::Impossible<(), Self::Error>;
        type SerializeTupleStruct = serde::ser::Impossible<(), Self::Error>;
        type SerializeTupleVariant = serde::ser::Impossible<(), Self::Error>;
        type SerializeMap = serde::ser::Impossible<(), Self::Error>;
        type SerializeStruct = CompactStructSer<'a>;
        type SerializeStructVariant = serde::ser::Impossible<(), Self::Error>;

        fn is_human_readable(&self) -> bool {
            false
        }

        fn serialize_struct(
            self,
            _name: &'static str,
            len: usize,
        ) -> Result<Self::SerializeStruct, Self::Error> {
            Ok(CompactStructSer(self.0, len))
        }

        fn serialize_bool(self, _: bool) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_i8(self, _: i8) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_i16(self, _: i16) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_i32(self, _: i32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_i64(self, _: i64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_u8(self, _: u8) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_u16(self, _: u16) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_u32(self, _: u32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_u64(self, _: u64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_f32(self, _: f32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_f64(self, _: f64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_char(self, _: char) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_str(self, _: &str) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_bytes(self, bytes: &[u8]) -> Result<(), Self::Error> {
            self.0.extend(bytes.iter().copied().map(serde_json::Value::from));
            Ok(())
        }
        fn serialize_none(self) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_some<T: ?Sized + serde::Serialize>(self, _: &T) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_unit(self) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_unit_struct(self, _: &'static str) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_unit_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
            self,
            _: &'static str,
            _: &T,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: &T,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_tuple_struct(
            self,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleStruct, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            Err(serde::ser::Error::custom("expected struct"))
        }
    }

    pub(crate) fn to_compact_seq<T: serde::Serialize>(value: &T) -> String {
        let mut items = Vec::new();
        value.serialize(CompactSeqSer(&mut items)).unwrap();
        serde_json::to_string(&items).unwrap()
    }

    pub(crate) fn from_compact_seq<T: serde::de::DeserializeOwned>(
        wire: &str,
    ) -> Result<T, serde_json::Error> {
        let mut de = serde_json::Deserializer::from_str(wire);
        let value = T::deserialize(CompactSeqDe(&mut de))?;
        de.end()?;
        Ok(value)
    }

    #[cfg(all(feature = "serde", feature = "uuid"))]
    mod serialize {
        use super::{from_compact_seq, to_compact_seq};
        use uuid::Uuid;
        use verin::{Refined, UuidVersion};

        #[verin::domain(uuid_v4, no_proptest)]
        #[derive(Debug)]
        struct Id(Uuid);

        type Checked = Refined<Uuid, UuidVersion<4>>;

        fn check(bytes: [u8; 16]) {
            let uuid = Uuid::from_bytes(bytes);
            let expected = serde_json::to_string(&bytes).unwrap();
            let nominal = to_compact_seq(&Id::try_new(uuid).unwrap());
            let refined = to_compact_seq(&Checked::try_new(uuid).unwrap());
            assert_eq!(nominal, expected);
            assert_eq!(refined, expected);
            assert_eq!(from_compact_seq::<Id>(&nominal).unwrap().as_inner(), &uuid);
            assert_eq!(from_compact_seq::<Checked>(&refined).unwrap().as_inner(), &uuid);
            let id = from_compact_seq::<Id>(&expected).unwrap();
            let checked = from_compact_seq::<Checked>(&expected).unwrap();
            assert_eq!(to_compact_seq(&id), expected);
            assert_eq!(to_compact_seq(&checked), expected);
        }

        #[test]
        fn compact_uuid() {
            check([0, 1, 2, 3, 4, 5, 0x46, 7, 0x88, 9, 10, 11, 12, 13, 14, 255]);
        }

        #[test]
        fn compact_uuid_round_trip() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::prelude::any::<[u8; 16]>(), |mut bytes| {
                bytes[6] = bytes[6] & 15 | 0x40;
                bytes[8] = bytes[8] & 63 | 0x80;
                check(bytes);
                Ok(())
            })
            .unwrap();
        }
    }

    pub(crate) struct HumanMapOnlySer<'a>(
        pub(crate) &'a mut serde_json::Map<String, serde_json::Value>,
    );
    pub(crate) struct HumanMapState<'a>(
        &'a mut serde_json::Map<String, serde_json::Value>,
        Option<String>,
        Option<usize>,
    );
    impl serde::ser::SerializeMap for HumanMapState<'_> {
        type Ok = ();
        type Error = serde_json::Error;

        fn serialize_key<T: ?Sized + serde::Serialize>(
            &mut self,
            key: &T,
        ) -> Result<(), Self::Error> {
            let serde_json::Value::String(s) = serde_json::to_value(key)? else {
                return Err(serde::ser::Error::custom("expected string key"));
            };
            assert!(self.1.is_none(), "a key has no value");
            self.1 = Some(s);
            Ok(())
        }

        fn serialize_value<T: ?Sized + serde::Serialize>(
            &mut self,
            value: &T,
        ) -> Result<(), Self::Error> {
            let key = self.1.take().ok_or_else(|| serde::ser::Error::custom("missing key"))?;
            assert!(self.0.insert(key, serde_json::to_value(value)?).is_none());
            Ok(())
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            assert_eq!(self.2, Some(self.0.len()));
            assert!(self.1.is_none(), "a key has no value");
            Ok(())
        }
    }

    impl<'a> Serializer for HumanMapOnlySer<'a> {
        type Ok = ();
        type Error = serde_json::Error;
        type SerializeSeq = serde::ser::Impossible<(), Self::Error>;
        type SerializeTuple = serde::ser::Impossible<(), Self::Error>;
        type SerializeTupleStruct = serde::ser::Impossible<(), Self::Error>;
        type SerializeTupleVariant = serde::ser::Impossible<(), Self::Error>;
        type SerializeMap = HumanMapState<'a>;
        type SerializeStruct = serde::ser::Impossible<(), Self::Error>;
        type SerializeStructVariant = serde::ser::Impossible<(), Self::Error>;

        fn is_human_readable(&self) -> bool {
            true
        }

        fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
            Ok(HumanMapState(self.0, None, len))
        }

        fn serialize_bool(self, _: bool) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_i8(self, _: i8) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_i16(self, _: i16) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_i32(self, _: i32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_i64(self, _: i64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_u8(self, _: u8) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_u16(self, _: u16) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_u32(self, _: u32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_u64(self, _: u64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_f32(self, _: f32) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_f64(self, _: f64) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_char(self, _: char) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_str(self, _: &str) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_bytes(self, _: &[u8]) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_none(self) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_some<T: ?Sized + serde::Serialize>(self, _: &T) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_unit(self) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_unit_struct(self, _: &'static str) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_unit_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
            self,
            _: &'static str,
            _: &T,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: &T,
        ) -> Result<(), Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_tuple_struct(
            self,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleStruct, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_struct(
            self,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStruct, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            Err(serde::ser::Error::custom("expected map"))
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn model_named_json_and_compact_sequence_bidirectional_round_trips() {
    use compact_seq_codec::{from_compact_seq, to_compact_seq};
    use serde::Serialize;

    #[verin::model]
    #[verin::check(Ordered, "max must be >= min", |m: &Self| *m.max() >= *m.min())]
    #[derive(Debug, PartialEq, Eq)]
    struct Window {
        #[verin(1..=100)]
        min: u8,
        #[verin(1..=100)]
        max: u8,
        #[verin(len(1..=3))]
        tags: Vec<u8>,
        #[verin(chars(1..=8))]
        label: String,
    }

    let window = Window::try_new(10, 40, vec![1, 2], String::from("alpha")).unwrap();

    // 1. Named JSON map: data -> string -> data AND string -> data -> string.
    assert_json_bidirectional(&window);
    assert_json_wire_bidirectional::<Window>(r#"{"min":10,"max":40,"tags":[1,2],"label":"alpha"}"#);

    // Semantic key-reordered JSON object -> canonical object -> identical model.
    let reordered = r#"{"label":"alpha","tags":[1,2],"max":40,"min":10}"#;
    let decoded: Window = serde_json::from_str(reordered).unwrap();
    assert_eq!(decoded, window);
    assert_eq!(
        serde_json::to_string(&decoded).unwrap(),
        r#"{"min":10,"max":40,"tags":[1,2],"label":"alpha"}"#,
    );

    // 2. Compact sequence: data -> seq -> data AND seq -> data -> seq.
    let seq_1 = to_compact_seq(&window);
    assert_eq!(seq_1, r#"[10,40,[1,2],"alpha"]"#);
    let decoded_seq: Window = from_compact_seq(&seq_1).unwrap();
    assert_eq!(decoded_seq, window);
    assert_eq!(to_compact_seq(&decoded_seq), seq_1);

    // 3. Human-readable JSON strictly rejects sequence encoding for models.
    assert!(serde_json::from_str::<Window>(&seq_1).is_err());

    // 4. Human-readable serializer (like `rmp_serde::Serializer::with_human_readable()`)
    // emits an explicit map so human-readable compact formats round-trip with the
    // object-only human-readable reader.
    let mut map_out = serde_json::Map::new();
    window.serialize(compact_seq_codec::HumanMapOnlySer(&mut map_out)).unwrap();
    let map_wire = serde_json::to_string(&serde_json::Value::Object(map_out)).unwrap();
    let decoded_from_map: Window = serde_json::from_str(&map_wire).unwrap();
    assert_eq!(decoded_from_map, window);
    assert_eq!(
        serde_json::to_string(&decoded_from_map).unwrap(),
        r#"{"min":10,"max":40,"tags":[1,2],"label":"alpha"}"#,
    );
}

#[cfg(all(feature = "serde", feature = "proptest"))]
mod proptests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::{
        assert_display_from_str_bidirectional, assert_json_bidirectional, assert_str_bidirectional,
    };

    #[verin::domain(1..=255)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PropChannel(u8);

    #[verin::domain(-50..=50)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PropOffset(i8);

    #[verin::domain(0.0..=100.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct PropScore(f64);

    #[verin::domain(250ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PropDelay(core::time::Duration);

    #[verin::domain(
        normalize(trim, ascii_uppercase),
        chars(2..=4),
        each_char(ascii_uppercase | ascii_digit)
    )]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct PropCode(String);

    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropPath(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum PropTier {
        #[verin(wire = "a")]
        Alpha,
        #[verin(wire = "b")]
        Beta,
        Gamma,
    }

    #[verin::domain(len(0..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropUnique(Vec<u8>);

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropMap(BTreeMap<PropTier, PropChannel>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropModel {
        #[verin(1..=255)]
        ch: u8,
        #[verin(chars(1..=8))]
        name: String,
        #[verin(len(0..=3))]
        items: Vec<u8>,
    }

    proptest! {
        #![proptest_config(proptest::test_runner::Config {
            cases: 64,
            failure_persistence: None,
            ..proptest::test_runner::Config::default()
        })]

        #[test]
        fn all_domain_and_model_codecs_satisfy_bidirectional_round_trip(
            ch in any::<PropChannel>(),
            off in any::<PropOffset>(),
            score in any::<PropScore>(),
            delay in any::<PropDelay>(),
            code in any::<PropCode>(),
            path in any::<PropPath>(),
            tier in any::<PropTier>(),
            unique in any::<PropUnique>(),
            map in any::<PropMap>(),
            model in any::<PropModel>(),
        ) {
            assert_display_from_str_bidirectional(&ch);
            assert_json_bidirectional(&ch);
            assert_display_from_str_bidirectional(&off);
            assert_json_bidirectional(&off);
            assert_display_from_str_bidirectional(&score);
            assert_json_bidirectional(&score);
            assert_json_bidirectional(&delay);
            assert_str_bidirectional(&code);
            assert_json_bidirectional(&code);
            assert_str_bidirectional(&path);
            assert_json_bidirectional(&path);
            assert_str_bidirectional(&tier);
            assert_json_bidirectional(&tier);
            assert_json_bidirectional(&unique);
            assert_json_bidirectional(&map);
            assert_json_bidirectional(&model);
        }
    }

    #[cfg(all(
        feature = "serde",
        feature = "decimal",
        feature = "chrono",
        feature = "url",
        feature = "uuid"
    ))]
    mod boundary_carriers {
        use proptest::prelude::*;

        use super::super::{assert_display_from_str_bidirectional, assert_json_bidirectional};

        #[verin::domain(0.00..=1000.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct PropPrice(rust_decimal::Decimal);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PropDateModel {
            #[verin(2020-01-01..=2035-12-31)]
            date: chrono::NaiveDate,
        }

        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PropWebhook(url::Url);

        #[verin::domain(uuid_v7)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct PropUuidV7(uuid::Uuid);

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn all_boundary_carrier_codecs_satisfy_bidirectional_round_trip(
                price in any::<PropPrice>(),
                date_model in any::<PropDateModel>(),
                webhook in any::<PropWebhook>(),
                id in any::<PropUuidV7>(),
            ) {
                if price.as_inner().is_zero() && price.as_inner().is_sign_negative() {
                    // `rust_decimal` canonicalizes `-0` to `+0` on parse/deserialize; verify
                    // semantic equality and idempotent canonical round-trip on the decoded value.
                    let wire = serde_json::to_string(&price).expect("serialize -0 decimal");
                    let decoded: PropPrice = serde_json::from_str(&wire).expect("deserialize -0");
                    prop_assert_eq!(decoded, price);
                    assert_json_bidirectional(&decoded);
                    assert_display_from_str_bidirectional(&decoded);
                } else {
                    assert_json_bidirectional(&price);
                    assert_display_from_str_bidirectional(&price);
                }
                assert_json_bidirectional(&date_model);
                assert_display_from_str_bidirectional(&webhook);
                assert_json_bidirectional(&webhook);
                assert_display_from_str_bidirectional(&id);
                assert_json_bidirectional(&id);
            }
        }
    }
}

#[test]
fn s15_2_string_from_str_and_validation_parity() {
    #[verin::domain(bytes(2..=4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PureCode(String);

    #[verin::domain(normalize(trim), chars(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedTitle(String);

    #[verin::domain(normalize(trim_ascii, ascii_uppercase), bytes(2..=4), each_char(ascii_uppercase | ascii_digit))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FlightTag(String);

    #[verin::domain(normalize(ascii_lowercase), chars(2..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LowerWord(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        #[verin(wire = "ok")]
        Ok,
    }

    for sample in [
        "",
        "a",
        "ab",
        "abcd",
        "abcde",
        "  ab  ",
        "  AB12  ",
        "  ab12  ",
        "\u{00A0}éé\u{00A0}",
        "🦀",
        "🦀🦀",
        "éééé",
        "ééééé",
        "   ",
        "A!",
    ] {
        assert_eq!(sample.parse::<PureCode>(), PureCode::try_new(sample.to_owned()));
        assert_eq!(PureCode::try_from(sample), PureCode::try_new(sample.to_owned()));
        assert_eq!(sample.parse::<TrimmedTitle>(), TrimmedTitle::try_new(sample.to_owned()));
        assert_eq!(TrimmedTitle::try_from(sample), TrimmedTitle::try_new(sample.to_owned()));
        assert_eq!(sample.parse::<FlightTag>(), FlightTag::try_new(sample.to_owned()));
        assert_eq!(FlightTag::try_from(sample), FlightTag::try_new(sample.to_owned()));
        assert_eq!(sample.parse::<LowerWord>(), LowerWord::try_new(sample.to_owned()));
        assert_eq!(LowerWord::try_from(sample), LowerWord::try_new(sample.to_owned()));
    }

    // ClosedSetError truncation boundary on ASCII and multi-byte UTF-8.
    let utf8_64 = "é".repeat(64);
    let err_64 = <Kind as verin::ClosedSet>::parse(&utf8_64).unwrap_err();
    assert_eq!(err_64.received(), utf8_64);
    assert!(!err_64.is_truncated());

    let utf8_65 = "é".repeat(65);
    let err_65 = <Kind as verin::ClosedSet>::parse(&utf8_65).unwrap_err();
    assert_eq!(err_65.received(), utf8_64);
    assert!(err_65.is_truncated());
}

/// JSON has no numeric encoding for NaN or infinity, so `serde_json` emits
/// `null`. These tests pin that behavior across fields, vectors, maps, and
/// `Option<f64>` alongside finite float domains.
#[cfg(feature = "serde")]
mod json_floats {
    use std::collections::BTreeMap;

    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, from_str, json, to_string};

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Invoice {
        #[verin(1..=2)]
        id: u8,
        amount: f64,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Sample {
        #[verin(1..=2)]
        id: u8,
        score: Option<f64>,
    }

    #[verin::domain(len(1..=2), no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Amounts(Vec<f64>);

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Prices(BTreeMap<u8, f64>);

    #[verin::domain(finite, no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Money(f64);

    fn decode<T: Serialize + DeserializeOwned>(
        value: &T,
        expected: &Value,
    ) -> serde_json::Result<T> {
        let wire = to_string(value).unwrap();
        assert_eq!(&from_str::<Value>(&wire).unwrap(), expected);
        from_str(&wire)
    }

    fn check_nonfinite(x: f64) {
        let invoice = Invoice::try_new(1, x).unwrap();
        let amounts = Amounts::try_new(vec![x]).unwrap();
        let prices = Prices::try_new(BTreeMap::from([(1, x)])).unwrap();
        let sample = Sample::try_new(1, Some(x)).unwrap();

        assert!(decode(&invoice, &json!({"id": 1, "amount": null})).is_err());
        assert!(decode(&amounts, &json!([null])).is_err());
        assert!(decode(&prices, &json!({"1": null})).is_err());
        assert_eq!(sample.score().map(f64::to_bits), Some(x.to_bits()));
        let back = decode(&sample, &json!({"id": 1, "score": null})).unwrap();
        assert_eq!(back.into_parts(), (1, None));
        assert!(Money::try_new(x).is_err());
        assert!(from_str::<Money>("null").is_err());
    }

    fn check_finite(x: f64) {
        let invoice = Invoice::try_new(1, x).unwrap();
        let amounts = Amounts::try_new(vec![x]).unwrap();
        let prices = Prices::try_new(BTreeMap::from([(1, x)])).unwrap();
        let sample = Sample::try_new(1, Some(x)).unwrap();
        let money = Money::try_new(x).unwrap();

        assert_eq!(decode(&invoice, &json!({"id": 1, "amount": x})).unwrap(), invoice);
        assert_eq!(decode(&amounts, &json!([x])).unwrap(), amounts);
        assert_eq!(decode(&prices, &json!({"1": x})).unwrap(), prices);
        assert_eq!(decode(&sample, &json!({"id": 1, "score": x})).unwrap(), sample);
        assert_eq!(decode(&money, &json!(x)).unwrap(), money);
    }

    #[test]
    fn nonfinite_floats_write_null_and_lose_value() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            check_nonfinite(x);
        }
    }

    #[test]
    fn finite_floats_survive() {
        check_finite(1.25);
    }

    #[test]
    fn absent_score_is_null_and_missing_key_is_error() {
        let absent = Sample::try_new(1, None).unwrap();

        assert_eq!(decode(&absent, &json!({"id": 1, "score": null})).unwrap(), absent);
        assert!(from_str::<Sample>(r#"{"id":1}"#).is_err());
        assert!(from_str::<Invoice>(r#"{"id":1}"#).is_err());
    }

    #[cfg(feature = "proptest")]
    #[test]
    fn quarters_survive_and_every_nan_becomes_null() {
        use proptest::prelude::any;
        use proptest::test_runner::{Config, TestRunner};

        let config = Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };

        TestRunner::new(config)
            .run(&(any::<i16>(), any::<u32>()), |(quarters, payload)| {
                check_finite(f64::from(quarters) / 4.0);
                check_nonfinite(f64::from_bits(f64::NAN.to_bits() | u64::from(payload)));
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(feature = "serde")]
mod buffered_models {
    use super::compact_seq_codec::{from_compact_seq, to_compact_seq};
    use serde::{Deserialize, Serialize};

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Amount {
        #[verin(1..=33_554_432)]
        units: u32,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct Plain<T> {
        units: T,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(untagged)]
    enum Envelope<T, L = String> {
        Current(T),
        Legacy(L),
    }

    fn check_shapes(units: u32) {
        let model = Amount::try_new(units).unwrap();
        let plain = Plain { units };
        let compact = format!("[{units}]");
        let named = format!(r#"{{"units":{units}}}"#);

        assert_eq!(to_compact_seq(&model), compact);
        assert_eq!(to_compact_seq(&plain), compact);
        assert_eq!(serde_json::to_string(&model).unwrap(), named);
        for wire in [&compact, &named] {
            assert_eq!(from_compact_seq::<Amount>(wire).unwrap(), model);
            assert_eq!(from_compact_seq::<Plain<u32>>(wire).unwrap(), plain);
            assert_eq!(
                from_compact_seq::<Envelope<Plain<u32>>>(wire).unwrap(),
                Envelope::Current(Plain { units })
            );
        }

        assert!(from_compact_seq::<Envelope<Amount>>(&compact).is_err());
        assert!(serde_json::from_str::<Amount>(&compact).is_err());
        assert!(serde_json::from_str::<Envelope<Amount>>(&compact).is_err());
        let expected = Envelope::<Amount, Plain<f32>>::Current(model);
        assert_eq!(from_compact_seq::<Envelope<Amount, Plain<f32>>>(&named).unwrap(), expected);
        assert_eq!(serde_json::from_str::<Envelope<Amount, Plain<f32>>>(&named).unwrap(), expected);
    }

    mod tests {
        mod deserialize {
            use super::super::{Amount, Envelope, Plain, check_shapes, from_compact_seq};

            #[test]
            fn compact_requires_direct_decoding() {
                for units in [3, 16_777_216, 16_777_217, 16_777_218] {
                    check_shapes(units);
                }
            }

            #[test]
            fn overlapping_legacy_variant_can_round_amount() {
                assert_eq!(
                    from_compact_seq::<Envelope<Amount, Plain<f32>>>("[16777217]").unwrap(),
                    Envelope::Legacy(Plain { units: 16_777_216.0 })
                );
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn model_shape_across_valid_amounts() {
                TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(1_u32..=33_554_432), |units| {
                    super::super::check_shapes(units);
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
mod model_wire {
    use core::marker::PhantomData;
    use serde::{Deserialize, Serialize, de::DeserializeOwned};
    use std::fmt::Debug;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, verin::Value)]
    enum TriState<T> {
        Unset,
        Null,
        Value(T),
    }

    impl<T> TriState<T> {
        const fn is_present(&self) -> bool {
            !matches!(self, Self::Unset)
        }
    }

    #[verin::model(no_proptest, no_schemars)]
    #[verin::check(Present, "must be present", |m: &Self| m.item().is_present())]
    #[derive(Debug, PartialEq, Eq)]
    struct ByModel {
        item: TriState<u8>,
    }

    #[verin::model(no_proptest, no_schemars)]
    #[verin::check(Present, "must be present", exec = TriState::is_present)]
    #[derive(Debug, PartialEq, Eq)]
    struct ByField {
        item: TriState<u8>,
    }

    #[verin::domain(1..=255)]
    #[derive(Debug, PartialEq, Eq)]
    struct Port(u8);

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    struct UnitAndPhantom {
        unit: (),
        marker: PhantomData<u8>,
        port: Option<Port>,
    }

    #[verin::model(no_proptest)]
    #[verin::check(NoRoom, "need spare capacity", |m: &Self| m.items().len() < m.items().capacity())]
    #[derive(Debug)]
    struct Spare {
        #[verin(len(0..=4))]
        items: Vec<u8>,
    }

    #[verin::model(no_proptest)]
    struct Buffer {
        items: Vec<u8>,
    }

    #[verin::model(no_proptest)]
    #[verin::check(Exact, "capacity must match length", |m: &Self| m.items().len() == m.items().capacity())]
    #[derive(Debug)]
    struct Exact {
        items: Vec<u8>,
    }

    fn rejects<T: Debug + DeserializeOwned>(wire: &str, reason: &str) {
        let error = serde_json::from_str::<T>(wire).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }

    fn roundtrips_state<T: Debug + PartialEq + Serialize + DeserializeOwned>(
        value: &T,
        expected_wire: &str,
    ) {
        let wire = serde_json::to_string(value).unwrap();
        assert_eq!(wire, expected_wire);
        assert_eq!(serde_json::from_str::<T>(&wire).unwrap(), *value);
    }

    fn present(n: u8) {
        let raw = TriState::Value(n);
        let wire = format!(r#"{{"item":{{"Value":{n}}}}}"#);
        let by_model = ByModel::try_new(raw).unwrap();
        let by_field = ByField::try_new(raw).unwrap();
        roundtrips_state(&by_model, &wire);
        roundtrips_state(&by_field, &wire);
        let plain = UnitAndPhantom::new((), PhantomData, Some(Port::try_new(n).unwrap()));
        roundtrips_state(&plain, &format!(r#"{{"unit":null,"marker":null,"port":{n}}}"#));
    }

    fn exact_capacity(items: &[u8]) {
        let original = Exact::try_new(Box::<[u8]>::from(items).into_vec()).unwrap();
        let wire = serde_json::to_value(&original).unwrap();
        let plain: Vec<u8> = serde_json::from_value(wire["items"].clone()).unwrap();
        assert_eq!(plain, items);
        let buffer: Buffer = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(buffer.items(), &plain);
        let decoded = serde_json::from_value::<Exact>(wire);
        if buffer.items().capacity() == items.len() {
            assert_eq!(decoded.unwrap().items(), &plain);
        } else {
            assert!(decoded.unwrap_err().to_string().contains("capacity must match length"));
        }
    }

    mod tests {
        mod deserialize {
            use super::super::*;

            #[test]
            fn checks_run_on_decoded_fields() {
                assert!(ByModel::try_new(TriState::Unset).is_err());
                assert!(ByField::try_new(TriState::Unset).is_err());
                roundtrips_state(&ByModel::try_new(TriState::Null).unwrap(), r#"{"item":"Null"}"#);
                roundtrips_state(&ByField::try_new(TriState::Null).unwrap(), r#"{"item":"Null"}"#);
                rejects::<ByModel>(r#"{"item":"Unset"}"#, "must be present");
                rejects::<ByField>(r#"{"item":"Unset"}"#, "must be present");
                rejects::<ByModel>("{}", "missing field `item`");
                rejects::<ByField>("{}", "missing field `item`");
                present(7);
            }

            #[test]
            fn plain_unit_and_phantom_roundtrip_without_option() {
                let none_port = UnitAndPhantom::new((), PhantomData, None);
                roundtrips_state(&none_port, r#"{"unit":null,"marker":null,"port":null}"#);
                rejects::<UnitAndPhantom>(r#"{"marker":null,"port":null}"#, "missing field `unit`");
            }

            #[test]
            fn empty_sequence_does_not_encode_spare_capacity() {
                let spare = Spare::try_new(Vec::with_capacity(1)).unwrap();
                let wire = serde_json::to_string(&spare).unwrap();
                assert_eq!(wire, r#"{"items":[]}"#);
                rejects::<Spare>(&wire, "need spare capacity");
                assert_eq!(serde_json::from_str::<Buffer>(&wire).unwrap().items(), spare.items());
            }

            #[test]
            fn size_hint_boundary_preserves_elements() {
                for n in [64, 65, 128] {
                    exact_capacity(&vec![7; n]);
                }
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use super::super::*;
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn payloads_survive_independently_of_allocation() {
                let config = Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(config)
                    .run(
                        &(1..=u8::MAX, prop::collection::vec(any::<u8>(), 0..=130)),
                        |(n, items)| {
                            present(n);
                            exact_capacity(&items);
                            Ok(())
                        },
                    )
                    .unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
mod model_dispatch {
    use super::compact_seq_codec::{HumanMapOnlySer, from_compact_seq, to_compact_seq};
    use serde::de::Visitor;
    use serde::{Deserialize, Deserializer, Serialize};
    use std::collections::BTreeMap;

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Row {
        #[verin(1..=9)]
        n: u8,
    }

    #[derive(Debug, Deserialize, Serialize)]
    struct Plain {
        n: u8,
    }

    struct Strict<'a>(&'a str, bool);

    impl<'de> Deserializer<'de> for Strict<'de> {
        type Error = serde_json::Error;

        fn is_human_readable(&self) -> bool {
            self.1
        }

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(serde::de::Error::custom("unexpected entry point"))
        }

        fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            if self.1 {
                serde_json::Deserializer::from_str(self.0).deserialize_map(visitor)
            } else {
                self.deserialize_any(visitor)
            }
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            name: &'static str,
            fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            if self.1 {
                Err(serde::de::Error::custom("struct requested"))
            } else {
                serde_json::Deserializer::from_str(self.0).deserialize_struct(name, fields, visitor)
            }
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct enum identifier ignored_any
        }
    }

    #[verin::model(no_proptest)]
    struct Other {
        #[verin(1..=9)]
        m: u8,
    }

    #[derive(Deserialize)]
    struct Two<T> {
        #[serde(flatten)]
        row: T,
        #[serde(flatten)]
        other: Other,
    }

    #[derive(Deserialize)]
    struct Loose<T> {
        id: u8,
        #[serde(flatten)]
        row: T,
    }

    #[derive(Deserialize)]
    struct Rest<T> {
        #[serde(flatten)]
        row: T,
        #[serde(flatten)]
        rest: BTreeMap<String, u8>,
    }

    fn check_rest(n: u8, x: u8) {
        let text = format!(r#"{{"n":{n},"x":{x}}}"#);
        let expected = BTreeMap::from([("x".to_owned(), x)]);
        let plain: Rest<Plain> = serde_json::from_str(&text).unwrap();
        assert_eq!(plain.row.n, n);
        assert_eq!(plain.rest, expected);
        let model: Rest<Row> = serde_json::from_str(&text).unwrap();
        assert_eq!(*model.row.n(), n);
        assert_eq!(model.rest, expected);
    }

    mod tests {
        mod deserialize {
            use super::super::{
                BTreeMap, Deserialize, HumanMapOnlySer, Loose, Plain, Row, Serialize, Strict, Two,
                check_rest, from_compact_seq, to_compact_seq,
            };

            #[test]
            fn map_only_reader_refuses_struct_requests() {
                let mut map = serde_json::Map::new();
                Row::try_new(2).unwrap().serialize(HumanMapOnlySer(&mut map)).unwrap();
                let wire = serde_json::Value::Object(map).to_string();
                assert_eq!(wire, r#"{"n":2}"#);
                assert_eq!(
                    BTreeMap::<String, u8>::deserialize(Strict(&wire, true)).unwrap(),
                    BTreeMap::from([("n".to_owned(), 2)])
                );
                assert!(
                    Plain { n: 2 }.serialize(HumanMapOnlySer(&mut serde_json::Map::new())).is_err()
                );
                assert_eq!(
                    Plain::deserialize(Strict(&wire, true)).unwrap_err().to_string(),
                    "struct requested"
                );
                assert_eq!(
                    Row::deserialize(Strict(&wire, true)).unwrap_err().to_string(),
                    "struct requested"
                );
            }

            #[test]
            fn positional_rows_require_compact_input() {
                let row = Row::try_new(2).unwrap();
                let named = r#"{"n":2}"#;
                assert_eq!(serde_json::to_string(&row).unwrap(), named);
                assert_eq!(serde_json::from_str::<Row>(named).unwrap(), row);
                assert!(serde_json::from_str::<Row>("[2]").is_err());
                assert_eq!(to_compact_seq(&row), "[2]");
                assert_eq!(from_compact_seq::<Row>(named).unwrap(), row);
                assert_eq!(Row::deserialize(Strict("[2]", false)).unwrap(), row);
            }

            #[test]
            fn flatten_two_models() {
                let text = r#"{"n":1,"m":2}"#;
                let plain: Two<Plain> = serde_json::from_str(text).unwrap();
                assert_eq!((plain.row.n, *plain.other.m()), (1, 2));
                let model: Two<Row> = serde_json::from_str(text).unwrap();
                assert_eq!((*model.row.n(), *model.other.m()), (1, 2));
            }

            fn check_loose(text: &str) {
                let plain: Loose<Plain> = serde_json::from_str(text).unwrap();
                assert_eq!((plain.id, plain.row.n), (7, 1));
                let model: Loose<Row> = serde_json::from_str(text).unwrap();
                assert_eq!((model.id, *model.row.n()), (7, 1));
            }

            #[test]
            fn flatten_beside_named_field() {
                check_loose(r#"{"id":7,"n":1}"#);
            }

            #[test]
            fn flatten_beside_unknown_key() {
                check_loose(r#"{"id":7,"n":1,"x":3}"#);
            }

            #[test]
            fn flatten_beside_map() {
                check_rest(1, 3);
            }
        }
    }

    #[cfg(feature = "proptest")]
    mod proptests {
        mod deserialize {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn flatten_leaves_only_unclaimed_fields_in_map() {
                let config = Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(config)
                    .run(&(1..=9u8, 0..=u8::MAX), |(n, x)| {
                        super::super::check_rest(n, x);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

mod path_error_order {
    use verin::{NormalRelativePath as Path, PathError, Predicate};

    #[test]
    fn first_path_error() {
        for raw in ["é\\x", "é\\x\x7f", "é\\x\\"] {
            assert_eq!(
                Path::check(raw),
                Err(PathError::ForbiddenByte { byte_offset: 2, byte: b'\\' })
            );
        }
        assert_eq!(Path::check("a/./../b"), Err(PathError::CurrentSegment));
        assert_eq!(Path::check("a/..//b"), Err(PathError::ParentSegment));
        assert_eq!(Path::check("a//./b"), Err(PathError::EmptySegment));
        assert_eq!(Path::check("é/a.b"), Ok(()));
    }

    #[test]
    fn overlapping_path_errors() {
        use proptest::test_runner::{Config, TestRunner};
        let text = "[a-zé界🦀]{1,12}";
        let forbidden = proptest::sample::select(vec!['\\', '\0', '\t', '\x7f']);
        let segments = [
            ("", PathError::EmptySegment),
            (".", PathError::CurrentSegment),
            ("..", PathError::ParentSegment),
        ];
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(
            &(text, text, forbidden.clone(), forbidden, 0..3usize, 1..3usize),
            |(prefix, gap, a, b, i, step)| {
                let raw = format!("{prefix}{a}{gap}{b}");
                let (byte_offset, byte) = raw
                    .bytes()
                    .enumerate()
                    .find(|(_, c)| c.is_ascii_control() || *c == b'\\')
                    .unwrap();
                assert_eq!(Path::check(&raw), Err(PathError::ForbiddenByte { byte_offset, byte }));
                let (first, error) = &segments[i];
                let second = segments[(i + step) % 3].0;
                assert_eq!(Path::check(&format!("{prefix}/{first}/{gap}/{second}/z")), Err(*error));
                Ok(())
            },
        )
        .unwrap();
    }
}

mod closed_set {
    #[cfg(not(feature = "serde"))]
    use serde::Deserialize as Decode;

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[cfg_attr(not(feature = "serde"), derive(Decode))]
    pub enum Fruit {
        #[verin(wire = "Berry")]
        Apple,
        #[verin(wire = "Apple")]
        Berry,
    }

    #[test]
    fn crossed_wire_names_distinguish_the_two_readers() {
        for (wire, parsed, rust_name) in
            [("Apple", Fruit::Berry, Fruit::Apple), ("Berry", Fruit::Apple, Fruit::Berry)]
        {
            assert_eq!(Fruit::parse(wire).unwrap(), parsed);
            let json = serde_json::to_string(wire).unwrap();
            let decoded: Fruit = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, if cfg!(feature = "serde") { parsed } else { rust_name });
        }
    }
}

#[cfg(feature = "serde")]
mod constrained_maps {
    use super::compact_seq_codec::from_compact_seq;
    use serde::Deserialize;
    use std::{cell::Cell, collections::BTreeMap};

    thread_local! {
        static READS: Cell<usize> = const { Cell::new(0) };
    }

    #[derive(Debug, PartialEq, serde::Serialize, verin::Value)]
    struct Amount(u8);

    impl<'de> Deserialize<'de> for Amount {
        fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
            READS.set(READS.get() + 1);
            u8::deserialize(input).map(Self)
        }
    }

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq)]
    struct Invoice {
        #[verin(len_entries(0..=2))]
        first: BTreeMap<String, Amount>,
        #[verin(1..=10)]
        id: u8,
        #[verin(len_entries(0..=2))]
        last: BTreeMap<String, Amount>,
    }

    fn check_entries(entries: &str, reads: usize, reason: Option<&str>) {
        // Keep the original stream. A JSON object built in memory loses duplicate keys.
        for (field, first, last) in [("first", entries, "{}"), ("last", "{}", entries)] {
            let named = format!(r#"{{"first":{first},"id":1,"last":{last}}}"#);
            let compact = format!("[{first},1,{last}]");
            for positional in [false, true] {
                READS.set(0);
                let value = if positional {
                    from_compact_seq::<Invoice>(&compact)
                } else {
                    serde_json::from_str::<Invoice>(&named)
                };
                assert_eq!(READS.get(), reads);
                if let Some(reason) = reason {
                    let message = value.unwrap_err().to_string();
                    assert!(
                        message.starts_with(&format!("field `{field}`: {reason} at line")),
                        "{message}"
                    );
                } else {
                    assert_eq!(serde_json::to_string(&value.unwrap()).unwrap(), named);
                }
            }
        }
    }

    mod tests {
        mod deserialize {
            use super::super::{Invoice, READS, check_entries, from_compact_seq};

            #[test]
            fn checks_maps_before_decoding_excess_values() {
                check_entries(r#"{"a":1,"b":2}"#, 2, None);
                check_entries(r#"{"a":1,"a":2}"#, 1, Some("duplicate map key"));
                check_entries(r#"{"a":1,"a":true}"#, 1, Some("duplicate map key"));
                for entries in [r#"{"a":1,"b":2,"a":3}"#, r#"{"a":1,"b":2,"c":3}"#] {
                    check_entries(entries, 2, Some("map entry count exceeds ingress cap"));
                }
            }

            #[test]
            fn rejects_invalid_id_before_reading_last() {
                for positional in [false, true] {
                    READS.set(0);
                    let result = if positional {
                        from_compact_seq::<Invoice>(r#"[{},0,{"a":true}]"#)
                    } else {
                        serde_json::from_str::<Invoice>(r#"{"first":{},"id":0,"last":{"a":true}}"#)
                    };
                    assert_eq!(READS.get(), 0);
                    let error = result.unwrap_err().to_string();
                    assert!(
                        error.starts_with("field `id`: value 0 is below the allowed minimum"),
                        "{error}"
                    );
                }
            }

            #[test]
            fn reports_first_missing_field_or_position() {
                let error = serde_json::from_str::<Invoice>(r#"{"last":{}}"#).unwrap_err();
                assert!(error.to_string().starts_with("missing field `first`"));
                for (named, compact, key, count) in [
                    ("{}", "[]", "first", 0),
                    (r#"{"first":{}}"#, "[{}]", "id", 1),
                    (r#"{"first":{},"id":1}"#, "[{},1]", "last", 2),
                ] {
                    let error = serde_json::from_str::<Invoice>(named).unwrap_err().to_string();
                    assert!(error.starts_with(&format!("missing field `{key}`")));
                    let error = from_compact_seq::<Invoice>(compact).unwrap_err().to_string();
                    assert!(error.starts_with(&format!(
                        "invalid length {count}, expected struct `Invoice`"
                    )));
                }
            }
        }
    }

    mod proptests {
        mod deserialize {
            #[test]
            fn stops_at_first_repeated_or_excess_key() {
                use proptest::test_runner::{Config, TestRunner};
                TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(0..=255u8, 0..=255u8, 0..=255u8), |(key, a, b)| {
                    let pair = format!(r#""a{key}":{a},"b{key}":{b}"#);
                    super::super::check_entries(&format!("{{{pair}}}"), 2, None);
                    super::super::check_entries(
                        &format!(r#"{{"a{key}":{a},"a{key}":{b}}}"#),
                        1,
                        Some("duplicate map key"),
                    );
                    super::super::check_entries(
                        &format!(r#"{{{pair},"a{key}":false}}"#),
                        2,
                        Some("map entry count exceeds ingress cap"),
                    );
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
mod model_key_width {
    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Long {
        n: u8,
        #[verin(1..=10)]
        xéééééééééééééééééééééééééééééééé: u8,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Short {
        n: u8,
    }

    mod tests {
        mod deserialize {
            use super::super::{Long, Short};

            #[test]
            fn measures_keys_after_unescaping() {
                let value = Long::try_new(1, 2).unwrap();
                let canonical = format!(r#"{{"n":1,"x{}":2}}"#, "é".repeat(32));
                assert_eq!(serde_json::to_string(&value).unwrap(), canonical);
                for spelling in ["é", r"\u00e9"] {
                    let suffix = spelling.repeat(32);
                    let wire = |prefix: &str| format!(r#"{{"n":1,"{prefix}{suffix}":2}}"#);
                    assert_eq!(serde_json::from_str::<Long>(&wire("x")).unwrap(), value);
                    let short =
                        |p| serde_json::from_str::<Short>(&wire(p)).unwrap_err().to_string();
                    let long = |p| serde_json::from_str::<Long>(&wire(p)).unwrap_err().to_string();
                    assert!(short("").contains("unknown field"));
                    assert!(
                        short("x").starts_with(&format!("unknown field `x{}...`", "é".repeat(30)))
                    );
                    assert!(long("y").contains("unknown field"));
                    assert!(
                        long("xy").starts_with(&format!("unknown field `xy{}...`", "é".repeat(30)))
                    );
                }
            }
        }
    }
}

#[cfg(feature = "serde")]
mod closed_set_width {
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum Label {
        #[verin(wire = "🦀")]
        Crab,
        #[verin(wire = "x")]
        Short,
    }

    mod tests {
        mod deserialize {
            use super::super::Label;

            #[test]
            fn accepts_longest_label_first() {
                for (wire, value) in [
                    (r#""🦀""#, Label::Crab),
                    (r#""\ud83e\udd80""#, Label::Crab),
                    (r#""x""#, Label::Short),
                ] {
                    assert_eq!(serde_json::from_str::<Label>(wire).unwrap(), value);
                    assert_eq!(
                        serde_json::to_string(&value).unwrap(),
                        serde_json::to_string(&serde_json::from_str::<String>(wire).unwrap())
                            .unwrap()
                    );
                }
            }
        }
    }
}

#[cfg(all(feature = "serde", feature = "decimal"))]
mod exact_decimal {
    use rust_decimal::Decimal;

    #[verin::domain(
        7922816251426433759354395034..=7922816251426433759354395035.0,
        max_scale = 1,
        no_schemars,
        no_proptest
    )]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Amount(Decimal);

    #[test]
    fn quoted_tenths_can_round_into_range() {
        let below = "7922816251426433759354395033.5";
        let outside = "7922816251426433759354395033.6";
        let lower = Decimal::from_str_exact("7922816251426433759354395034").unwrap();
        let min = Amount::try_new(lower).unwrap();
        assert!(Amount::try_new(Decimal::from_str_exact(below).unwrap()).is_err());
        assert!(Decimal::from_str_exact(outside).is_err());
        assert_eq!(outside.parse::<Decimal>().unwrap(), lower);
        assert_eq!(outside.parse::<Amount>().unwrap(), min);
        assert_eq!(serde_json::from_str::<Amount>(&format!(r#""{outside}""#)).unwrap(), min);
        assert!(serde_json::from_str::<Amount>(&format!(r#""{below}""#)).is_err());
    }

    #[test]
    fn coefficient_limit_applies_at_every_fractional_scale() {
        let limit = 1_i128 << 96;
        for scale in 1..=28 {
            let render = |n: i128| {
                let mut digits = n.to_string();
                digits.insert(digits.len() - scale, '.');
                digits
            };
            let exact = Decimal::from_str_exact(&render(limit - 1)).unwrap();
            assert_eq!(exact.mantissa(), limit - 1);
            assert_eq!(exact.scale() as usize, scale);
            let outside = render(limit);
            assert!(Decimal::from_str_exact(&outside).is_err());
            let rounded = outside.parse::<Decimal>().unwrap();
            assert_eq!(rounded.mantissa(), (limit + 5) / 10);
            assert_eq!(rounded.scale() as usize, scale - 1);
        }
    }
}

mod normalized_length {
    #[verin::domain(normalize(trim, ascii_uppercase), chars(3..=8), each_char(ascii_uppercase | ascii_digit))]
    #[derive(Debug, PartialEq)]
    struct Flight(String);

    #[verin::domain(normalize(trim_ascii, ascii_lowercase), bytes(3..=8))]
    #[derive(Debug, PartialEq)]
    struct Lower(String);

    #[verin::domain(normalize(ascii_uppercase), each_char(ascii_uppercase), chars(3..=8))]
    #[derive(Debug, PartialEq)]
    struct Letter(String);

    fn check(raw: &str) {
        let upper = raw.trim().to_ascii_uppercase();
        let actual = upper.chars().count();
        let expected = if !(3..=8).contains(&actual) {
            Err(FlightError::CharLen { actual })
        } else if let Some((byte_offset, ch)) =
            upper.char_indices().find(|(_, ch)| !ch.is_ascii_alphanumeric())
        {
            Err(FlightError::InvalidChar { byte_offset, ch })
        } else {
            Ok(upper)
        };
        assert_eq!(raw.parse::<Flight>().map(Flight::into_inner), expected);
        assert_eq!(Flight::try_from(raw).map(Flight::into_inner), expected);

        let lower = raw.trim_ascii().to_ascii_lowercase();
        let actual = lower.len();
        let expected =
            if (3..=8).contains(&actual) { Ok(lower) } else { Err(LowerError::ByteLen { actual }) };
        assert_eq!(raw.parse::<Lower>().map(Lower::into_inner), expected);
        assert_eq!(Lower::try_from(raw).map(Lower::into_inner), expected);
        assert_eq!(Letter::try_from(raw), Letter::try_new(raw.to_owned()));
    }

    mod tests {
        mod from_str {
            #[test]
            fn preserves_trimmed_lengths_and_error_order() {
                for raw in [" a ", "  ab3  ", "\u{2002}abé\u{2002}", "éa", "猫a🦀", "!a"] {
                    super::super::check(raw);
                }
                let mut long = "A".repeat(65_536);
                super::super::check(&long);
                long.replace_range(65_535.., "a");
                super::super::check(&long);
            }
        }
    }

    mod proptests {
        mod from_str {
            #[test]
            fn preserves_trimmed_lengths_and_error_order() {
                use proptest::test_runner::{Config, TestRunner};

                TestRunner::new(Config {
                    cases: 128,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&"[ aZ9!é猫🦀\u{2002}]{0,16}", |raw| {
                    super::super::check(&raw);
                    Ok(())
                })
                .unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
mod nested_field_errors {
    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Window {
        #[verin(1..=100)]
        start: u8,
        #[verin(1..=100)]
        end: u8,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Schedule {
        morning: Window,
        evening: Window,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq)]
    struct Week {
        #[verin(len(1..=2))]
        days: Vec<Schedule>,
    }

    /// Compact (non-human-readable) sequence deserializer for nested-model tests.
    struct Compact(&'static [u8]);

    impl<'de> serde::Deserializer<'de> for Compact {
        type Error = serde::de::value::Error;

        fn is_human_readable(&self) -> bool {
            false
        }

        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_seq(serde::de::value::SeqDeserializer::new(self.0.iter().copied()))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map struct enum identifier ignored_any
        }
    }

    impl serde::de::IntoDeserializer<'_> for Compact {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self {
            self
        }
    }

    mod tests {
        mod deserialize {
            use serde::Deserialize as _;
            use serde::de::value::MapDeserializer;

            use super::super::{Compact, Schedule, Week, Window};

            const CASES: [(&str, &str); 3] = [
                (r#"{"start":3}"#, "missing field `end`"),
                (r#"{"start":3,"start":4}"#, "duplicate field `start`"),
                (r#"{"start":3,"stop":4}"#, "unknown field `stop`, expected `start` or `end`"),
            ];

            #[test]
            fn labels_nested_compact_model_with_too_many_values() {
                let fields = [("morning", Compact(&[1, 2])), ("evening", Compact(&[1, 2, 3]))];
                let schedule = MapDeserializer::new(fields.into_iter());

                let error = Schedule::deserialize(schedule).unwrap_err();

                assert_eq!(
                    error.to_string(),
                    "field `evening`: too many values, expected 2 for struct `Window`"
                );
            }

            #[test]
            fn names_the_fields_around_a_wrong_field() {
                for (window, error) in CASES {
                    let schedule =
                        format!(r#"{{"morning":{{"start":1,"end":2}},"evening":{window}}}"#);
                    let week = format!(r#"{{"days":[{schedule}]}}"#);

                    let root = serde_json::from_str::<Window>(window).unwrap_err();
                    let nested = serde_json::from_str::<Schedule>(&schedule).unwrap_err();
                    let deep = serde_json::from_str::<Week>(&week).unwrap_err();

                    let starts = |text: String, prefix: &str| {
                        assert!(text.starts_with(&format!("{prefix}{error} at line 1")), "{text}");
                    };
                    starts(root.to_string(), "");
                    starts(nested.to_string(), "field `evening`: ");
                    starts(deep.to_string(), "field `days`: index 0: field `evening`: ");
                }
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn valid_json_map_keys_and_manual_serde_opt_out_round_trip() {
    use core::num::NonZeroU16;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;

    #[verin::domain(chars(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct TagKey(String);

    #[verin::domain(1..=9)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct SlotKey(u8);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum ChannelKey {
        #[verin(wire = "web")]
        Web,
        #[verin(wire = "api")]
        Api,
    }

    #[derive(
        Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, verin::Value,
    )]
    #[serde(transparent)]
    struct CustomStrKey(String);

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CharMap(BTreeMap<char, u8>);

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoolMap(BTreeMap<bool, u8>);

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonZeroMap(BTreeMap<NonZeroU16, u8>);

    #[verin::domain(len_entries(0..=3), manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct OptionalKeyPairs(BTreeMap<Option<u8>, u8>);

    impl Serialize for OptionalKeyPairs {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let pairs: Vec<(Option<u8>, u8)> =
                self.as_inner().iter().map(|(&k, &v)| (k, v)).collect();
            pairs.serialize(serializer)
        }
    }

    impl<'de> Deserialize<'de> for OptionalKeyPairs {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let pairs = Vec::<(Option<u8>, u8)>::deserialize(deserializer)?;
            let map: BTreeMap<Option<u8>, u8> = pairs.into_iter().collect();
            Self::try_new(map).map_err(serde::de::Error::custom)
        }
    }

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct KeyCatalog {
        by_char: CharMap,
        by_bool: BoolMap,
        by_nz: NonZeroMap,
        #[verin(len_entries(0..=3))]
        by_int: BTreeMap<i32, u8>,
        #[verin(len_entries(0..=3))]
        by_str: BTreeMap<String, u8>,
        #[verin(len_entries(0..=3))]
        by_tag: BTreeMap<TagKey, u8>,
        #[verin(len_entries(0..=3))]
        by_slot: BTreeMap<SlotKey, u8>,
        #[verin(len_entries(0..=2))]
        by_channel: BTreeMap<ChannelKey, u8>,
        #[verin(len_entries(0..=2))]
        by_custom: BTreeMap<CustomStrKey, u8>,
        manual_pairs: OptionalKeyPairs,
    }

    let catalog = KeyCatalog::try_new(
        CharMap::try_new(BTreeMap::from([('a', 1), ('z', 2)])).unwrap(),
        BoolMap::try_new(BTreeMap::from([(false, 0), (true, 1)])).unwrap(),
        NonZeroMap::try_new(BTreeMap::from([(NonZeroU16::new(7).unwrap(), 3)])).unwrap(),
        BTreeMap::from([(-5, 1), (42, 2)]),
        BTreeMap::from([(String::from("k"), 9)]),
        BTreeMap::from([(TagKey::try_new(String::from("ok")).unwrap(), 4)]),
        BTreeMap::from([(SlotKey::const_new::<3>(), 5)]),
        BTreeMap::from([(ChannelKey::Web, 6), (ChannelKey::Api, 7)]),
        BTreeMap::from([(CustomStrKey(String::from("id")), 8)]),
        OptionalKeyPairs::try_new(BTreeMap::from([(None, 10), (Some(2), 20)])).unwrap(),
    )
    .unwrap();

    let encoded = serde_json::to_string(&catalog).unwrap();
    let decoded: KeyCatalog = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, catalog);
}

#[cfg(feature = "serde")]
#[test]
fn valid_boundary_domain_map_keys_round_trip() {
    use std::collections::BTreeMap;

    #[cfg(feature = "chrono-serde")]
    {
        #[verin::domain(2025-01-01..=2025-12-31)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct DayKey(chrono::NaiveDate);

        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DayMap(BTreeMap<DayKey, u8>);

        let day = DayKey::try_new(chrono::NaiveDate::from_ymd_opt(2025, 6, 15).unwrap()).unwrap();
        let dm = DayMap::try_new(BTreeMap::from([(day, 1)])).unwrap();
        let json = serde_json::to_string(&dm).unwrap();
        assert_eq!(serde_json::from_str::<DayMap>(&json).unwrap(), dm);
    }

    #[cfg(feature = "url-serde")]
    {
        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct HookKey(url::Url);

        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct HookMap(BTreeMap<HookKey, u8>);

        let hook: HookKey = "https://example.com/v1".parse().unwrap();
        let hm = HookMap::try_new(BTreeMap::from([(hook, 2)])).unwrap();
        let json = serde_json::to_string(&hm).unwrap();
        assert_eq!(serde_json::from_str::<HookMap>(&json).unwrap(), hm);
    }

    #[cfg(feature = "uuid-serde")]
    {
        #[verin::domain(uuid_v4)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct UuidKey(uuid::Uuid);

        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UuidMap(BTreeMap<UuidKey, u8>);

        let id: UuidKey = "550e8400-e29b-41d4-a716-446655440000".parse().unwrap();
        let um = UuidMap::try_new(BTreeMap::from([(id, 3)])).unwrap();
        let json = serde_json::to_string(&um).unwrap();
        assert_eq!(serde_json::from_str::<UuidMap>(&json).unwrap(), um);
    }

    #[cfg(feature = "decimal-serde")]
    {
        #[verin::domain(0.00..=100.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct PriceKey(rust_decimal::Decimal);

        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PriceMap(BTreeMap<PriceKey, u8>);

        let price: PriceKey = "12.50".parse().unwrap();
        let pm = PriceMap::try_new(BTreeMap::from([(price, 4)])).unwrap();
        let json = serde_json::to_string(&pm).unwrap();
        assert_eq!(serde_json::from_str::<PriceMap>(&json).unwrap(), pm);
    }

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Ratio(f64);

    impl Eq for Ratio {}

    impl PartialOrd for Ratio {
        fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    impl Ord for Ratio {
        fn cmp(&self, other: &Self) -> core::cmp::Ordering {
            self.as_inner().total_cmp(other.as_inner())
        }
    }

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RatioMap(BTreeMap<Ratio, u8>);

    let rm = RatioMap::try_new(BTreeMap::from([
        (Ratio::try_new(0.25).unwrap(), 1),
        (Ratio::try_new(1.0).unwrap(), 2),
    ]))
    .unwrap();
    let rm_json = serde_json::to_string(&rm).unwrap();
    assert_eq!(rm_json, r#"{"0.25":1,"1.0":2}"#);
    assert_eq!(serde_json::from_str::<RatioMap>(&rm_json).unwrap(), rm);
}

#[cfg(feature = "serde")]
#[test]
fn swapped_btreemap_alias_with_valid_json_key_round_trips() {
    type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Entries<K>(BTreeMap<Option<u8>, K>);

    let entries = Entries::<String>::try_new(BTreeMap::from([
        (String::from("a"), Some(1)),
        (String::from("b"), None),
    ]))
    .unwrap();
    let json = serde_json::to_string(&entries).unwrap();
    assert_eq!(json, r#"{"a":1,"b":null}"#);
    assert_eq!(serde_json::from_str::<Entries<String>>(&json).unwrap(), entries);
}
