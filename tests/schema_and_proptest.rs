//! S8 tests: canonical `Schema` algebra, 3-way `jsonschema` differential oracle,
//! and constructive `proptest` / `verin::testing` boundary matrices.
//! Note that `jsonschema` validates `serde_json::Value`: beyond the `i64`/`u64`
//! range, distinct integer tokens can round to the same float before
//! `uniqueItems` runs. Verify typed round trips before attributing a
//! disagreement to the exported schema.

#![cfg(all(feature = "schemars", feature = "proptest"))]

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use verin::testing::{
    assert_boundaries, closed_set_strategy, int_domain_strategy, prop_total, str_domain_strategy,
};
use verin::{
    And, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase, AtLeast,
    AtMost, CharLiteral, CharOr, CharSet, Distinct, DistinctBy, DistinctChecker, DomainType,
    DuplicateError, DurationAtLeast, DurationAtMost, DurationInRange, EachChar, Finite,
    FloatInRange, IndexBelow, LenBytes, LenChars, LenEntries, LenItems, NonEmpty,
    NormalRelativePath, Predicate, PredicateSchema, PrintableLineChar, Refined, Schema, StrRule,
    Value, Within, check_distinct_by, schema_to_schemars,
};

#[verin::domain(1024..=49_151)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UserPort(u16);

#[verin::domain(1..=1_023)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PrivPort(u16);

#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(3..=8),
    each_char(ascii_uppercase | ascii_digit),
    borrowed = FlightCodeRef,
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FlightCode(String);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tier {
    #[verin(wire = "free")]
    Free,
    #[verin(wire = "pro")]
    Pro,
}

struct SelfKey;
impl DistinctChecker<u8> for SelfKey {
    fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
        check_distinct_by(items, |x| x)
    }
}

#[test]
fn three_way_differential_oracle_runtime_schema_jsonschema() {
    let port_schema = UserPort::schema();
    let port_json = serde_json::to_value(schemars::schema_for!(UserPort)).unwrap();
    let port_validator = jsonschema::validator_for(&port_json).unwrap();
    for x in [0_u16, 1, 1023, 1024, 8080, 49_151, 49_152, u16::MAX] {
        let rt = UserPort::try_new(x).is_ok();
        let sc = port_schema.denotes_i128(i128::from(x));
        let js = port_validator.is_valid(&json!(x));
        assert_eq!(rt, sc, "runtime vs schema mismatch for {x}");
        assert_eq!(rt, js, "runtime vs jsonschema mismatch for {x}");
    }

    // Exact 64-bit integer precision above IEEE-754 2^53 boundary (9_007_199_254_740_993).
    #[verin::domain(9_007_199_254_740_993..=9_007_199_254_740_993)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ExactAboveTwoTo53(i64);
    let exact_schema = ExactAboveTwoTo53::schema();
    let exact_json = serde_json::to_value(schemars::schema_for!(ExactAboveTwoTo53)).unwrap();
    let exact_validator = jsonschema::validator_for(&exact_json).unwrap();
    for x in [9_007_199_254_740_992_i64, 9_007_199_254_740_993, 9_007_199_254_740_994] {
        let rt = ExactAboveTwoTo53::try_new(x).is_ok();
        let sc = exact_schema.denotes_i128(i128::from(x));
        let js = exact_validator.is_valid(&json!(x));
        assert_eq!(rt, sc, "2^53+1 runtime vs schema mismatch for {x}");
        assert_eq!(rt, js, "2^53+1 runtime vs jsonschema mismatch for {x}");
    }

    let code_schema = FlightCode::schema();
    let code_ser_gen = schemars::generate::SchemaSettings::default()
        .with(|s| s.contract = schemars::generate::Contract::Serialize)
        .into_generator();
    let code_ser_json =
        serde_json::to_value(code_ser_gen.into_root_schema_for::<FlightCode>()).unwrap();
    let code_ser_validator = jsonschema::validator_for(&code_ser_json).unwrap();
    for s in ["", "AB", "ABC", "BA2490", "12345678", "123456789", "ab12", "AB-12", "AB 12"] {
        let rt = FlightCodeRef::try_new(s).is_ok();
        let sc = code_schema.denotes_str(s);
        let js = code_ser_validator.is_valid(&json!(s));
        assert_eq!(rt, sc, "runtime vs schema mismatch for {s:?}");
        assert_eq!(rt, js, "runtime vs Serialize jsonschema mismatch for {s:?}");
    }
    let code_de_json = serde_json::to_value(schemars::schema_for!(FlightCode)).unwrap();
    let code_de_validator = jsonschema::validator_for(&code_de_json).unwrap();
    for raw in ["ABC", "ab12", "  ab12  ", "\u{0085}abc\u{3000}"] {
        assert!(FlightCode::try_new(raw.to_owned()).is_ok(), "try_new failed: {raw:?}");
        #[cfg(feature = "serde")]
        assert!(serde_json::from_value::<FlightCode>(json!(raw)).is_ok(), "serde failed: {raw:?}");
        assert!(code_de_validator.is_valid(&json!(raw)), "Deserialize schema rejected: {raw:?}");
    }
    for bad in ["", "AB", "AB-12", "AB 12", &" ".repeat(73)] {
        assert!(!code_de_validator.is_valid(&json!(bad)), "Deserialize schema accepted: {bad:?}");
    }

    let tier_schema = Schema::of_closed_set::<Tier>();
    let tier_json = serde_json::to_value(schemars::schema_for!(Tier)).unwrap();
    let tier_validator = jsonschema::validator_for(&tier_json).unwrap();
    for s in ["free", "pro", "enterprise", ""] {
        let rt = Tier::parse(s).is_ok();
        let sc = tier_schema.denotes_str(s);
        let js = tier_validator.is_valid(&json!(s));
        assert_eq!(rt, sc, "runtime vs schema mismatch for {s:?}");
        assert_eq!(rt, js, "runtime vs jsonschema mismatch for {s:?}");
    }
    assert_eq!(*Tier::Free.refined_index().as_inner(), 0);
    assert_eq!(*Tier::Pro.refined_index().as_inner(), 1);
}

#[test]
fn three_way_differential_oracle_floats_slugs_and_collections() {
    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitProb(f64);
    let prob_schema = UnitProb::schema();
    let prob_json = serde_json::to_value(schemars::schema_for!(UnitProb)).unwrap();
    let prob_validator = jsonschema::validator_for(&prob_json).unwrap();
    for x in [-0.01_f64, 0.0, 0.25, 1.0, 1.01] {
        let rt = UnitProb::try_new(x).is_ok();
        let sc = prob_schema.denotes_f64(x);
        let js = prob_validator.is_valid(&json!(x));
        assert_eq!(rt, sc, "float runtime vs schema mismatch for {x}");
        assert_eq!(rt, js, "float runtime vs jsonschema mismatch for {x}");
    }

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF64(f64);
    let fin_schema = FiniteF64::schema();
    let fin_json = serde_json::to_value(schemars::schema_for!(FiniteF64)).unwrap();
    let fin_validator = jsonschema::validator_for(&fin_json).unwrap();
    for x in [-1.0e100_f64, 0.0, 42.5, 1.0e100] {
        let rt = FiniteF64::try_new(x).is_ok();
        let sc = fin_schema.denotes_f64(x);
        let js = fin_validator.is_valid(&json!(x));
        assert_eq!(rt, sc, "finite float runtime vs schema mismatch for {x}");
        assert_eq!(rt, js, "finite float runtime vs jsonschema mismatch for {x}");
    }
    assert!(FiniteF64::try_new(-0.0).is_err() && !fin_schema.denotes_f64(-0.0));

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF32(f32);
    let fin32_schema = FiniteF32::schema();
    let fin32_json = serde_json::to_value(schemars::schema_for!(FiniteF32)).unwrap();
    let fin32_validator = jsonschema::validator_for(&fin32_json).unwrap();
    for x in [f64::from(f32::MIN), -1.5, 0.0, f64::from(f32::MAX)] {
        assert!(fin32_schema.denotes_f64(x));
        assert!(fin32_validator.is_valid(&json!(x)));
    }
    for oob in [-1.0e39_f64, 1.0e39_f64] {
        assert!(!fin32_schema.denotes_f64(oob));
        assert!(!fin32_validator.is_valid(&json!(oob)));
    }
    assert!(FiniteF64::try_new(f64::NAN).is_err() && !fin_schema.denotes_f64(f64::NAN));
    assert!(FiniteF64::try_new(f64::INFINITY).is_err() && !fin_schema.denotes_f64(f64::INFINITY));

    #[verin::domain(bytes(1..=8), each_char(ascii_lowercase | '-'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Slug(String);
    let slug_schema = Slug::schema();
    let slug_json = serde_json::to_value(schemars::schema_for!(Slug)).unwrap();
    let slug_validator = jsonschema::validator_for(&slug_json).unwrap();
    for s in ["", "a", "a-b", "hello-1", "HELLO", "toolong-slug"] {
        let rt = Slug::try_new(s.to_owned()).is_ok();
        let sc = slug_schema.denotes_str(s);
        let js = slug_validator.is_valid(&json!(s));
        assert_eq!(rt, sc, "slug runtime vs schema mismatch for {s:?}");
        assert_eq!(rt, js, "slug runtime vs jsonschema mismatch for {s:?}");
    }

    #[verin::domain(len(1..=3), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueBoundedIds(Vec<u16>);
    let uniq_json = serde_json::to_value(schemars::schema_for!(UniqueBoundedIds)).unwrap();
    let uniq_validator = jsonschema::validator_for(&uniq_json).unwrap();
    for items in [vec![], vec![1_u16], vec![1, 1], vec![1, 2, 3], vec![1, 2, 3, 4]] {
        let rt = UniqueBoundedIds::try_new(items.clone()).is_ok();
        let js = uniq_validator.is_valid(&json!(items));
        assert_eq!(rt, js, "unique vec runtime vs jsonschema mismatch for {items:?}");
    }
    assert!(!uniq_validator.is_valid(&json!(["not-a-u16"])));
    assert!(!uniq_validator.is_valid(&json!([-1])));

    #[verin::domain(len(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedIds(Vec<u16>);
    let ids_json = serde_json::to_value(schemars::schema_for!(BoundedIds)).unwrap();
    let ids_validator = jsonschema::validator_for(&ids_json).unwrap();
    for items in [vec![], vec![1_u16], vec![1, 2, 3], vec![1, 2, 3, 4]] {
        let rt = BoundedIds::try_new(items.clone()).is_ok();
        let js = ids_validator.is_valid(&json!(items));
        assert_eq!(rt, js, "vec runtime vs jsonschema mismatch for {items:?}");
    }
    assert!(!ids_validator.is_valid(&json!(["not-a-u16"])));

    #[verin::domain(len_entries(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedHeaders(BTreeMap<String, String>);
    let hdr_json = serde_json::to_value(schemars::schema_for!(BoundedHeaders)).unwrap();
    let hdr_validator = jsonschema::validator_for(&hdr_json).unwrap();
    for entries in [
        vec![],
        vec![("a", "1")],
        vec![("a", "1"), ("b", "2")],
        vec![("a", "1"), ("b", "2"), ("c", "3")],
    ] {
        let map: BTreeMap<String, String> =
            entries.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let rt = BoundedHeaders::try_new(map.clone()).is_ok();
        let js = hdr_validator.is_valid(&json!(map));
        assert_eq!(rt, js, "map runtime vs jsonschema mismatch for {entries:?}");
    }
    assert!(!hdr_validator.is_valid(&json!({"a": 123})));
}

#[cfg(feature = "serde")]
mod wide_keys {
    use schemars::JsonSchema;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, num::NonZeroI128};

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug)]
    struct Dict<K: Ord>(BTreeMap<K, u8>);

    macro_rules! key {
        ($name:ident, $($bounds:tt)+) => {
            #[verin::domain($($bounds)+)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
            struct $name(NonZeroI128);
        };
    }

    key!(Positive, 18446744073709551616..=18446744073709551871);
    key!(Negative, -9223372036854776064..=-9223372036854775809);
    key!(Spanning, -9223372036854775809..=18446744073709551616);
    key!(Adjacent, 18446744073709551615..=18446744073709551615);

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Signed {
        #[verin(len_entries(1..=2))]
        positive: BTreeMap<Positive, u8>,
        #[verin(len_entries(1..=2))]
        negative: BTreeMap<Negative, u8>,
    }

    fn check<K: Ord + JsonSchema + verin::Value>(valid: i128, wrong_sign: i128)
    where
        Dict<K>: JsonSchema + serde::de::DeserializeOwned,
    {
        let scalar = Value::from(schemars::schema_for!(K));
        assert!(!jsonschema::validator_for(&scalar).unwrap().is_valid(&json!(0)));
        let map = Value::from(schemars::schema_for!(Dict<K>));
        let validator = jsonschema::validator_for(&map).unwrap();
        for n in [valid, wrong_sign, 0] {
            let wire = json!({(n.to_string()): 1});
            let typed = serde_json::from_str::<Dict<K>>(&wire.to_string()).is_ok();
            assert_eq!(typed, n == valid);
            assert_eq!(validator.is_valid(&wire), typed);
        }
    }

    fn referenced_bounds(positive: &str, negative: &str) {
        let unknown = schemars::json_schema!({"type": "integer", "minimum": "unknown"});
        let map = verin::__private::model_map_schemars(
            0,
            2,
            &unknown,
            &serde_json::Map::new(),
            schemars::Schema::from(true),
        );
        let validator = jsonschema::validator_for(map.as_value()).unwrap();
        for name in [positive, negative, "0"] {
            assert!(validator.is_valid(&json!({(name): 1})));
        }

        for (bound, wide, valid, too_small_same_sign, opposite) in [
            ("minimum", 1.844_674_407_370_955e19, positive, "1", "-1"),
            ("maximum", -9.223_372_036_854_774e18, negative, "-1", "1"),
        ] {
            for (target, sibling) in [
                (json!({"type": "integer"}), json!(wide)),
                (json!({"type": "integer", (bound): wide}), json!(0)),
            ] {
                let key = schemars::Schema::try_from(json!({
                    "$ref": "#/$defs/K", (bound): sibling
                }))
                .unwrap();
                let defs = serde_json::Map::from_iter([("K".to_owned(), target)]);
                let map = verin::__private::model_map_schemars(
                    0,
                    2,
                    &key,
                    &defs,
                    schemars::Schema::from(true),
                );
                let validator = jsonschema::validator_for(map.as_value()).unwrap();
                for name in [valid, too_small_same_sign, "0", opposite] {
                    assert_eq!(validator.is_valid(&json!({(name): 1})), name == valid, "{map:?}");
                }
            }
        }
    }

    fn signs(offset: u8) {
        let p = (i128::from(u64::MAX) + 1 + i128::from(offset)).to_string();
        let n = (i128::from(i64::MIN) - 1 - i128::from(offset)).to_string();
        let schema = Value::from(schemars::schema_for!(Signed));
        let validator = jsonschema::validator_for(&schema).unwrap();
        for (positive, negative) in [(&p[..], &n[..]), ("0", &n), (&p, "0")] {
            let wire = json!({"positive": {(positive): 1}, "negative": {(negative): 1}});
            let typed = serde_json::from_str::<Signed>(&wire.to_string()).is_ok();
            assert_eq!(typed, positive != "0" && negative != "0");
            assert_eq!(validator.is_valid(&wire), typed);
        }
        check::<Positive>(i128::from(u64::MAX) + 1 + i128::from(offset), -1);
        check::<Negative>(i128::from(i64::MIN) - 1 - i128::from(offset), 1);
        for valid in [-1, 1, i128::from(i64::MIN) - 1, i128::from(u64::MAX) + 1] {
            check::<Spanning>(valid, 0);
        }
        referenced_bounds(&p, &n);
        check::<Adjacent>(i128::from(u64::MAX), -1);
    }

    mod tests {
        mod model_map_schemars_for {
            use super::super::*;

            #[test]
            fn fixed_cases() {
                signs(0);
                signs(255);
            }
        }
    }

    mod proptests {
        mod model_map_schemars_for {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0u8..=255), |case| {
                        signs(case);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
fn signed_key_membership_matches_the_integer_interval() {
    use proptest::prelude::{Just, any, prop_oneof};

    // Anchor one endpoint at zero half the time to exercise the sign boundary.
    let endpoint = prop_oneof![Just(0_i8), any::<i8>()];
    prop_total((endpoint, any::<i8>(), any::<i8>()), |(a, b, probe)| {
        let min = i128::from(a.min(b));
        let max = i128::from(a.max(b));
        let keys = schema_to_schemars(&Schema::IntInterval { min, max });
        let map = verin::__private::model_map_schemars(
            1,
            1,
            &keys,
            &serde_json::Map::new(),
            schemars::Schema::from(true),
        );
        let validator = jsonschema::validator_for(&serde_json::Value::from(map)).unwrap();
        for key in [min - 1, min, i128::from(probe), max, max + 1] {
            let ok = validator.is_valid(&json!({ (key.to_string()): 1 }));
            assert_eq!(ok, (min..=max).contains(&key), "{min}..={max} key {key}");
        }
    });
}

#[test]
#[allow(clippy::too_many_lines)]
fn schema_algebra_charset_and_schemars_full_matrix() {
    assert_eq!(UserPort::schema().intersect(&PrivPort::schema()), Schema::Empty);
    assert!(CharSet::ANY.union(CharSet::ASCII_DIGIT).contains('é'));
    assert_eq!(
        CharSet::literal('~').union(CharSet::literal('\x7f')).to_regex_pattern(),
        Some("^[~\x7f]*$".into())
    );
    let s_min_chars = Schema::Str {
        min_chars: 5,
        max_chars: None,
        min_bytes: 0,
        max_bytes: None,
        charset: CharSet::ANY,
        opaque: false,
    };
    let s_max_chars = Schema::Str {
        min_chars: 0,
        max_chars: Some(3),
        min_bytes: 0,
        max_bytes: None,
        charset: CharSet::ANY,
        opaque: false,
    };
    assert_eq!(s_min_chars.intersect(&s_max_chars), Schema::Empty);
    let s_min_bytes = Schema::Str {
        min_chars: 0,
        max_chars: None,
        min_bytes: 9,
        max_bytes: None,
        charset: CharSet::ANY,
        opaque: false,
    };
    let s_max_bytes = Schema::Str {
        min_chars: 0,
        max_chars: None,
        min_bytes: 0,
        max_bytes: Some(3),
        charset: CharSet::ANY,
        opaque: false,
    };
    assert_eq!(s_min_bytes.intersect(&s_max_bytes), Schema::Empty);
    let s_max_two_chars = Schema::Str {
        min_chars: 0,
        max_chars: Some(2),
        min_bytes: 0,
        max_bytes: None,
        charset: CharSet::ANY,
        opaque: false,
    };
    assert_eq!(s_min_bytes.intersect(&s_max_two_chars), Schema::Empty);
    assert!(!Schema::FloatInterval { min: 0.0, max: 1.0 }.denotes_f64(-0.5));
    assert_eq!(
        Schema::IntInterval { min: 1, max: 10 }.intersect(&Schema::IntInterval { min: 5, max: 20 }),
        Schema::IntInterval { min: 5, max: 10 }
    );
    assert_eq!(Schema::Empty.intersect(&Schema::Opaque), Schema::Empty);
    assert_eq!(Schema::Opaque.intersect(&Schema::Empty), Schema::Empty);
    assert_eq!(
        Schema::Opaque.intersect(&Schema::IntInterval { min: 0, max: 5 }),
        Schema::IntInterval { min: 0, max: 5 }
    );
    assert_eq!(
        Schema::IntInterval { min: 0, max: 5 }.intersect(&Schema::Opaque),
        Schema::IntInterval { min: 0, max: 5 }
    );
    assert_eq!(
        Schema::FloatInterval { min: 0.0, max: 1.0 }
            .intersect(&Schema::FloatInterval { min: 0.5, max: 2.0 }),
        Schema::FloatInterval { min: 0.5, max: 1.0 }
    );
    assert_eq!(
        Schema::FloatInterval { min: 0.0, max: 0.4 }
            .intersect(&Schema::FloatInterval { min: 0.5, max: 1.0 }),
        Schema::Empty
    );
    assert!(Schema::FloatInterval { min: 0.0, max: 1.0 }.denotes_f64(0.5));
    assert!(!Schema::FloatInterval { min: 0.0, max: 1.0 }.denotes_f64(f64::NAN));
    assert!(!Schema::FloatInterval { min: 0.0, max: 1.0 }.denotes_f64(2.0));
    assert!(!Schema::Opaque.denotes_str("x"));

    let cs1 = Schema::ClosedSet { variants: vec!["a", "b"], opaque: false };
    let cs2 = Schema::ClosedSet { variants: vec!["b", "c"], opaque: false };
    let cs3 = Schema::ClosedSet { variants: vec!["d"], opaque: false };
    assert_eq!(cs1.intersect(&cs2), Schema::ClosedSet { variants: vec!["b"], opaque: false });
    assert_eq!(cs1.intersect(&cs3), Schema::Empty);

    let seq1 = Schema::Seq { min_items: 1, max_items: Some(5), unique_items: false };
    let seq2 = Schema::Seq { min_items: 3, max_items: None, unique_items: true };
    let seq3 = Schema::Seq { min_items: 6, max_items: Some(10), unique_items: false };
    assert_eq!(
        seq1.intersect(&seq2),
        Schema::Seq { min_items: 3, max_items: Some(5), unique_items: true }
    );
    assert_eq!(seq1.intersect(&seq3), Schema::Empty);

    let map1 = Schema::Map { min_entries: 1, max_entries: Some(5) };
    let map2 = Schema::Map { min_entries: 2, max_entries: Some(4) };
    let map3 = Schema::Map { min_entries: 6, max_entries: None };
    assert_eq!(map1.intersect(&map2), Schema::Map { min_entries: 2, max_entries: Some(4) });
    assert_eq!(map1.intersect(&map3), Schema::Empty);

    assert_eq!(seq1.intersect(&map1), Schema::Empty);

    let str_c = <StrRule<LenChars<5, 10>> as PredicateSchema<String>>::schema();
    let str_b = <StrRule<LenBytes<1, 3>> as PredicateSchema<String>>::schema();
    assert_eq!(str_c.intersect(&str_b), Schema::Empty);
    let str_u = <StrRule<EachChar<AsciiUppercase>> as PredicateSchema<String>>::schema();
    let str_d = <StrRule<EachChar<AsciiDigit>> as PredicateSchema<String>>::schema();
    let str_ne = <StrRule<NonEmpty> as PredicateSchema<String>>::schema();
    assert_eq!(str_u.intersect(&str_d).intersect(&str_ne), Schema::Empty);
    assert!(!str_b.denotes_str(""));
    assert!(!str_b.denotes_str("1234"));
    assert!(!str_c.denotes_str("ab"));
    assert!(!str_c.denotes_str("12345678901"));

    assert_eq!(CharSet::EMPTY.to_regex_pattern(), None);
    assert_eq!(CharSet::ANY.to_regex_pattern(), None);
    assert!(CharSet::literal('é').allow_non_ascii);
    assert!(CharSet::literal('é').contains('é'));
    assert!(!CharSet::ASCII_DIGIT.contains('é'));
    let two_run = CharSet::literal('a').union(CharSet::literal('b'));
    assert_eq!(two_run.to_regex_pattern().as_deref(), Some("^[ab]*$"));
    let escaped = CharSet::literal('-').union(CharSet::literal('['));
    assert_eq!(escaped.to_regex_pattern().as_deref(), Some("^[\\-\\[]*$"));

    for (schema, expected_type) in [
        (<Within<1, 5> as PredicateSchema<u8>>::schema(), Some("integer")),
        (<AtLeast<1> as PredicateSchema<u8>>::schema(), Some("integer")),
        (<AtMost<5> as PredicateSchema<u8>>::schema(), Some("integer")),
        (<IndexBelow<4> as PredicateSchema<usize>>::schema(), Some("integer")),
        (<Finite as PredicateSchema<f64>>::schema(), Some("number")),
        (<FloatInRange<0, 1, 1, 1> as PredicateSchema<f64>>::schema(), Some("number")),
        (<DurationInRange<1, 2> as PredicateSchema<Duration>>::schema(), None),
        (<DurationAtLeast<1> as PredicateSchema<Duration>>::schema(), None),
        (<DurationAtMost<2> as PredicateSchema<Duration>>::schema(), None),
        (
            <StrRule<And<LenChars<1, 4>, EachChar<CharOr<AsciiLowercase, AsciiAlphabetic>>>> as PredicateSchema<String>>::schema(),
            Some("string"),
        ),
        (
            <StrRule<And<LenBytes<1, 4>, EachChar<CharOr<AsciiAlphanumeric, CharLiteral<'-'>>>>> as PredicateSchema<String>>::schema(),
            Some("string"),
        ),
        (
            <StrRule<And<NormalRelativePath, EachChar<PrintableLineChar>>> as PredicateSchema<String>>::schema(),
            Some("string"),
        ),
        (<LenItems<1, 3> as PredicateSchema<Vec<u8>>>::schema(), Some("array")),
        (<Distinct as PredicateSchema<Vec<u8>>>::schema(), None),
        (<DistinctBy<SelfKey> as PredicateSchema<Vec<u8>>>::schema(), None),
        (<LenEntries<0, 4> as PredicateSchema<BTreeMap<u8, u8>>>::schema(), Some("object")),
        (<And<LenItems<1, 3>, Distinct> as PredicateSchema<Vec<u8>>>::schema(), Some("array")),
        (Schema::of_closed_set::<Tier>(), Some("string")),
    ] {
        let rendered = serde_json::to_value(schema_to_schemars(&schema)).unwrap();
        if let Some(ty) = expected_type {
            assert_eq!(rendered["type"].as_str(), Some(ty), "schema type mismatch for {schema:?}");
        }
    }

    assert_eq!(schema_to_schemars(&Schema::Empty), schemars::Schema::from(false));
    assert_eq!(schema_to_schemars(&Schema::Opaque), schemars::Schema::from(true));

    // Exact boundary and mutation-killing tests for CharSet and Schema::intersect/denotes.
    let non_ascii_boundary = CharSet::literal('\u{80}');
    assert!(non_ascii_boundary.allow_non_ascii);
    assert_eq!(non_ascii_boundary.ascii_mask, 0);
    assert!(CharSet::ANY.contains('\u{80}'));
    assert!(!CharSet::ASCII_DIGIT.contains('\u{80}'));
    assert!(CharSet::ASCII_HEX_LOWER.union(CharSet::ASCII_HEX_UPPER).contains('0'));
    assert!(CharSet::ASCII_HEX_LOWER.union(CharSet::ASCII_HEX_UPPER).contains('9'));
    assert_eq!(CharSet::literal('a').ascii_chars(), vec!['a']);

    assert_eq!(
        Schema::IntInterval { min: 0, max: 5 }.intersect(&Schema::IntInterval { min: 5, max: 10 }),
        Schema::IntInterval { min: 5, max: 5 }
    );
    assert_eq!(
        Schema::FloatInterval { min: 0.0, max: 5.0 }
            .intersect(&Schema::FloatInterval { min: 5.0, max: 10.0 }),
        Schema::FloatInterval { min: 5.0, max: 5.0 }
    );
    let exact_str = |min_chars, max_chars, min_bytes, max_bytes, charset| Schema::Str {
        min_chars,
        max_chars,
        min_bytes,
        max_bytes,
        charset,
        opaque: false,
    };
    assert_ne!(
        exact_str(3, Some(3), 3, Some(3), CharSet::ANY).intersect(&exact_str(
            3,
            Some(3),
            3,
            Some(3),
            CharSet::ANY
        )),
        Schema::Empty
    );
    // Empty alphabet still admits "" when min_chars == 0 && min_bytes == 0,
    // and becomes Empty when either min_chars > 0 or min_bytes > 0.
    assert_ne!(
        exact_str(0, Some(2), 0, Some(2), CharSet::ASCII_DIGIT).intersect(&exact_str(
            0,
            Some(2),
            0,
            Some(2),
            CharSet::ASCII_UPPERCASE
        )),
        Schema::Empty
    );
    assert_eq!(
        exact_str(1, Some(2), 0, None, CharSet::ASCII_DIGIT).intersect(&exact_str(
            0,
            Some(2),
            0,
            None,
            CharSet::ASCII_UPPERCASE
        )),
        Schema::Empty
    );
    assert_eq!(
        exact_str(0, Some(2), 1, None, CharSet::ASCII_DIGIT).intersect(&exact_str(
            0,
            Some(2),
            0,
            None,
            CharSet::ASCII_UPPERCASE
        )),
        Schema::Empty
    );
    // UTF-8 byte/char exact boundary: 2 chars can take up to 8 bytes, not 9.
    assert_ne!(
        exact_str(0, Some(2), 8, None, CharSet::ANY).intersect(&exact_str(
            0,
            Some(2),
            8,
            None,
            CharSet::ANY
        )),
        Schema::Empty
    );
    assert_eq!(
        exact_str(0, Some(2), 9, None, CharSet::ANY).intersect(&exact_str(
            0,
            Some(2),
            9,
            None,
            CharSet::ANY
        )),
        Schema::Empty
    );
    assert_ne!(
        exact_str(3, None, 0, Some(3), CharSet::ANY).intersect(&exact_str(
            3,
            None,
            0,
            Some(3),
            CharSet::ANY
        )),
        Schema::Empty
    );
    assert_eq!(
        exact_str(4, None, 0, Some(3), CharSet::ANY).intersect(&exact_str(
            4,
            None,
            0,
            Some(3),
            CharSet::ANY
        )),
        Schema::Empty
    );
    assert_eq!(
        Schema::Seq { min_items: 3, max_items: Some(3), unique_items: false }
            .intersect(&Schema::Seq { min_items: 3, max_items: Some(3), unique_items: false }),
        Schema::Seq { min_items: 3, max_items: Some(3), unique_items: false }
    );
    assert_eq!(
        Schema::Map { min_entries: 3, max_entries: Some(3) }
            .intersect(&Schema::Map { min_entries: 3, max_entries: Some(3) }),
        Schema::Map { min_entries: 3, max_entries: Some(3) }
    );
    let exact_i = Schema::IntInterval { min: 5, max: 5 };
    assert!(exact_i.denotes_i128(5));
    assert!(!exact_i.denotes_i128(4));
    assert!(!exact_i.denotes_i128(6));
    let exact_f = Schema::FloatInterval { min: 0.25, max: 0.75 };
    assert!(exact_f.denotes_f64(0.25));
    assert!(exact_f.denotes_f64(0.75));
    assert!(!exact_f.denotes_f64(0.24));
    assert!(!exact_f.denotes_f64(0.76));
    assert!(!exact_f.denotes_f64(f64::NAN));
    assert_eq!(
        <IndexBelow<4> as PredicateSchema<usize>>::schema(),
        Schema::IntInterval { min: 0, max: 3 }
    );
    assert_eq!(
        <FloatInRange<1, 4, 3, 4> as PredicateSchema<f64>>::schema(),
        Schema::FloatInterval { min: 0.25, max: 0.75 }
    );
    let exact_s = exact_str(2, Some(2), 2, Some(2), CharSet::ASCII_DIGIT);
    assert!(exact_s.denotes_str("12"));
    assert!(!exact_s.denotes_str("1"));
    assert!(!exact_s.denotes_str("123"));
    for extra in [
        str_c,
        str_b,
        str_ne,
        <StrRule<NormalRelativePath> as PredicateSchema<String>>::schema(),
        <StrRule<And<LenChars<1, 5>, And<LenBytes<1, 4>, EachChar<AsciiDigit>>>> as PredicateSchema<String>>::schema(),
        <StrRule<And<LenChars<1, 5>, EachChar<AsciiDigit>>> as PredicateSchema<String>>::schema(),
        <StrRule<EachChar<AsciiDigit>> as PredicateSchema<String>>::schema(),
        cs1,
        seq1,
        map1,
    ] {
        drop(schema_to_schemars(&extra));
    }
}

#[derive(Debug, Clone, Copy, Value)]
struct OpaqueInt(Refined<u8, Within<1, 5>>);
impl DomainType for OpaqueInt {
    type Raw = u8;
    type Predicate = Within<1, 5>;
    type Error = verin::RangeError<u8>;
    fn try_new(raw: u8) -> Result<Self, Self::Error> {
        Refined::try_new(raw).map(Self)
    }
    fn as_inner(&self) -> &u8 {
        self.0.as_inner()
    }
    fn into_inner(self) -> u8 {
        self.0.into_inner()
    }
    fn as_refined(&self) -> &Refined<u8, Within<1, 5>> {
        &self.0
    }
    fn into_refined(self) -> Refined<u8, Within<1, 5>> {
        self.0
    }
    fn from_refined(refined: Refined<u8, Within<1, 5>>) -> Self {
        Self(refined)
    }
    fn schema() -> Schema {
        Schema::Opaque
    }
}

struct NonEmptyCustom;
impl Predicate<String> for NonEmptyCustom {
    type Error = verin::EmptyError;
    fn check(value: &String) -> Result<(), Self::Error> {
        if value.is_empty() { Err(verin::EmptyError) } else { Ok(()) }
    }
}

#[derive(Debug, Value)]
struct OpaqueStr(Refined<String, NonEmptyCustom>);
impl DomainType for OpaqueStr {
    type Raw = String;
    type Predicate = NonEmptyCustom;
    type Error = verin::EmptyError;
    fn try_new(raw: String) -> Result<Self, Self::Error> {
        Refined::try_new(raw).map(Self)
    }
    fn as_inner(&self) -> &String {
        self.0.as_inner()
    }
    fn into_inner(self) -> String {
        self.0.into_inner()
    }
    fn as_refined(&self) -> &Refined<String, NonEmptyCustom> {
        &self.0
    }
    fn into_refined(self) -> Refined<String, NonEmptyCustom> {
        self.0
    }
    fn from_refined(refined: Refined<String, NonEmptyCustom>) -> Self {
        Self(refined)
    }
    fn schema() -> Schema {
        Schema::Opaque
    }
}

#[derive(Debug, Clone, Value)]
struct EmptyCharsetStr(Refined<String, StrRule<LenChars<0, 0>>>);
impl DomainType for EmptyCharsetStr {
    type Raw = String;
    type Predicate = StrRule<LenChars<0, 0>>;
    type Error = verin::CharLenError;
    fn try_new(raw: String) -> Result<Self, Self::Error> {
        Refined::try_new(raw).map(Self)
    }
    fn as_inner(&self) -> &String {
        self.0.as_inner()
    }
    fn into_inner(self) -> String {
        self.0.into_inner()
    }
    fn as_refined(&self) -> &Refined<String, Self::Predicate> {
        &self.0
    }
    fn into_refined(self) -> Refined<String, Self::Predicate> {
        self.0
    }
    fn from_refined(refined: Refined<String, Self::Predicate>) -> Self {
        Self(refined)
    }
    fn schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: Some(0),
            min_bytes: 0,
            max_bytes: Some(0),
            charset: CharSet::EMPTY,
            opaque: false,
        }
    }
}

#[test]
fn boundary_probes_and_constructive_proptest_cover_all_carriers() {
    #[verin::domain(bytes(1..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ByteBoundedStr(String);
    prop_total(str_domain_strategy::<ByteBoundedStr>(), |s| {
        assert!(!s.as_inner().is_empty() && s.as_inner().len() <= 8);
    });

    macro_rules! check_int_width {
        ($name:ident, $ty:ty) => {{
            #[verin::domain(1..=10)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct $name($ty);
            assert_boundaries::<$name>();
        }};
    }
    check_int_width!(WI8, i8);
    check_int_width!(WI16, i16);
    check_int_width!(WI32, i32);
    check_int_width!(WI64, i64);
    check_int_width!(WI128, i128);
    check_int_width!(WIsize, isize);
    check_int_width!(WU8, u8);
    check_int_width!(WU16, u16);
    check_int_width!(WU32, u32);
    check_int_width!(WU64, u64);
    check_int_width!(WUsize, usize);

    // Carrier-edge domains (`min == u8::MIN` -> below is None; `max == u8::MAX` -> above is None):
    #[verin::domain(..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ZeroFloor(u8);
    assert_boundaries::<ZeroFloor>();

    #[verin::domain(10..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MaxCeil(u8);
    assert_boundaries::<MaxCeil>();

    assert_boundaries::<FlightCode>();

    #[verin::domain(bytes(0..=4), chars(0..=4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct OptTag(String);
    assert_boundaries::<OptTag>();

    #[verin::domain(non_empty)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AnyNonEmpty(String);
    assert_boundaries::<AnyNonEmpty>();

    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RelPath(String);
    assert_boundaries::<RelPath>();

    assert_eq!(OpaqueInt::schema(), Schema::Opaque);
    assert_boundaries::<OpaqueInt>();
    prop_total(int_domain_strategy::<OpaqueInt>(), |v| assert!(*v.as_inner() >= 1));

    assert_boundaries::<OpaqueStr>();
    prop_total(str_domain_strategy::<OpaqueStr>(), |s| assert_ne!(s.as_inner(), ""));

    assert_boundaries::<EmptyCharsetStr>();
    prop_total(str_domain_strategy::<EmptyCharsetStr>(), |s| assert_eq!(s.as_inner(), ""));
    prop_total(proptest::prelude::any::<(UserPort, FlightCode, Tier)>(), |(p, f, t)| {
        assert!(*p.as_inner() >= 1024);
        assert!(f.as_ref().len() >= 3);
        assert_ne!(t.as_str(), "");
    });
    prop_total(closed_set_strategy::<Tier>(), |t| assert_ne!(t.as_str(), ""));
    prop_total(str_domain_strategy::<AnyNonEmpty>(), |s| assert_ne!(s.as_inner(), ""));
}

#[cfg(feature = "serde")]
mod discrete_lengths {
    use serde_json::{Value, json};
    const MIN: usize = 2;
    const MAX: usize = 4;

    macro_rules! word {
        ($name:ident, $($range:tt)+) => {
            #[verin::domain(bytes(2 | 4), each_char(ascii_lowercase), $($range)+)]
            #[derive(Debug)]
            struct $name(String);
        };
    }

    word!(Literal, chars(2..=4));
    word!(Lower, chars(MIN..=4));
    word!(Upper, chars(2..=MAX));
    word!(Both, chars(MIN..=MAX));
    word!(Bytes, bytes(MIN..=MAX));
    word!(Exact, chars(MAX));
    word!(ExactBytes, bytes(MAX));

    #[verin::domain(bytes(1 | 3), each_char(ascii_digit), chars(1..=MAX))]
    #[derive(Debug)]
    struct Digits(String);

    fn check(n: usize) {
        macro_rules! compare {
            ($ty:ty, $letter:literal, $expected:expr) => {
                let input = $letter.repeat(n);
                let wire = json!(input);
                let schema = Value::from(schemars::schema_for!($ty));
                let typed = serde_json::from_str::<$ty>(&wire.to_string()).is_ok();
                assert_eq!(typed, $expected);
                assert_eq!(<$ty>::try_new(input).is_ok(), typed);
                assert_eq!(
                    jsonschema::validator_for(&schema).unwrap().is_valid(&wire),
                    typed,
                    "{schema}"
                );
            };
        }
        let allowed = matches!(n, 2 | 4);
        compare!(Literal, "a", allowed);
        compare!(Lower, "a", allowed);
        compare!(Upper, "a", allowed);
        compare!(Both, "a", allowed);
        compare!(Bytes, "a", allowed);
        compare!(Exact, "a", n == 4);
        compare!(ExactBytes, "a", n == 4);
        compare!(Digits, "1", matches!(n, 1 | 3));
    }

    mod tests {
        mod json_schema {
            use super::super::*;

            #[test]
            fn fixed_cases() {
                for n in 0..=6 {
                    check(n);
                }
            }
        }
    }

    mod proptests {
        mod json_schema {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0usize..=12), |case| {
                        check(case);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
fn hex_discrete_lengths_path_proptest_and_opt_outs() {
    #[verin::domain(normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RelPath(String);

    // Constructive 0%-rejection Arbitrary for discrete lengths (`bytes(40 | 64)`)
    // and `normal_relative_path`:
    #[verin::domain(bytes(40 | 64), each_char(ascii_hexdigit_lower))]
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct GitOid(String);

    prop_total(proptest::prelude::any::<GitOid>(), |oid| {
        let len = oid.as_ref().len();
        assert!(len == 40 || len == 64);
        assert!(oid.as_ref().bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    });
    assert_eq!(GitOid::try_new("a".repeat(41)), Err(GitOidError::ByteLen { actual: 41 }));
    #[cfg(feature = "serde")]
    {
        let cap_err: Result<GitOid, _> = serde_json::from_str(&format!("\"{}\"", "a".repeat(65)));
        assert!(cap_err.is_err());
    }
    let oid_json = serde_json::to_value(schemars::schema_for!(GitOid)).unwrap();
    assert_eq!(oid_json["pattern"].as_str(), Some("^[0-9a-f]*$"));

    #[verin::domain(bytes(0 | 4), non_empty, each_char(ascii_hexdigit_lower))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonEmptyOrZeroHex(String);
    prop_total(proptest::prelude::any::<NonEmptyOrZeroHex>(), |v| {
        assert_eq!(v.as_ref().len(), 4);
    });
    drop(verin::testing::str_domain_strategy_with_lens::<NonEmptyOrZeroHex>(&[99]));

    prop_total(proptest::prelude::any::<RelPath>(), |path| {
        assert_ne!(path.as_ref(), "");
        assert!(!path.as_ref().starts_with('/'));
    });

    #[verin::domain(bytes(4), each_char(ascii_hexdigit_upper))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ExactHex4(String);
    assert!(ExactHex4::try_new("DEAF".to_owned()).is_ok());
    assert!(ExactHex4::try_new("deaf".to_owned()).is_err());
    assert!(ExactHex4::try_new("DEA".to_owned()).is_err());

    #[verin::domain(chars(2), each_char(ascii_hexdigit))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ExactHex2(String);
    assert!(ExactHex2::try_new("aF".to_owned()).is_ok());
    assert!(ExactHex2::try_new("aF0".to_owned()).is_err());

    // `no_proptest` + `error_copy` allows manual `Arbitrary` and preserves Copy + Hash:
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct NotEvenLen;
    impl core::fmt::Display for NotEvenLen {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("length must be even")
        }
    }
    impl core::error::Error for NotEvenLen {}

    struct EvenLen;
    impl verin::Predicate<str> for EvenLen {
        type Error = NotEvenLen;
        fn check(value: &str) -> Result<(), Self::Error> {
            if value.len().is_multiple_of(2) { Ok(()) } else { Err(NotEvenLen) }
        }
    }

    #[verin::domain(non_empty, predicate(EvenLen), no_proptest, error_copy)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EvenNonEmpty(String);

    impl proptest::arbitrary::Arbitrary for EvenNonEmpty {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;
        fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            proptest::strategy::Just(EvenNonEmpty::try_new("ab".to_owned()).unwrap()).boxed()
        }
    }

    fn assert_copy_hash<T: Copy + core::hash::Hash>(_v: T) {}
    let err = EvenNonEmpty::try_new("abc".to_owned()).unwrap_err();
    assert_copy_hash(err);
    prop_total(proptest::prelude::any::<EvenNonEmpty>(), |v| {
        assert!(v.as_ref().len().is_multiple_of(2));
    });
}

#[test]
fn int_and_discrete_str_strategies_honor_schema_bounds() {
    use proptest::test_runner::{Config, TestRunner};

    #[verin::domain(42..=42)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SingletonU64(u64);

    #[verin::domain(bytes(2..=4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedStr24(String);

    let strict_config =
        || Config { max_global_rejects: 0, max_local_rejects: 0, ..Config::with_cases(32) };
    let int_cases = core::cell::Cell::new(0usize);
    TestRunner::new(strict_config())
        .run(&proptest::prelude::any::<SingletonU64>(), |v| {
            int_cases.set(int_cases.get() + 1);
            assert_eq!(*v.as_inner(), 42);
            Ok(())
        })
        .unwrap();
    assert_eq!(int_cases.get(), 32);

    let str_cases = core::cell::Cell::new(0usize);
    TestRunner::new(strict_config())
        .run(&verin::__private::str_domain_strategy_with_lens::<BoundedStr24>(&[1, 3, 9]), |s| {
            str_cases.set(str_cases.get() + 1);
            assert_eq!(s.as_ref().len(), 3);
            Ok(())
        })
        .unwrap();
    assert_eq!(str_cases.get(), 32);
}

#[test]
fn all_domain_kinds_and_models_generate_arbitrary_values() {
    use std::collections::BTreeMap;

    #[verin::domain(100ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RetryWindow(core::time::Duration);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct AnyFinite(f64);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitScore(f64);

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueIds(Vec<u16>);

    #[verin::domain(len_entries(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct HeaderMap(BTreeMap<u8, u16>);

    #[verin::model]
    #[verin::check(EndBeforeStart, "end >= start", Self::ordered)]
    #[derive(Debug, PartialEq, Eq)]
    struct SpanModel {
        #[verin(1..=100)]
        start: u16,
        #[verin(1..=100)]
        end: u16,
        #[verin(non_empty)]
        label: String,
    }

    impl SpanModel {
        fn ordered(&self) -> bool {
            self.end >= self.start
        }
    }

    prop_total(proptest::prelude::any::<RetryWindow>(), |d| {
        assert!((100_000_000..=5_000_000_000).contains(&d.as_inner().as_nanos()));
    });
    prop_total(proptest::prelude::any::<AnyFinite>(), |v| {
        assert!(v.as_inner().is_finite());
    });
    prop_total(proptest::prelude::any::<UnitScore>(), |v| {
        assert!((0.0..=1.0).contains(v.as_inner()));
    });
    prop_total(proptest::prelude::any::<UniqueIds>(), |v| {
        assert!((1..=4).contains(&v.as_inner().len()));
    });
    prop_total(proptest::prelude::any::<HeaderMap>(), |m| {
        assert!((1..=3).contains(&m.as_inner().len()));
    });
    prop_total(proptest::prelude::any::<SpanModel>(), |w| {
        assert!(w.end() >= w.start());
        assert_ne!(w.label(), "");
    });

    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;

        #[verin::domain(0.01..=100.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct InvoicePrice(Decimal);

        prop_total(proptest::prelude::any::<InvoicePrice>(), |p| {
            let v = *p.as_inner();
            assert!((Decimal::new(1, 2)..=Decimal::new(10_000, 2)).contains(&v));
            assert!(v.normalize().scale() <= 2);
        });
    }

    #[cfg(feature = "url")]
    {
        use url::Url;

        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Endpoint(Url);

        prop_total(proptest::prelude::any::<Endpoint>(), |u| {
            assert!(matches!(u.as_inner().scheme(), "http" | "https"));
        });
    }

    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::model]
        #[verin::check(Inverted, "end >= start", exec = Self::ordered)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct DateRangeModel {
            #[verin(2025-01-01..=2035-12-31)]
            start: NaiveDate,
            #[verin(2025-01-01..=2035-12-31)]
            end: NaiveDate,
        }

        impl DateRangeModel {
            #[allow(clippy::trivially_copy_pass_by_ref)]
            fn ordered(start: &NaiveDate, end: &NaiveDate) -> bool {
                end >= start
            }
        }

        prop_total(proptest::prelude::any::<DateRangeModel>(), |r| {
            assert!(r.end() >= r.start());
        });
    }
}

#[cfg(feature = "uuid")]
#[test]
fn uuid_v1_through_v8_prop_total_zero_rejects() {
    use proptest::test_runner::{Config, TestRunner};
    use uuid::{Uuid, Variant};

    macro_rules! check_uuid_prop_total {
        ($name:ident, $attr:ident, $ver:literal) => {
            #[verin::domain($attr)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct $name(Uuid);

            prop_total(proptest::prelude::any::<$name>(), |id| {
                assert_eq!(id.as_inner().get_variant(), Variant::RFC4122);
                assert_eq!(id.as_inner().get_version_num(), $ver);
                assert_eq!(id.as_inner().to_string().parse::<$name>(), Ok(id));
            });

            let cfg =
                Config { max_global_rejects: 0, max_local_rejects: 0, ..Config::with_cases(32) };
            TestRunner::new(cfg)
                .run(&proptest::prelude::any::<$name>(), |id| {
                    assert_eq!(id.as_inner().get_variant(), Variant::RFC4122);
                    assert_eq!(id.as_inner().get_version_num(), $ver);
                    Ok(())
                })
                .unwrap();
        };
    }

    check_uuid_prop_total!(PropUuidV1, uuid_v1, 1);
    check_uuid_prop_total!(PropUuidV3, uuid_v3, 3);
    check_uuid_prop_total!(PropUuidV4, uuid_v4, 4);
    check_uuid_prop_total!(PropUuidV5, uuid_v5, 5);
    check_uuid_prop_total!(PropUuidV6, uuid_v6, 6);
    check_uuid_prop_total!(PropUuidV7, uuid_v7, 7);
    check_uuid_prop_total!(PropUuidV8, uuid_v8, 8);
}

#[cfg(feature = "uuid")]
#[test]
fn three_way_differential_oracle_uuid_v1_through_v8() {
    use uuid::Uuid;

    let corpus: Vec<String> = vec![
        // Valid canonical lowercase & uppercase across all 7 versions and RFC 4122/9562 variant nibbles:
        "0195f1a2-0000-1000-8000-000000000001".to_owned(),
        "0195F1A2-0000-1ABC-9DEF-0123456789AB".to_owned(),
        "0195f1a2-0000-3000-a000-000000000003".to_owned(),
        "0195f1a2-0000-4000-b000-000000000004".to_owned(),
        "550E8400-E29B-41D4-A716-446655440000".to_owned(),
        "0195f1a2-0000-5000-8abc-000000000005".to_owned(),
        "0195f1a2-0000-6000-9abc-000000000006".to_owned(),
        "0195f1a2-0000-7000-aabc-000000000007".to_owned(),
        "0195F1A2-0000-7DEF-B123-456789ABCDEF".to_owned(),
        "0195f1a2-0000-8000-babc-000000000008".to_owned(),
        // Nil, Max, unsupported version nibbles (0, 2, 9, a, f):
        "00000000-0000-0000-0000-000000000000".to_owned(),
        "ffffffff-ffff-ffff-ffff-ffffffffffff".to_owned(),
        "0195f1a2-0000-0000-8000-000000000000".to_owned(),
        "0195f1a2-0000-2000-8000-000000000002".to_owned(),
        "0195f1a2-0000-9000-8000-000000000009".to_owned(),
        "0195f1a2-0000-a000-8000-00000000000a".to_owned(),
        "0195f1a2-0000-f000-8000-00000000000f".to_owned(),
        // Invalid variants (NCS 0xxx, Microsoft 110x, Future 111x):
        "0195f1a2-0000-7000-0000-000000000007".to_owned(),
        "0195f1a2-0000-7000-7000-000000000007".to_owned(),
        "0195f1a2-0000-7000-c000-000000000007".to_owned(),
        "0195f1a2-0000-7000-d000-000000000007".to_owned(),
        "0195f1a2-0000-7000-e000-000000000007".to_owned(),
        "0195f1a2-0000-7000-f000-000000000007".to_owned(),
        // Non-canonical wire encodings (unhyphenated, braced, URN, broken hyphens, non-hex):
        "0195f1a2000070008000000000000007".to_owned(),
        "{0195f1a2-0000-7000-8000-000000000007}".to_owned(),
        "urn:uuid:0195f1a2-0000-7000-8000-000000000007".to_owned(),
        "0195f1a200000-7000-8000-000000000007".to_owned(),
        "0195f1a2-0000-7000-8000-00000000000g".to_owned(),
        String::new(),
    ];

    macro_rules! verify_uuid_oracle {
        ($name:ident, $attr:ident) => {
            #[verin::domain($attr)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct $name(Uuid);

            let schema = $name::schema();
            let json_schema = serde_json::to_value(schemars::schema_for!($name)).unwrap();
            let validator = jsonschema::validator_for(&json_schema).unwrap();

            for s in &corpus {
                let rt = s.parse::<$name>().is_ok();
                let js = validator.is_valid(&json!(s));
                assert_eq!(
                    rt,
                    js,
                    "{}: runtime vs jsonschema mismatch for {s:?}",
                    stringify!($name)
                );
                if rt {
                    assert!(
                        schema.denotes_str(s),
                        "{}: Schema::denotes_str must accept valid {s:?}",
                        stringify!($name)
                    );
                }
            }
        };
    }

    verify_uuid_oracle!(OracleUuidV1, uuid_v1);
    verify_uuid_oracle!(OracleUuidV3, uuid_v3);
    verify_uuid_oracle!(OracleUuidV4, uuid_v4);
    verify_uuid_oracle!(OracleUuidV5, uuid_v5);
    verify_uuid_oracle!(OracleUuidV6, uuid_v6);
    verify_uuid_oracle!(OracleUuidV7, uuid_v7);
    verify_uuid_oracle!(OracleUuidV8, uuid_v8);
}

#[test]
fn non_ascii_char_literal_emits_opaque_schema_and_suppresses_broken_arbitrary() {
    #[verin::domain(chars(1..=4), each_char('é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AccentOnly(String);

    #[verin::domain(chars(1..=4), each_char('-'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DashOnly(String);

    assert!(AccentOnly::try_new("éé".to_owned()).is_ok());
    assert!(AccentOnly::try_new("ü".to_owned()).is_err());
    assert!(matches!(AccentOnly::schema(), verin::Schema::Str { opaque: true, .. }));
    assert!(matches!(DashOnly::schema(), verin::Schema::Str { opaque: false, .. }));

    // Disjoint ASCII charsets with min == 0 admit only "" across runtime, Schema, and jsonschema.
    #[verin::domain(chars(0..=5), each_char(ascii_digit), each_char(ascii_uppercase), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EmptyOnly(String);

    let schema = EmptyOnly::schema();
    let json_schema = serde_json::to_value(schemars::schema_for!(EmptyOnly)).unwrap();
    let validator = jsonschema::validator_for(&json_schema).unwrap();
    for s in ["", "A", "1", "a", "A1"] {
        let rt = EmptyOnly::try_new(s.to_owned()).is_ok();
        assert_eq!(rt, s.is_empty());
        assert_eq!(schema.denotes_str(s), rt);
        assert_eq!(validator.is_valid(&serde_json::json!(s)), rt);
    }
}

#[test]
#[should_panic(expected = "schema value 0 must be accepted")]
fn assert_boundaries_panics_when_domain_contradicts_schema() {
    #[derive(Debug, Clone, Copy, verin::Value)]
    struct AlwaysFail;
    impl verin::Predicate<u8> for AlwaysFail {
        type Error = ();
        fn check(_value: &u8) -> Result<(), ()> {
            Err(())
        }
    }

    #[derive(Debug, verin::Value)]
    struct BrokenDomain(verin::Refined<u8, AlwaysFail>);

    impl verin::DomainType for BrokenDomain {
        type Raw = u8;
        type Predicate = AlwaysFail;
        type Error = ();

        fn try_new(raw: u8) -> Result<Self, ()> {
            verin::Refined::try_new(raw).map(Self)
        }
        fn as_inner(&self) -> &u8 {
            self.0.as_inner()
        }
        fn into_inner(self) -> u8 {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &verin::Refined<u8, AlwaysFail> {
            &self.0
        }
        fn into_refined(self) -> verin::Refined<u8, AlwaysFail> {
            self.0
        }
        fn from_refined(refined: verin::Refined<u8, AlwaysFail>) -> Self {
            Self(refined)
        }
        fn schema() -> Schema {
            Schema::IntInterval { min: 0, max: 5 }
        }
    }

    assert_boundaries::<BrokenDomain>();
}

#[test]
fn borrowed_string_view_implements_value_borrow_and_try_from() {
    fn assert_value<T: verin::Value>() {}
    assert_value::<FlightCodeRef<'_>>();

    let r = FlightCodeRef::try_from("AB12").unwrap();
    assert_eq!(r.as_str(), "AB12");
    assert_eq!(<FlightCodeRef<'_> as core::borrow::Borrow<str>>::borrow(&r), "AB12");
    assert!(FlightCodeRef::try_from("x").is_err());
}

#[cfg(feature = "serde")]
mod delegated_maps {
    use schemars::JsonSchema;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    #[verin::domain(chars(1), each_char(ascii_uppercase), no_proptest)]
    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Letter(String);

    type Table = BTreeMap<Letter, u8>;

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Raw {
        map: Table,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Checked {
        #[verin(1..=3)]
        index: u8,
        map: Table,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Bounded {
        #[verin(len_entries(0..=2))]
        map: Table,
    }

    #[verin::domain(1..=3, no_proptest)]
    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Index(i8);

    type Numbers = BTreeMap<Index, u8>;

    #[verin::domain(len_entries(0..=2), no_proptest)]
    #[derive(Debug)]
    struct Letters(Table);

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Wrapped {
        raw: Option<Box<Table>>,
        projected: Option<Box<Letters>>,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct IntegerMap {
        raw: Numbers,
        #[verin(len_entries(0..=2))]
        projected: Numbers,
    }

    fn decisions<T: JsonSchema + serde::de::DeserializeOwned>(
        inline: bool,
        wire: &Value,
    ) -> (bool, bool) {
        let schema: Value = schemars::generate::SchemaSettings::default()
            .with(|s| s.inline_subschemas = inline)
            .into_generator()
            .into_root_schema_for::<T>()
            .into();
        (
            serde_json::from_str::<T>(&wire.to_string()).is_ok(),
            jsonschema::validator_for(&schema).unwrap().is_valid(wire),
        )
    }

    fn check(inline: bool, map: &Value, valid: bool, plain: bool) {
        let expected = decisions::<Table>(inline, map);
        assert_eq!(expected, (valid, plain));
        let wire = json!({"map": map});
        assert_eq!(decisions::<Raw>(inline, &wire), expected);
        assert_eq!(decisions::<Checked>(inline, &json!({"index": 1, "map": map})), expected);
        assert_eq!(decisions::<Bounded>(inline, &wire), (valid, valid));
        assert_eq!(decisions::<Option<Box<Table>>>(inline, map), expected);
        assert_eq!(decisions::<Wrapped>(inline, &json!({"raw": map, "projected": {}})), expected);
        assert_eq!(
            decisions::<Wrapped>(inline, &json!({"raw": {}, "projected": map})),
            (valid, valid)
        );
    }

    fn integer(inline: bool, n: i8) {
        let valid = (1..=3).contains(&n);
        let map = json!({(n.to_string()): 1});
        let expected = decisions::<Numbers>(inline, &map);
        assert_eq!(expected, (valid, true));
        assert_eq!(
            decisions::<IntegerMap>(inline, &json!({"raw": map, "projected": {}})),
            expected
        );
        assert_eq!(
            decisions::<IntegerMap>(inline, &json!({"raw": {}, "projected": map})),
            (valid, valid)
        );
    }

    mod tests {
        mod field_schemars {
            use super::super::*;

            #[test]
            fn fixed_cases() {
                for inline in [true, false] {
                    for n in -1..=4 {
                        integer(inline, n);
                    }
                    check(inline, &json!({}), true, true);
                    for name in ["", "A", "AB", "a"] {
                        check(inline, &json!({(name): 1}), name == "A", name != "a");
                    }
                }
            }
        }
    }

    mod proptests {
        mod field_schemars {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(proptest::bool::ANY, "[A-Z]{0,5}", -10i8..=10), |case| {
                        integer(case.0, case.2);
                        check(case.0, &json!({(case.1.clone()): 1}), case.1.len() == 1, true);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[cfg(feature = "schemars")]
#[test]
fn model_emits_strict_closed_object_json_schema() {
    use std::collections::BTreeMap;

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DeploySpec {
        code: FlightCode,
        #[verin(1..=10)]
        replicas: u8,
        #[verin(len(1..=2))]
        tags: Vec<FlightCode>,
        #[verin(len_entries(0..=2))]
        labels: BTreeMap<String, u16>,
    }

    let schema = serde_json::to_value(schemars::schema_for!(DeploySpec)).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    assert!(validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 3,
        "tags": ["XY99"],
        "labels": { "tier": 1 }
    })));
    // Rejects unknown property (`additionalProperties: false`):
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 3,
        "tags": ["XY99"],
        "labels": {},
        "extra": true
    })));
    // Rejects missing required property:
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 3,
        "tags": ["XY99"]
    })));
    // Rejects out-of-range scalar field, empty tags, invalid item in tags, and oversized map:
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 11,
        "tags": ["XY99"],
        "labels": {}
    })));
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 1,
        "tags": [],
        "labels": {}
    })));
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 1,
        "tags": ["x"],
        "labels": {}
    })));
    assert!(!validator.is_valid(&serde_json::json!({
        "code": "AB12",
        "replicas": 1,
        "tags": ["XY99"],
        "labels": { "a": 1, "b": 2, "c": 3 }
    })));

    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct DateSpec {
            #[verin(2025-01-01..=2035-12-31)]
            day: NaiveDate,
        }

        let date_schema = serde_json::to_value(schemars::schema_for!(DateSpec)).unwrap();
        assert_eq!(date_schema["properties"]["day"]["type"], serde_json::json!("string"));
        assert_eq!(date_schema["properties"]["day"]["format"], serde_json::json!("date"));
    }
}

#[test]
fn f32_non_dyadic_range_inward_bounds_match_runtime_jsonschema_and_proptest() {
    #[verin::domain(0.0..=0.1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UpToTenth(f32);

    let js = serde_json::to_value(schemars::schema_for!(UpToTenth)).unwrap();
    let validator = jsonschema::validator_for(&js).unwrap();
    assert!(!validator.is_valid(&serde_json::json!(0.1)));
    assert!(UpToTenth::try_new(0.1_f32).is_err());

    let (lo, hi) = verin_core::f32_inward_bounds(0.0, 0.1);
    assert!(UpToTenth::try_new(lo).is_ok());
    assert!(UpToTenth::try_new(hi).is_ok());
    assert!(validator.is_valid(&serde_json::json!(f64::from(hi))));

    prop_total(proptest::prelude::any::<UpToTenth>(), |v| {
        assert!(f64::from(*v.as_inner()) >= 0.0 && f64::from(*v.as_inner()) <= 0.1);
    });

    // Finding 9: valid serialized f32 values (0.1_f32 -> "0.1", f32::MAX -> "3.4028235e38")
    // must validate against their own JSON Schema.
    #[verin::domain(0.1..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct RatioF32(f32);

    let ratio_js = serde_json::to_value(schemars::schema_for!(RatioF32)).unwrap();
    let ratio_validator = jsonschema::validator_for(&ratio_js).unwrap();
    let ratio_min = RatioF32::try_new(0.1_f32).unwrap();
    #[cfg(feature = "serde")]
    {
        let ratio_wire: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&ratio_min).unwrap()).unwrap();
        assert!(ratio_validator.is_valid(&ratio_wire), "serialized 0.1_f32 must pass {ratio_js}");
    }
    #[cfg(not(feature = "serde"))]
    assert!(ratio_validator.is_valid(&serde_json::json!(f64::from(*ratio_min.as_inner()))));
    assert!(!ratio_validator.is_valid(&serde_json::json!(0.099_999_994_f64)));

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF32(f32);

    let finite_js = serde_json::to_value(schemars::schema_for!(FiniteF32)).unwrap();
    let finite_validator = jsonschema::validator_for(&finite_js).unwrap();
    for edge in [f32::MIN, f32::MAX] {
        let dom = FiniteF32::try_new(edge).unwrap();
        #[cfg(feature = "serde")]
        let wire: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&dom).unwrap()).unwrap();
        #[cfg(not(feature = "serde"))]
        let wire: serde_json::Value = serde_json::json!(f64::from(*dom.as_inner()));
        assert!(finite_validator.is_valid(&wire), "serialized {edge} must pass {finite_js}");
    }
}

#[test]
fn assert_boundaries_and_proptest_handle_trimmed_printable_and_multibyte_utf8() {
    #[verin::domain(normalize(trim), chars(1..=80), printable_line)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedTitle(String);

    assert_boundaries::<TrimmedTitle>();
    prop_total(proptest::prelude::any::<TrimmedTitle>(), |t| {
        assert!((1..=80).contains(&t.as_inner().chars().count()));
    });

    #[verin::domain(chars(1..=2), bytes(3..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MultiByteTag(String);

    assert_boundaries::<MultiByteTag>();
    prop_total(proptest::prelude::any::<MultiByteTag>(), |t| {
        assert!((1..=2).contains(&t.as_inner().chars().count()));
        assert!((3..=8).contains(&t.as_inner().len()));
    });

    #[verin::domain(normal_relative_path, bytes(40..=80))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LongUploadPath(String);

    prop_total(proptest::prelude::any::<LongUploadPath>(), |p| {
        assert!((40..=80).contains(&p.as_inner().len()));
    });

    #[verin::domain(normal_relative_path, each_char(ascii_uppercase | '/'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UpperUploadPath(String);

    prop_total(proptest::prelude::any::<UpperUploadPath>(), |p| {
        assert!(p.as_inner().chars().all(|c| c.is_ascii_uppercase() || c == '/'));
    });
}

#[test]
fn same_named_domains_in_distinct_modules_do_not_collide_in_json_schema() {
    mod product {
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Id(u32);
    }

    mod order {
        #[verin::domain(100..=200)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Id(u32);
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LineItem {
        product: product::Id,
        order: order::Id,
        #[verin(1..=5)]
        quantity: u8,
    }

    let json_schema = serde_json::to_value(schemars::schema_for!(LineItem)).unwrap();
    let validator = jsonschema::validator_for(&json_schema).unwrap();

    for (raw, expected) in [
        (r#"{"product":1,"order":100,"quantity":1}"#, true),
        (r#"{"product":10,"order":200,"quantity":5}"#, true),
        (r#"{"product":1,"order":1,"quantity":1}"#, false),
        (r#"{"product":100,"order":100,"quantity":1}"#, false),
    ] {
        let json: serde_json::Value = serde_json::from_str(raw).unwrap();
        #[cfg(feature = "serde")]
        assert_eq!(serde_json::from_str::<LineItem>(raw).is_ok(), expected, "serde for {raw}");
        assert_eq!(validator.is_valid(&json), expected, "jsonschema for {raw}: {json_schema}");
    }

    // Ledger #12: two block-local `Id` structs sharing identical `type_name::<Self>()`
    // must keep independent constraints in both field orders.
    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Id(u16);
    type OuterId = Id;
    {
        #[verin::domain(100..=200)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct Id(u16);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Forward {
            product: OuterId,
            order: Id,
            #[verin(1..=5)]
            quantity: u8,
        }

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Reverse {
            order: Id,
            product: OuterId,
            #[verin(1..=5)]
            quantity: u8,
        }

        for schema in [
            serde_json::to_value(schemars::schema_for!(Forward)).unwrap(),
            serde_json::to_value(schemars::schema_for!(Reverse)).unwrap(),
        ] {
            let v = jsonschema::validator_for(&schema).unwrap();
            assert!(
                v.is_valid(&serde_json::json!({"product": 1, "order": 100, "quantity": 1})),
                "{schema}"
            );
            assert!(
                !v.is_valid(&serde_json::json!({"product": 1, "order": 1, "quantity": 1})),
                "{schema}"
            );
            assert!(
                !v.is_valid(&serde_json::json!({"product": 100, "order": 100, "quantity": 1})),
                "{schema}"
            );
        }
    }
}

#[test]
fn strict_json_schema_format_validation_accepts_all_valid_dates_and_urls() {
    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct UnboundedDates {
            #[verin(2025-01-01..)]
            future: NaiveDate,
            #[verin(..=2025-01-01)]
            past: NaiveDate,
            #[verin(2025-01-01..=10000-01-01)]
            extended: NaiveDate,
            #[verin(2025-01-01..=2035-12-31)]
            bounded: NaiveDate,
        }

        let schema = serde_json::to_value(schemars::schema_for!(UnboundedDates)).unwrap();
        let validator = jsonschema::options().should_validate_formats(true).build(&schema).unwrap();
        let model = UnboundedDates::try_new(
            NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(-1, 12, 31).unwrap(),
            NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 6, 15).unwrap(),
        )
        .unwrap();
        let sample_value = serde_json::json!({
            "future": model.future().to_string(),
            "past": model.past().to_string(),
            "extended": model.extended().to_string(),
            "bounded": model.bounded().to_string(),
        });
        assert!(
            validator.is_valid(&sample_value),
            "strict format validation rejected {sample_value}: {schema}"
        );
        #[cfg(feature = "serde")]
        {
            let wire = serde_json::to_string(&model).unwrap();
            let roundtrip: UnboundedDates = serde_json::from_str(&wire).unwrap();
            assert_eq!(roundtrip, model);
            let value: serde_json::Value = serde_json::from_str(&wire).unwrap();
            assert!(
                validator.is_valid(&value),
                "strict format validation rejected {wire}: {schema}"
            );
        }
        assert_eq!(schema["properties"]["bounded"]["format"], serde_json::json!("date"));
        assert!(schema["properties"]["future"].get("format").is_none());
        assert!(schema["properties"]["past"].get("format").is_none());
        assert!(schema["properties"]["extended"].get("format").is_none());
    }

    #[cfg(feature = "url")]
    {
        use url::Url;

        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Webhook(Url);

        let schema = serde_json::to_value(schemars::schema_for!(Webhook)).unwrap();
        let validator = jsonschema::options().should_validate_formats(true).build(&schema).unwrap();
        for raw in [
            "https://example.com/discount/100%",
            "https://example.com/array[0]",
            "https://example.com/discount/100%25",
            "http://example.com/ok",
        ] {
            let hook: Webhook = raw.parse().unwrap();
            let canonical = serde_json::json!(hook.as_inner().as_str());
            assert!(
                validator.is_valid(&canonical),
                "strict format validation rejected {canonical}: {schema}"
            );
            #[cfg(feature = "serde")]
            {
                let wire = serde_json::to_string(&hook).unwrap();
                let decoded: Webhook = serde_json::from_str(&wire).unwrap();
                assert_eq!(decoded, hook);
                let value: serde_json::Value = serde_json::from_str(&wire).unwrap();
                assert!(
                    validator.is_valid(&value),
                    "strict format validation rejected {wire}: {schema}"
                );
            }
        }
        assert!(!validator.is_valid(&serde_json::json!("ftp://example.com/bad")));
    }
}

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

#[test]
#[allow(clippy::too_many_lines)]
fn all_core_strategies_satisfy_zero_rejection_and_shrink_invariants() {
    use proptest::arbitrary::any;
    use std::collections::{BTreeMap, BTreeSet};

    // Integer domains
    #[verin::domain(1..=65535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PortNum(u16);

    #[verin::domain(-128..=127)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SignedByte(i8);

    #[verin::domain(10..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AtLeastTen(u64);

    #[verin::domain(..=500)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AtMostFiveHundred(u16);

    assert_zero_rejects_and_valid_shrinks(any::<PortNum>(), 256, |p| {
        assert!((1..=65535).contains(p.as_inner()));
    });
    assert_zero_rejects_and_valid_shrinks(any::<SignedByte>(), 256, |b| {
        assert!((-128..=127).contains(b.as_inner()));
    });
    assert_zero_rejects_and_valid_shrinks(any::<AtLeastTen>(), 256, |n| {
        assert!(*n.as_inner() >= 10);
    });
    assert_zero_rejects_and_valid_shrinks(any::<AtMostFiveHundred>(), 256, |n| {
        assert!(*n.as_inner() <= 500);
    });

    // String & UTF-8 / path domains (including Codex controls "aé", "é", "ß")
    #[verin::domain(normalize(trim), chars(1..=80), printable_line)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedTitle(String);

    #[verin::domain(chars(1..=2), bytes(3..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MultiByteTag(String);

    #[verin::domain(chars(2), bytes(3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoCharsThreeBytes(String);

    #[verin::domain(chars(1), bytes(2 | 3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SingleWide(String);

    #[verin::domain(chars(1), bytes(2), each_char('a' | 'ß'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MixedLit(String);

    #[verin::domain(chars(1), bytes(2), normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ShortPath(String);

    #[verin::domain(bytes(40 | 64), each_char(ascii_hexdigit_lower))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct HashHex(String);

    #[verin::domain(normal_relative_path, bytes(8 | 16))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FixedLenPath(String);

    #[verin::domain(chars(0..=0))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EmptyOnly(String);

    assert!(TwoCharsThreeBytes::try_from("aé").is_ok());
    assert!(SingleWide::try_from("é").is_ok());
    assert!(MixedLit::try_from("ß").is_ok());
    assert!(ShortPath::try_from("ß").is_ok());

    assert_zero_rejects_and_valid_shrinks(any::<TrimmedTitle>(), 256, |s| {
        assert!((1..=80).contains(&s.as_inner().chars().count()));
        assert_eq!(s.as_inner().trim(), s.as_inner());
    });
    assert_zero_rejects_and_valid_shrinks(any::<MultiByteTag>(), 256, |s| {
        assert!((1..=2).contains(&s.as_inner().chars().count()));
        assert!((3..=8).contains(&s.as_inner().len()));
    });
    assert_zero_rejects_and_valid_shrinks(any::<TwoCharsThreeBytes>(), 256, |s| {
        assert_eq!(s.as_inner().chars().count(), 2);
        assert_eq!(s.as_inner().len(), 3);
    });
    assert_zero_rejects_and_valid_shrinks(any::<SingleWide>(), 256, |s| {
        assert_eq!(s.as_inner().chars().count(), 1);
        assert!(matches!(s.as_inner().len(), 2 | 3));
    });
    assert_zero_rejects_and_valid_shrinks(any::<MixedLit>(), 256, |s| {
        assert_eq!(s.as_inner(), "ß");
    });
    assert_zero_rejects_and_valid_shrinks(any::<ShortPath>(), 256, |s| {
        assert_eq!(s.as_inner().chars().count(), 1);
        assert_eq!(s.as_inner().len(), 2);
        assert!(<verin::NormalRelativePath as verin::Predicate<str>>::check(s.as_inner()).is_ok());
    });
    assert_zero_rejects_and_valid_shrinks(any::<HashHex>(), 256, |s| {
        assert!(matches!(s.as_inner().len(), 40 | 64));
        assert!(s.as_inner().bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    });
    assert_zero_rejects_and_valid_shrinks(any::<FixedLenPath>(), 256, |s| {
        assert!(matches!(s.as_inner().len(), 8 | 16));
        assert!(<verin::NormalRelativePath as verin::Predicate<str>>::check(s.as_inner()).is_ok());
    });
    assert_zero_rejects_and_valid_shrinks(any::<EmptyOnly>(), 256, |s| {
        assert_eq!(s.as_inner(), "");
    });

    type RefinedStr = verin::Refined<
        String,
        verin::StrRule<verin::And<verin::LenChars<1, 8>, verin::EachChar<verin::AsciiLowercase>>>,
    >;
    assert_zero_rejects_and_valid_shrinks(any::<RefinedStr>(), 256, |s| {
        assert!((1..=8).contains(&s.as_inner().chars().count()));
        assert!(s.as_inner().chars().all(|c| c.is_ascii_lowercase()));
    });

    // Collections, distinctness, maps, ClosedSet, TotalMap, CharSet, Schema, check-free Model
    fn id_key(n: &u16) -> &u16 {
        n
    }

    #[verin::domain(len(1..=6))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedVec(Vec<u16>);

    #[verin::domain(len(1..=6), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctVec(Vec<u16>);

    #[verin::domain(len(1..=6), distinct_by(id_key))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctByVec(Vec<u16>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedMap(BTreeMap<u8, u16>);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum Mode {
        #[verin(wire = "fast")]
        Fast,
        #[verin(wire = "safe")]
        Safe,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CheckFreeModel {
        port: PortNum,
        mode: Mode,
        #[verin(1..=10)]
        retries: u8,
    }

    assert_zero_rejects_and_valid_shrinks(any::<BoundedVec>(), 256, |v| {
        assert!((1..=6).contains(&v.as_inner().len()));
    });
    assert_zero_rejects_and_valid_shrinks(any::<DistinctVec>(), 256, |v| {
        assert!((1..=6).contains(&v.as_inner().len()));
        assert_eq!(v.as_inner().iter().copied().collect::<BTreeSet<_>>().len(), v.as_inner().len());
    });
    assert_zero_rejects_and_valid_shrinks(any::<DistinctByVec>(), 256, |v| {
        assert!((1..=6).contains(&v.as_inner().len()));
        assert_eq!(v.as_inner().iter().copied().collect::<BTreeSet<_>>().len(), v.as_inner().len());
    });
    assert_zero_rejects_and_valid_shrinks(any::<BoundedMap>(), 256, |m| {
        assert!((1..=4).contains(&m.as_inner().len()));
    });
    assert_zero_rejects_and_valid_shrinks(
        verin::testing::bounded_map_strategy::<bool, u8>(2, 2),
        256,
        |m| {
            assert_eq!(m.len(), 2);
        },
    );
    assert_zero_rejects_and_valid_shrinks(
        any::<verin::Refined<BTreeMap<u8, u16>, verin::LenEntries<1, 4>>>(),
        256,
        |m| {
            assert!((1..=4).contains(&m.as_inner().len()));
        },
    );
    assert_zero_rejects_and_valid_shrinks(any::<Mode>(), 256, |m| {
        assert!(matches!(m, Mode::Fast | Mode::Safe));
    });
    assert_zero_rejects_and_valid_shrinks(any::<verin::TotalMap<Mode, u16>>(), 256, |tm| {
        let _ = tm.get(Mode::Fast);
        let _ = tm.get(Mode::Safe);
    });
    assert_zero_rejects_and_valid_shrinks(any::<verin::CharSet>(), 256, |cs| {
        assert_eq!(cs.intersect(*cs), *cs);
    });
    assert_zero_rejects_and_valid_shrinks(any::<verin::Schema>(), 256, |s| {
        assert_eq!(s.intersect(s), *s, "arbitrary Schema must already be canonical: {s:?}");
        if let verin::Schema::Str {
            min_chars,
            max_chars,
            min_bytes,
            max_bytes,
            charset,
            opaque: false,
        } = s
        {
            let lo_bpc = usize::from(charset.ascii_mask == 0 && charset.allow_non_ascii) + 1;
            let hi_bpc = if charset.allow_non_ascii { 4 } else { 1 };
            let eff_lo_c = (*min_chars).max(min_bytes.div_ceil(hi_bpc));
            if charset.is_empty() {
                assert_eq!(
                    (*min_chars, *max_chars, *min_bytes, *max_bytes),
                    (0, Some(0), 0, Some(0))
                );
            } else {
                assert!(max_chars.is_none_or(|mx| eff_lo_c <= mx));
                assert!(max_bytes.is_none_or(|mx| eff_lo_c * lo_bpc <= mx));
            }
        }
    });
    assert_zero_rejects_and_valid_shrinks(any::<CheckFreeModel>(), 256, |m| {
        assert!((1..=65535).contains(m.port().as_inner()));
        assert!((1..=10).contains(m.retries()));
    });
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn block_local_containers_preserve_distinct_json_schemas_in_both_orders() {
    use std::collections::BTreeMap;

    fn assert_pair<T: schemars::JsonSchema + serde::Serialize + serde::de::DeserializeOwned>(
        valid: &serde_json::Value,
        invalid: &serde_json::Value,
    ) {
        let parsed: T = serde_json::from_value(valid.clone()).unwrap();
        assert_eq!(&serde_json::to_value(parsed).unwrap(), valid);
        assert!(serde_json::from_value::<T>(invalid.clone()).is_err());
        let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(validator.is_valid(valid), "valid rejected: {valid} against {schema}");
        assert!(!validator.is_valid(invalid), "invalid accepted: {invalid} against {schema}");
    }

    // Two block-local models named `Entry`.
    {
        #[verin::model]
        #[derive(Debug)]
        struct Entry {
            #[verin(1..=10)]
            number: u16,
        }
        type First = Entry;
        {
            #[verin::model]
            #[derive(Debug)]
            struct Entry {
                #[verin(100..=200)]
                number: u16,
            }
            #[verin::model]
            #[derive(Debug)]
            struct Forward {
                first: First,
                second: Entry,
                #[verin(1..=9)]
                quantity: u8,
            }
            #[verin::model]
            #[derive(Debug)]
            struct Reverse {
                second: Entry,
                first: First,
                #[verin(1..=9)]
                quantity: u8,
            }
            assert_pair::<Forward>(
                &serde_json::json!({"first": {"number": 1}, "second": {"number": 100}, "quantity": 1}),
                &serde_json::json!({"first": {"number": 1}, "second": {"number": 1}, "quantity": 1}),
            );
            assert_pair::<Reverse>(
                &serde_json::json!({"second": {"number": 100}, "first": {"number": 1}, "quantity": 1}),
                &serde_json::json!({"second": {"number": 1}, "first": {"number": 1}, "quantity": 1}),
            );
        }
    }

    // Two block-local vector domains named `Items`.
    {
        #[verin::domain(len(1..=1))]
        #[derive(Debug)]
        struct Items(Vec<u8>);
        type First = Items;
        {
            #[verin::domain(len(2..=2))]
            #[derive(Debug)]
            struct Items(Vec<u8>);
            #[verin::model]
            #[derive(Debug)]
            struct Envelope {
                first: First,
                second: Items,
                #[verin(1..=9)]
                quantity: u8,
            }
            assert_pair::<Envelope>(
                &serde_json::json!({"first": [1], "second": [1, 2], "quantity": 1}),
                &serde_json::json!({"first": [1], "second": [1], "quantity": 1}),
            );
        }
    }

    // Two block-local map domains named `Directory`.
    {
        #[verin::domain(len_entries(1..=1))]
        #[derive(Debug)]
        struct Directory(BTreeMap<String, u8>);
        type First = Directory;
        {
            #[verin::domain(len_entries(2..=2))]
            #[derive(Debug)]
            struct Directory(BTreeMap<String, u8>);
            #[verin::model]
            #[derive(Debug)]
            struct Envelope {
                first: First,
                second: Directory,
                #[verin(1..=9)]
                quantity: u8,
            }
            assert_pair::<Envelope>(
                &serde_json::json!({"first": {"a": 1}, "second": {"a": 1, "b": 2}, "quantity": 1}),
                &serde_json::json!({"first": {"a": 1}, "second": {"a": 1}, "quantity": 1}),
            );
        }
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn block_local_total_map_closed_sets_preserve_distinct_json_schemas() {
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Key {
        #[verin(wire = "")]
        A,
    }
    type Left = Result<verin::TotalMap<Key, u8>, u8>;
    {
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Key {
            #[verin(wire = "é")]
            B,
        }
        type Right = Result<verin::TotalMap<Key, u8>, u8>;
        let schema_val = serde_json::to_value(schemars::schema_for!((Left, Right))).unwrap();
        let defs = schema_val["$defs"].as_object().unwrap();
        assert_eq!(defs.len(), 2);
        let validator = jsonschema::validator_for(&schema_val).unwrap();
        let valid = serde_json::json!([{"Ok": {"": 1}}, {"Ok": {"é": 2}}]);
        let invalid = serde_json::json!([{"Ok": {"": 1}}, {"Ok": {"": 2}}]);
        assert!(validator.is_valid(&valid));
        assert!(!validator.is_valid(&invalid));
        let decoded: (Left, Right) = serde_json::from_value(valid.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), valid);
        assert!(serde_json::from_value::<(Left, Right)>(invalid).is_err());
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn i128_json_schema_tokens_enclose_exact_singleton_values() {
    use core::cmp::Ordering;

    fn compare_exact_decimal(token: &str, target: i128) -> Ordering {
        let neg = token.starts_with('-');
        let body = token.trim_start_matches('-');
        let (base, exp) =
            body.split_once('e').map_or((body, 0_i32), |(b, e)| (b, e.parse::<i32>().unwrap()));
        let (whole, frac) = base.split_once('.').unwrap_or((base, ""));
        let digits: u128 = format!("{whole}{frac}").parse().unwrap();
        let power = exp - i32::try_from(frac.len()).unwrap();
        let mut target_mag = target.unsigned_abs();
        let mut exact = digits;
        if power < 0 {
            target_mag = target_mag.checked_mul(10_u128.pow(power.unsigned_abs())).unwrap();
        } else {
            exact = exact.checked_mul(10_u128.pow(power.unsigned_abs())).unwrap();
        }
        match (neg, target < 0) {
            (false, false) => exact.cmp(&target_mag),
            (true, true) => target_mag.cmp(&exact),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
        }
    }

    #[verin::domain(18446744073709551616..=18446744073709551616)]
    #[derive(Debug, PartialEq, Eq)]
    struct ExactlyTwoTo64(i128);

    let n = 1_i128 << 64;
    let val = ExactlyTwoTo64::try_new(n).unwrap();
    let wire = serde_json::to_string(&val).unwrap();
    assert_eq!(wire, n.to_string());
    assert_eq!(serde_json::from_str::<ExactlyTwoTo64>(&wire).unwrap(), val);
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<ExactlyTwoTo64>(&wire).unwrap()).unwrap(),
        wire
    );

    let mut targets = vec![
        i128::MIN,
        i128::MIN + 1,
        i128::from(i64::MIN),
        -1,
        0,
        1,
        i128::from(u64::MAX),
        i128::MAX - 1,
        i128::MAX,
    ];
    for power in 64..=126 {
        let p = 1_i128 << power;
        for offset in [-1, 0, 1] {
            targets.extend([p + offset, -(p + offset)]);
        }
    }
    for v in targets {
        let js = verin::schema_to_schemars(&verin::Schema::IntInterval { min: v, max: v });
        let lo = js.get("minimum").unwrap().to_string();
        let hi = js.get("maximum").unwrap().to_string();
        assert!(
            compare_exact_decimal(&lo, v).is_le() && compare_exact_decimal(&hi, v).is_ge(),
            "exact decimal bounds [{lo}, {hi}] failed to enclose {v}"
        );
    }
}

#[cfg(all(feature = "schemars", feature = "serde", feature = "chrono"))]
#[test]
fn strict_date_schema_rejects_malformed_dates_in_all_range_forms() {
    use chrono::NaiveDate;

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    struct Period {
        #[verin(0000-01-01..=9999-12-31)]
        bounded: NaiveDate,
        #[verin(9999-12-31..=10000-01-01)]
        extended: NaiveDate,
        #[verin(..=2024-12-31)]
        past: NaiveDate,
        #[verin(2025-01-01..)]
        future: NaiveDate,
    }

    let schema = serde_json::to_value(schemars::schema_for!(Period)).unwrap();
    let default_validator = jsonschema::validator_for(&schema).unwrap();
    let validator = jsonschema::options().should_validate_formats(true).build(&schema).unwrap();

    for (y, m, d) in [(0, 1, 1), (0, 2, 29), (2000, 2, 29), (9999, 12, 31)] {
        let value = Period::try_new(
            NaiveDate::from_ymd_opt(y, m, d).unwrap(),
            NaiveDate::from_ymd_opt(10000, 1, 1).unwrap(),
            NaiveDate::MIN,
            NaiveDate::MAX,
        )
        .unwrap();
        let wire = serde_json::to_string(&value).unwrap();
        let back: Period = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, value);
        assert_eq!(serde_json::to_string(&back).unwrap(), wire);
        let json_val = serde_json::to_value(&value).unwrap();
        assert!(default_validator.is_valid(&json_val), "default validator rejected {json_val}");
        assert!(validator.is_valid(&json_val), "strict validator rejected {json_val}");
    }

    // Explicit -0001-12-31 and +10000-01-01 check under BOTH default and strict validators.
    let signed_year = Period::try_new(
        NaiveDate::from_ymd_opt(2024, 2, 29).unwrap(),
        NaiveDate::from_ymd_opt(10000, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(-1, 12, 31).unwrap(),
        NaiveDate::from_ymd_opt(10000, 1, 1).unwrap(),
    )
    .unwrap();
    let signed_json = serde_json::to_value(&signed_year).unwrap();
    assert!(default_validator.is_valid(&signed_json));
    assert!(validator.is_valid(&signed_json));

    let valid = serde_json::json!({
        "bounded": "2000-02-29",
        "extended": "9999-12-31",
        "past": "2024-02-29",
        "future": "2025-01-01"
    });
    assert!(default_validator.is_valid(&valid));
    assert!(validator.is_valid(&valid));
    for field in ["bounded", "extended", "past", "future"] {
        for malformed in [
            "x",
            "2025-02-29",
            "2024-13-01",
            "2024-00-00",
            "",
            "2024-2-28",
            "2024-02-8",
            " 2024-02-28",
            "2024-02-28 ",
            "  2024-02-28\t",
            "\n2024-02-28",
            "2024- 02-28",
            "2024 -02-28",
            "+2024-02-28",
            "02024-02-28",
            "2024-02-28T00:00",
        ] {
            let mut candidate = valid.clone();
            candidate[field] = serde_json::json!(malformed);
            assert!(
                serde_json::from_value::<Period>(candidate.clone()).is_err(),
                "expected decode rejection for {field}={malformed:?}"
            );
            assert!(
                !validator.is_valid(&candidate),
                "strict schema accepted malformed date {malformed:?} in `{field}`: {schema}"
            );
            if malformed != "2025-02-29" {
                assert!(
                    !default_validator.is_valid(&candidate),
                    "default schema accepted malformed date {malformed:?} in `{field}`: {schema}"
                );
            }
        }
    }
}

#[cfg(all(feature = "schemars", feature = "serde", feature = "chrono"))]
#[test]
fn date_domain_json_schema_matches_wire_across_range_singleton_and_containers() {
    use std::collections::BTreeMap;

    use chrono::NaiveDate;

    #[verin::domain(2025-01-01..=2025-12-31)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Day(NaiveDate);

    #[verin::domain(2025-06-15..=2025-06-15)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SingleDay(NaiveDate);

    #[verin::domain(2025-01-01..)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ExtendedDay(NaiveDate);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Calendar {
        opt: Option<Day>,
        #[verin(len(0..=2))]
        list: Vec<Day>,
        #[verin(len_entries(0..=2))]
        by_day: BTreeMap<Day, SingleDay>,
        single: SingleDay,
        ext: ExtendedDay,
    }

    let single_schema = serde_json::to_value(schemars::schema_for!(SingleDay)).unwrap();
    assert_eq!(single_schema["const"], "2025-06-15");
    assert_eq!(single_schema["format"], "date");

    let ext_schema = serde_json::to_value(schemars::schema_for!(ExtendedDay)).unwrap();
    assert!(ext_schema["oneOf"].is_array());

    let schema = serde_json::to_value(schemars::schema_for!(Calendar)).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    let d = Day::try_new(NaiveDate::from_ymd_opt(2025, 6, 15).unwrap()).unwrap();
    let s = SingleDay::try_new(NaiveDate::from_ymd_opt(2025, 6, 15).unwrap()).unwrap();
    let e = ExtendedDay::try_new(NaiveDate::from_ymd_opt(10_000, 1, 1).unwrap()).unwrap();
    let mut by_day = BTreeMap::new();
    let _ = by_day.insert(d, s);
    let cal = Calendar::try_new(Some(d), vec![d], by_day, s, e).unwrap();
    let val = serde_json::to_value(&cal).unwrap();
    assert!(validator.is_valid(&val), "schema rejected valid Calendar {val}");
    assert_eq!(serde_json::from_value::<Calendar>(val).unwrap(), cal);

    let null_cal = serde_json::json!({
        "opt": null,
        "list": [],
        "by_day": {},
        "single": "2025-06-15",
        "ext": "2025-01-01"
    });
    assert!(validator.is_valid(&null_cal));
    assert!(serde_json::from_value::<Calendar>(null_cal).is_ok());

    let bad_single = serde_json::json!({
        "opt": null,
        "list": [],
        "by_day": {},
        "single": "2025-06-16",
        "ext": "2025-01-01"
    });
    assert!(!validator.is_valid(&bad_single));
    assert!(serde_json::from_value::<Calendar>(bad_single).is_err());
}

#[test]
fn normalized_string_domains_carry_postconditions_in_predicates_views_boundaries_and_sampling() {
    use core::any::TypeId;
    #[cfg(feature = "serde")]
    use std::collections::BTreeMap;

    #[verin::domain(chars(1..=4))]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Text(String);

    #[verin::domain(normalize(trim), chars(1..=4))]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Name(String);

    #[verin::domain(normalize(trim, ascii_uppercase), bytes(2..=4), each_char(ascii_alphanumeric), borrowed = CodeRef)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Code(String);

    #[verin::domain(normalize(trim), chars(1..=4), borrowed = LabelRef)]
    #[derive(Debug, PartialEq, Eq)]
    struct Label(String);

    #[verin::domain(normalize(ascii_uppercase, ascii_lowercase), chars(1..=4), borrowed = LowerRef)]
    #[derive(Debug, PartialEq, Eq)]
    struct LowerChain(String);

    #[verin::domain(normalize(ascii_uppercase), chars(32), each_char('a' | '0'))]
    #[derive(Debug, PartialEq, Eq)]
    struct ZeroCode(String);

    #[verin::domain(normalize(ascii_lowercase), chars(1), each_char('A' | 'b'))]
    #[derive(Debug, PartialEq, Eq)]
    struct LowerOnly(String);

    #[verin::domain(normalize(trim_ascii), chars(1), each_char('\u{b}' | 'x'))]
    #[derive(Debug, PartialEq, Eq)]
    struct AsciiTrimmed(String);

    #[verin::domain(normalize(trim), chars(1), each_char('\u{b}' | 'x'))]
    #[derive(Debug, PartialEq, Eq)]
    struct UnicodeTrimmed(String);

    #[verin::domain(normalize(trim), chars(0..=2), each_char(' '))]
    #[derive(Debug, PartialEq, Eq)]
    struct BlankTrimmed(String);

    // Ledger #29: unnormalized vs normalized domains carry distinct Predicate types,
    // making cross-domain `Name::from_refined(Text::...into_refined())` a compile-time error.
    assert_ne!(
        TypeId::of::<<Text as DomainType>::Predicate>(),
        TypeId::of::<<Name as DomainType>::Predicate>()
    );
    let name = Name::try_from(" x ").unwrap();
    assert_eq!(name.as_str(), "x");
    let same = Name::from_refined(name.into_refined());
    assert_eq!(same.as_str(), "x");

    // Borrowed views enforce normalization fixed-point postconditions.
    let code = Code::try_from(" ab ").unwrap();
    assert_eq!(code.as_domain_ref(), CodeRef::try_new("AB").unwrap());
    assert_eq!(CodeRef::try_new("ab"), Err(CodeRefError::NotNormalized));
    assert!(matches!(
        CodeRef::try_new("A!"),
        Err(CodeRefError::Domain(CodeError::InvalidChar { .. }))
    ));
    assert_eq!(LabelRef::try_from(" x "), Err(LabelRefError::NotNormalized));
    assert_eq!(LabelRef::try_new("x").unwrap().as_str(), "x");
    assert_eq!(LowerRef::try_new("Ab"), Err(LowerRefError::NotNormalized));
    assert_eq!(LowerRef::try_new("ab").unwrap().as_str(), "ab");

    // Ledger #30: assert_boundaries passes on all inhabited normalized domains.
    assert_boundaries::<LowerOnly>();
    assert_boundaries::<AsciiTrimmed>();
    assert_boundaries::<UnicodeTrimmed>();
    assert_boundaries::<BlankTrimmed>();

    // Ledger #16: effective case postcondition narrows sampling alphabet to '0' at 0 rejects.
    #[cfg(feature = "proptest")]
    {
        assert_zero_rejects_and_valid_shrinks(proptest::arbitrary::any::<ZeroCode>(), 64, |c| {
            assert_eq!(c.as_str(), "0".repeat(32));
        });
        assert_zero_rejects_and_valid_shrinks(proptest::arbitrary::any::<LowerOnly>(), 64, |c| {
            assert_eq!(c.as_str(), "b");
        });
    }

    // Bidirectional Serde round-trip for canonical normalized values and maps.
    #[cfg(feature = "serde")]
    {
        let left = Name::try_from(" x ").unwrap();
        let right = Name::try_from(" y ").unwrap();
        let map = BTreeMap::from([(left, 1_u8), (right, 2_u8)]);
        let wire = serde_json::to_string(&map).unwrap();
        let back: BTreeMap<Name, u8> = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, map);
        assert_eq!(serde_json::to_string(&back).unwrap(), wire);
    }
}

#[cfg(feature = "proptest")]
#[test]
fn utf8_path_separator_pool_support_and_empty_samplers_are_sound() {
    use proptest::arbitrary::any;
    use proptest::strategy::Strategy;
    use proptest::test_runner::{Config, RngSeed, TestRunner};
    use verin::testing::{
        normal_relative_path_strategy, normal_relative_path_strategy_with_lens,
        str_domain_strategy_from_pred,
    };

    fn seeded_runner(seed: u64) -> TestRunner {
        TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(seed),
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    // Ledger #10 & #11: punctuation/separator paths and empty UTF-8 domains.
    #[verin::domain(normal_relative_path, each_char('.' | 'é' | '🦀'), chars(2), bytes(5))]
    #[derive(Debug)]
    struct MixedPath(String);

    #[verin::domain(normal_relative_path, each_char('.' | 'é'), chars(3), bytes(3))]
    #[derive(Debug)]
    struct ThreeDots(String);

    #[verin::domain(normal_relative_path, each_char(':' | 'é'), chars(1), bytes(1))]
    #[derive(Debug)]
    struct SingleColon(String);

    #[verin::domain(normal_relative_path, each_char('/' | 'é'), chars(3), bytes(5))]
    #[derive(Debug)]
    struct SlashBetweenMultibyte(String);

    #[verin::domain(normal_relative_path, each_char('/' | 'é'), chars(3), bytes(6))]
    #[derive(Debug)]
    struct MultibyteNoSlash(String);

    #[verin::domain(normalize(trim), each_char(' ' | 'é'), chars(1), bytes(1))]
    #[derive(Debug)]
    struct ImpossibleUtf8(String);

    assert_zero_rejects_and_valid_shrinks(any::<MixedPath>(), 64, |v| {
        assert!(matches!(v.as_str(), ".🦀" | "🦀."));
    });
    assert_zero_rejects_and_valid_shrinks(
        str_domain_strategy_from_pred::<MixedPath>(false),
        32,
        |v| {
            assert!(matches!(v.as_str(), ".🦀" | "🦀."));
        },
    );
    assert_zero_rejects_and_valid_shrinks(any::<ThreeDots>(), 32, |v| {
        assert_eq!(v.as_str(), "...");
    });
    assert_zero_rejects_and_valid_shrinks(any::<SingleColon>(), 32, |v| {
        assert_eq!(v.as_str(), ":");
    });
    assert_zero_rejects_and_valid_shrinks(any::<SlashBetweenMultibyte>(), 32, |v| {
        assert_eq!(v.as_str(), "é/é");
    });
    assert_zero_rejects_and_valid_shrinks(any::<MultibyteNoSlash>(), 32, |v| {
        assert_eq!(v.as_str(), "ééé");
    });
    assert!(any::<ImpossibleUtf8>().new_tree(&mut seeded_runner(42)).is_err());

    // Ledger #19: standalone path helpers preserve predicate non-ASCII literal hints.
    #[verin::domain(normal_relative_path, each_char('x' | 'λ' | '猫'), chars(1), bytes(2 | 3))]
    #[derive(Debug)]
    struct NonAsciiPath(String);

    for strat in [
        any::<NonAsciiPath>(),
        str_domain_strategy_from_pred::<NonAsciiPath>(false),
        normal_relative_path_strategy::<NonAsciiPath>(),
        normal_relative_path_strategy_with_lens::<NonAsciiPath>(&[2, 3, 9]),
    ] {
        assert_zero_rejects_and_valid_shrinks(strat, 32, |v| {
            assert!(matches!(v.as_str(), "λ" | "猫"));
        });
    }
}

#[cfg(feature = "proptest")]
#[test]
fn mixed_unicode_string_samplers_cover_full_ascii_pool_past_64() {
    use std::collections::BTreeSet;

    use proptest::arbitrary::any;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, RngSeed, TestRunner};

    // Ledger #40: adding one Unicode literal keeps all 65 ASCII symbols reachable (including 'z').
    #[verin::domain(chars(1), each_char(ascii_alphanumeric | '_' | '.' | '-' | 'é'))]
    #[derive(Debug)]
    struct Mixed66(String);

    #[verin::domain(chars(1), bytes(1 | 2), each_char(ascii_alphanumeric | '_' | '.' | '-' | 'é'))]
    #[derive(Debug)]
    struct Discrete66(String);

    let expected: BTreeSet<String> = (0_u8..=127)
        .map(char::from)
        .filter(|c| c.is_ascii_alphanumeric() || "_.-".contains(*c))
        .chain(['é'])
        .map(|c| c.to_string())
        .collect();
    assert_eq!(expected.len(), 66);

    for strat in [
        any::<Mixed66>().prop_map(Mixed66::into_inner).boxed(),
        any::<Discrete66>().prop_map(Discrete66::into_inner).boxed(),
    ] {
        let mut seen = BTreeSet::new();
        for seed in [0_u64, 1, 42, 123_456] {
            let mut r = TestRunner::new(Config {
                rng_seed: RngSeed::Fixed(seed),
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            for _ in 0..1024 {
                let mut tree = strat.new_tree(&mut r).unwrap();
                let val = tree.current();
                assert!(expected.contains(&val));
                seen.insert(val);
                for _ in 0..8 {
                    if !tree.simplify() {
                        break;
                    }
                    assert!(expected.contains(&tree.current()));
                }
            }
        }
        assert_eq!(seen, expected, "all 66 symbols including 'z' and 'é' must be reachable");
    }
}

#[cfg(feature = "proptest")]
#[test]
fn public_empty_interval_and_float_decimal_samplers_reject_without_substituting() {
    use std::time::Duration;

    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, RngSeed, TestRunner};
    use verin::testing::{
        FloatSample, bounded_int_strategy, bounded_str_strategy, duration_domain_strategy,
    };

    fn seeded_runner() -> TestRunner {
        TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(42),
            failure_persistence: None,
            ..Config::default()
        })
    }

    #[verin::domain(1ns..)]
    #[derive(Debug)]
    struct Wait(Duration);

    // Ledger #20: FloatSample::range_strategy rejects empty/gap/infinite-only ranges & draws in-range.
    for (lo, hi) in [(1.000_000_01, 1.000_000_02), (f64::INFINITY, f64::INFINITY)] {
        assert!(f32::range_strategy(lo, hi).new_tree(&mut seeded_runner()).is_err());
    }
    for (lo, hi) in
        [(f64::NEG_INFINITY, f64::NEG_INFINITY), (f64::NAN, 1.0), (1.0, f64::NAN), (2.0, 1.0)]
    {
        assert!(f64::range_strategy(lo, hi).new_tree(&mut seeded_runner()).is_err());
    }
    for (lo, hi) in [(f64::NEG_INFINITY, 0.0_f64), (0.0, f64::INFINITY), (f64::MIN, f64::MAX)] {
        let mut r = seeded_runner();
        let s = f64::range_strategy(lo, hi);
        for _ in 0..32 {
            let v = s.new_tree(&mut r).unwrap().current();
            assert!(v.is_finite() && (lo..=hi).contains(&v));
        }
    }

    // Ledger #22: Empty intervals reject instead of clamping into fabricated singletons.
    assert!(bounded_int_strategy::<u8>(256, 257).new_tree(&mut seeded_runner()).is_err());
    assert!(bounded_int_strategy::<u8>(-2, -1).new_tree(&mut seeded_runner()).is_err());
    let beyond = Duration::MAX.as_nanos() + 1;
    assert!(
        duration_domain_strategy::<Wait>(beyond, beyond).new_tree(&mut seeded_runner()).is_err()
    );
    assert!(bounded_str_strategy(2, Some(2), 1, Some(1)).new_tree(&mut seeded_runner()).is_err());

    // Partially overlapping controls still produce the sole valid boundary value.
    assert_eq!(
        bounded_int_strategy::<u8>(255, 257).new_tree(&mut seeded_runner()).unwrap().current(),
        255
    );
    assert_eq!(
        bounded_int_strategy::<u8>(-2, 0).new_tree(&mut seeded_runner()).unwrap().current(),
        0
    );
    let max_ns = Duration::MAX.as_nanos();
    assert_eq!(
        *duration_domain_strategy::<Wait>(max_ns, max_ns + 1)
            .new_tree(&mut seeded_runner())
            .unwrap()
            .current()
            .as_inner(),
        Duration::MAX
    );

    #[cfg(feature = "chrono")]
    {
        use chrono::{Datelike, NaiveDate};
        use verin::testing::date_range_strategy;

        let end = NaiveDate::MAX.num_days_from_ce();
        assert!(date_range_strategy(end + 1, end + 1).new_tree(&mut seeded_runner()).is_err());
        assert_eq!(
            date_range_strategy(end, end + 1).new_tree(&mut seeded_runner()).unwrap().current(),
            NaiveDate::MAX
        );
    }

    #[cfg(feature = "decimal")]
    {
        use rust_decimal::Decimal;
        use verin::testing::decimal_domain_strategy;

        #[verin::domain(0.0..=1.0, max_scale = 28)]
        #[derive(Debug)]
        struct TinyDec(Decimal);

        // 10 * 10^-29 == 10^-28 (representable at scale 28).
        let got = decimal_domain_strategy::<TinyDec>(10, 29, 10, 29, 28)
            .new_tree(&mut seeded_runner())
            .unwrap()
            .current();
        assert_eq!(*got.as_inner(), Decimal::from_i128_with_scale(1, 28));

        // 1 * 10^-29 is strictly unrepresentable at scale <= 28 -> empty intersection.
        assert!(
            decimal_domain_strategy::<TinyDec>(1, 29, 1, 29, 28)
                .new_tree(&mut seeded_runner())
                .is_err()
        );
        // Huge scales (> 38) where 10^diff overflows i128 still compute exact ceil/floor bounds.
        assert!(
            decimal_domain_strategy::<TinyDec>(1, 40, -1, 40, 28)
                .new_tree(&mut seeded_runner())
                .is_err()
        );
        let zero = decimal_domain_strategy::<TinyDec>(0, 40, 0, 40, 28)
            .new_tree(&mut seeded_runner())
            .unwrap()
            .current();
        assert_eq!(*zero.as_inner(), Decimal::ZERO);
    }
}

#[cfg(feature = "proptest")]
fn sample_str_set<S>(strat: S, cases: u32) -> std::collections::BTreeSet<String>
where
    S: proptest::strategy::Strategy,
    S::Value: core::fmt::Debug + AsRef<str>,
{
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngSeed, TestRunner};

    let mut runner = TestRunner::new(Config {
        cases,
        max_local_rejects: 0,
        max_global_rejects: 0,
        rng_seed: RngSeed::Fixed(7),
        failure_persistence: None,
        ..Config::default()
    });
    let mut out = std::collections::BTreeSet::new();
    for _ in 0..cases {
        let mut tree = strat.new_tree(&mut runner).unwrap();
        out.insert(tree.current().as_ref().to_owned());
        for _ in 0..4 {
            if !tree.simplify() {
                break;
            }
            drop(tree.current());
        }
    }
    out
}

#[cfg(feature = "proptest")]
#[verin::domain(normal_relative_path, chars(7), each_char('/' | 'é'))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SevenSlash(String);

/// All 128 seven-character strings over `'/'` and `'é'`, paired with independent
/// validity (`starts_with('é') && ends_with('é') && !contains("//")`, giving 13 paths).
#[cfg(feature = "proptest")]
fn seven_slash_candidates() -> impl Iterator<Item = (String, bool)> {
    (0_u8..128).map(|mask| {
        let s: String = (0..7).map(|bit| if (mask >> bit) & 1 == 0 { 'é' } else { '/' }).collect();
        let valid = s.starts_with('é') && s.ends_with('é') && !s.contains("//");
        (s, valid)
    })
}

#[cfg(feature = "proptest")]
fn seven_slash_language() -> std::collections::BTreeSet<String> {
    seven_slash_candidates().filter(|(_, valid)| *valid).map(|(s, _)| s).collect()
}

#[cfg(feature = "proptest")]
#[test]
fn seven_slash_accepts_exactly_the_path_language() {
    let candidates: Vec<_> = seven_slash_candidates().collect();
    let accepted: Vec<_> =
        candidates.iter().map(|(s, _)| SevenSlash::try_new(s.clone()).is_ok()).collect();
    for ((s, valid), accepted) in candidates.iter().zip(accepted) {
        assert_eq!(accepted, *valid, "{s:?}");
    }
    assert_eq!(seven_slash_language().len(), 13);
}

#[cfg(feature = "proptest")]
#[test]
fn seven_slash_strategy_reaches_every_valid_path() {
    use proptest::prelude::any;

    let language = seven_slash_language();
    let sampled = sample_str_set(any::<SevenSlash>(), 512);
    assert_eq!(sampled, language);
}

#[cfg(feature = "proptest")]
#[test]
fn seven_slash_draws_and_shrinks_stay_in_the_language() {
    use proptest::prelude::any;

    let language = seven_slash_language();
    assert_zero_rejects_and_valid_shrinks(any::<SevenSlash>(), 64, |v| {
        assert!(language.contains(v.as_inner()), "{v:?}");
    });
}

#[cfg(feature = "proptest")]
#[test]
fn exact_dp_utf8_trim_and_path_samplers_cover_all_inhabited_witnesses() {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use verin::Refined;
    use verin::testing::{normal_relative_path_strategy, str_domain_strategy_trimmed};

    #[verin::domain(normalize(trim), chars(3), bytes(4..=9), each_char('a' | '\u{3000}'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThinEdges(String);

    #[verin::domain(
        normalize(trim),
        normal_relative_path,
        chars(3),
        bytes(4..=9),
        each_char('a' | '\u{3000}')
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThinPath(String);

    #[verin::domain(normalize(trim), chars(2), each_char(' ' | '🦀'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct WideEdges(String);

    #[verin::domain(normal_relative_path, chars(2), each_char('/' | '猫'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Cats(String);

    #[verin::domain(normal_relative_path, chars(3), each_char('/' | '🦀'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CrabPath(String);

    #[verin::domain(normal_relative_path, chars(2), each_char('.' | ':' | 'a'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PunctPath(String);

    #[verin::domain(normalize(trim), normal_relative_path, chars(3), each_char(' ' | 'a'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SpacePath(String);

    #[verin::domain(
        normalize(trim),
        normal_relative_path,
        chars(3),
        bytes(10),
        each_char('\u{00a0}' | '🦀')
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CrabNbspPath(String);

    #[verin::domain(normalize(trim_ascii), chars(1), each_char(' ' | '\u{000b}'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AsciiVertical(String);

    #[verin::domain(normalize(trim_ascii), chars(1), each_char(' ' | '\u{00a0}'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AsciiNbsp(String);

    #[verin::domain(
        normalize(trim),
        chars(2),
        each_char('a' | ' ' | '\t' | '\n' | '\r' | '\u{00a0}' | '\u{3000}')
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Padded(String);

    assert_eq!(sample_str_set(any::<ThinEdges>(), 32), BTreeSet::from(["a\u{3000}a".to_owned()]));
    assert_eq!(sample_str_set(any::<ThinPath>(), 32), BTreeSet::from(["a\u{3000}a".to_owned()]));
    assert_eq!(sample_str_set(any::<WideEdges>(), 32), BTreeSet::from(["🦀🦀".to_owned()]));
    assert_eq!(sample_str_set(any::<Cats>(), 32), BTreeSet::from(["猫猫".to_owned()]));
    assert_eq!(
        sample_str_set(any::<CrabPath>(), 64),
        BTreeSet::from(["🦀/🦀".to_owned(), "🦀🦀🦀".to_owned()])
    );
    assert_eq!(
        sample_str_set(any::<PunctPath>(), 256),
        BTreeSet::from([
            ".:".to_owned(),
            ".a".to_owned(),
            ":.".to_owned(),
            "::".to_owned(),
            ":a".to_owned(),
            "a.".to_owned(),
            "aa".to_owned(),
        ])
    );
    assert_eq!(
        sample_str_set(any::<SpacePath>(), 64),
        BTreeSet::from(["a a".to_owned(), "aaa".to_owned()])
    );
    assert_eq!(
        sample_str_set(normal_relative_path_strategy::<CrabNbspPath>(), 32),
        BTreeSet::from(["🦀\u{00a0}🦀".to_owned()])
    );
    assert_eq!(
        sample_str_set(str_domain_strategy_trimmed::<CrabNbspPath>(), 32),
        BTreeSet::from(["🦀\u{00a0}🦀".to_owned()])
    );
    assert_eq!(sample_str_set(any::<AsciiVertical>(), 32), BTreeSet::from(["\u{000b}".to_owned()]));
    assert_eq!(sample_str_set(any::<AsciiNbsp>(), 32), BTreeSet::from(["\u{00a0}".to_owned()]));
    assert_zero_rejects_and_valid_shrinks(
        any::<Refined<String, <Padded as DomainType>::Predicate>>(),
        128,
        |r| assert_eq!(r.as_inner(), "aa"),
    );
}

#[cfg(feature = "proptest")]
#[test]
fn public_string_and_path_samplers_cover_literals_slash_positions_and_upper_bounds() {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use verin::testing::{
        normal_relative_path_strategy, str_domain_strategy, str_domain_strategy_trimmed,
    };

    #[verin::domain(chars(1), bytes(2 | 3), each_char('x' | 'λ' | '猫'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MultiLit(String);

    #[verin::domain(normalize(trim), chars(1), bytes(2 | 3), each_char('x' | 'λ' | '猫'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedMultiLit(String);

    #[verin::domain(normal_relative_path, chars(4), each_char('a' | '/'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Slash4(String);

    #[verin::domain(normal_relative_path, chars(5), each_char('a' | '/'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Slash5(String);

    #[verin::domain(normal_relative_path, chars(3), each_char('a' | 'é' | '/'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MixedSlash3(String);

    #[verin::domain(chars(1..=66), each_char('a'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Len66(String);

    #[verin::domain(bytes(65 | 130), each_char('a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Discrete130(String);

    assert_eq!(
        sample_str_set(str_domain_strategy::<MultiLit>(), 64),
        BTreeSet::from(["λ".to_owned(), "猫".to_owned()])
    );
    assert_eq!(
        sample_str_set(str_domain_strategy_trimmed::<TrimmedMultiLit>(), 64),
        BTreeSet::from(["λ".to_owned(), "猫".to_owned()])
    );
    assert_eq!(
        sample_str_set(normal_relative_path_strategy::<Slash4>(), 128),
        BTreeSet::from(["a/aa".to_owned(), "aa/a".to_owned(), "aaaa".to_owned()])
    );
    assert_eq!(
        sample_str_set(any::<Slash5>(), 256),
        BTreeSet::from([
            "a/a/a".to_owned(),
            "a/aaa".to_owned(),
            "aa/aa".to_owned(),
            "aaa/a".to_owned(),
            "aaaaa".to_owned(),
        ])
    );
    let mixed = sample_str_set(any::<MixedSlash3>(), 256);
    for expected in ["a/a", "a/é", "é/a", "é/é"] {
        assert!(mixed.contains(expected), "missing {expected} in {mixed:?}");
    }
    assert!(sample_str_set(any::<Len66>(), 256).iter().any(|s| s.len() == 66));
    assert!(sample_str_set(any::<Discrete130>(), 128).iter().any(|s| s.len() == 130));
}

#[cfg(feature = "proptest")]
#[test]
fn with_lens_preserves_canonical_lengths_and_empty_plans_spend_zero_local_rejects() {
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, RngSeed, TestRunner};
    use verin::testing::{
        FloatSample, bounded_int_strategy, bounded_str_strategy,
        normal_relative_path_strategy_with_lens, str_domain_strategy_with_lens,
    };

    fn assert_direct_empty<T: core::fmt::Debug>(
        name: &str,
        res: Result<T, proptest::test_runner::Reason>,
    ) {
        let err = res.expect_err(name);
        assert_ne!(
            err.message(),
            "Too many local rejects",
            "{name} should fail directly instead of exhausting local rejects"
        );
    }

    #[verin::domain(normalize(trim), each_char(' ' | 'a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedText(String);

    #[verin::domain(normalize(trim_ascii), each_char(' ' | 'a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AsciiTrimmedText(String);

    #[verin::domain(normalize(trim), normal_relative_path, each_char(' ' | 'a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimmedPath(String);

    #[verin::domain(normalize(trim_ascii), normal_relative_path, each_char(' ' | 'a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AsciiTrimmedPath(String);

    #[verin::domain(normalize(trim), each_char(' ' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SpaceOrE(String);

    #[verin::domain(normalize(trim), each_char(' '))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AllSpaces(String);

    #[verin::domain(normalize(trim), chars(2), each_char('a' | '\u{00a0}'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NbspOrA(String);

    assert_zero_rejects_and_valid_shrinks(
        str_domain_strategy_with_lens::<TrimmedText>(&[2]),
        64,
        |v| {
            assert_eq!(v.as_inner().len(), 2);
        },
    );
    assert_zero_rejects_and_valid_shrinks(
        str_domain_strategy_with_lens::<AsciiTrimmedText>(&[2]),
        64,
        |v| assert_eq!(v.as_inner().len(), 2),
    );
    assert_zero_rejects_and_valid_shrinks(
        normal_relative_path_strategy_with_lens::<TrimmedPath>(&[2]),
        64,
        |v| assert_eq!(v.as_inner().len(), 2),
    );
    assert_zero_rejects_and_valid_shrinks(
        normal_relative_path_strategy_with_lens::<AsciiTrimmedPath>(&[2]),
        64,
        |v| assert_eq!(v.as_inner().len(), 2),
    );

    // Impossible canonical lengths and known-empty plans return Err directly with 0 local rejects.
    let mut runner = TestRunner::new(Config {
        max_local_rejects: 65_536,
        max_global_rejects: 0,
        rng_seed: RngSeed::Fixed(11),
        failure_persistence: None,
        ..Config::default()
    });
    assert_direct_empty(
        "SpaceOrE &[3]",
        str_domain_strategy_with_lens::<SpaceOrE>(&[3]).new_tree(&mut runner).map(|t| t.current()),
    );
    assert_direct_empty(
        "AllSpaces &[1, 2]",
        str_domain_strategy_with_lens::<AllSpaces>(&[1, 2])
            .new_tree(&mut runner)
            .map(|t| t.current()),
    );
    assert_direct_empty(
        "NbspOrA &[3]",
        str_domain_strategy_with_lens::<NbspOrA>(&[3]).new_tree(&mut runner).map(|t| t.current()),
    );
    assert_direct_empty(
        "empty int",
        bounded_int_strategy::<u8>(5, 3).new_tree(&mut runner).map(|t| t.current()),
    );
    assert_direct_empty(
        "empty ascii str",
        bounded_str_strategy(2, Some(2), 1, Some(1)).new_tree(&mut runner).map(|t| t.current()),
    );
    assert_direct_empty(
        "empty f64",
        f64::range_strategy(2.0, 1.0).new_tree(&mut runner).map(|t| t.current()),
    );
}

#[test]
#[allow(clippy::too_many_lines, clippy::option_option)]
fn json_schema_soundness_and_precision_regressions() {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use serde_json::json;

    let compile = |schema: schemars::Schema| jsonschema::validator_for(schema.as_value()).unwrap();

    // 1. Discrete ASCII lengths (GitOid rejects 41..=63; 2|4 rejects 3).
    #[verin::domain(bytes(40 | 64), each_char(ascii_hexdigit_lower))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GitOid(String);
    let oid_validator = compile(schemars::schema_for!(GitOid));
    assert!(oid_validator.is_valid(&json!("a".repeat(40))));
    assert!(oid_validator.is_valid(&json!("a".repeat(64))));
    for bad_len in 41..=63 {
        assert!(!oid_validator.is_valid(&json!("a".repeat(bad_len))));
    }

    #[verin::domain(bytes(2 | 4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoOrFour(String);
    let tf_validator = compile(schemars::schema_for!(TwoOrFour));
    assert!(tf_validator.is_valid(&json!("ab")));
    assert!(tf_validator.is_valid(&json!("abcd")));
    assert!(!tf_validator.is_valid(&json!("abc")));

    // 2. distinct_by without `wire_key_preserving` stays in-memory and does not emit false `uniqueItems: true`.
    fn f64_sign(x: &f64) -> &bool {
        if x.is_sign_negative() { &true } else { &false }
    }
    #[verin::domain(len(0..=4), distinct_by(f64_sign), no_proptest)]
    #[derive(Debug, Clone, PartialEq)]
    struct SignDistinct(Vec<f64>);
    let sd_validator = compile(schemars::schema_for!(SignDistinct));
    let sd_val = SignDistinct::try_new(vec![0.0, -0.0]).unwrap();
    assert_eq!(sd_val.as_inner().len(), 2);
    assert!(sd_validator.is_valid(&json!([0.0, -0.0])));

    // With `no_serde`, non-injective distinct carriers compile in-memory across
    // all feature sets and their JSON Schema omits `uniqueItems` so serialized
    // duplicates stay valid. Without `no_serde`, `WireInjective` rejects all
    // three at compile time (covered by `tests/ui/reject_distinct_*.rs`).
    {
        #[verin::domain(len(2..=2), distinct, no_serde, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[allow(clippy::option_option)]
        struct NestedNullDistinct(Vec<Option<Option<u8>>>);
        let nnd_validator = compile(schemars::schema_for!(NestedNullDistinct));
        assert!(NestedNullDistinct::try_new(vec![None, Some(None)]).is_ok());
        assert!(nnd_validator.is_valid(&json!([null, null])));

        #[verin::domain(len(2..=2), distinct, no_serde, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UnitOptDistinct(Vec<Option<()>>);
        let uod_validator = compile(schemars::schema_for!(UnitOptDistinct));
        assert!(UnitOptDistinct::try_new(vec![None, Some(())]).is_ok());
        assert!(uod_validator.is_valid(&json!([null, null])));

        // Transparent scalar struct with skipped tag: distinct in Rust Ord, equal in JSON (`[7, 7]`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
        struct TaggedScalar {
            n: u8,
            tag: u8,
        }
        impl schemars::JsonSchema for TaggedScalar {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed("TaggedScalar")
            }
            fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
                u8::json_schema(generator)
            }
        }
        #[verin::domain(len(2..=2), distinct, no_serde, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct TaggedDistinct(Vec<TaggedScalar>);
        let td_val = TaggedDistinct::try_new(vec![
            TaggedScalar { n: 7, tag: 0 },
            TaggedScalar { n: 7, tag: 1 },
        ])
        .unwrap();
        let tagged_validator = compile(schemars::schema_for!(TaggedDistinct));
        assert!(tagged_validator.is_valid(&json!([7, 7])));
        assert_eq!(td_val.as_inner().len(), 2);
    }

    // With `serde` enabled, wire-injective distinct collections (scalars, single-layer
    // `Option<NonNullWire>`, `#[verin::closed_set]`, and `#[verin::domain]`) satisfy
    // bidirectional typed serde round-trips AND JSON Schema validation.
    #[cfg(feature = "serde")]
    {
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum InjectiveTag {
            #[verin(wire = "alpha")]
            Alpha,
            #[verin(wire = "beta")]
            Beta,
        }

        #[verin::domain(bytes(1..=4), each_char(ascii_lowercase))]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct InjectiveSlug(String);

        #[verin::domain(len(0..=4), distinct, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UniqueOptBytes(Vec<Option<u8>>);

        #[verin::domain(len(0..=4), distinct, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UniqueTags(Vec<InjectiveTag>);

        #[verin::domain(len(0..=4), distinct, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UniqueSlugs(Vec<InjectiveSlug>);

        let opt_val = UniqueOptBytes::try_new(vec![None, Some(0), Some(7)]).unwrap();
        let opt_json = serde_json::to_string(&opt_val).unwrap();
        assert_eq!(opt_json, "[null,0,7]");
        let opt_back: UniqueOptBytes = serde_json::from_str(&opt_json).unwrap();
        assert_eq!(opt_back, opt_val);
        assert_eq!(serde_json::to_string(&opt_back).unwrap(), opt_json);
        assert!(serde_json::from_str::<UniqueOptBytes>("[null,null]").is_err());
        assert!(compile(schemars::schema_for!(UniqueOptBytes)).is_valid(&json!([null, 0, 7])));

        let tag_val = UniqueTags::try_new(vec![InjectiveTag::Alpha, InjectiveTag::Beta]).unwrap();
        let tag_json = serde_json::to_string(&tag_val).unwrap();
        assert_eq!(tag_json, r#"["alpha","beta"]"#);
        let tag_back: UniqueTags = serde_json::from_str(&tag_json).unwrap();
        assert_eq!(tag_back, tag_val);
        assert_eq!(serde_json::to_string(&tag_back).unwrap(), tag_json);
        assert!(serde_json::from_str::<UniqueTags>(r#"["alpha","alpha"]"#).is_err());
        assert!(compile(schemars::schema_for!(UniqueTags)).is_valid(&json!(["alpha", "beta"])));

        let slug_val = UniqueSlugs::try_new(vec![
            InjectiveSlug::try_new("a".to_owned()).unwrap(),
            InjectiveSlug::try_new("b".to_owned()).unwrap(),
        ])
        .unwrap();
        let slug_json = serde_json::to_string(&slug_val).unwrap();
        assert_eq!(slug_json, r#"["a","b"]"#);
        let slug_back: UniqueSlugs = serde_json::from_str(&slug_json).unwrap();
        assert_eq!(slug_back, slug_val);
        assert_eq!(serde_json::to_string(&slug_back).unwrap(), slug_json);
        assert!(serde_json::from_str::<UniqueSlugs>(r#"["a","a"]"#).is_err());
        assert!(compile(schemars::schema_for!(UniqueSlugs)).is_valid(&json!(["a", "b"])));

        // Wrapping an injective Vec in a length domain preserves `WireInjective` + `NonNullWire`.
        #[verin::domain(len(1..=4), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct WrappedBytes(Vec<u8>);

        #[verin::domain(len(0..=4), distinct, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UniqueWrappedBytes(Vec<WrappedBytes>);

        #[verin::domain(len(0..=4), distinct, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UniqueOptWrappedBytes(Vec<Option<WrappedBytes>>);

        let wb_val = UniqueWrappedBytes::try_new(vec![
            WrappedBytes::try_new(vec![1, 2]).unwrap(),
            WrappedBytes::try_new(vec![3]).unwrap(),
        ])
        .unwrap();
        let wb_json = serde_json::to_string(&wb_val).unwrap();
        assert_eq!(wb_json, "[[1,2],[3]]");
        let wb_back: UniqueWrappedBytes = serde_json::from_str(&wb_json).unwrap();
        assert_eq!(wb_back, wb_val);
        assert_eq!(serde_json::to_string(&wb_back).unwrap(), wb_json);
        assert!(serde_json::from_str::<UniqueWrappedBytes>("[[1],[1]]").is_err());

        let owb_val = UniqueOptWrappedBytes::try_new(vec![
            None,
            Some(WrappedBytes::try_new(vec![7]).unwrap()),
        ])
        .unwrap();
        let owb_json = serde_json::to_string(&owb_val).unwrap();
        assert_eq!(owb_json, "[null,[7]]");
        let owb_back: UniqueOptWrappedBytes = serde_json::from_str(&owb_json).unwrap();
        assert_eq!(owb_back, owb_val);
        assert_eq!(serde_json::to_string(&owb_back).unwrap(), owb_json);

        // Explicit `wire_key_preserving` opts projected `distinct_by` into serde round-tripping.
        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct KeyedRec {
            #[verin(1..=10)]
            id: u8,
            #[verin(bytes(1..=16))]
            label: String,
        }
        #[verin::domain(len(1..=4), distinct_by(KeyedRec::id, wire_key_preserving), no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        struct KeyedRecs(Vec<KeyedRec>);

        let kr_val = KeyedRecs::try_new(vec![
            KeyedRec::try_new(1, "a".to_owned()).unwrap(),
            KeyedRec::try_new(2, "b".to_owned()).unwrap(),
        ])
        .unwrap();
        let kr_json = serde_json::to_string(&kr_val).unwrap();
        let kr_back: KeyedRecs = serde_json::from_str(&kr_json).unwrap();
        assert_eq!(kr_back, kr_val);
        assert_eq!(serde_json::to_string(&kr_back).unwrap(), kr_json);
        assert!(
            serde_json::from_str::<KeyedRecs>(r#"[{"id":1,"label":"a"},{"id":1,"label":"b"}]"#)
                .is_err()
        );

        // All four supported string carriers serialize identically via `StrRule` + `SerializeRule`.
        let owned_s =
            verin::Refined::<String, verin::StrRule<verin::NonEmpty>>::try_new("hello".to_owned())
                .unwrap();
        let view_s = owned_s.as_str_refined();
        let borrowed_s =
            verin::Refined::<&str, verin::StrRule<verin::NonEmpty>>::try_new("hello").unwrap();
        let boxed_s = verin::Refined::<Box<str>, verin::StrRule<verin::NonEmpty>>::try_new(
            Box::from("hello"),
        )
        .unwrap();
        let cow_s =
            verin::Refined::<std::borrow::Cow<'_, str>, verin::StrRule<verin::NonEmpty>>::try_new(
                std::borrow::Cow::Borrowed("hello"),
            )
            .unwrap();
        for encoded in [
            serde_json::to_string(&owned_s).unwrap(),
            serde_json::to_string(&view_s).unwrap(),
            serde_json::to_string(&borrowed_s).unwrap(),
            serde_json::to_string(&boxed_s).unwrap(),
            serde_json::to_string(&cow_s).unwrap(),
        ] {
            assert_eq!(encoded, r#""hello""#);
        }

        // Lossless IP/SocketAddrV4 carriers remain `NonNullWire` (while `SocketAddrV6`/`SocketAddr` are excluded).
        fn assert_non_null_wire<T: verin::NonNullWire>() {}
        assert_non_null_wire::<std::net::IpAddr>();
        assert_non_null_wire::<std::net::Ipv4Addr>();
        assert_non_null_wire::<std::net::Ipv6Addr>();
        assert_non_null_wire::<std::net::SocketAddrV4>();
    }

    // Discrete ASCII lengths combined with normal_relative_path must not erase minLength 1.
    #[verin::domain(normal_relative_path, bytes(0 | 2), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PathZeroOrTwo(String);
    let pzt_validator = compile(schemars::schema_for!(PathZeroOrTwo));
    assert!(PathZeroOrTwo::try_new(String::new()).is_err());
    assert!(PathZeroOrTwo::try_new("ab".to_owned()).is_ok());
    assert!(!pzt_validator.is_valid(&json!("")));
    assert!(pzt_validator.is_valid(&json!("ab")));

    // 3. UTF-8 byte bounds preserve sound char-count envelope and ASCII deduction.
    #[verin::domain(bytes(2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoBytes(String);
    let two_bytes_validator = compile(schemars::schema_for!(TwoBytes));
    assert!(two_bytes_validator.is_valid(&json!("ab")));
    assert!(two_bytes_validator.is_valid(&json!("é")));
    assert!(!two_bytes_validator.is_valid(&json!("")));
    assert!(!two_bytes_validator.is_valid(&json!("abc")));

    #[verin::domain(chars(2), bytes(2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoCharsTwoBytes(String);
    let tctb_validator = compile(schemars::schema_for!(TwoCharsTwoBytes));
    assert!(tctb_validator.is_valid(&json!("ab")));
    assert!(!tctb_validator.is_valid(&json!("éa")));

    // 4. Mixed and non-ASCII-only literal sets preserve ASCII exclusions.
    #[verin::domain(chars(1), each_char('a' | 'é'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MixedAOrE(String);
    let mixed_validator = compile(schemars::schema_for!(MixedAOrE));
    assert!(mixed_validator.is_valid(&json!("a")));
    assert!(mixed_validator.is_valid(&json!("é")));
    assert!(!mixed_validator.is_valid(&json!("z")));

    #[verin::domain(chars(1), each_char('é' | 'λ'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonAsciiOnly(String);
    let nao_validator = compile(schemars::schema_for!(NonAsciiOnly));
    assert!(nao_validator.is_valid(&json!("é")));
    assert!(!nao_validator.is_valid(&json!("z")));

    // 5. Duration domain schema accepts only canonical {secs, nanos} with nanos < 1_000_000_000.
    #[verin::domain(1s..=60s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Timeout(Duration);
    let dur_validator = compile(schemars::schema_for!(Timeout));
    assert!(dur_validator.is_valid(&json!({"secs": 5, "nanos": 0})));
    assert!(dur_validator.is_valid(&json!({"secs": 5, "nanos": 999_999_999})));
    assert!(!dur_validator.is_valid(&json!({"secs": 0, "nanos": 1_000_000_000})));
    assert!(!dur_validator.is_valid(&json!([5, 0])));
    assert!(!dur_validator.is_valid(&json!(null)));
    assert!(!dur_validator.is_valid(&json!({})));
    assert!(!dur_validator.is_valid(&json!(5)));
    assert!(!dur_validator.is_valid(&json!({"secs": 5, "nanos": 0, "extra": 1})));

    // 6. Decimal domain schema accepts strings and numbers, rejects bool/null/{}/[].
    #[cfg(feature = "decimal")]
    {
        #[verin::domain(0.00..=100.00, max_scale = 2)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct Price(rust_decimal::Decimal);
        let dec_validator = compile(schemars::schema_for!(Price));
        assert!(dec_validator.is_valid(&json!("12.34")));
        assert!(dec_validator.is_valid(&json!(12.34)));
        assert!(!dec_validator.is_valid(&json!(true)));
        assert!(!dec_validator.is_valid(&json!(null)));
        assert!(!dec_validator.is_valid(&json!({})));
        assert!(!dec_validator.is_valid(&json!([])));
    }

    // 7. Singleton date fields emit exact `"const"` across 4-digit, year-0, negative, and >9999 years.
    #[cfg(feature = "chrono")]
    {
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SingletonDates {
            #[verin(2025-06-15..=2025-06-15)]
            mid: chrono::NaiveDate,
            #[verin(0000-01-01..=0000-01-01)]
            zero: chrono::NaiveDate,
            #[verin(-0001-12-31..=-0001-12-31)]
            neg: chrono::NaiveDate,
            #[verin(+10000-01-01..=+10000-01-01)]
            ext: chrono::NaiveDate,
        }
        let sd_model_validator = compile(schemars::schema_for!(SingletonDates));
        assert!(sd_model_validator.is_valid(&json!({
            "mid": "2025-06-15",
            "zero": "0000-01-01",
            "neg": "-0001-12-31",
            "ext": "+10000-01-01"
        })));
        assert!(!sd_model_validator.is_valid(&json!({
            "mid": "2025-06-16",
            "zero": "0000-01-01",
            "neg": "-0001-12-31",
            "ext": "+10000-01-01"
        })));
        assert!(!sd_model_validator.is_valid(&json!({
            "mid": "2025-06-15",
            "zero": "0000-01-02",
            "neg": "-0001-12-31",
            "ext": "+10000-01-01"
        })));
        assert!(!sd_model_validator.is_valid(&json!({
            "mid": "2025-06-15",
            "zero": "0000-01-01",
            "neg": "-0001-12-30",
            "ext": "+10000-01-01"
        })));
    }

    // 8. Map `propertyNames` retains string key lengths/patterns/URL bounds, exact numeric key
    // ranges (including u8 rejecting "256"), non-string-keyable Duration keys, and recursive keys.
    #[verin::domain(chars(2), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct TwoLetterKey(String);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoLetterMap(BTreeMap<TwoLetterKey, u8>);

    #[cfg(feature = "url")]
    {
        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct UrlKey(url::Url);

        #[verin::domain(len_entries(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UrlKeyMap(BTreeMap<UrlKey, u8>);

        let urlm_validator = compile(schemars::schema_for!(UrlKeyMap));
        assert!(urlm_validator.is_valid(&json!({"https://example.com": 1})));
        let overlong_url = format!("https://example.com/{}", "a".repeat(2029));
        assert_eq!(overlong_url.len(), 2049);
        assert!(!urlm_validator.is_valid(&json!({ overlong_url: 1 })));
    }

    #[verin::domain(1..=3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct SeatKey(u8);

    #[verin::domain(len_entries(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SeatMap(BTreeMap<SeatKey, u8>);

    #[verin::domain(-1..=1)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct SignedKey(i8);

    #[verin::domain(len_entries(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SignedMap(BTreeMap<SignedKey, u8>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RawU8Map(BTreeMap<u8, u8>);

    #[verin::domain(len_entries(0..=2), no_proptest, no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DurationKeyMap(BTreeMap<Timeout, u8>);

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct RecursiveKeyNode {
        #[verin(len_entries(0..=2))]
        children: BTreeMap<RecursiveKeyNode, u8>,
    }

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct NestedRecursiveKeyNode {
        #[verin(len_entries(0..=2))]
        children: BTreeMap<u8, BTreeMap<NestedRecursiveKeyNode, u8>>,
    }

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct UnconstrainedRecursiveMapNode {
        #[verin(1..=10)]
        id: u8,
        children: BTreeMap<UnconstrainedRecursiveMapNode, u8>,
    }

    #[verin::domain(len_entries(0..=2), no_proptest, no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ResultKeyMap(BTreeMap<Result<u8, u8>, u8>);

    // Caller constants named like internal map schema vars must not collide with macro output.
    #[allow(non_upper_case_globals, dead_code)]
    const __verin_key_schema: u8 = 1;
    #[allow(non_upper_case_globals, dead_code)]
    const __verin_val_schema: u8 = 2;
    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConstShadowSafeMap(BTreeMap<u8, u8>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct KeyedModel {
        #[verin(len_entries(1..=4))]
        letters: BTreeMap<TwoLetterKey, u8>,
        #[verin(len_entries(1..=3))]
        seats: BTreeMap<SeatKey, u8>,
    }

    let tlm_validator = compile(schemars::schema_for!(TwoLetterMap));
    assert!(tlm_validator.is_valid(&json!({"ab": 1})));
    assert!(!tlm_validator.is_valid(&json!({"": 1})));
    assert!(!tlm_validator.is_valid(&json!({"a": 1})));
    assert!(!tlm_validator.is_valid(&json!({"abc": 1})));
    assert!(!tlm_validator.is_valid(&json!({"AB": 1})));

    let seat_validator = compile(schemars::schema_for!(SeatMap));
    assert!(seat_validator.is_valid(&json!({"1": 1, "3": 2})));
    for bad in ["-1", "0", "4", "255", "256", "01"] {
        assert!(!seat_validator.is_valid(&json!({ bad: 1 })));
    }

    let signed_validator = compile(schemars::schema_for!(SignedMap));
    assert!(signed_validator.is_valid(&json!({"-1": 1, "0": 2, "1": 3})));
    assert!(!signed_validator.is_valid(&json!({"-2": 1})));
    assert!(!signed_validator.is_valid(&json!({"2": 1})));

    let u8_validator = compile(schemars::schema_for!(RawU8Map));
    assert!(u8_validator.is_valid(&json!({"0": 1, "42": 2, "255": 3})));
    assert!(!u8_validator.is_valid(&json!({"256": 1})));
    assert!(!u8_validator.is_valid(&json!({"01": 1})));
    assert!(!u8_validator.is_valid(&json!({"-1": 1})));

    let dkm_validator = compile(schemars::schema_for!(DurationKeyMap));
    assert!(dkm_validator.is_valid(&json!({})));
    assert!(!dkm_validator.is_valid(&json!({"5": 1})));

    // Direct, nested, and unconstrained recursive map keys terminate cleanly without stack overflow.
    let rec_validator = compile(schemars::schema_for!(RecursiveKeyNode));
    assert!(rec_validator.is_valid(&json!({"children": {}})));
    assert!(!rec_validator.is_valid(&json!({"children": {"k": 1}})));

    let nested_rec_validator = compile(schemars::schema_for!(NestedRecursiveKeyNode));
    assert!(nested_rec_validator.is_valid(&json!({"children": {"1": {}}})));

    let uncon_rec_validator = compile(schemars::schema_for!(UnconstrainedRecursiveMapNode));
    assert!(uncon_rec_validator.is_valid(&json!({"id": 1, "children": {}})));

    let res_key_validator = compile(schemars::schema_for!(ResultKeyMap));
    assert!(res_key_validator.is_valid(&json!({})));
    assert!(!res_key_validator.is_valid(&json!({"Ok": 1})));

    let shadow_map_validator = compile(schemars::schema_for!(ConstShadowSafeMap));
    assert!(shadow_map_validator.is_valid(&json!({"0": 1})));

    let km_validator = compile(schemars::schema_for!(KeyedModel));
    assert!(km_validator.is_valid(&json!({"letters": {"ab": 1}, "seats": {"2": 1}})));
    assert!(!km_validator.is_valid(&json!({"letters": {"a": 1}, "seats": {"2": 1}})));
    assert!(!km_validator.is_valid(&json!({"letters": {"ab": 1}, "seats": {"4": 1}})));

    // Collection-domain recursion through inline `BTreeMap` keys terminates cleanly.
    #[verin::domain(len(0..=2), no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct Forest(Vec<BTreeMap<Forest, u8>>);

    #[verin::domain(len_entries(0..=2), no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct Tree(BTreeMap<u8, BTreeMap<Tree, u8>>);

    let forest_validator = compile(schemars::schema_for!(Forest));
    assert!(forest_validator.is_valid(&json!([])));
    assert!(forest_validator.is_valid(&json!([{}])));

    let tree_validator = compile(schemars::schema_for!(Tree));
    assert!(tree_validator.is_valid(&json!({})));
    assert!(tree_validator.is_valid(&json!({"1": {}})));

    // Direct map-key visit of a recursive model followed by a `$defs` field
    // backfills `$defs["BackfillNode"]` with its concrete object schema rather
    // than leaving `{"$ref": "#/$defs/BackfillNode"}`.
    #[verin::model(no_proptest)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct BackfillNode {
        #[verin(1..=10)]
        id: u8,
        children: Vec<BackfillNode>,
    }

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq)]
    struct BackfillParent {
        keys: BTreeMap<BackfillNode, u8>,
        #[verin(1..=10)]
        id: u8,
        node: BackfillNode,
    }

    let parent_schema = schemars::schema_for!(BackfillParent);
    let parent_json = serde_json::to_value(&parent_schema).unwrap();
    let parent_validator = compile(parent_schema);
    assert_eq!(parent_json["$defs"]["BackfillNode"]["type"], json!("object"));
    assert!(parent_validator.is_valid(&json!({
        "keys": {},
        "id": 1,
        "node": { "id": 2, "children": [{ "id": 3, "children": [] }] }
    })));
    assert!(!parent_validator.is_valid(&json!({
        "keys": {},
        "id": 1,
        "node": { "id": 0, "children": [] }
    })));

    // A non-inline user key whose schema is `true` must NOT be misclassified as
    // an active model sentinel inside a constrained model map.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    #[cfg_attr(feature = "serde", serde(transparent))]
    struct TrueSchemaKey(u8);

    impl schemars::JsonSchema for TrueSchemaKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("TrueSchemaKey")
        }

        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::Schema::from(true)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrueKeyModel {
        #[verin(len_entries(0..=2))]
        items: BTreeMap<TrueSchemaKey, u8>,
    }

    let true_key_validator = compile(schemars::schema_for!(TrueKeyModel));
    assert!(true_key_validator.is_valid(&json!({"items": {"7": 1}})));
    #[cfg(feature = "serde")]
    {
        let parsed: TrueKeyModel = serde_json::from_str(r#"{"items":{"7":1}}"#).unwrap();
        let encoded = serde_json::to_string(&parsed).unwrap();
        assert_eq!(serde_json::from_str::<TrueKeyModel>(&encoded).unwrap(), parsed);
    }

    // `NonZeroI8` and `NonZeroU32` map keys preserve zero exclusion in `propertyNames`.
    #[verin::domain(len_entries(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonZeroI8Map(BTreeMap<core::num::NonZeroI8, u8>);

    #[verin::domain(len_entries(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonZeroU32Map(BTreeMap<core::num::NonZeroU32, u8>);

    let nzi8_validator = compile(schemars::schema_for!(NonZeroI8Map));
    assert!(nzi8_validator.is_valid(&json!({"-128": 1, "-1": 2, "1": 3, "127": 4})));
    assert!(!nzi8_validator.is_valid(&json!({"0": 1})));
    assert!(!nzi8_validator.is_valid(&json!({"128": 1})));

    let nzu32_validator = compile(schemars::schema_for!(NonZeroU32Map));
    assert!(nzu32_validator.is_valid(&json!({"1": 1, "4294967295": 2})));
    assert!(!nzu32_validator.is_valid(&json!({"0": 1})));
    assert!(!nzu32_validator.is_valid(&json!({"-1": 1})));
    #[cfg(feature = "serde")]
    {
        let nzi8: NonZeroI8Map =
            serde_json::from_str(r#"{"-128":1,"-1":2,"1":3,"127":4}"#).unwrap();
        let nzi8_json = serde_json::to_string(&nzi8).unwrap();
        assert_eq!(serde_json::from_str::<NonZeroI8Map>(&nzi8_json).unwrap(), nzi8);
        assert!(serde_json::from_str::<NonZeroI8Map>(r#"{"0":1}"#).is_err());

        let nzu32: NonZeroU32Map = serde_json::from_str(r#"{"1":1,"4294967295":2}"#).unwrap();
        let nzu32_json = serde_json::to_string(&nzu32).unwrap();
        assert_eq!(serde_json::from_str::<NonZeroU32Map>(&nzu32_json).unwrap(), nzu32);
        assert!(serde_json::from_str::<NonZeroU32Map>(r#"{"0":1}"#).is_err());
    }
}

#[cfg(feature = "serde")]
mod embedded_nodes {
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct Node {
        keys: BTreeMap<Node, bool>,
        children: Vec<Node>,
    }

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct Reversed {
        children: Vec<Reversed>,
        keys: BTreeMap<Reversed, bool>,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Simple {
        children: Vec<Simple>,
    }

    #[derive(serde::Deserialize, serde::Serialize)]
    struct Parent<T, const DIRECT: bool> {
        node: T,
    }

    impl<T: JsonSchema, const DIRECT: bool> JsonSchema for Parent<T, DIRECT> {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            "Parent".into()
        }
        fn json_schema(g: &mut SchemaGenerator) -> Schema {
            let node = if DIRECT { T::json_schema(g) } else { g.subschema_for::<T>() };
            schemars::json_schema!({
                "type": "object",
                "required": ["node"],
                "properties": {"node": node}
            })
        }
    }

    fn build_wire(valid: bool, depth: u8, leaf: &Value) -> Value {
        let mut child = if valid { leaf.clone() } else { json!({"node": leaf}) };
        for _ in 0..depth {
            let mut parent = leaf.clone();
            parent["children"] = json!([child]);
            child = parent;
        }
        json!({"node": child})
    }

    fn check_schema<P: JsonSchema>(inline: bool, depth: u8, leaf: &Value) {
        let schema: Value = schemars::generate::SchemaSettings::default()
            .with(|s| s.inline_subschemas = inline)
            .into_generator()
            .into_root_schema_for::<P>()
            .into();
        let validator = jsonschema::validator_for(&schema).unwrap();

        for valid in [true, false] {
            let wire = build_wire(valid, depth, leaf);
            assert_eq!(validator.is_valid(&wire), valid, "{schema}");
        }
    }

    fn check<P: JsonSchema + serde::de::DeserializeOwned + serde::Serialize>(
        inline: bool,
        depth: u8,
        leaf: &Value,
    ) {
        check_schema::<P>(inline, depth, leaf);
        for valid in [true, false] {
            let wire = build_wire(valid, depth, leaf);
            let typed = serde_json::from_str::<P>(&wire.to_string());
            assert_eq!(typed.is_ok(), valid);
            if let Ok(value) = typed {
                assert_eq!(serde_json::to_value(value).unwrap(), wire);
            }
        }
    }

    fn modes(inline: bool, depth: u8) {
        let leaf = json!({"children": []});
        check::<Parent<Simple, false>>(inline, depth, &leaf);
        check::<Parent<Simple, true>>(inline, depth, &leaf);
        let leaf = json!({"keys": {}, "children": []});
        check_schema::<Parent<Node, false>>(inline, depth, &leaf);
        check_schema::<Parent<Reversed, false>>(inline, depth, &leaf);
        check_schema::<Parent<Node, true>>(inline, depth, &leaf);
        check_schema::<Parent<Reversed, true>>(inline, depth, &leaf);
    }

    mod tests {
        mod model_schema_guarded {
            use super::super::*;

            #[test]
            fn fixed_cases() {
                for inline in [false, true] {
                    modes(inline, 1);
                }
            }
        }
    }

    mod proptests {
        mod model_schema_guarded {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(proptest::bool::ANY, 1u8..=5), |case| {
                        modes(case.0, case.1);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn recursive_schema_identity_and_custom_definitions_path() {
    mod inner {
        #[verin::model(no_proptest)]
        #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
        pub struct Node {
            #[verin(1..=10)]
            id: u8,
            children: Vec<Node>,
        }
    }

    macro_rules! holder {
        ($name:ident) => {
            #[verin::model(no_proptest, no_serde)]
            #[derive(Debug, Eq, PartialEq)]
            struct $name {
                keys: BTreeMap<inner::Node, u8>,
                #[verin(1..=10)]
                id: u8,
                node: inner::Node,
            }
        };
    }
    holder!(Node);
    holder!(Node2);
    holder!(Parent);

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq)]
    struct Earlier {
        node: inner::Node,
        #[verin(1..=10)]
        id: u8,
        keys: BTreeMap<inner::Node, u8>,
    }

    #[verin::domain(2..=4, no_proptest)]
    #[derive(Debug, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
    struct SmallKey(u8);

    #[verin::domain(len_entries(0..=4), no_proptest)]
    #[derive(Debug, Eq, PartialEq)]
    struct SmallMap(BTreeMap<SmallKey, u8>);

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct RecMap {
        #[verin(len_entries(0..=2))]
        children: BTreeMap<RecMap, u8>,
    }

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Eq, PartialEq)]
    struct RecParent {
        #[verin(len(0..=2))]
        children: Vec<RecMap>,
    }

    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    #[derive(Debug, PartialEq)]
    enum CollidingNever {}

    impl schemars::JsonSchema for CollidingNever {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("Node")
        }
        fn schema_id() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("schema_and_proptest::CollidingNever")
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::Schema::from(false)
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    enum RecEnumKey {
        Leaf,
        Branch(RecEnumChildren),
    }

    impl schemars::JsonSchema for RecEnumKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("RecEnumKey")
        }
        fn schema_id() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("schema_and_proptest::RecEnumKey")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let branch_sub = generator.subschema_for::<RecEnumChildren>();
            schemars::Schema::try_from(json!({
                "oneOf": [
                    { "type": "string", "const": "Leaf" },
                    {
                        "type": "object",
                        "properties": { "Branch": branch_sub },
                        "additionalProperties": false,
                        "required": ["Branch"]
                    }
                ]
            }))
            .unwrap()
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct RecEnumChildren {
        #[verin(len_entries(0..=2))]
        items: std::collections::BTreeMap<RecEnumKey, u8>,
    }

    fn check_all_paths<T: schemars::JsonSchema>(pos: &serde_json::Value, neg: &serde_json::Value) {
        for (draft7, path) in
            [(false, "/$defs"), (false, "/components/schemas"), (true, "/definitions")]
        {
            let mut settings = if draft7 {
                schemars::generate::SchemaSettings::draft07()
            } else {
                schemars::generate::SchemaSettings::draft2020_12()
            };
            settings.definitions_path = path.into();
            let schema = settings.into_generator().into_root_schema_for::<T>();
            let raw_schema = serde_json::to_value(&schema).unwrap();
            let validator = jsonschema::validator_for(&raw_schema).unwrap();
            assert!(validator.is_valid(pos), "expected valid at {path}: {raw_schema}");
            assert!(!validator.is_valid(neg), "expected invalid at {path}: {raw_schema}");
        }
    }

    #[cfg(feature = "serde")]
    fn check_serde_and_paths<
        T: schemars::JsonSchema
            + serde::Serialize
            + serde::de::DeserializeOwned
            + core::fmt::Debug
            + PartialEq,
    >(
        pos: &serde_json::Value,
        neg: &serde_json::Value,
    ) {
        let v: T = serde_json::from_value(pos.clone()).unwrap();
        let wire = serde_json::to_string(&v).unwrap();
        assert_eq!(&serde_json::from_str::<serde_json::Value>(&wire).unwrap(), pos);
        assert_eq!(serde_json::from_str::<T>(&wire).unwrap(), v);
        assert!(serde_json::from_value::<T>(neg.clone()).is_err());
        check_all_paths::<T>(pos, neg);
    }

    #[cfg(not(feature = "serde"))]
    fn check_serde_and_paths<T: schemars::JsonSchema>(
        pos: &serde_json::Value,
        neg: &serde_json::Value,
    ) {
        check_all_paths::<T>(pos, neg);
    }

    let ok = json!({"keys":{},"id":1,"node":{"id":2,"children":[{"id":3,"children":[]}]}});
    let mut bad = ok.clone();
    bad["node"]["id"] = json!(0);

    check_all_paths::<Parent>(&ok, &bad);
    check_all_paths::<Earlier>(&ok, &bad);
    let ok_list = json!([ok]);
    let bad_list = json!([bad]);
    check_all_paths::<Vec<Parent>>(&ok_list, &bad_list);
    check_all_paths::<Vec<Node>>(&ok_list, &bad_list);
    check_all_paths::<Vec<Node2>>(&ok_list, &bad_list);
    check_all_paths::<(Vec<CollidingNever>, Parent)>(&json!([[], ok]), &json!([[], bad]));
    check_all_paths::<(Parent, Vec<CollidingNever>)>(&json!([ok, []]), &json!([bad, []]));
    check_serde_and_paths::<SmallMap>(&json!({"2": 3}), &json!({"8": 3}));

    let rec_empty = json!({"children":{}});
    let rec_nonempty = json!({"children":{"k":1}});
    check_all_paths::<RecMap>(&rec_empty, &rec_nonempty);
    check_all_paths::<Vec<RecMap>>(&json!([rec_empty]), &json!([rec_nonempty]));
    check_all_paths::<RecParent>(
        &json!({"children":[{"children":{}}]}),
        &json!({"children":[{"children":{"k":1}}]}),
    );

    // Exercise both recursive key variants in memory at the two-entry limit.
    let empty_children = RecEnumChildren::try_new(BTreeMap::new()).unwrap();
    let two_entries =
        BTreeMap::from([(RecEnumKey::Leaf, 1), (RecEnumKey::Branch(empty_children), 2)]);
    let rec_children = RecEnumChildren::try_new(two_entries).unwrap();
    assert_eq!(rec_children.items().len(), 2);

    // Recursive enum key rooted at BOTH `RecEnumKey` and `RecEnumChildren`:
    // valid unit key `"Leaf"` and valid empty map must pass BOTH serde and JSON Schema;
    // unknown key `"Bad"` must fail serde; overflowing `maxProperties: 2` fails both.
    let overflow_items = json!({"a": 1, "b": 2, "c": 3});
    check_serde_and_paths::<RecEnumKey>(
        &json!({"Branch":{"items":{"Leaf":1}}}),
        &json!({"Branch":{"items":overflow_items}}),
    );
    check_serde_and_paths::<RecEnumKey>(
        &json!({"Branch":{"items":{}}}),
        &json!({"Branch":{"items":overflow_items}}),
    );
    check_serde_and_paths::<RecEnumChildren>(
        &json!({"items":{"Leaf":1}}),
        &json!({"items":overflow_items}),
    );
    check_serde_and_paths::<RecEnumChildren>(
        &json!({"items":{}}),
        &json!({"items":overflow_items}),
    );
    #[cfg(feature = "serde")]
    {
        assert!(
            serde_json::from_value::<RecEnumKey>(json!({"Branch":{"items":{"Bad":1}}})).is_err()
        );
        assert!(serde_json::from_value::<RecEnumChildren>(json!({"items":{"Bad":1}})).is_err());
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn f32_non_dyadic_bounds_match_in_both_derived_and_public_schema_bridge() {
    #[verin::domain(0.1..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct RatioLo(f32);

    #[verin::domain(0.0..=0.7)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct RatioHi(f32);

    #[verin::domain(-1.0..=-0.1)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct RatioNegHi(f32);

    let lo = RatioLo::try_new(0.1_f32).unwrap();
    let lo_json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&lo).unwrap()).unwrap();
    let hi = RatioHi::try_new(0.7_f32).unwrap();
    let hi_json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&hi).unwrap()).unwrap();
    let neg_hi = RatioNegHi::try_new(-0.1_f32).unwrap();
    let neg_hi_json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&neg_hi).unwrap()).unwrap();

    for (raw_schema, val, bad_val) in [
        (
            serde_json::to_value(schemars::schema_for!(RatioLo)).unwrap(),
            &lo_json,
            serde_json::json!(0.05),
        ),
        (
            serde_json::to_value(verin::schema_to_schemars(&RatioLo::schema())).unwrap(),
            &lo_json,
            serde_json::json!(0.05),
        ),
        (
            serde_json::to_value(schemars::schema_for!(RatioHi)).unwrap(),
            &hi_json,
            serde_json::json!(0.8),
        ),
        (
            serde_json::to_value(verin::schema_to_schemars(&RatioHi::schema())).unwrap(),
            &hi_json,
            serde_json::json!(0.8),
        ),
        (
            serde_json::to_value(schemars::schema_for!(RatioNegHi)).unwrap(),
            &neg_hi_json,
            serde_json::json!(-0.05),
        ),
        (
            serde_json::to_value(verin::schema_to_schemars(&RatioNegHi::schema())).unwrap(),
            &neg_hi_json,
            serde_json::json!(-0.05),
        ),
    ] {
        let validator = jsonschema::validator_for(&raw_schema).unwrap();
        assert!(validator.is_valid(val), "expected {val} valid against {raw_schema}");
        assert!(!validator.is_valid(&bad_val), "expected {bad_val} invalid against {raw_schema}");
    }
}

#[cfg(feature = "proptest")]
#[test]
fn string_sample_hints_preserve_literals_trim_mode_and_trimmed_path_lookahead() {
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, RngSeed, TestRunner};
    use verin::testing::{
        str_domain_strategy, str_domain_strategy_from_pred, str_domain_strategy_trimmed,
    };

    #[verin::domain(chars(1), bytes(3), each_char('x' | '猫'), predicate(verin::NonEmpty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Cat(String);

    #[verin::domain(normalize(trim_ascii), chars(1), each_char('\x0b'), predicate(verin::NonEmpty))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Vt(String);

    #[verin::domain(normalize(trim), normal_relative_path, chars(5), each_char(' ' | '.' | '/'))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimDotPath(String);

    #[verin::domain(
        normalize(trim),
        normal_relative_path,
        chars(4),
        bytes(5),
        each_char(' ' | '.' | '/' | 'é')
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MbTrimPath(String);

    assert_eq!(Cat::try_new("猫".to_string()).unwrap().as_str(), "猫");
    assert_eq!(Vt::try_new("\x0b".to_string()).unwrap().as_str(), "\x0b");
    assert_eq!(TrimDotPath::try_new(". / .".to_string()).unwrap().as_str(), ". / .");
    assert_eq!(MbTrimPath::try_new("é/ .".to_string()).unwrap().as_str(), "é/ .");

    for seed in 1_u64..=64 {
        let mut runner = TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(seed),
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        });
        assert_eq!(
            str_domain_strategy::<Cat>().new_tree(&mut runner).unwrap().current().as_str(),
            "猫"
        );
        assert_eq!(
            str_domain_strategy_trimmed::<Cat>().new_tree(&mut runner).unwrap().current().as_str(),
            "猫"
        );
        assert_eq!(
            str_domain_strategy_from_pred::<Cat>(false)
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .as_str(),
            "猫"
        );
        assert_eq!(
            str_domain_strategy::<Vt>().new_tree(&mut runner).unwrap().current().as_str(),
            "\x0b"
        );
        assert_eq!(
            str_domain_strategy_trimmed::<Vt>().new_tree(&mut runner).unwrap().current().as_str(),
            "\x0b"
        );
        assert_eq!(
            str_domain_strategy_from_pred::<Vt>(true)
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .as_str(),
            "\x0b"
        );
        let mut path_tree =
            proptest::arbitrary::any::<TrimDotPath>().new_tree(&mut runner).unwrap();
        assert_eq!(path_tree.current().as_str().chars().count(), 5);
        while path_tree.simplify() {
            assert_eq!(path_tree.current().as_str().chars().count(), 5);
        }
        let mb_tree = proptest::arbitrary::any::<MbTrimPath>().new_tree(&mut runner).unwrap();
        assert_eq!(mb_tree.current().as_str().chars().count(), 4);
        assert_eq!(mb_tree.current().as_str().len(), 5);
    }
}

#[cfg(feature = "serde")]
mod recursive_keys {
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde_json::{Value, json};
    use std::{borrow::Cow, collections::BTreeMap};

    #[derive(
        Debug,
        Clone,
        Eq,
        Ord,
        PartialEq,
        PartialOrd,
        serde::Serialize,
        serde::Deserialize,
        verin::Value,
    )]
    #[serde(transparent)]
    struct Alias<T>(T);

    impl<T: JsonSchema> JsonSchema for Alias<T> {
        fn schema_name() -> Cow<'static, str> {
            format!("Alias_{}", T::schema_name()).into()
        }
        fn json_schema(g: &mut SchemaGenerator) -> Schema {
            g.subschema_for::<T>()
        }
    }

    macro_rules! tree {
        ($name:ident, $key:ty, $union:literal, $second:tt) => {
            mod $name {
                use super::*;

                #[derive(
                    Debug,
                    Clone,
                    Eq,
                    Ord,
                    PartialEq,
                    PartialOrd,
                    serde::Serialize,
                    serde::Deserialize,
                    verin::Value,
                )]
                pub(super) enum Key {
                    Leaf,
                    Bud,
                    Branch(Branches),
                }

                impl JsonSchema for Key {
                    fn schema_name() -> Cow<'static, str> {
                        "Key".into()
                    }

                    fn json_schema(g: &mut SchemaGenerator) -> Schema {
                        let branch = g.subschema_for::<Branches>();
                        schemars::json_schema!({
                            $union: [
                                {"type": "string", "const": "Leaf"},
                                $second,
                                {"type": "object", "required": ["Branch"],
                                 "properties": {"Branch": branch}}
                            ]
                        })
                    }
                }

                #[verin::domain(len_entries(0..=2), no_proptest)]
                #[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
                pub(super) struct Branches(BTreeMap<$key, u8>);

                pub(super) fn orders(inline: bool, name: &str) {
                    let map = json!({(name): 1});
                    check_pair::<(Key, Branches)>(
                        inline,
                        &json!(["Leaf", map]),
                        matches!(name, "Leaf" | "Bud"),
                    );
                    check_pair::<(Branches, Key)>(
                        inline,
                        &json!([map, "Leaf"]),
                        matches!(name, "Leaf" | "Bud"),
                    );
                }

                pub(super) fn empty_branch() {
                    let branch = serde_json::from_str::<Branches>("{}").unwrap();
                    assert!(branch.is_empty());
                    assert_eq!(branch.len(), 0);
                }
            }
        };
    }

    tree!(bare, Key, "oneOf", {"type": "string", "const": "Bud"});
    // Both alternatives admit Leaf, which is legal only in `anyOf`.
    tree!(once, Alias<Key>, "anyOf", {"type": "string", "enum": ["Leaf", "Bud"]});
    tree!(twice, Alias<Alias<Key>>, "oneOf", {"type": "string", "const": "Bud"});

    /// A key with an anchor, whose schema also mentions a map with that key.
    #[derive(
        Debug,
        Clone,
        Eq,
        Ord,
        PartialEq,
        PartialOrd,
        serde::Serialize,
        serde::Deserialize,
        verin::Value,
    )]
    enum Anchored {
        Leaf,
    }

    impl JsonSchema for Anchored {
        fn schema_name() -> Cow<'static, str> {
            "Anchored".into()
        }

        fn json_schema(g: &mut SchemaGenerator) -> Schema {
            g.subschema_for::<AnchoredMap>();
            schemars::json_schema!({"type": "string", "$anchor": "leaf", "const": "Leaf"})
        }
    }

    #[verin::domain(len_entries(0..=2), no_proptest)]
    #[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
    struct AnchoredMap(BTreeMap<Anchored, u8>);

    fn check_pair<T: JsonSchema + serde::de::DeserializeOwned>(
        inline: bool,
        wire: &Value,
        expected: bool,
    ) {
        let schema: Value = schemars::generate::SchemaSettings::default()
            .with(|s| s.inline_subschemas = inline)
            .into_generator()
            .into_root_schema_for::<T>()
            .into();
        assert_eq!(serde_json::from_str::<T>(&wire.to_string()).is_ok(), expected);
        assert_eq!(jsonschema::validator_for(&schema).unwrap().is_valid(wire), expected);
    }

    fn check<T: JsonSchema + serde::de::DeserializeOwned>(inline: bool, name: &str) {
        let doc: Value = schemars::generate::SchemaSettings::default()
            .with(|s| s.inline_subschemas = inline)
            .into_generator()
            .into_root_schema_for::<T>()
            .into();
        let validator = jsonschema::validator_for(&doc).unwrap();
        for wire in [json!(name), json!({"Branch": {(name): 1}})] {
            let typed = serde_json::from_str::<T>(&wire.to_string()).is_ok();
            assert_eq!(typed, matches!(name, "Leaf" | "Bud"));
            assert_eq!(validator.is_valid(&wire), typed, "{doc}");
        }
    }

    fn layouts(inline: bool, name: &str) {
        bare::empty_branch();
        once::empty_branch();
        twice::empty_branch();
        bare::orders(inline, name);
        once::orders(inline, name);
        twice::orders(inline, name);
        // An opaque or malformed union must not narrow the map.
        for source in [
            json!({}),
            json!({"oneOf": true}),
            json!({"anyOf": []}),
            json!({"oneOf": [{}]}),
            json!({"oneOf": [{"type": ["string", "integer"]}]}),
        ] {
            let map = verin::__private::model_map_schemars(
                0,
                2,
                &Schema::try_from(source).unwrap(),
                &serde_json::Map::new(),
                Schema::from(true),
            );
            assert!(map.as_value().get("propertyNames").is_none());
        }
        // Another branch can add key names. References, identifiers, and anchors
        // also prevent treating the literal as the complete set of names.
        for other in [
            json!({"type": "integer"}),
            json!({"type": "string", "$ref": "#"}),
            json!({"type": "string", "$dynamicRef": "#/$defs/L"}),
            json!({"type": "string", "allOf": [{"$recursiveRef": "#"}]}),
            json!({"type": "string", "$id": "leaf", "const": "Bud"}),
            json!({"type": "string", "$anchor": "leaf", "const": "Bud"}),
            json!({"type": "string", "allOf": [{"$dynamicAnchor": "leaf"}]}),
        ] {
            let key = schemars::json_schema!({
                "$defs": {"L": {"const": "Leaf"}},
                "anyOf": [{"type": "string", "const": "Leaf"}, other, {"type": "object", "$ref": "#"}]
            });
            let map = verin::__private::model_map_schemars(
                0,
                2,
                &key,
                &serde_json::Map::new(),
                Schema::from(true),
            );
            assert!(map.as_value().get("propertyNames").is_none());
        }
        check::<bare::Key>(inline, name);
        check::<once::Key>(inline, name);
        check::<twice::Key>(inline, name);
    }

    mod tests {
        mod model_map_schemars_for {
            use super::super::*;

            #[test]
            fn leaves_anchor_of_key_in_one_place() {
                assert_eq!(serde_json::from_str::<AnchoredMap>(r#"{"Leaf":1}"#).unwrap().len(), 1);
                let doc: Value =
                    SchemaGenerator::default().into_root_schema_for::<Anchored>().into();
                assert_eq!(doc["$anchor"], "leaf");
                assert!(!doc["$defs"]["AnchoredMap"].to_string().contains("$anchor"));
                assert_eq!(doc["$defs"]["AnchoredMap"]["maxProperties"], 2);
            }

            #[test]
            fn fixed_cases() {
                for inline in [false, true] {
                    for name in ["Leaf", "Bud", "k"] {
                        layouts(inline, name);
                    }
                }
            }
        }
    }

    mod proptests {
        mod model_map_schemars_for {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(proptest::bool::ANY, "[a-z]{0,5}"), |case| {
                        layouts(case.0, &case.1);
                        layouts(case.0, "Leaf");
                        layouts(case.0, "Bud");
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn recursive_vec_boxed_key_escaped_refs_and_mixed_f32_schema_regressions() {
    use std::collections::BTreeMap;

    use serde_json::json;

    // 1. Recursive enum nested inside Vec<RecEnumKey> still admits its unit variant key.
    #[derive(
        Debug,
        Clone,
        PartialEq,
        Eq,
        PartialOrd,
        Ord,
        serde::Serialize,
        serde::Deserialize,
        verin::Value,
    )]
    enum VecRecKey {
        Leaf,
        Branch(VecRecChildren),
    }
    impl schemars::JsonSchema for VecRecKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("VecRecKey")
        }
        fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let children_ref = g.subschema_for::<VecRecChildren>();
            schemars::json_schema!({
                "oneOf": [
                    { "const": "Leaf" },
                    { "type": "object", "properties": { "Branch": children_ref }, "required": ["Branch"] }
                ]
            })
        }
    }
    #[verin::domain(len_entries(0..=2), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct VecRecChildren(BTreeMap<VecRecKey, u8>);

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct BoxedRec {
        #[verin(len_entries(0..=2))]
        children: BTreeMap<Box<BoxedRec>, u8>,
    }

    struct LegacyUnit;
    impl verin::Predicate<f32> for LegacyUnit {
        type Error = ();
        fn check(value: &f32) -> Result<(), ()> {
            if *value >= 0.0 && *value <= 1.0 { Ok(()) } else { Err(()) }
        }
    }
    impl verin::PredicateSchema<f32> for LegacyUnit {
        fn schema() -> verin::Schema {
            verin::Schema::FloatInterval { min: 0.0, max: 1.0 }
        }
    }

    // 1. Recursive enum nested inside Vec<VecRecKey> still admits its unit variant key.
    let vec_schema = serde_json::to_value(schemars::schema_for!(Vec<VecRecKey>)).unwrap();
    let vec_val = json!([{"Branch": {"Leaf": 1}}]);
    let decoded_vec: Vec<VecRecKey> = serde_json::from_value(vec_val.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded_vec).unwrap(), vec_val);
    assert!(
        jsonschema::validator_for(&vec_schema).unwrap().is_valid(&vec_val),
        "Vec<VecRecKey> schema rejected valid unit key: {vec_schema}"
    );

    // 2. Boxed recursive model key (`BTreeMap<Box<BoxedRec>, u8>`) emits `propertyNames: false`.
    let boxed_schema = serde_json::to_value(schemars::schema_for!(BoxedRec)).unwrap();
    let boxed_validator = jsonschema::validator_for(&boxed_schema).unwrap();
    assert!(boxed_validator.is_valid(&json!({"children": {}})));
    assert!(!boxed_validator.is_valid(&json!({"children": {"k": 1}})));

    // 3. Legacy f32 FloatInterval predicate intersected with Finite (`Float32Interval`) stays inhabited.
    let s1 = <verin::And<LegacyUnit, verin::Finite> as verin::PredicateSchema<f32>>::schema();
    let s2 = <verin::And<verin::Finite, LegacyUnit> as verin::PredicateSchema<f32>>::schema();
    assert_eq!(s1, s2);
    assert!(s1.denotes_f64(0.5));
    let legacy_json = serde_json::to_value(verin::schema_to_schemars(&s1)).unwrap();
    assert!(jsonschema::validator_for(&legacy_json).unwrap().is_valid(&json!(0.5)));
}

#[cfg(feature = "serde")]
#[test]
#[allow(clippy::too_many_lines)]
fn schemars_vs_serde_json_differential_oracle_for_s12_carriers_and_models() {
    use core::num::{NonZero, NonZeroI8, NonZeroU8};

    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    const MAX_SLOTS: usize = 4;
    const MAX_LABEL: usize = 12;
    const MAX_RATE: u8 = 100;

    #[verin::domain(1..=MAX_RATE)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NzRate(NonZeroU8);

    #[verin::domain(1024..=65_535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NzPort(NonZero<u16>);

    #[verin::domain(-5..=5)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NzDelta(NonZeroI8);

    #[verin::domain(..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NzSignedCap(NonZero<i16>);

    #[verin::domain(chars(1..=MAX_LABEL), each_char(ascii_alphanumeric | '-'))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct ConstLabel(String);

    #[verin::domain(len(1..=MAX_SLOTS))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericItems<T>(Vec<T>);

    #[verin::domain(len(0..=MAX_SLOTS), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericUnique<T>(Vec<T>);

    #[verin::domain(len_entries(0..=MAX_SLOTS))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericTable<K, V>(BTreeMap<K, V>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CompositeEnvelope {
        rate: NzRate,
        port: NzPort,
        delta: NzDelta,
        signed_cap: NzSignedCap,
        label: ConstLabel,
        items: GenericItems<NzRate>,
        table: GenericTable<NzDelta, Tier>,
    }

    fn check_oracle<T>(cases: u32, max_local_rejects: u32, bad_wires: &[serde_json::Value])
    where
        T: Arbitrary
            + serde::Serialize
            + serde::de::DeserializeOwned
            + schemars::JsonSchema
            + PartialEq
            + core::fmt::Debug
            + 'static,
    {
        let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
        let validator = jsonschema::options().should_validate_formats(true).build(&schema).unwrap();
        let mut runner = TestRunner::new_with_rng(
            Config { cases, max_local_rejects, failure_persistence: None, ..Config::default() },
            TestRng::from_seed(RngAlgorithm::ChaCha, &[42; 32]),
        );
        runner
            .run(&any::<T>(), |sample| {
                let wire = serde_json::to_value(&sample).unwrap();
                prop_assert!(
                    validator.is_valid(&wire),
                    "schema rejected valid serialized value {wire} for schema {schema}"
                );
                let roundtrip: T = serde_json::from_value(wire).unwrap();
                prop_assert_eq!(roundtrip, sample);
                Ok(())
            })
            .unwrap();
        for bad in bad_wires {
            assert!(
                serde_json::from_value::<T>(bad.clone()).is_err(),
                "serde accepted invalid wire {bad}"
            );
            assert!(
                !validator.is_valid(bad),
                "schema accepted invalid wire {bad} for schema {schema}"
            );
        }
    }

    check_oracle::<NzRate>(64, 0, &[json!(0), json!(101), json!(-1), json!("50")]);
    check_oracle::<NzPort>(64, 0, &[json!(0), json!(80), json!(65_536)]);
    check_oracle::<NzDelta>(64, 0, &[json!(-6), json!(0), json!(6)]);
    check_oracle::<NzSignedCap>(64, 0, &[json!(0), json!(11)]);
    check_oracle::<ConstLabel>(64, 0, &[json!(""), json!("a".repeat(13)), json!("bad!")]);
    check_oracle::<GenericItems<NzRate>>(
        48,
        0,
        &[json!([]), json!([1, 2, 3, 4, 5]), json!([0]), json!([101])],
    );
    check_oracle::<GenericUnique<NonZeroI8>>(
        32,
        64,
        &[json!([1, 1]), json!([0]), json!([-5, -4, -3, -2, -1])],
    );
    check_oracle::<GenericUnique<NzDelta>>(32, 64, &[json!([0]), json!([-5, -4, -3, -2, -1])]);
    assert!(serde_json::from_value::<GenericUnique<NzDelta>>(json!([1, 1])).is_err());
    check_oracle::<GenericTable<NzDelta, NzRate>>(
        32,
        64,
        &[json!({"0": 50}), json!({"1": 0}), json!({"-5": 1, "-4": 2, "-3": 3, "-2": 4, "-1": 5})],
    );
    check_oracle::<CompositeEnvelope>(
        32,
        64,
        &[
            json!({
                "rate": 0,
                "port": 8080,
                "delta": -1,
                "signed_cap": 5,
                "label": "ok",
                "items": [10],
                "table": {"-1": "pro"}
            }),
            json!({
                "rate": 50,
                "port": 8080,
                "delta": 0,
                "signed_cap": 5,
                "label": "ok",
                "items": [10],
                "table": {"-1": "pro"}
            }),
            json!({
                "rate": 50,
                "port": 8080,
                "delta": -1,
                "signed_cap": 5,
                "label": "ok",
                "items": [10],
                "table": {"0": "pro"}
            }),
            json!({
                "rate": 50,
                "port": 8080,
                "delta": -1,
                "signed_cap": 5,
                "label": "ok",
                "items": [10],
                "table": {"-1": "pro"},
                "extra_unknown": true
            }),
        ],
    );
}

/// Regression coverage for S14-3 (Wave 17H-3 proptest shrinking and schema `$ref` refinements):
/// - `DistinctVecTree` payload shrink recovery after key collision across all distinct-vec routes,
/// - uniform discrete byte-length selection independent of UTF-8 scalar-plan multiplicity,
/// - zero-step `Just` tree for singleton strings inside tuples,
/// - zero child-strategy setups on `max_len == 0` maps and vectors,
/// - one-sided model date sampling across distant years (1800 / 2200) and endpoint error pruning,
/// - a referenced uninhabited `enum NeverKey {}` map key emitting `propertyNames: false`.
#[cfg(all(feature = "proptest", feature = "schemars", feature = "serde", feature = "chrono"))]
#[test]
#[allow(clippy::too_many_lines)]
fn s14_3_proptest_shrink_and_schema_ref_refinements() {
    use chrono::Datelike;
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestError, TestRunner};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 1. DistinctVecTree recovers after a key collision and shrinks payload coordinates to 0.
    {
        #[verin::domain(len(2..=2), distinct_by(Self::key))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BoolKeyedPairs(Vec<(bool, u8)>);
        impl BoolKeyedPairs {
            const fn key(item: &(bool, u8)) -> &bool {
                &item.0
            }
        }

        let mut shrink_runner = TestRunner::new_with_rng(
            Config {
                cases: 16,
                max_shrink_iters: 256,
                failure_persistence: None,
                ..Config::default()
            },
            proptest::test_runner::TestRng::from_seed(
                proptest::test_runner::RngAlgorithm::ChaCha,
                &[5; 32],
            ),
        );
        let err = shrink_runner
            .run(&any::<BoolKeyedPairs>(), |pairs| {
                prop_assert!(false, "force minimal shrink: {pairs:?}");
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(
            err,
            TestError::Fail(_, ref minimal)
                if minimal.as_inner().len() == 2
                    && minimal.as_inner().iter().all(|&(_, payload)| payload == 0)
        ));
    }

    // 2. Singleton string shrinks in 0 steps so a sibling coordinate reaches 1 within tiny budget.
    {
        #[verin::domain(chars(4..=4), each_char('a'))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct FixedAAAA(String);

        let mut tuple_runner = TestRunner::new_with_rng(
            Config {
                cases: 8,
                max_shrink_iters: 32,
                failure_persistence: None,
                ..Config::default()
            },
            proptest::test_runner::TestRng::from_seed(
                proptest::test_runner::RngAlgorithm::ChaCha,
                &[9; 32],
            ),
        );
        let tuple_err = tuple_runner
            .run(&(any::<FixedAAAA>(), 1_u8..=255_u8), |(s, n)| {
                prop_assert_eq!(s.as_str(), "aaaa");
                prop_assert!(n == 0, "force shrink to 1");
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(
            tuple_err,
            TestError::Fail(_, (ref s, 1)) if s.as_str() == "aaaa"
        ));
    }

    // 3. Empty (`0..=0`) map domain constructs zero child key/value strategies.
    {
        static EMPTY_CHILD_SETUPS: AtomicUsize = AtomicUsize::new(0);
        #[derive(
            Debug,
            Clone,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
            verin::Value,
        )]
        struct GuardedChild(u8);
        impl schemars::JsonSchema for GuardedChild {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed("GuardedChild")
            }
            fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
                u8::json_schema(g)
            }
        }
        impl Arbitrary for GuardedChild {
            type Parameters = ();
            type Strategy = BoxedStrategy<Self>;
            fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
                EMPTY_CHILD_SETUPS.fetch_add(1, Ordering::SeqCst);
                Just(Self(1)).boxed()
            }
        }

        #[verin::domain(len_entries(0..=0))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AlwaysEmptyMap(BTreeMap<GuardedChild, GuardedChild>);

        EMPTY_CHILD_SETUPS.store(0, Ordering::SeqCst);
        let empty_strat = any::<AlwaysEmptyMap>();
        assert_eq!(EMPTY_CHILD_SETUPS.load(Ordering::SeqCst), 0);
        let mut empty_runner =
            TestRunner::new(Config { cases: 8, failure_persistence: None, ..Config::default() });
        empty_runner
            .run(&empty_strat, |m| {
                prop_assert!(m.is_empty());
                Ok(())
            })
            .unwrap();
        assert_eq!(EMPTY_CHILD_SETUPS.load(Ordering::SeqCst), 0);
        drop(GuardedChild::arbitrary_with(()));
        assert_eq!(EMPTY_CHILD_SETUPS.load(Ordering::SeqCst), 1);
    }

    // 4. One-sided model dates sample distant years (1800 and 2200) and prune impossible carrier-endpoint errors.
    {
        #[verin::model]
        #[verin::check(TooEarly, "must be at or after year 2200", exec = Self::is_distant_future)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DistantFutureModel {
            #[verin(2000-01-01..)]
            when: chrono::NaiveDate,
        }
        impl DistantFutureModel {
            #[allow(clippy::trivially_copy_pass_by_ref)]
            fn is_distant_future(when: &chrono::NaiveDate) -> bool {
                when.year() >= 2200
            }
        }

        #[verin::model]
        #[verin::check(TooLate, "must be at or before year 1800", exec = Self::is_distant_past)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DistantPastModel {
            #[verin(..=2000-01-01)]
            when: chrono::NaiveDate,
        }
        impl DistantPastModel {
            #[allow(clippy::trivially_copy_pass_by_ref)]
            fn is_distant_past(when: &chrono::NaiveDate) -> bool {
                when.year() <= 1800
            }
        }

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct EndpointPrunedDates {
            #[verin(-262143-01-01..=2000-01-01)]
            upper_only: chrono::NaiveDate,
            #[verin(2000-01-01..=+262142-12-31)]
            lower_only: chrono::NaiveDate,
        }

        let make_date_runner = || {
            TestRunner::new_with_rng(
                Config {
                    cases: 16,
                    max_local_rejects: 64,
                    failure_persistence: None,
                    ..Config::default()
                },
                proptest::test_runner::TestRng::from_seed(
                    proptest::test_runner::RngAlgorithm::ChaCha,
                    &[11; 32],
                ),
            )
        };
        let future_calls = core::cell::Cell::new(0_usize);
        make_date_runner()
            .run(&any::<DistantFutureModel>(), |m| {
                future_calls.set(future_calls.get() + 1);
                prop_assert!(m.when().year() >= 2200);
                Ok(())
            })
            .unwrap();
        assert_eq!(future_calls.get(), 16);
        let past_calls = core::cell::Cell::new(0_usize);
        make_date_runner()
            .run(&any::<DistantPastModel>(), |m| {
                past_calls.set(past_calls.get() + 1);
                prop_assert!(m.when().year() <= 1800);
                Ok(())
            })
            .unwrap();
        assert_eq!(past_calls.get(), 16);
        let y2001 = chrono::NaiveDate::from_ymd_opt(2001, 1, 1).unwrap();
        let y1999 = chrono::NaiveDate::from_ymd_opt(1999, 1, 1).unwrap();
        let err_upper = EndpointPrunedDates::try_new(y2001, y2001).unwrap_err();
        assert!(matches!(err_upper, EndpointPrunedDatesError::UpperOnly(_)));
        let err_lower = EndpointPrunedDates::try_new(y1999, y1999).unwrap_err();
        assert!(matches!(err_lower, EndpointPrunedDatesError::LowerOnly(_)));
        assert!(
            serde_json::to_value(schemars::schema_for!(DistantFutureModel)).unwrap().is_object()
        );
        assert!(serde_json::to_value(schemars::schema_for!(DistantPastModel)).unwrap().is_object());
        assert!(
            serde_json::to_value(schemars::schema_for!(EndpointPrunedDates)).unwrap().is_object()
        );
    }

    // 5. Uninhabited `enum NeverKey {}` map keys project to `propertyNames: false`.
    {
        #[derive(
            Debug,
            Clone,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
            verin::Value,
        )]
        enum NeverKey {}
        impl schemars::JsonSchema for NeverKey {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed("NeverKey")
            }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::Schema::from(false)
            }
        }

        #[verin::domain(len_entries(0..=2), no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct NeverKeyMap(BTreeMap<NeverKey, u8>);

        let never_schema = serde_json::to_value(schemars::schema_for!(NeverKeyMap)).unwrap();
        assert_eq!(never_schema["propertyNames"], json!(false));
        let never_validator = jsonschema::validator_for(&never_schema).unwrap();
        assert!(never_validator.is_valid(&json!({})));
        assert!(!never_validator.is_valid(&json!({"anything": 1})));
    }
}

#[cfg(feature = "serde")]
mod conditional_keys {
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde_json::{Value, json};
    use std::{borrow::Cow, cell::RefCell, collections::BTreeMap};

    thread_local! {
        static SOURCE: RefCell<Value> = const { RefCell::new(Value::Null) };
    }

    #[derive(
        Debug,
        Clone,
        Eq,
        Ord,
        PartialEq,
        PartialOrd,
        serde::Serialize,
        serde::Deserialize,
        verin::Value,
    )]
    enum Letter {
        A,
        C,
    }

    impl JsonSchema for Letter {
        fn schema_name() -> Cow<'static, str> {
            "Letter".into()
        }
        fn json_schema(_: &mut SchemaGenerator) -> Schema {
            SOURCE.with_borrow(|v| Schema::try_from(v.clone()).unwrap())
        }
    }

    #[verin::domain(len_entries(0..=2), no_proptest)]
    #[derive(Debug)]
    struct Letters(BTreeMap<Letter, u8>);

    fn check(depth: u8, otherwise: bool, mask: u8) {
        let b = if mask & 1 == 0 { json!({"const":"B"}) } else { json!({"$ref":"#/$defs/B"}) };
        let deny = if mask & 2 == 0 { json!(false) } else { json!({"$ref":"#/$defs/Deny"}) };
        let mut key = json!({"type":"string","enum":["A","B","C"]});
        if otherwise {
            key["if"] = json!({"not":b});
            key["else"] = deny;
        } else {
            key["if"] = b;
            key["then"] = deny;
        }
        let mut defs = json!({"B":{"const":"B"},"Deny":{"not":{}}});
        for i in 0..depth {
            defs[i.to_string()] = key;
            key = json!({"$ref":format!("#/$defs/{i}")});
        }
        key["$defs"] = defs;
        key["$id"] = json!("https://example.org/letter");
        SOURCE.with_borrow_mut(|v| *v = key.clone());
        let direct = jsonschema::validator_for(&key).unwrap();
        let map = jsonschema::validator_for(&Value::from(schemars::schema_for!(Letters))).unwrap();
        for name in ["A", "C", "Z", "B"] {
            let wire = json!({(name):1});
            let typed = serde_json::from_str::<Letters>(&wire.to_string()).is_ok();
            assert_eq!(typed, matches!(name, "A" | "C"));
            assert_eq!(direct.is_valid(&json!(name)), typed);
            assert_eq!(map.is_valid(&wire), typed);
        }
    }

    mod tests {
        mod model_map_schemars_for {
            use super::super::*;

            #[test]
            fn fixed_cases() {
                for depth in 0..=2 {
                    for otherwise in [false, true] {
                        for mask in 0..4 {
                            check(depth, otherwise, mask);
                        }
                    }
                }
            }
        }
    }

    mod proptests {
        mod model_map_schemars_for {
            use super::super::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generated_cases() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0u8..=3, proptest::bool::ANY, 0u8..4), |case| {
                        check(case.0, case.1, case.2);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
fn referenced_map_key_with_tighter_sibling_max_length_rejects_wider_keys() {
    #[verin::domain(chars(1..=3), each_char(ascii_uppercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct UpperWord(String);

    // `UpperWord` inlines its schema; this named delegate forces a `$defs` entry and `$ref`.
    enum UpperWordDef {}
    impl schemars::JsonSchema for UpperWordDef {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("UpperWordDef")
        }
        fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
            <UpperWord as schemars::JsonSchema>::json_schema(g)
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
    struct SingleCharRefKey(UpperWord);
    impl schemars::JsonSchema for SingleCharRefKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("SingleCharRefKey")
        }
        fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let mut sub = g.subschema_for::<UpperWordDef>();
            sub.ensure_object().insert(String::from("maxLength"), json!(1));
            sub
        }
    }

    #[verin::domain(len_entries(0..=2), no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SiblingRefMap(BTreeMap<SingleCharRefKey, u8>);

    let sib_schema = serde_json::to_value(schemars::schema_for!(SiblingRefMap)).unwrap();
    let key_def = &sib_schema["$defs"]["SingleCharRefKey"];
    assert_eq!(key_def["$ref"], json!("#/$defs/UpperWordDef"), "key must nest a `$ref`");
    assert_eq!(key_def["maxLength"], json!(1), "key must tighten beside its `$ref`");
    assert_eq!(
        sib_schema["$defs"]["UpperWordDef"]["maxLength"],
        json!(3),
        "referenced definition must stay wider",
    );
    let sib_validator = jsonschema::validator_for(&sib_schema).unwrap();
    let instances = [json!({}), json!({"A": 1}), json!({"AB": 1}), json!({"a": 1}), json!({"": 1})];

    let verdicts = instances.map(|instance| sib_validator.is_valid(&instance));

    assert_eq!(verdicts, [true, true, false, false, false]);
}

#[test]
fn inline_map_key_preserves_target_of_absolute_definition_ref() {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    enum Key {
        A,
        B,
    }
    impl schemars::JsonSchema for Key {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            "Key".into()
        }
        fn inline_schema() -> bool {
            true
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({
                "$id": "https://example.org/key",
                "$defs": {"Letters": {"enum": ["A", "B"]}},
                "type": "string",
                "allOf": [{"$ref": "https://example.org/key#/$defs/Letters"}],
            })
        }
    }
    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug)]
    struct Table(BTreeMap<Key, u8>);
    let built = Table::try_new(BTreeMap::from([(Key::A, 1), (Key::B, 2)])).unwrap();
    assert_eq!(built.len(), 2);
    let wire = json!({"A": 1, "B": 2});
    let schema = serde_json::to_value(schemars::schema_for!(Table)).unwrap();

    let validator = jsonschema::validator_for(&schema).unwrap();

    #[cfg(feature = "serde")]
    {
        let table: Table = serde_json::from_value(wire.clone()).unwrap();
        assert!(validator.is_valid(&serde_json::to_value(table).unwrap()));
    }
    assert!(validator.is_valid(&wire));
    assert!(!validator.is_valid(&json!({"C": 1})));
}

#[test]
fn inline_map_key_with_tighter_max_length_rejects_wider_keys() {
    #[verin::domain(chars(1..=3), each_char(ascii_uppercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct UpperWord(String);

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
    struct SingleCharInlineKey(UpperWord);
    impl schemars::JsonSchema for SingleCharInlineKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("SingleCharInlineKey")
        }
        fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let mut sub = g.subschema_for::<UpperWord>();
            sub.ensure_object().insert(String::from("maxLength"), json!(1));
            sub
        }
    }

    #[verin::domain(len_entries(0..=2), no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InlineKeyMap(BTreeMap<SingleCharInlineKey, u8>);

    let inline_schema = serde_json::to_value(schemars::schema_for!(InlineKeyMap)).unwrap();
    let key_def = &inline_schema["$defs"]["SingleCharInlineKey"];
    assert_eq!(
        key_def.as_object().map(|def| def.contains_key("$ref")),
        Some(false),
        "control key definition must have no nested `$ref`",
    );
    assert_eq!(key_def["maxLength"], json!(1), "inline key must tighten");
    let inline_validator = jsonschema::validator_for(&inline_schema).unwrap();
    let instances = [json!({}), json!({"A": 1}), json!({"AB": 1}), json!({"a": 1}), json!({"": 1})];

    let verdicts = instances.map(|instance| inline_validator.is_valid(&instance));

    assert_eq!(verdicts, [true, true, false, false, false]);
}

#[test]
#[allow(clippy::too_many_lines)]
fn s15_3_to_10_schemars_ref_scope_type_and_generator_isolation() {
    use schemars::generate::SchemaSettings;

    fn all_settings() -> Vec<SchemaSettings> {
        let mut out = Vec::new();
        for base in [
            SchemaSettings::draft2020_12(),
            SchemaSettings::draft07(),
            SchemaSettings::draft2020_12()
                .with(|s| s.definitions_path = "/components/schemas".into()),
        ] {
            for inline in [false, true] {
                out.push(base.clone().with(|s| s.inline_subschemas = inline));
            }
        }
        out
    }

    // S15-10 (L128) & S15-7 (L111): two same-named `Node` models with transparent alias
    // recursive key + wrapped `Never` + referenced `anyOf`/`oneOf` with `false` branch.
    {
        #[derive(
            Debug,
            Clone,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
            verin::Value,
        )]
        #[serde(transparent)]
        struct Alias<T>(T);
        impl<T: schemars::JsonSchema> schemars::JsonSchema for Alias<T> {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                format!("Alias_{}", T::schema_name()).into()
            }
            fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
                g.subschema_for::<T>()
            }
        }

        mod other_ns {
            #[verin::model(no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
            pub struct Node {
                #[verin(1..=3)]
                n: u8,
            }
        }

        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct Node {
            #[verin(len_entries(0..=2))]
            items: BTreeMap<Alias<Node>, u8>,
        }

        #[verin::model(no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        struct Outer {
            first: other_ns::Node,
            second: Node,
        }

        let good = json!({"first": {"n": 1}, "second": {"items": {}}});
        let bad_swap = json!({"first": {"items": {}}, "second": {"items": {}}});
        let bad_key = json!({"first": {"n": 1}, "second": {"items": {"k": 1}}});
        #[cfg(feature = "serde")]
        {
            let parsed: Outer = serde_json::from_value(good.clone()).unwrap();
            assert_eq!(serde_json::to_value(&parsed).unwrap(), good);
        }
        for s in all_settings() {
            let schema =
                serde_json::to_value(s.into_generator().into_root_schema_for::<Outer>()).unwrap();
            let v = jsonschema::validator_for(&schema).unwrap();
            assert!(v.is_valid(&good), "good rejected: schema={schema}");
            assert!(!v.is_valid(&bad_swap), "bad_swap accepted: schema={schema}");
            assert!(!v.is_valid(&bad_key), "bad_key accepted: schema={schema}");
        }

        {
            #[derive(
                Debug,
                Clone,
                PartialEq,
                Eq,
                PartialOrd,
                Ord,
                serde::Serialize,
                serde::Deserialize,
                verin::Value,
            )]
            enum Never {}
            impl schemars::JsonSchema for Never {
                fn schema_name() -> std::borrow::Cow<'static, str> {
                    "NeverS15".into()
                }
                fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                    schemars::Schema::from(false)
                }
            }
            #[derive(
                Debug,
                Clone,
                PartialEq,
                Eq,
                PartialOrd,
                Ord,
                serde::Serialize,
                serde::Deserialize,
                verin::Value,
            )]
            #[serde(untagged)]
            enum UnionNever<const ONE: bool, const REF: bool> {
                Arr(Vec<u8>),
                Dead(Never),
            }
            impl<const ONE: bool, const REF: bool> schemars::JsonSchema for UnionNever<ONE, REF> {
                fn schema_name() -> std::borrow::Cow<'static, str> {
                    format!("UnionNever_{ONE}_{REF}").into()
                }
                fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
                    let never =
                        if REF { g.subschema_for::<Never>() } else { Never::json_schema(g) };
                    let arr = Vec::<u8>::json_schema(g);
                    schemars::Schema::try_from(
                        json!({ (if ONE { "oneOf" } else { "anyOf" }): [arr, never] }),
                    )
                    .unwrap()
                }
            }
            #[verin::domain(len_entries(0..=2), no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct MapOf<K>(BTreeMap<K, u8>);

            for s in all_settings() {
                for schema in [
                    serde_json::to_value(
                        s.clone().into_generator().into_root_schema_for::<MapOf<Alias<Never>>>(),
                    )
                    .unwrap(),
                    serde_json::to_value(
                        s.clone()
                            .into_generator()
                            .into_root_schema_for::<MapOf<UnionNever<true, false>>>(),
                    )
                    .unwrap(),
                    serde_json::to_value(
                        s.clone()
                            .into_generator()
                            .into_root_schema_for::<MapOf<UnionNever<true, true>>>(),
                    )
                    .unwrap(),
                    serde_json::to_value(
                        s.clone()
                            .into_generator()
                            .into_root_schema_for::<MapOf<UnionNever<false, false>>>(),
                    )
                    .unwrap(),
                    serde_json::to_value(
                        s.into_generator().into_root_schema_for::<MapOf<UnionNever<false, true>>>(),
                    )
                    .unwrap(),
                ] {
                    let v = jsonschema::validator_for(&schema).unwrap();
                    assert!(v.is_valid(&json!({})));
                    assert!(!v.is_valid(&json!({"k": 1})));
                }
            }
        }
    }

    // S15-3 (L107), S15-4 (L108), S15-5 (L109): `$id` distinct cycle tracking, branch `$id`
    // isolation, and orphan `$ref` scope preservation.
    {
        #[verin::model(no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        struct Shared {
            #[verin(1..=5)]
            n: u8,
        }
        #[derive(
            Clone,
            Debug,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
            verin::Value,
        )]
        #[serde(transparent)]
        struct ScopedKey(String);
        impl schemars::JsonSchema for ScopedKey {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                "ScopedKey".into()
            }
            fn inline_schema() -> bool {
                true
            }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::Schema::try_from(json!({
                    "$id": "https://example.org/key.json",
                    "$defs": {
                        "Shared": {"type": "string", "minLength": 1},
                        "Word": {"type": "string", "allOf": [{"$ref": "#/$defs/Shared"}]}
                    },
                    "allOf": [{"$ref": "#/$defs/Shared"}],
                    "$ref": "#/$defs/Word"
                }))
                .unwrap()
            }
        }
        #[verin::model(no_proptest)]
        #[derive(Debug, PartialEq, Eq)]
        struct ScopedRoot {
            other: Shared,
            #[verin(len_entries(0..=2))]
            map: BTreeMap<ScopedKey, u8>,
        }
        let schema = serde_json::to_value(schemars::schema_for!(ScopedRoot)).unwrap();
        let v = jsonschema::validator_for(&schema).unwrap();
        assert!(v.is_valid(&json!({"other": {"n": 1}, "map": {"A": 1}})));
        assert!(!v.is_valid(&json!({"other": {"n": 1}, "map": {"": 1}})));
    }

    // S15-6 (L110): `if`/`then`/`else` isolation across `$ref` and sibling layers (`C=0..=9`).
    {
        for (base_extra, sib_extra) in [
            (json!({"if": {"const": "A"}}), json!({"then": {"const": "A"}})),
            (json!({"if": {"const": "A"}}), json!({"then": {"const": "B"}})),
            (json!({"then": {"const": "B"}}), json!({"if": {"const": "A"}})),
            (json!({"if": {"const": "A"}}), json!({"else": {"const": "A"}})),
            (json!({"else": {"const": "A"}}), json!({"if": {"const": "A"}})),
            (json!({"if": {"const": "A"}}), json!({"else": {"const": "B"}})),
            (
                json!({"if": {"const": "A"}, "then": {"const": "A"}}),
                json!({"if": {"const": "B"}, "else": {"const": "A"}}),
            ),
            (
                json!({"if": {"const": "A"}, "else": {"const": "B"}}),
                json!({"if": {"const": "B"}, "then": {"const": "B"}}),
            ),
        ] {
            let mut base = json!({"type": "string", "enum": ["A", "B"]});
            for (k, v) in base_extra.as_object().unwrap() {
                base.as_object_mut().unwrap().insert(k.clone(), v.clone());
            }
            let mut defs = serde_json::Map::new();
            defs.insert(String::from("Base"), base);
            let mut key = json!({"$ref": "#/$defs/Base"});
            for (k, v) in sib_extra.as_object().unwrap() {
                key.as_object_mut().unwrap().insert(k.clone(), v.clone());
            }
            let projected = serde_json::to_value(verin::__private::model_map_schemars(
                0,
                2,
                &schemars::Schema::try_from(key).unwrap(),
                &defs,
                schemars::Schema::from(true),
            ))
            .unwrap();
            let v = jsonschema::validator_for(&projected).unwrap();
            assert!(v.is_valid(&json!({"A": 1})));
            assert!(v.is_valid(&json!({"B": 1})));
            assert!(!v.is_valid(&json!({"C": 1})));
        }
    }

    // S15-8 (L112) & S15-9 (L113): non-string `minLength`/`maxLength` and `integer` / `number`
    // / type-array overlap.
    {
        for (target_ty, layer_ty) in [
            (json!("integer"), json!("number")),
            (json!("number"), json!("integer")),
            (json!(["integer", "null"]), json!(["number", "boolean"])),
            (json!(["number", "boolean"]), json!(["integer", "null"])),
            (json!(["integer", "null"]), json!("number")),
            (json!("number"), json!(["integer", "null"])),
            (json!(["number", "null"]), json!("integer")),
            (json!("integer"), json!(["number", "null"])),
        ] {
            let mut defs = serde_json::Map::new();
            defs.insert(
                String::from("K"),
                json!({"type": target_ty, "minimum": 1, "maximum": 3, "minLength": 3}),
            );
            let key = schemars::Schema::try_from(
                json!({"$ref": "#/$defs/K", "type": layer_ty, "maxLength": 1}),
            )
            .unwrap();
            let projected = serde_json::to_value(verin::__private::model_map_schemars(
                0,
                2,
                &key,
                &defs,
                schemars::Schema::from(true),
            ))
            .unwrap();
            let v = jsonschema::validator_for(&projected).unwrap();
            assert!(v.is_valid(&json!({"1": 1})));
            assert!(v.is_valid(&json!({"2": 1})));
            assert!(v.is_valid(&json!({"3": 1})));
            assert!(!v.is_valid(&json!({"4": 1})));
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn s15_11_to_14_shrinking_monotonicity_and_child_setup_reuse() {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngAlgorithm, TestError, TestRng, TestRunner};

    fn seeded_runner(seed: u8, budget: u32) -> TestRunner {
        TestRunner::new_with_rng(
            Config {
                cases: 1,
                failure_persistence: None,
                max_local_rejects: 0,
                max_global_rejects: 0,
                max_shrink_iters: budget,
                max_shrink_time: 0,
                ..Config::default()
            },
            TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]),
        )
    }

    // S15-11 (L134) & S15-12 (L135): direct string pool shrinking and fixed-length
    // string fields reach `'a'` monotonically with 0 regrowth across all 64 seeds.
    {
        #[verin::domain(chars(1..=1), each_char(ascii_lowercase))]
        #[derive(Debug)]
        struct Letter(String);

        #[verin::domain(chars(1..=1), each_char(ascii_lowercase), normal_relative_path)]
        #[derive(Debug)]
        struct PathLetter(String);

        #[verin::model]
        #[derive(Debug)]
        struct FixedCharModel {
            #[verin(chars(1..=1))]
            text: String,
        }

        #[verin::model]
        #[derive(Debug)]
        struct FixedByteModel {
            #[verin(bytes(1..=1))]
            text: String,
        }

        for seed in 0_u8..64_u8 {
            assert!(matches!(
                seeded_runner(seed, 9).run(&any::<Letter>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref l)) if l.as_inner() == "a"
            ));
            assert!(matches!(
                seeded_runner(seed, 9)
                    .run(&any::<PathLetter>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref p)) if p.as_inner() == "a"
            ));
            assert!(matches!(
                seeded_runner(seed, 6)
                    .run(&any::<FixedCharModel>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref cm)) if cm.text() == "a"
            ));
            assert!(matches!(
                seeded_runner(seed, 6)
                    .run(&any::<FixedByteModel>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref bm)) if bm.text() == "a"
            ));
        }
    }

    // S15-13 (L136): fixed-length vectors & distinct/model vectors shrink monotonically
    // to `[0]` within budget 9 without length-selector regrowth.
    {
        #[verin::domain(len(1..=1))]
        #[derive(Debug)]
        struct OneVec(Vec<u8>);

        #[verin::domain(len(1..=1), distinct)]
        #[derive(Debug)]
        struct OneDistinct(Vec<u8>);

        fn u8_key(v: &u8) -> &u8 {
            v
        }

        #[verin::domain(len(1..=1), distinct_by(u8_key))]
        #[derive(Debug)]
        struct OneDistinctBy(Vec<u8>);

        #[verin::model]
        #[derive(Debug)]
        struct OneVecModel {
            #[verin(len(1..=1))]
            bytes: Vec<u8>,
        }

        for seed in 0_u8..64_u8 {
            let mut tree = any::<OneVec>().new_tree(&mut seeded_runner(seed, 9)).unwrap();
            let mut trace = vec![tree.current().as_inner()[0]];
            while tree.simplify() {
                trace.push(tree.current().as_inner()[0]);
            }
            assert_eq!(trace.last(), Some(&0));
            assert!(trace.windows(2).all(|w| w[0] > w[1]));
            assert!(trace.len() <= 9);

            assert!(matches!(
                seeded_runner(seed, 9)
                    .run(&any::<OneDistinct>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref d)) if d.as_inner().as_slice() == [0]
            ));
            assert!(matches!(
                seeded_runner(seed, 9)
                    .run(&any::<OneDistinctBy>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref db)) if db.as_inner().as_slice() == [0]
            ));
            assert!(matches!(
                seeded_runner(seed, 9)
                    .run(&any::<OneVecModel>(), |_| Err(TestCaseError::fail("fail"))),
                Err(TestError::Fail(_, ref m)) if m.bytes().as_slice() == [0]
            ));
        }
    }

    // S15-14 (L149): cap-1 distinct/distinct_by vectors build their child strategy ONCE.
    {
        static BUILDS: AtomicUsize = AtomicUsize::new(0);

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
        struct CountedChild(u8);
        impl Arbitrary for CountedChild {
            type Parameters = ();
            type Strategy = Just<Self>;

            fn arbitrary_with((): ()) -> Self::Strategy {
                BUILDS.fetch_add(1, Ordering::SeqCst);
                Just(Self(1))
            }
        }

        fn child_key(c: &CountedChild) -> &u8 {
            &c.0
        }

        #[verin::domain(len(0..=1), distinct, no_serde, no_schemars)]
        #[derive(Debug)]
        struct CapOneOrd(Vec<CountedChild>);

        #[verin::domain(len(1..=1), distinct, no_serde, no_schemars)]
        #[derive(Debug)]
        struct FixedOneOrd(Vec<CountedChild>);

        #[verin::domain(len(0..=1), distinct_by(child_key), no_serde, no_schemars)]
        #[derive(Debug)]
        struct CapOneBy(Vec<CountedChild>);

        #[verin::domain(len(1..=1), distinct_by(child_key), no_serde, no_schemars)]
        #[derive(Debug)]
        struct FixedOneBy(Vec<CountedChild>);

        let mut r = seeded_runner(7, 8);
        for (index, strat) in [
            any::<CapOneOrd>().prop_map(|v| v.as_inner().len()).boxed(),
            any::<FixedOneOrd>().prop_map(|v| v.as_inner().len()).boxed(),
            any::<CapOneBy>().prop_map(|v| v.as_inner().len()).boxed(),
            any::<FixedOneBy>().prop_map(|v| v.as_inner().len()).boxed(),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(BUILDS.load(Ordering::SeqCst), index);
            for _ in 0..32 {
                let t = strat.new_tree(&mut r).unwrap();
                assert!(t.current() <= 1);
            }
            assert_eq!(BUILDS.load(Ordering::SeqCst), index + 1);
        }
        assert_eq!(BUILDS.load(Ordering::SeqCst), 4);
    }
}

/// Lossless tagged-enum `BTreeSet` values in models and collection domains
/// round-trip cleanly and satisfy their exported `uniqueItems` schemas, while
/// in-memory `no_serde` wrappers still allow nested `Option` / `Option<()>` sets.
#[cfg(feature = "serde")]
mod nested_set_json {
    use std::collections::{BTreeMap, BTreeSet};

    use schemars::JsonSchema;
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Absence {
        #[verin(wire = "unset")]
        Unset,
        #[verin(wire = "null")]
        Null,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tag {
        #[verin(wire = "absent")]
        Absent,
        #[verin(wire = "present")]
        Present,
    }

    type Cells = BTreeSet<Result<u8, Absence>>;

    #[verin::domain(len(1..=3), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Groups(Vec<BTreeSet<Tag>>);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Sample {
        #[verin(1..=2)]
        id: u8,
        tags: BTreeSet<Tag>,
    }

    #[verin::domain(len_entries(1..=1), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Entries(BTreeMap<String, Cells>);

    type OptByte = Option<u8>;

    #[verin::model(no_serde, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct InMemoryOptSet {
        tags: BTreeSet<Option<()>>,
        nested: BTreeSet<Option<OptByte>>,
    }

    fn reread<T>(source: &T, expected: &str)
    where
        T: Serialize + DeserializeOwned + JsonSchema + PartialEq + std::fmt::Debug,
    {
        let wire = serde_json::to_string(source).unwrap();
        assert_eq!(wire, expected);
        let schema = json!(schemars::schema_for!(T));
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(validator.is_valid(&serde_json::from_str(&wire).unwrap()));
        let decoded: T = serde_json::from_str(&wire).unwrap();
        assert_eq!(&decoded, source);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), expected);
    }

    #[test]
    fn tagged_enum_set_members_survive_json_and_schema() {
        for (tags, wire) in [
            (BTreeSet::from([Tag::Absent]), r#"["absent"]"#),
            (BTreeSet::from([Tag::Present]), r#"["present"]"#),
            (BTreeSet::from([Tag::Absent, Tag::Present]), r#"["absent","present"]"#),
        ] {
            let groups = Groups::try_new(vec![tags.clone()]).unwrap();
            reread(&groups, &format!("[{wire}]"));
            let sample = Sample::try_new(1, tags).unwrap();
            reread(&sample, &format!(r#"{{"id":1,"tags":{wire}}}"#));
        }
        let in_memory = InMemoryOptSet::new(
            BTreeSet::from([None, Some(())]),
            BTreeSet::from([None, Some(None), Some(Some(1))]),
        );
        assert_eq!(in_memory.tags().len(), 2);
        assert_eq!(in_memory.nested().len(), 3);
    }

    #[test]
    fn tagged_enum_cells_roundtrip_across_all_states() {
        let cells = Cells::from([Ok(0), Ok(255), Err(Absence::Unset), Err(Absence::Null)]);
        let raw = BTreeMap::from([(String::from("k"), cells)]);
        let bounded = Entries::try_new(raw).unwrap();
        reread(&bounded, r#"{"k":[{"Ok":0},{"Ok":255},{"Err":"unset"},{"Err":"null"}]}"#);
    }

    #[test]
    fn duplicate_set_elements_fail_both_schema_and_decode() {
        use proptest::test_runner::{Config, TestRunner};

        let sample_schema = json!(schemars::schema_for!(Sample));
        let sample_val = jsonschema::validator_for(&sample_schema).unwrap();
        let dup_sample = r#"{"id":1,"tags":["absent","absent"]}"#;
        assert!(!sample_val.is_valid(&serde_json::from_str(dup_sample).unwrap()));
        let err = serde_json::from_str::<Sample>(dup_sample).unwrap_err().to_string();
        assert!(err.starts_with("field `tags`: duplicate set element at index 1"), "{err}");

        let groups_schema = json!(schemars::schema_for!(Groups));
        let groups_val = jsonschema::validator_for(&groups_schema).unwrap();
        let dup_groups = r#"[["present","present"]]"#;
        assert!(!groups_val.is_valid(&serde_json::from_str(dup_groups).unwrap()));
        let g_err = serde_json::from_str::<Groups>(dup_groups).unwrap_err().to_string();
        assert!(g_err.starts_with("index 0: duplicate set element at index 1"), "{g_err}");

        let entries_schema = json!(schemars::schema_for!(Entries));
        let entries_val = jsonschema::validator_for(&entries_schema).unwrap();
        let config = Config {
            cases: 64,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };
        TestRunner::new(config)
            .run(&proptest::num::u8::ANY, |byte| {
                let doc = format!(r#"{{"k":[{{"Ok":{byte}}},{{"Ok":{byte}}}]}}"#);
                assert!(!entries_val.is_valid(&serde_json::from_str(&doc).unwrap()));
                let err = serde_json::from_str::<Entries>(&doc).unwrap_err().to_string();
                assert!(err.starts_with("key `k`: duplicate set element at index 1"), "{err}");
                Ok(())
            })
            .unwrap();
    }
}

mod string_error_reachability {
    use verin::{DomainType, PrintableLine as Empty};

    #[verin::domain(bytes(1..=4), normal_relative_path, borrowed = PieceRef)]
    #[derive(Debug)]
    struct Piece(String);

    #[verin::domain(bytes(1..=4), normal_relative_path, predicate(Empty))]
    #[derive(Debug)]
    struct Custom(String);

    #[verin::domain(normal_relative_path, bytes(1..=4))]
    #[derive(Debug)]
    struct First(String);

    #[verin::domain(bytes(0..=4), normal_relative_path)]
    #[derive(Debug)]
    struct Zero(String);

    #[verin::domain(chars(1), bytes(1..=4), borrowed = OneRef)]
    #[derive(Debug)]
    struct One(String);

    #[verin::domain(chars(1), bytes(1..=3))]
    #[derive(Debug)]
    struct Three(String);

    #[verin::domain(normalize(ascii_uppercase), chars(1), each_char('A' | 'a'), each_char('A' | 'b'), borrowed = JointRef)]
    #[derive(Debug)]
    struct Joint(String);

    #[verin::domain(normalize(ascii_uppercase), chars(1), each_char('A' | 'a'), each_char('A' | 'a' | 'b'), borrowed = WideRef)]
    #[derive(Debug)]
    struct Wide(String);

    #[verin::domain(normalize(trim), chars(1), each_char('é'), borrowed = AccentRef)]
    #[derive(Debug)]
    struct Accent(String);

    #[verin::domain(normalize(trim), each_char('é' | '\u{a0}'), each_char('é' | '\u{2003}'), borrowed = CommonRef)]
    #[derive(Debug)]
    struct Common(String);

    #[verin::domain(normalize(trim), chars(1), each_char('é' | '\u{a0}'), borrowed = WhiteRef)]
    #[derive(Debug)]
    struct White(String);

    #[verin::domain(normalize(trim), chars(0), borrowed = BlankRef)]
    #[derive(Debug)]
    struct Blank(String);

    #[verin::domain(normalize(trim), chars(0..=1), borrowed = AnyRef)]
    #[derive(Debug)]
    struct Any(String);

    #[verin::domain(normalize(trim), bytes(1), each_char('A' | '\u{a0}'), borrowed = ByteRef)]
    #[derive(Debug)]
    struct Byte(String);

    #[verin::domain(normalize(trim), bytes(1..=2), each_char('A' | '\u{a0}'), borrowed = TwoRef)]
    #[derive(Debug)]
    struct Two(String);

    #[test]
    fn first_failure_and_borrowed_errors_are_exhaustive() {
        assert!(matches!(First::try_from(""), Err(FirstError::Empty)));
        assert!(matches!(Zero::try_from(""), Err(ZeroError::Empty)));
        assert!(matches!(Custom::try_from("é"), Err(CustomError::Empty(_))));
        for raw in ["", "hello", "\\", "/", "a/", ".", "..", "a"] {
            let result = Piece::try_from(raw);
            assert_eq!(result.as_ref().err(), PieceRef::try_new(raw).as_ref().err());
            match result {
                Ok(_) => assert_eq!(raw, "a"),
                Err(PieceError::ByteLen { actual }) => assert_eq!(actual, raw.len()),
                Err(PieceError::ForbiddenByte { .. }) => assert_eq!(raw, "\\"),
                Err(PieceError::AbsoluteRoot) => assert_eq!(raw, "/"),
                Err(PieceError::EmptySegment) => assert_eq!(raw, "a/"),
                Err(PieceError::CurrentSegment) => assert_eq!(raw, "."),
                Err(PieceError::ParentSegment) => assert_eq!(raw, ".."),
            }
        }
        for raw in ["", "🦀🦀"] {
            let OneError::CharLen { actual } = One::try_from(raw).unwrap_err();
            assert_eq!(actual, raw.chars().count());
            assert_eq!(OneRef::try_new(raw), Err(OneError::CharLen { actual }));
        }
        assert!(matches!(Three::try_from("🦀"), Err(ThreeError::ByteLen { actual: 4 })));
        let JointRefError::Domain(err) = JointRef::try_new("a").unwrap_err();
        let displayed: &dyn std::error::Error = &JointRefError::from(err);
        assert_eq!(displayed.to_string(), err.to_string());
        assert!(matches!(AccentRef::try_new(" "), Err(AccentRefError::Domain(_))));
        assert!(matches!(BlankRef::try_new(" "), Err(BlankRefError::Domain(_))));
        let ByteRefError::Domain(inner) = ByteRef::try_new("\u{a0}").unwrap_err();
        assert_eq!(inner, ByteError::ByteLen { actual: 2 });
        assert_eq!(WideRef::try_new("a"), Err(WideRefError::NotNormalized));
        assert_eq!(WhiteRef::try_new("\u{a0}"), Err(WhiteRefError::NotNormalized));
        assert_eq!(AnyRef::try_new(" "), Err(AnyRefError::NotNormalized));
        assert_eq!(TwoRef::try_new("\u{a0}"), Err(TwoRefError::NotNormalized));
        assert_eq!(Joint::try_from("a").unwrap().as_str(), "A");
        assert_eq!(Accent::try_from(" é ").unwrap().as_str(), "é");
        assert_eq!(Blank::try_from(" ").unwrap().as_str(), "");
        assert!(BlankRef::try_new("").is_ok());
        assert!(CommonRef::try_new("éé").is_ok());
        for raw in ["\u{a0}", "\u{2003}"] {
            assert!(matches!(CommonRef::try_new(raw), Err(CommonRefError::Domain(_))));
        }
    }

    #[verin::domain(each_char(ascii_digit), normal_relative_path, borrowed = DigitsRef)]
    #[derive(Debug)]
    struct Digits(String);

    #[verin::domain(bytes(1..=4), each_char(ascii_digit), normal_relative_path)]
    #[derive(Debug)]
    struct Year(String);

    #[test]
    fn alphabet_without_path_special_chars_collapses_path_check_to_non_empty() {
        for raw in ["", "1", "12", ".", "/", "1/2", "\\", "é"] {
            let result = Digits::try_from(raw);
            assert_eq!(result.as_ref().err(), DigitsRef::try_new(raw).as_ref().err());
            match result {
                Ok(_) => assert!(matches!(raw, "1" | "12")),
                Err(DigitsError::Empty) => assert_eq!(raw, ""),
                Err(DigitsError::InvalidChar { byte_offset, ch }) => {
                    assert_eq!(raw[byte_offset..].chars().next(), Some(ch));
                }
            }
            match Year::try_from(raw) {
                Ok(_) => assert!(matches!(raw, "1" | "12")),
                Err(YearError::ByteLen { actual }) => assert_eq!((raw, actual), ("", 0)),
                Err(YearError::InvalidChar { .. }) => assert_ne!(raw, ""),
            }
        }
    }

    #[verin::domain(bytes(2 | 4), chars(1..=4))]
    #[derive(Debug)]
    struct Token(String);

    #[verin::domain(bytes(2 | 4), chars(2..=4))]
    #[derive(Debug)]
    struct Pair(String);

    #[test]
    fn earlier_byte_lengths_bound_reachable_char_counts() {
        for raw in ["", "a", "é", "ab", "猫", "🦀", "éé", "abcd", "abcde"] {
            let valid = matches!(raw.len(), 2 | 4);
            match Token::try_from(raw) {
                Ok(_) => assert!(valid),
                Err(TokenError::ByteLen { actual }) => {
                    assert_eq!((actual, valid), (raw.len(), false));
                }
            }
            // Schema keeps the byte length bounds 2..=4 from the written specification.
            assert_eq!(Token::schema().denotes_str(raw), (2..=4).contains(&raw.len()));
            match Pair::try_from(raw) {
                Ok(_) => assert!(matches!(raw, "ab" | "éé" | "abcd")),
                Err(PairError::ByteLen { .. }) => assert!(!valid),
                Err(PairError::CharLen { actual }) => {
                    assert!(actual < 2);
                    assert_eq!((raw.chars().count(), valid), (actual, true));
                }
            }
        }
    }

    #[verin::domain(non_empty, chars(0..=1), bytes(1..=4))]
    #[derive(Debug)]
    struct Scalar(String);

    #[test]
    fn earlier_check_sets_lower_byte_bound() {
        for (raw, valid) in [("", false), ("a", true), ("🦀", true), ("ab", false)] {
            let empty = match Scalar::try_new(raw.to_owned()) {
                Ok(_) => None,
                Err(ScalarError::Empty) => Some(true),
                Err(ScalarError::CharLen { actual: _ }) => Some(false),
            };
            assert_eq!(empty, (!valid).then_some(raw.is_empty()));
        }
    }

    #[test]
    fn all_scalar_widths_and_whitespace() {
        let mut total = 0;
        for ch in char::MIN..=char::MAX {
            let mut buf = [0; 4];
            let raw = &*ch.encode_utf8(&mut buf);
            assert!(OneRef::try_new(raw).is_ok());
            assert_eq!(Three::try_from(raw).is_ok(), raw.len() <= 3);
            assert_eq!(JointRef::try_new(raw).is_ok(), ch == 'A');
            assert_eq!(AccentRef::try_new(raw).is_ok(), ch == 'é');
            assert!(BlankRef::try_new(raw).is_err());
            assert_eq!(ByteRef::try_new(raw).is_ok(), ch == 'A');
            assert_eq!(AnyRef::try_new(raw).is_ok(), !ch.is_whitespace());
            assert_eq!(
                PieceRef::try_new(raw).is_ok(),
                !ch.is_ascii_control() && !matches!(ch, '.' | '/' | '\\')
            );
            total += 1;
        }
        assert_eq!(total, 1_112_064);
        for raw in ["", "A", "é", "猫", "🦀", "AA"] {
            assert_eq!(One::schema().denotes_str(raw), raw.chars().count() == 1);
        }
    }

    #[test]
    fn short_strings_preserve_order_and_normalization() {
        let alphabet = ["", "a", "A", "b", " ", "\u{a0}", "é", "猫", "🦀", ".", "/", "\\"];
        for a in alphabet {
            for b in alphabet {
                for c in alphabet {
                    let raw = [a, b, c].concat();
                    let s = raw.as_str();
                    let valid_path = (1..=4).contains(&s.len())
                        && !s.contains('\\')
                        && s.split('/').all(|part| !matches!(part, "" | "." | ".."));
                    assert_eq!(PieceRef::try_new(s).is_ok(), valid_path);
                    assert_eq!(Piece::try_from(s).is_ok(), valid_path);
                    assert_eq!(One::try_from(s).is_ok(), s.chars().count() == 1);
                    assert_eq!(JointRef::try_new(s).is_ok(), s == "A");
                    assert_eq!(Joint::try_from(s).is_ok(), s.eq_ignore_ascii_case("A"));
                    assert_eq!(AccentRef::try_new(s).is_ok(), s == "é");
                    assert_eq!(Accent::try_from(s).is_ok(), s.trim() == "é");
                    assert_eq!(BlankRef::try_new(s).is_ok(), s.is_empty());
                    assert_eq!(Blank::try_from(s).is_ok(), s.trim().is_empty());
                    assert_eq!(ByteRef::try_new(s).is_ok(), s == "A");
                    assert_eq!(Byte::try_from(s).is_ok(), s.trim() == "A");
                }
            }
        }
    }
}

mod boundary_matrix {
    use proptest::test_runner::{Config, TestRunner};
    use std::cell::RefCell;
    use std::num::NonZeroI8;
    use verin::testing::{BoundaryProbe, assert_boundaries};
    use verin::{DomainType, Numeric, Predicate, Refined, Schema, Value};

    fn runner() -> TestRunner {
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    thread_local! {
        static SCHEMA: RefCell<Schema> = const { RefCell::new(Schema::Empty) };
        static INTS: RefCell<Vec<i128>> = const { RefCell::new(Vec::new()) };
    }

    struct Record;
    #[derive(verin::Value)]
    struct Probe<T: Value, P>(Refined<T, P>);
    impl<T: Value, P> DomainType for Probe<T, P>
    where
        P: Predicate<T, Error = ()>,
    {
        type Raw = T;
        type Predicate = P;
        type Error = ();
        fn try_new(raw: T) -> Result<Self, ()> {
            Refined::try_new(raw).map(Self)
        }
        fn as_inner(&self) -> &T {
            self.0.as_inner()
        }
        fn into_inner(self) -> T {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<T, P> {
            &self.0
        }
        fn into_refined(self) -> Refined<T, P> {
            self.0
        }
        fn from_refined(r: Refined<T, P>) -> Self {
            Self(r)
        }
        fn schema() -> Schema {
            SCHEMA.with_borrow(Clone::clone)
        }
    }

    impl<T: Numeric> Predicate<T> for Record {
        type Error = ();
        fn check(raw: &T) -> Result<(), ()> {
            let n = raw.to_i128();
            INTS.with_borrow_mut(|seen| seen.push(n));
            SCHEMA.with_borrow(|s| s.denotes_i128(n)).then_some(()).ok_or(())
        }
    }

    fn compare_ints<T: Numeric + BoundaryProbe>(a: i8, b: i8) {
        let min = i128::from(a.min(b));
        let max = i128::from(a.max(b));
        let split = !T::ALLOWS_ZERO && min < 0 && max > 0;
        SCHEMA.set(if split {
            Schema::NonZeroIntInterval { min, max }
        } else {
            Schema::IntInterval { min, max }
        });
        assert_boundaries::<Probe<T, Record>>();
        let mut actual = INTS.take();
        actual.sort_unstable();
        let mut expected = vec![min - 1, min, (min + max).div_euclid(2), max, max + 1];
        if split {
            expected.extend([-1, 1]);
        }
        expected.retain(|&n| i8::try_from(n).is_ok() && (T::ALLOWS_ZERO || n != 0));
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(actual, expected, "{min}..={max}");
    }

    use super::{FlightCode, OpaqueInt};
    use verin::CharSet;
    use verin::testing::try_assert_boundaries;

    thread_local! {
        static STRINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    struct RecordString;
    impl Predicate<String> for RecordString {
        type Error = ();
        fn check(raw: &String) -> Result<(), ()> {
            STRINGS.with_borrow_mut(|seen| seen.push(raw.clone()));
            SCHEMA.with_borrow(|s| s.denotes_str(raw)).then_some(()).ok_or(())
        }
    }

    fn strings(schema: Schema) -> Vec<String> {
        SCHEMA.set(schema);
        let checked = try_assert_boundaries::<Probe<String, RecordString>>();
        let seen = STRINGS.take();
        assert_eq!(checked, !seen.is_empty());
        seen
    }

    fn text(
        min_chars: usize,
        max_chars: usize,
        min_bytes: usize,
        max_bytes: Option<usize>,
        charset: CharSet,
    ) -> Schema {
        Schema::Str {
            min_chars,
            max_chars: Some(max_chars),
            min_bytes,
            max_bytes,
            charset,
            opaque: false,
        }
    }

    fn compare_neighbors(max: usize) {
        let seen = strings(text(1, max, 7, None, CharSet::ANY));
        assert!(seen.iter().any(|s| s.chars().count() == 2 && s.len() == 6));
        for bytes in [2, 3] {
            let seen = strings(text(3, max, bytes, None, CharSet::ANY));
            assert!(seen.iter().any(|s| s.is_ascii() && s.len() == 2));
        }
        let ascii = strings(text(1, max, 3, None, CharSet::ANY));
        assert!(ascii.iter().any(|s| s.is_ascii() && s.len() == 2));
        assert!(ascii.iter().any(|s| s.is_ascii() && s.len() == 3));
    }

    fn compare_lengths(lo: usize, hi: usize) {
        let expected: Vec<_> = (0..=hi + 1)
            .filter(|&n| [lo, hi, lo + (hi - lo) / 2, hi + 1].contains(&n) || n + 1 == lo)
            .collect();
        let mut actual: Vec<_> = strings(text(lo, hi, 0, None, CharSet::ANY))
            .iter()
            .map(|s| s.chars().count())
            .collect();
        actual.sort_unstable();
        assert_eq!(actual, expected);
    }

    /// Lengths of the probes that contain no excluded character.
    fn dimensions(charset: CharSet, schema: Schema) -> Vec<(usize, usize)> {
        let mut pairs: Vec<_> = strings(schema)
            .iter()
            .filter(|s| s.chars().all(|c| charset.contains(c)))
            .map(|s| (s.chars().count(), s.len()))
            .collect();
        pairs.sort_unstable();
        pairs
    }

    // Enumerate the small grid independently; for each axis keep its ends,
    // lower midpoint, and neighbors.
    fn compare_grid(min_chars: usize, max_chars: usize, min_bytes: usize, max_bytes: usize) {
        for (narrow, charset) in [(1, CharSet::ANY), (2, CharSet::literal('é'))] {
            compare_grid_of(narrow, charset, (min_chars, max_chars), (min_bytes, max_bytes));
        }
    }

    // `narrow` is the fewest bytes that one scalar of `charset` takes.
    fn compare_grid_of(
        narrow: usize,
        charset: CharSet,
        (min_chars, max_chars): (usize, usize),
        (min_bytes, max_bytes): (usize, usize),
    ) {
        let grid: Vec<_> =
            (0..=max_chars + 1).flat_map(|n| (narrow * n..=4 * n).map(move |m| (n, m))).collect();
        let valid: Vec<_> = grid
            .iter()
            .copied()
            .filter(|(n, m)| {
                (min_chars..=max_chars).contains(n) && (min_bytes..=max_bytes).contains(m)
            })
            .collect();
        let Some(&(first, _)) = valid.first() else { return };
        let last = valid.last().unwrap().0;
        let low = valid.iter().map(|p| p.1).min().unwrap();
        let high = valid.iter().map(|p| p.1).max().unwrap();
        let edges = |x: usize, y: usize| [x, x.saturating_sub(1), x + (y - x) / 2, y, y + 1];
        let mut expected = Vec::new();
        for n in edges(first, last) {
            expected.push(
                *grid.iter().filter(|p| p.0 == n).min_by_key(|p| p.1.abs_diff(min_bytes)).unwrap(),
            );
        }
        if narrow == 1 && min_bytes > max_chars {
            expected.push((first, min_bytes - 1));
        }
        for m in edges(low, high) {
            // No string of two-byte scalars is one byte long.
            expected
                .extend(grid.iter().filter(|p| p.1 == m).min_by_key(|p| p.0.abs_diff(max_chars)));
        }
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(
            dimensions(charset, text(min_chars, max_chars, min_bytes, Some(max_bytes), charset)),
            expected,
            "{narrow} bytes or more each, chars {min_chars}..={max_chars}, bytes {min_bytes}..={max_bytes}"
        );
    }

    #[verin::domain(normalize(ascii_uppercase), chars(1), no_proptest)]
    #[derive(Debug)]
    struct Upper(String);
    #[verin::domain(normalize(ascii_lowercase), chars(1), no_proptest)]
    #[derive(Debug)]
    struct Lower(String);

    mod tests {
        mod assert_boundaries {
            use super::super::*;

            #[test]
            fn every_signed_byte_interval() {
                for a in i8::MIN..=i8::MAX {
                    for b in a..=i8::MAX {
                        compare_ints::<i8>(a, b);
                        if a != 0 && b != 0 {
                            compare_ints::<NonZeroI8>(a, b);
                        }
                    }
                }
            }

            #[test]
            #[should_panic(expected = "schema value 3 must be accepted")]
            fn rejects_only_three() {
                struct ExceptThree;
                impl Predicate<NonZeroI8> for ExceptThree {
                    type Error = ();
                    fn check(raw: &NonZeroI8) -> Result<(), ()> {
                        let n = raw.get();
                        ((-2..=8).contains(&n) && n != 3).then_some(()).ok_or(())
                    }
                }
                SCHEMA.set(Schema::NonZeroIntInterval { min: -2, max: 8 });
                assert_boundaries::<Probe<NonZeroI8, ExceptThree>>();
            }

            #[test]
            fn visible_skips_and_empty_witness() {
                let assert_flight_boundaries: fn() = assert_boundaries::<FlightCode>;
                assert_flight_boundaries();
                assert!(!try_assert_boundaries::<FlightCode>());
                assert!(!try_assert_boundaries::<OpaqueInt>());
                assert_eq!(strings(Schema::Opaque), Vec::<String>::new());
                assert_eq!(strings(text(0, 5, 0, None, CharSet::EMPTY)), ["", "\0", "a"]);
                assert!(strings(text(1, 5, 0, None, CharSet::literal('é'))).contains(&"é".into()));
                for (raw, canonical) in [(" ab1 ", "AB1"), ("ab123456", "AB123456")] {
                    assert_eq!(FlightCode::try_new(raw.to_owned()).unwrap().as_inner(), canonical);
                    assert!(<FlightCode as DomainType>::Predicate::check(&raw.to_owned()).is_err());
                    assert!(
                        <FlightCode as DomainType>::Predicate::check(&canonical.to_owned()).is_ok()
                    );
                }
                for raw in [" ab ", " ab1234567 ", " AB! "] {
                    assert!(FlightCode::try_new(raw.to_owned()).is_err());
                }
            }

            #[test]
            #[should_panic(expected = "must be accepted")]
            fn rejects_empty_despite_zero_minimum() {
                struct Reject;
                impl Predicate<String> for Reject {
                    type Error = ();
                    fn check(_: &String) -> Result<(), ()> {
                        Err(())
                    }
                }
                SCHEMA.set(text(0, 5, 0, None, CharSet::EMPTY));
                assert_boundaries::<Probe<String, Reject>>();
            }

            #[test]
            #[should_panic(expected = "midpoint must be accepted")]
            fn accepts_only_endpoints() {
                struct Endpoints;
                impl Predicate<String> for Endpoints {
                    type Error = ();
                    fn check(s: &String) -> Result<(), ()> {
                        matches!(s.chars().count(), 1 | 3).then_some(()).ok_or(())
                    }
                }
                SCHEMA.set(text(1, 3, 0, None, CharSet::ANY));
                assert_boundaries::<Probe<String, Endpoints>>();
            }

            #[test]
            fn short_scalar_intervals() {
                for lo in 0..=8 {
                    for hi in lo..=8 {
                        compare_lengths(lo, hi);
                    }
                }
            }

            #[test]
            #[should_panic(expected = "min - 1 must be rejected (2 chars, 6 bytes)")]
            fn accepts_six_bytes_below_seven() {
                struct TooLoose;
                impl Predicate<String> for TooLoose {
                    type Error = ();
                    fn check(s: &String) -> Result<(), ()> {
                        ((1..=3).contains(&s.chars().count()) && s.len() >= 6)
                            .then_some(())
                            .ok_or(())
                    }
                }
                SCHEMA.set(text(1, 3, 7, None, CharSet::ANY));
                assert_boundaries::<Probe<String, TooLoose>>();
            }

            #[test]
            fn byte_minimum_neighbors() {
                compare_neighbors(3);
            }

            #[test]
            fn mixed_dimensions() {
                let seen = dimensions(CharSet::ANY, text(2, 3, 3, Some(5), CharSet::ANY));
                assert_eq!(seen, [(1, 3), (2, 2), (2, 3), (3, 3), (3, 4), (3, 5), (3, 6), (4, 4)]);
                // One byte is allowed but cannot be filled, so the middle is three.
                assert!(
                    strings(text(0, 2, 1, Some(4), CharSet::literal('é'))).contains(&"中".into())
                );
                for c in 0..=4 {
                    for d in c..=4 {
                        for b in 0..=8 {
                            for e in b..=8 {
                                compare_grid(c, d, b, e);
                            }
                        }
                    }
                }
            }

            #[test]
            fn canonical_complements() {
                assert!(
                    strings(text(2, 3, 0, None, CharSet::literal('a'))).contains(&"\0\0".into())
                );
                assert_eq!(Upper::try_new("a".into()).unwrap().as_inner(), "A");
                assert_eq!(Lower::try_new("A".into()).unwrap().as_inner(), "a");
                assert!(<Upper as DomainType>::Predicate::check(&"a".to_owned()).is_err());
                assert!(<Lower as DomainType>::Predicate::check(&"A".to_owned()).is_err());
                assert!(strings(Upper::schema()).contains(&"a".into()));
                assert!(strings(Lower::schema()).contains(&"A".into()));
                assert_boundaries::<Upper>();
                assert_boundaries::<Lower>();
                assert!(
                    strings(text(
                        1,
                        2,
                        0,
                        None,
                        CharSet { ascii_mask: u128::MAX, allow_non_ascii: false }
                    ))
                    .contains(&"é".into())
                );
                assert!(
                    strings(text(1, 2, 2, Some(6), CharSet::literal('é'))).contains(&"é".into())
                );
            }
        }
    }

    mod proptests {
        mod assert_boundaries {
            use super::super::*;

            #[test]
            fn signed_byte_intervals() {
                runner()
                    .run(&(proptest::num::i8::ANY, proptest::num::i8::ANY), |(a, b)| {
                        compare_ints::<i8>(a, b);
                        let radius = a.saturating_abs().max(1);
                        compare_ints::<NonZeroI8>(-radius, radius);
                        compare_ints::<NonZeroI8>(
                            if a == 0 { 1 } else { a },
                            if b == 0 { -1 } else { b },
                        );
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            fn skipped_or_empty() {
                runner()
                    .run(&(0usize..=8, "[a-z0-9]{3,8}"), |(max, code)| {
                        assert_eq!(strings(text(0, max, 0, None, CharSet::EMPTY)), ["", "\0", "a"]);
                        assert!(
                            strings(text(1, max + 1, 0, None, CharSet::literal('é')))
                                .contains(&"é".into())
                        );
                        assert_eq!(strings(Schema::Opaque), Vec::<String>::new());
                        assert!(!try_assert_boundaries::<FlightCode>());
                        assert!(!try_assert_boundaries::<OpaqueInt>());
                        let expected = code.to_ascii_uppercase();
                        assert_eq!(
                            FlightCode::try_new(format!(" {code} ")).unwrap().as_inner(),
                            &expected
                        );
                        assert!(<FlightCode as DomainType>::Predicate::check(&expected).is_ok());
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            fn scalar_midpoints_and_neighbors() {
                runner()
                    .run(&(0usize..=16, 0usize..=16), |(a, b)| {
                        compare_lengths(a.min(b), a.max(b));
                        compare_neighbors(3 + a % 4);
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            fn utf8_edges_and_exclusions() {
                runner()
                    .run(
                        &(1usize..=5, 0usize..=4, 0usize..=3, 0u8..128),
                        |(n, extra, gap, excluded)| {
                            compare_grid(n - 1, n + gap, n, n + extra);
                            compare_grid(1, 3, 7, 7 + extra);
                            let charset =
                                CharSet { ascii_mask: !(1u128 << excluded), allow_non_ascii: true };
                            assert!(
                                strings(text(1, n, 0, None, charset))
                                    .contains(&char::from(excluded).to_string())
                            );
                            assert!(
                                strings(text(1, n, 2, Some(4 * n), CharSet::literal('é')))
                                    .contains(&"é".into())
                            );
                            Ok(())
                        },
                    )
                    .unwrap();
            }
        }
    }
}

mod proptests {
    mod str_domain_strategy {
        use proptest::test_runner::{Config, TestRunner};
        use verin::testing::str_domain_strategy;

        #[verin::domain(chars(1), bytes(2), each_char('é'))]
        #[derive(Debug)]
        struct Accent(String);

        #[verin::domain(normal_relative_path, chars(3), bytes(3), each_char('.'))]
        #[derive(Debug)]
        struct Dots(String);

        #[verin::domain(normal_relative_path, chars(1), bytes(1), each_char(':'))]
        #[derive(Debug)]
        struct Colon(String);

        #[test]
        fn samples_singletons_without_automatic_arbitrary() {
            let strategy = (
                str_domain_strategy::<Accent>(),
                str_domain_strategy::<Dots>(),
                str_domain_strategy::<Colon>(),
            );
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&strategy, |(accent, dots, colon)| {
                    assert_eq!(accent.as_str(), "é");
                    assert_eq!(dots.as_str(), "...");
                    assert_eq!(colon.as_str(), ":");
                    Ok(())
                })
                .unwrap();
        }
    }
}

mod denotes_str {
    use verin::{CharSet, DomainType};

    #[verin::domain(chars(1), each_char(ascii_hexdigit_lower))]
    #[derive(Debug)]
    struct Lower(String);

    #[verin::domain(chars(1), each_char(ascii_hexdigit_upper))]
    #[derive(Debug)]
    struct Upper(String);

    #[verin::domain(chars(1), each_char(ascii_hexdigit_lower), each_char('f'))]
    #[derive(Debug)]
    struct LowerF(String);

    #[verin::domain(chars(1), each_char(ascii_hexdigit_upper), each_char('F'))]
    #[derive(Debug)]
    struct UpperF(String);

    #[verin::domain(normal_relative_path, each_char(';'))]
    #[derive(Debug)]
    struct Semicolon(String);

    #[test]
    fn ascii_tables_and_literal_intersections() {
        for c in '\0'..='\x7f' {
            let s = c.to_string();
            let lower = "0123456789abcdef".contains(c);
            let upper = "0123456789ABCDEF".contains(c);
            let safe = (' '..='~').contains(&c) && !"./:\\".contains(c);
            assert_eq!(CharSet::PATH_SEGMENT_SAFE.contains(c), safe);
            assert_eq!(Lower::try_new(s.clone()).is_ok(), lower);
            assert_eq!(Lower::schema().denotes_str(&s), lower);
            assert_eq!(Upper::try_new(s.clone()).is_ok(), upper);
            assert_eq!(Upper::schema().denotes_str(&s), upper);
            assert_eq!(LowerF::try_new(s.clone()).is_ok(), c == 'f');
            assert_eq!(LowerF::schema().denotes_str(&s), c == 'f');
            assert_eq!(UpperF::try_new(s.clone()).is_ok(), c == 'F');
            assert_eq!(UpperF::schema().denotes_str(&s), c == 'F');
            assert_eq!(Semicolon::try_new(s.clone()).is_ok(), c == ';');
            assert_eq!(Semicolon::schema().denotes_str(&s), c == ';');
        }
    }
}

mod model_map_schemars {
    use serde_json::{Value, json};
    use verin::{Schema, schema_to_schemars};

    fn check(max: i128, span: i128) {
        let min = max - span;
        let keys = schema_to_schemars(&Schema::IntInterval { min, max });
        let map = Value::from(verin::__private::model_map_schemars(
            1,
            1,
            &keys,
            &serde_json::Map::new(),
            schemars::Schema::from(true),
        ));
        let names = &map["propertyNames"];
        assert_eq!(names["enum"].is_array(), span <= 64);
        assert_eq!(names["pattern"].is_string(), span > 64);
        let validator = jsonschema::validator_for(&map).unwrap();
        for key in [min - 1, min, min + 1, max - 1, max, max + 1] {
            let accepted = validator.is_valid(&json!({(key.to_string()): 1}));
            assert_eq!(accepted, (min..=max).contains(&key), "{min}..={max} key {key}");
        }
    }

    #[test]
    fn negative_keys_at_pattern_threshold() {
        check(-100, 64);
        check(-100, 65);
    }

    #[test]
    fn negative_key_neighbors_match_interval() {
        use proptest::test_runner::{Config, TestRunner};
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(&(-1000i128..=-2, 65i128..=512), |(max, span)| {
            check(max, 64);
            check(max, span);
            Ok(())
        })
        .unwrap();
    }
}

#[cfg(feature = "serde")]
mod wide_integer_bridge {
    use std::num::{NonZeroI128, NonZeroU128};

    use serde_json::Value;

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Unsigned(Vec<u128>);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Signed(Vec<i128>);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Positive(Vec<NonZeroU128>);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct NonZeroSigned(Vec<NonZeroI128>);

    fn check<T>(sign: &str)
    where
        T: schemars::JsonSchema + serde::Serialize + serde::de::DeserializeOwned,
    {
        let mut schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
        assert_eq!(schema["uniqueItems"], true);
        let unique = jsonschema::validator_for(&schema).unwrap();
        schema.as_object_mut().unwrap().remove("uniqueItems");
        let items = jsonschema::validator_for(&schema).unwrap();

        let n = 1_u128 << 64;
        for (a, b, distinct_in_value) in
            [(1, 1, false), (1, 2, true), (n, n + 1, false), (n, n + 8192, true)]
        {
            let wire = format!("[{sign}{a},{sign}{b}]");
            let typed = serde_json::from_str::<T>(&wire);
            assert_eq!(typed.is_ok(), a != b);
            if let Ok(pair) = typed {
                assert_eq!(serde_json::to_string(&pair).unwrap(), wire);
            }
            let value = serde_json::from_str::<Value>(&wire).unwrap();
            assert_eq!(value[0] != value[1], distinct_in_value);
            assert!(items.is_valid(&value));
            assert_eq!(unique.is_valid(&value), distinct_in_value);
        }
    }

    #[test]
    fn unique_items_compares_numbers_left_after_value_parsing() {
        check::<Unsigned>("");
        check::<Signed>("-");
        check::<Positive>("");
        check::<NonZeroSigned>("-");
    }
}

mod custom_hints {
    use proptest::{
        strategy::{Strategy, ValueTree},
        test_runner::{Config, RngSeed, TestRunner},
    };
    use verin::testing::{
        str_domain_strategy, str_domain_strategy_from_pred, str_domain_strategy_trimmed,
    };

    #[verin::domain(
        normalize(trim_ascii),
        chars(32),
        each_char('a' | '\\'),
        predicate(verin::NormalRelativePath)
    )]
    #[derive(Debug)]
    struct Path(String);
    #[verin::domain(chars(1), bytes(2), predicate(verin::LenBytesEither<2, 3>))]
    #[derive(Debug)]
    struct Scalar(String);
    #[verin::domain(chars(1), bytes(2), predicate(verin::IsAsciiTrimmed))]
    #[derive(Debug)]
    struct AsciiTrimmed(String);
    type SampleHint = verin::LenBytesEither<40, 41>;
    #[verin::domain(normalize(trim_ascii), each_char('a'), predicate(SampleHint))]
    #[derive(Debug)]
    struct Length(String);
    #[cfg(feature = "unicode")]
    #[verin::domain(
        normalize(trim_ascii),
        chars(64),
        each_char('K' | '中'),
        predicate(verin::IsNfc)
    )]
    #[derive(Debug)]
    struct Normal(String);

    fn config() -> Config {
        Config {
            cases: 16,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        }
    }

    fn check(seed: u64) {
        let start = || TestRunner::new(Config { rng_seed: RngSeed::Fixed(seed), ..config() });
        let scalar = str_domain_strategy::<Scalar>();
        let mut r = start();
        let mut samples = std::collections::BTreeSet::new();
        for _ in 0..256 {
            let value = scalar.new_tree(&mut r).unwrap().current();
            assert_eq!(value.as_str().len(), 2);
            samples.insert(value.as_str().to_owned());
        }
        assert!(samples.len() > 4, "{samples:?}");
        assert!((0..262_144).any(|_| scalar.new_tree(&mut r).unwrap().current().as_str() == "λ"));
        let trimmed = str_domain_strategy::<AsciiTrimmed>();
        assert!((0..262_144).any(|_| trimmed.new_tree(&mut r).unwrap().current().as_str() == "λ"));
        for s in [
            str_domain_strategy::<Path>(),
            str_domain_strategy_trimmed::<Path>(),
            str_domain_strategy_from_pred::<Path>(true),
        ] {
            assert_eq!(s.new_tree(&mut start()).unwrap().current().as_str(), "a".repeat(32));
        }
        for s in [
            str_domain_strategy::<Length>(),
            str_domain_strategy_trimmed::<Length>(),
            str_domain_strategy_from_pred::<Length>(true),
        ] {
            let word = s.new_tree(&mut start()).unwrap().current();
            assert!(matches!(word.as_str().len(), 40 | 41));
        }
        #[cfg(feature = "unicode")]
        for s in [
            str_domain_strategy::<Normal>(),
            str_domain_strategy_trimmed::<Normal>(),
            str_domain_strategy_from_pred::<Normal>(true),
        ] {
            assert_eq!(s.new_tree(&mut start()).unwrap().current().as_str(), "中".repeat(64));
        }
    }

    mod tests {
        mod str_domain_strategy_trimmed {
            #[test]
            fn samples_unicode_and_respects_path_and_length_hints() {
                // Reaches lambda in both scalar and trimmed draws.
                super::super::check(42);
            }
        }
    }

    mod proptests {
        mod str_domain_strategy_trimmed {
            #[test]
            fn samples_unicode_and_respects_path_and_length_hints() {
                super::super::TestRunner::new(super::super::config())
                    .run(&proptest::arbitrary::any::<u64>(), |seed| {
                        super::super::check(seed);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

/// Optional map keys whose JSON schema includes `null` alongside the key type.
#[cfg(all(feature = "schemars", feature = "serde"))]
mod optional_keys {
    use serde::de::DeserializeOwned;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[verin::domain(chars(1), each_char(ascii_uppercase), no_proptest)]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Code(String);

    #[verin::domain(1..=12, no_proptest)]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Month(u8);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Cabin {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
    }

    #[verin::domain(len_entries(1..=2), no_proptest, no_serde)]
    #[derive(Debug)]
    struct Codes(BTreeMap<Option<Code>, u8>);

    #[verin::domain(len_entries(1..=2), no_proptest, no_serde)]
    #[derive(Debug)]
    struct Months(BTreeMap<Option<Month>, u8>);

    #[verin::domain(len_entries(1..=2), no_proptest, no_serde)]
    #[derive(Debug)]
    struct Cabins(BTreeMap<Option<Cabin>, u8>);

    fn check<S: schemars::JsonSchema, D: DeserializeOwned>(names: &[(&str, bool)]) {
        let schema = jsonschema::validator_for(schemars::schema_for!(S).as_value()).unwrap();
        for &(name, accepted) in names {
            let wire = json!({ name: 1 });
            assert_eq!(serde_json::from_str::<D>(&wire.to_string()).is_ok(), accepted, "{name}");
            assert_eq!(schema.is_valid(&wire), accepted, "{name}");
        }
    }

    #[test]
    fn schema_accepts_the_names_that_the_reader_accepts() {
        check::<Codes, BTreeMap<Option<Code>, u8>>(&[
            ("A", true),
            ("AB", false),
            ("a", false),
            ("", false),
        ]);
        check::<Months, BTreeMap<Option<Month>, u8>>(&[
            ("1", true),
            ("12", true),
            ("0", false),
            ("13", false),
            ("x", false),
        ]);
        check::<Cabins, BTreeMap<Option<Cabin>, u8>>(&[
            ("economy", true),
            ("first", false),
            ("null", false),
        ]);
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn map_key_schemas_preserve_integral_float_integer_limits() {
    use serde_json::json;
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    #[verin::domain(2..=4, no_proptest)]
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Key(u8);

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    struct DecimalBounds(Key);
    impl schemars::JsonSchema for DecimalBounds {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("DecimalBounds")
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({
                "type": "integer",
                "minimum": 2.0,
                "maximum": 4.0
            })
        }
    }

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    struct NzFloatZero(core::num::NonZeroI8);
    impl schemars::JsonSchema for NzFloatZero {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("NzFloatZero")
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({
                "type": "integer",
                "minimum": -128.0,
                "maximum": 127.0,
                "not": { "const": 0.0 }
            })
        }
    }

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug)]
    struct Table<K: Ord>(BTreeMap<K, bool>);

    let dec_schema = schemars::schema_for!(Table<DecimalBounds>);
    let dec_val = jsonschema::validator_for(dec_schema.as_value()).unwrap();
    for (k, ok) in [("0", false), ("1", false), ("2", true), ("3", true), ("4", true), ("5", false)]
    {
        let doc = json!({ k: true });
        assert_eq!(dec_val.is_valid(&doc), ok, "DecimalBounds key {k}");
        assert_eq!(serde_json::from_str::<Table<DecimalBounds>>(&doc.to_string()).is_ok(), ok);
    }

    let nz_schema = schemars::schema_for!(Table<NzFloatZero>);
    let nz_val = jsonschema::validator_for(nz_schema.as_value()).unwrap();
    assert!(!nz_val.is_valid(&json!({ "0": true })));
    assert!(nz_val.is_valid(&json!({ "1": true })));
    assert!(nz_val.is_valid(&json!({ "-1": true })));
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn map_key_schemas_preserve_one_of_exclusivity_and_sibling_restrictions() {
    use serde_json::json;
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    enum Key {
        A,
        B,
    }

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    #[serde(transparent)]
    struct ExclusiveKey(Key);
    impl schemars::JsonSchema for ExclusiveKey {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("ExclusiveKey")
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({
                "oneOf": [
                    { "type": "string", "enum": ["A", "C"] },
                    { "type": "string", "enum": ["B", "C"] }
                ]
            })
        }
    }

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    #[serde(transparent)]
    struct SiblingNotKey(Key);
    impl schemars::JsonSchema for SiblingNotKey {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("SiblingNotKey")
        }
        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({
                "anyOf": [
                    { "type": "string", "enum": ["A", "B", "C"] },
                    { "type": "object" }
                ],
                "not": { "const": "C" }
            })
        }
    }

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug)]
    struct Table<K: Ord>(BTreeMap<K, u8>);

    for (schema, label) in [
        (schemars::schema_for!(Table<ExclusiveKey>), "ExclusiveKey"),
        (schemars::schema_for!(Table<SiblingNotKey>), "SiblingNotKey"),
    ] {
        let val = jsonschema::validator_for(schema.as_value()).unwrap();
        assert!(val.is_valid(&json!({ "A": 1 })), "{label} should accept A");
        assert!(val.is_valid(&json!({ "B": 1 })), "{label} should accept B");
        assert!(!val.is_valid(&json!({ "C": 1 })), "{label} must reject C");
    }
}

#[cfg(all(feature = "schemars", feature = "serde"))]
#[test]
fn map_key_schemas_preserve_percent_encoded_urn_and_relative_resource_refs() {
    use serde_json::json;
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
    enum Key {
        A,
        B,
    }

    macro_rules! resource_key {
        ($name:ident, $id:expr, $target:expr) => {
            #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value, serde::Deserialize)]
            #[serde(transparent)]
            struct $name(Key);
            impl schemars::JsonSchema for $name {
                fn schema_name() -> Cow<'static, str> {
                    Cow::Borrowed(stringify!($name))
                }
                fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                    schemars::json_schema!({
                        "$id": $id,
                        "type": "string",
                        "$defs": { "Letters": { "enum": ["A", "B"] } },
                        "allOf": [{ "$ref": $target }]
                    })
                }
            }
        };
    }

    resource_key!(
        EncodedRefKey,
        "https://example.org/key",
        "https://example.org/key#/%24defs/Letters"
    );
    resource_key!(UrnRefKey, "urn:example:key", "urn:example:key#/$defs/Letters");
    resource_key!(RelativeRefKey, "https://example.org/key", "key#/$defs/Letters");

    #[verin::domain(len_entries(1..=2), no_proptest)]
    #[derive(Debug)]
    struct Table<K: Ord>(BTreeMap<K, u8>);

    for (schema, label) in [
        (schemars::schema_for!(Table<EncodedRefKey>), "EncodedRefKey"),
        (schemars::schema_for!(Table<UrnRefKey>), "UrnRefKey"),
        (schemars::schema_for!(Table<RelativeRefKey>), "RelativeRefKey"),
    ] {
        let val = jsonschema::validator_for(schema.as_value()).unwrap();
        assert!(val.is_valid(&json!({ "A": 1 })), "{label} should accept A");
        assert!(val.is_valid(&json!({ "B": 1 })), "{label} should accept B");
        assert!(!val.is_valid(&json!({ "C": 1 })), "{label} must reject C");
    }
}

#[test]
fn bare_distinct_collection_schema_and_proptest_stay_unbounded() {
    use proptest::strategy::{Strategy as _, ValueTree as _};
    use serde_json::json;

    #[verin::domain(distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Tags(Vec<u8>);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    struct Entry {
        id: u8,
    }

    impl Entry {
        fn id(&self) -> &u8 {
            &self.id
        }
    }

    impl schemars::JsonSchema for Entry {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("BareDistinctEntry")
        }

        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let id_schema = generator.subschema_for::<u8>();
            schemars::json_schema!({
                "type": "object",
                "properties": { "id": id_schema },
                "required": ["id"],
                "additionalProperties": false
            })
        }
    }

    impl proptest::arbitrary::Arbitrary for Entry {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): ()) -> Self::Strategy {
            proptest::strategy::Strategy::prop_map(proptest::arbitrary::any::<u8>(), |id| Self {
                id,
            })
            .boxed()
        }
    }

    #[verin::domain(distinct_by(Entry::id, wire_key_preserving))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Entries(Vec<Entry>);

    let tag_schema = serde_json::to_value(schemars::schema_for!(Tags)).unwrap();
    let tag_validator = jsonschema::validator_for(&tag_schema).unwrap();
    for len in [0_u8, 1, 16, 17, 200] {
        let items: Vec<u8> = (0..len).collect();
        let tags = Tags::try_new(items.clone()).unwrap();
        let wire = json!(items);
        assert!(tag_validator.is_valid(&wire), "{len} items refused by {tag_schema}");
        assert_eq!(tags.as_inner().len(), usize::from(len));
        #[cfg(feature = "serde")]
        assert_eq!(serde_json::from_value::<Tags>(wire).unwrap(), tags);
    }
    assert!(!tag_validator.is_valid(&json!([1, 1])));

    let entry_schema = serde_json::to_value(schemars::schema_for!(Entries)).unwrap();
    let entry_validator = jsonschema::validator_for(&entry_schema).unwrap();
    for len in [0_u8, 1, 16, 17] {
        let items: Vec<Entry> = (0..len).map(|id| Entry { id }).collect();
        let entries = Entries::try_new(items).unwrap();
        let wire: serde_json::Value = (0..len).map(|id| json!({ "id": id })).collect();
        assert!(entry_validator.is_valid(&wire), "{len} entries refused by {entry_schema}");
        assert_eq!(entries.as_inner().len(), usize::from(len));
        #[cfg(feature = "serde")]
        assert_eq!(serde_json::from_value::<Entries>(wire).unwrap(), entries);
    }

    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let tag_strategy = proptest::arbitrary::any::<Tags>();
    let mut saw_multi_tags = false;
    for _ in 0..64 {
        let tags = tag_strategy.new_tree(&mut runner).unwrap().current();
        let mut sorted = tags.as_inner().clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), tags.as_inner().len());
        saw_multi_tags |= tags.as_inner().len() > 1;
    }
    assert!(saw_multi_tags, "bare distinct generator must draw multi-item vectors");

    let entry_strategy = proptest::arbitrary::any::<Entries>();
    let mut saw_multi_entries = false;
    for _ in 0..64 {
        let entries = entry_strategy.new_tree(&mut runner).unwrap().current();
        let mut ids: Vec<u8> = entries.as_inner().iter().map(|e| *e.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), entries.as_inner().len());
        saw_multi_entries |= entries.as_inner().len() > 1;
    }
    assert!(saw_multi_entries, "bare distinct_by generator must draw multi-item vectors");
}

#[test]
fn single_multibyte_path_domains_sample_full_scalar_range() {
    use proptest::strategy::{Strategy as _, ValueTree as _};
    use std::collections::BTreeSet;

    #[verin::domain(chars(1), bytes(2), normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct TwoBytePath(String);

    #[verin::domain(chars(1), bytes(3), normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct ThreeBytePath(String);

    #[verin::domain(chars(1), bytes(4), normal_relative_path)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct FourBytePath(String);

    #[verin::domain(len(5..=5), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FiveTwoBytePaths(Vec<TwoBytePath>);

    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let seen_two: BTreeSet<_> = (0..64)
        .map(|_| {
            proptest::arbitrary::any::<TwoBytePath>()
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .as_str()
                .to_owned()
        })
        .collect();
    assert!(seen_two.len() > 4, "expected >4 distinct 2-byte path chars, got {seen_two:?}");
    let seen_three: BTreeSet<_> = (0..64)
        .map(|_| {
            proptest::arbitrary::any::<ThreeBytePath>()
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .as_str()
                .to_owned()
        })
        .collect();
    assert!(seen_three.len() > 4, "expected >4 distinct 3-byte path chars, got {seen_three:?}");
    let seen_four: BTreeSet<_> = (0..64)
        .map(|_| {
            proptest::arbitrary::any::<FourBytePath>()
                .new_tree(&mut runner)
                .unwrap()
                .current()
                .as_str()
                .to_owned()
        })
        .collect();
    assert!(seen_four.len() > 4, "expected >4 distinct 4-byte path chars, got {seen_four:?}");

    let five =
        proptest::arbitrary::any::<FiveTwoBytePaths>().new_tree(&mut runner).unwrap().current();
    assert_eq!(five.as_inner().len(), 5);
}

#[test]
fn distinct_negative_keys_shrink_all_the_way_toward_zero() {
    use proptest::strategy::{Strategy as _, ValueTree as _};
    use std::collections::BTreeMap;

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Side {
        Left,
        Right,
    }

    #[verin::domain(-2..=0)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Neg(i8);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PairNeg(Vec<Neg>);

    #[verin::domain(len_entries(2..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NegMap(BTreeMap<Neg, Side>);

    fn project(n: &Neg) -> &i8 {
        n.as_inner()
    }

    #[verin::domain(len(2..=2), distinct_by(project))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Projected(Vec<Neg>);

    fn assert_shrinks_neg_pair<T: proptest::arbitrary::Arbitrary>(extract: impl Fn(T) -> Vec<i8>) {
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let strategy = proptest::arbitrary::any::<T>();
        let mut checked = 0_usize;
        for _ in 0..256 {
            let mut tree = strategy.new_tree(&mut runner).unwrap();
            let mut before = extract(tree.current());
            before.sort_unstable();
            if before != [-2, -1] {
                continue;
            }
            while tree.simplify() {}
            let mut after = extract(tree.current());
            after.sort_unstable();
            assert_eq!(after, [-1, 0]);
            checked += 1;
        }
        assert!(checked > 0, "expected at least one [-2, -1] draw");
    }

    assert_shrinks_neg_pair::<PairNeg>(|v| v.as_inner().iter().map(|n| *n.as_inner()).collect());
    assert_shrinks_neg_pair::<NegMap>(|m| m.as_inner().keys().map(|n| *n.as_inner()).collect());
    assert_shrinks_neg_pair::<Projected>(|v| v.as_inner().iter().map(|n| *n.as_inner()).collect());
}

#[test]
fn map_key_property_names_enforce_exact_or_drop_contract() {
    use serde_json::{Map, Value, json};

    let empty_defs = Map::new();
    let project = |key: &Value| {
        Value::from(verin::__private::model_map_schemars(
            0,
            4,
            &schemars::Schema::try_from(key.clone()).unwrap(),
            &empty_defs,
            schemars::Schema::from(true),
        ))
    };

    // Integer key schemas that translate completely must match the key schema on every probe.
    let exact_int_schemas = [
        json!({"type": "integer", "minimum": 2}),
        json!({"type": "integer", "minimum": 2.0}),
        json!({"type": "integer", "minimum": 1.5}),
        json!({"type": "integer", "minimum": -5}),
        json!({"type": "integer", "maximum": 3}),
        json!({"type": "integer", "maximum": 3.5}),
        json!({"type": "integer", "maximum": -5}),
        json!({"type": "integer", "exclusiveMinimum": 0.0}),
        json!({"type": "integer", "exclusiveMinimum": 1}),
        json!({"type": "integer", "exclusiveMaximum": 3}),
        json!({"type": "integer", "const": 4}),
        json!({"type": "integer", "enum": [1, 3, -1]}),
        json!({"type": "integer", "enum": [1, 3, -1], "minimum": 1, "not": {"const": 3}}),
        json!({"type": "integer", "minimum": -5, "maximum": 5, "not": {"enum": [-1, 0, 2]}}),
        json!({"type": "integer", "not": {}}),
        json!({"type": "integer", "not": false}),
    ];
    let int_probes = [-10_i64, -6, -5, -4, -1, 0, 1, 2, 3, 4, 5, 10, 100];
    for ks in &exact_int_schemas {
        let kv = jsonschema::validator_for(ks).unwrap();
        let ms = project(ks);
        assert!(ms.get("propertyNames").is_some(), "expected exact propertyNames for {ks}");
        let mv = jsonschema::validator_for(&ms).unwrap();
        for p in int_probes {
            assert_eq!(
                mv.is_valid(&json!({ p.to_string(): 1 })),
                kv.is_valid(&json!(p)),
                "key schema {ks} disagreed with map schema {ms} at {p}"
            );
        }
    }

    // Untranslatable constraints must drop `propertyNames` rather than emit partial constraints.
    for ks in [
        json!({"type": "integer", "minimum": 2, "multipleOf": 2}),
        json!({"type": "integer", "not": {"minimum": 2}}),
        json!({"type": "integer", "anyOf": [{"minimum": 2}, {"maximum": -2}]}),
        json!({"type": "integer", "oneOf": [{"const": 1}, {"const": 2}]}),
        json!({"type": "integer", "allOf": [{"minimum": 1}, {"maximum": 5}]}),
        json!({"type": "boolean", "const": true}),
        json!({"type": "boolean", "enum": [false]}),
        json!({"not": {"type": "string", "pattern": "x"}}),
        json!({"pattern": "^a"}),
    ] {
        let ms = project(&ks);
        assert!(
            ms.get("propertyNames").is_none(),
            "expected dropped propertyNames for {ks}, got {}",
            ms["propertyNames"]
        );
    }
}

#[cfg(all(feature = "serde", feature = "schemars"))]
#[test]
fn total_map_json_schema_and_model_field_match_wire_contract() {
    use serde_json::{Value, json};

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Tier {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
    }

    #[verin::domain(1..=10_000)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(u32);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FareSheet {
        raw: verin::TotalMap<Tier, u32>,
        prices: verin::TotalMap<Tier, Price>,
    }

    let root = schemars::schema_for!(FareSheet);
    let schema_val = Value::from(root);
    let validator = jsonschema::validator_for(&schema_val).unwrap();

    // Canonical order and strict closed-object constraints on each TotalMap field.
    assert_eq!(schema_val["properties"]["raw"]["type"], json!("object"));
    assert_eq!(schema_val["properties"]["raw"]["required"], json!(["economy", "business"]));
    assert_eq!(schema_val["properties"]["raw"]["additionalProperties"], json!(false));

    let sheet = FareSheet::new(
        verin::TotalMap::try_new([(Tier::Economy, 100), (Tier::Business, 400)]).unwrap(),
        verin::TotalMap::try_new([
            (Tier::Economy, Price::try_new(100).unwrap()),
            (Tier::Business, Price::try_new(400).unwrap()),
        ])
        .unwrap(),
    );
    let wire = serde_json::to_value(&sheet).unwrap();
    assert!(validator.is_valid(&wire), "valid FareSheet must satisfy schema: {wire}");

    for invalid in [
        // Missing key in TotalMap.
        json!({"raw": {"economy": 100}, "prices": {"economy": 100, "business": 400}}),
        // Extra unknown key in TotalMap.
        json!({"raw": {"economy": 100, "business": 400, "first": 900}, "prices": {"economy": 100, "business": 400}}),
        // Out-of-range domain value inside TotalMap.
        json!({"raw": {"economy": 100, "business": 400}, "prices": {"economy": 0, "business": 400}}),
        // Non-object value for TotalMap.
        json!({"raw": [100, 400], "prices": {"economy": 100, "business": 400}}),
    ] {
        assert!(!validator.is_valid(&invalid), "schema must reject invalid payload: {invalid}");
        assert!(
            serde_json::from_value::<FareSheet>(invalid.clone()).is_err(),
            "serde must reject invalid payload: {invalid}"
        );
    }
}

#[cfg(all(feature = "serde", feature = "url"))]
#[test]
fn http_url_wire_decoding_agrees_with_json_schema() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    use serde_json::Value;
    use url::Url;

    #[verin::domain(http_url)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Link(Url);

    let schema = serde_json::to_value(schemars::schema_for!(Link)).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();

    for valid in
        ["http://h/", "https://example.com/hook", "https://EXAMPLE.COM", "http://example.com/a b"]
    {
        let j = Value::from(valid);
        assert!(serde_json::from_value::<Link>(j.clone()).is_ok(), "Link must accept {valid:?}");
        assert!(
            serde_json::from_value::<verin::Refined<Url, verin::HttpUrl>>(j.clone()).is_ok(),
            "Refined<Url, HttpUrl> must accept {valid:?}"
        );
        assert!(validator.is_valid(&j), "schema must accept {valid:?}");
    }

    // Prefix/leading-garbage inputs are refused by both decoder and `^https?://` schema.
    for schema_and_decode_rejected in [
        "HTTP://A",
        "Https://h/",
        "http:h",
        "http:/h",
        "http:\\\\h",
        "  http://h",
        "\thttp://h",
        "\u{1}http://h",
    ] {
        let j = Value::from(schema_and_decode_rejected);
        assert!(!validator.is_valid(&j), "schema must reject {schema_and_decode_rejected:?}");
        assert!(
            serde_json::from_value::<Link>(j.clone()).is_err(),
            "Link must reject {schema_and_decode_rejected:?}"
        );
        assert!(
            serde_json::from_value::<verin::Refined<Url, verin::HttpUrl>>(j).is_err(),
            "Refined<Url, HttpUrl> must reject {schema_and_decode_rejected:?}"
        );
    }

    // Trailing spaces and ASCII controls satisfy the intentionally conservative
    // `^https?://` schema pattern, while the decoder strictly rejects them.
    for decode_only_rejected in [
        "http://h ",
        "http://h  ",
        "http://a\tb/",
        "http://a\nb/",
        "http://a\rb/",
        "http://example.com/a\0b",
        "http://example.com/a\u{1f}b",
        "http://example.com/a\x7fb",
    ] {
        let j = Value::from(decode_only_rejected);
        assert!(
            validator.is_valid(&j),
            "conservative ^https?:// schema over-accepts {decode_only_rejected:?}"
        );
        assert!(
            serde_json::from_value::<Link>(j.clone()).is_err(),
            "Link must reject {decode_only_rejected:?}"
        );
        assert!(
            serde_json::from_value::<verin::Refined<Url, verin::HttpUrl>>(j).is_err(),
            "Refined<Url, HttpUrl> must reject {decode_only_rejected:?}"
        );
    }

    let candidate = prop_oneof![
        proptest::sample::select(vec![
            "http://",
            "https://",
            "HTTP://",
            "Https://",
            "http:",
            "http:/",
            "http:\\\\",
            "  http://",
            "\thttp://",
            "\u{1}http://",
        ])
        .prop_flat_map(|prefix| (
            Just(prefix),
            "[a-zA-Z0-9./\\t\\n\\r ]{0,16}",
            proptest::sample::select(vec!["", " ", "\t", "\n", "\x7f"]),
        ))
        .prop_map(|(p, body, tail)| format!("{p}{body}{tail}")),
        ".{0,32}",
    ];
    TestRunner::new(Config { cases: 256, failure_persistence: None, ..Config::default() })
        .run(&candidate, |raw| {
            let j = Value::from(raw.as_str());
            let dom = serde_json::from_value::<Link>(j.clone());
            let refined = serde_json::from_value::<verin::Refined<Url, verin::HttpUrl>>(j.clone());
            prop_assert_eq!(dom.is_ok(), refined.is_ok(), "mismatch on {:?}", raw);
            if dom.is_ok() {
                prop_assert!(validator.is_valid(&j), "accepted {:?} refused by schema", raw);
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn manual_proptest_domains_models_and_collections_sample_inside_default_models() {
    use std::collections::BTreeMap;

    #[verin::domain(1..=9, manual_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct ManualDigit(u8);

    impl proptest::arbitrary::Arbitrary for ManualDigit {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            (1_u8..=9_u8).prop_map(|n| Self::try_new(n).unwrap()).boxed()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct NotEvenLen;
    impl core::fmt::Display for NotEvenLen {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("odd")
        }
    }
    struct EvenLen;
    impl verin::Predicate<str> for EvenLen {
        type Error = NotEvenLen;
        fn check(value: &str) -> Result<(), Self::Error> {
            if value.len().is_multiple_of(2) { Ok(()) } else { Err(NotEvenLen) }
        }
    }

    #[verin::domain(non_empty, predicate(EvenLen), manual_proptest, error_copy)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EvenWord(String);

    impl proptest::arbitrary::Arbitrary for EvenWord {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            proptest::strategy::Just(Self::try_new("ab".to_owned()).unwrap()).boxed()
        }
    }

    #[verin::domain(len(1..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ManualVec(Vec<ManualDigit>);

    impl proptest::arbitrary::Arbitrary for ManualVec {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            proptest::arbitrary::any::<ManualDigit>()
                .prop_map(|d| Self::try_new(vec![d]).unwrap())
                .boxed()
        }
    }

    #[verin::domain(len_entries(1..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ManualMap(BTreeMap<ManualDigit, EvenWord>);

    impl proptest::arbitrary::Arbitrary for ManualMap {
        type Parameters = ();
        type Strategy = proptest::strategy::BoxedStrategy<Self>;

        fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy as _;
            (proptest::arbitrary::any::<ManualDigit>(), proptest::arbitrary::any::<EvenWord>())
                .prop_map(|(k, v)| Self::try_new(BTreeMap::from([(k, v)])).unwrap())
                .boxed()
        }
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Bundle {
        digit: ManualDigit,
        word: EvenWord,
        list: ManualVec,
        map: ManualMap,
    }

    prop_total(proptest::prelude::any::<Bundle>(), |b| {
        assert!((1..=9).contains(b.digit().as_inner()));
        assert!(b.word().as_str().len().is_multiple_of(2));
        assert_eq!(b.list().as_inner().len(), 1);
        assert_eq!(b.map().as_inner().len(), 1);
    });
}

#[test]
fn manual_schemars_domains_and_closed_sets_emit_schemas_inside_default_models() {
    #[verin::domain(1..=9, manual_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CustomDigit(u8);

    impl schemars::JsonSchema for CustomDigit {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("CustomDigit")
        }

        fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({ "type": "integer", "minimum": 1, "maximum": 9 })
        }
    }

    #[verin::closed_set(manual_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum CustomMode {
        Fast,
    }

    impl schemars::JsonSchema for CustomMode {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("CustomMode")
        }

        fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({ "type": "string", "enum": ["Fast"] })
        }
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Config {
        digit: CustomDigit,
        mode: CustomMode,
    }

    let schema = serde_json::to_value(schemars::schema_for!(Config)).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&json!({ "digit": 5, "mode": "Fast" })));
    assert!(!validator.is_valid(&json!({ "digit": 0, "mode": "Fast" })));
}

fn serialize_schema_json<T: schemars::JsonSchema>() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::default()
        .with(|s| s.contract = schemars::generate::Contract::Serialize)
        .into_generator();
    serde_json::to_value(generator.into_root_schema_for::<T>()).unwrap()
}

#[cfg(feature = "serde")]
fn check_norm_contract<T>(accepted_raw: &[&str], rejected_de: &[&str], rejected_ser: &[&str])
where
    T: schemars::JsonSchema + serde::de::DeserializeOwned + serde::Serialize,
{
    let de_json = serde_json::to_value(schemars::schema_for!(T)).unwrap();
    let ser_json = serialize_schema_json::<T>();
    let de_v = jsonschema::validator_for(&de_json).unwrap();
    let ser_v = jsonschema::validator_for(&ser_json).unwrap();

    for &raw in accepted_raw {
        let decoded: Result<T, _> = serde_json::from_value(json!(raw));
        assert!(decoded.is_ok(), "serde rejected {raw:?}: {:?}", decoded.err());
        let decoded = decoded.unwrap();
        assert!(de_v.is_valid(&json!(raw)), "Deserialize schema rejected {raw:?}: {de_json}");
        let encoded = serde_json::to_value(&decoded).unwrap();
        assert!(ser_v.is_valid(&encoded), "Serialize schema rejected {encoded}: {ser_json}");
    }
    for &bad in rejected_de {
        assert!(!de_v.is_valid(&json!(bad)), "Deserialize schema accepted {bad:?}: {de_json}");
    }
    for &bad in rejected_ser {
        assert!(!ser_v.is_valid(&json!(bad)), "Serialize schema accepted {bad:?}: {ser_json}");
    }
}

#[cfg(feature = "serde")]
#[test]
fn normalized_string_deserialize_and_serialize_contracts() {
    #[verin::domain(normalize(trim), chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimChars(String);

    #[verin::domain(normalize(trim_ascii), chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimAsciiChars(String);

    #[verin::domain(normalize(ascii_lowercase), chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LowerChars(String);

    #[verin::domain(normalize(ascii_uppercase), chars(1..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UpperChars(String);

    #[verin::domain(normalize(trim, ascii_uppercase), chars(1..=3), each_char(ascii_uppercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimUpperAlpha(String);

    #[verin::domain(normalize(trim), bytes(3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimExactBytes(String);

    #[verin::domain(normalize(trim), printable_line, chars(1..=6))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimPrintable(String);

    #[verin::domain(normalize(trim), normal_relative_path, chars(1..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimPath(String);

    #[verin::domain(normalize(ascii_lowercase), bytes(2 | 4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LowerDiscrete(String);

    check_norm_contract::<TrimChars>(
        &["a", " ab ", "\u{0085}abc\u{3000}"],
        &["", &" ".repeat(68)],
        &["", "abcd"],
    );
    check_norm_contract::<TrimAsciiChars>(
        &["a", " \tab\r\n ", "\u{000b}"],
        &["", &" ".repeat(68)],
        &["", "abcd"],
    );
    check_norm_contract::<LowerChars>(&["a", "AB", "aBc"], &["", "ABCD"], &["", "AB", "abcd"]);
    check_norm_contract::<UpperChars>(&["A", "ab", "AbC"], &["", "abcd"], &["", "ab", "ABCD"]);
    check_norm_contract::<TrimUpperAlpha>(
        &[" ab ", "\u{0085}aBc"],
        &["", " a1 ", " a b "],
        &["ab", " A "],
    );
    check_norm_contract::<TrimExactBytes>(
        &["abc", " abc ", "éa"],
        &["", &" ".repeat(68)],
        &["", "abcd"],
    );
    check_norm_contract::<TrimPrintable>(
        &[" hi ya ", "\t a b \n"],
        &["", "a\x01b", "a\nb"],
        &["\ta\n"],
    );
    check_norm_contract::<TrimPath>(&[" a/b "], &["", &" ".repeat(73)], &["", "123456789"]);
    check_norm_contract::<LowerDiscrete>(
        &["ab", "AB", "AbCd"],
        &["a", "abc", "ab12"],
        &["AB", "abc"],
    );
}

#[cfg(feature = "serde")]
#[test]
fn normalized_string_edge_caps_and_minima_match_serde() {
    const NORM_MAX: usize = 3;

    #[verin::domain(normalize(trim), chars(1..=NORM_MAX))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConstMaxTrim(String);

    #[verin::domain(normalize(trim), bytes(1 | 8), bytes(1..=7))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FilteredDiscrete(String);

    #[verin::domain(normalize(trim), each_char(ascii_lowercase), bytes(2 | 8), chars(3..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RaisedMinDiscrete(String);

    #[verin::domain(normalize(trim), each_char('a'), each_char('b'), chars(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EmptyAlphabetTrim(String);

    #[verin::domain(normalize(trim), bytes(1..=4), chars(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BytesCapTighter(String);

    #[verin::domain(normalize(trim), each_char('é'), bytes(2..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NonAsciiBytesTrim(String);

    let filtered_de = serde_json::to_value(schemars::schema_for!(FilteredDiscrete)).unwrap();
    assert_eq!(filtered_de["minLength"], json!(1));
    assert_eq!(filtered_de["maxLength"], json!(65));
    let pad64_a = format!("{}a", " ".repeat(64));
    let pad65_a = format!("{}a", " ".repeat(65));
    assert!(serde_json::from_value::<FilteredDiscrete>(json!(pad65_a)).is_err());
    check_norm_contract::<FilteredDiscrete>(
        &["a", &pad64_a],
        &["", &pad65_a, &" ".repeat(66)],
        &["", "12345678"],
    );

    let raised_de = serde_json::to_value(schemars::schema_for!(RaisedMinDiscrete)).unwrap();
    assert_eq!(raised_de["minLength"], json!(8));
    assert_eq!(raised_de["maxLength"], json!(72));
    check_norm_contract::<RaisedMinDiscrete>(
        &["abcdefgh", "  abcdefgh  "],
        &["abcdefg"],
        &["abcdefg", "  abcdefgh  "],
    );

    let empty_de = serde_json::to_value(schemars::schema_for!(EmptyAlphabetTrim)).unwrap();
    assert_eq!(empty_de["minLength"], json!(0));
    assert_eq!(empty_de["maxLength"], json!(66));
    let pad66 = " ".repeat(66);
    check_norm_contract::<EmptyAlphabetTrim>(&["", &pad66], &["a", &" ".repeat(67)], &[" "]);

    let bc_de = serde_json::to_value(schemars::schema_for!(BytesCapTighter)).unwrap();
    assert_eq!(bc_de["maxLength"], json!(68));
    let pad67_a = format!("{}a", " ".repeat(67));
    check_norm_contract::<BytesCapTighter>(&["a", &pad67_a], &["", &" ".repeat(69)], &["123"]);

    let const_de = serde_json::to_value(schemars::schema_for!(ConstMaxTrim)).unwrap();
    assert_eq!(const_de["minLength"], json!(1));
    assert_eq!(const_de["maxLength"], json!(67));
    check_norm_contract::<ConstMaxTrim>(&["a", " ab "], &["", &" ".repeat(68)], &["", "abcd"]);

    let non_ascii_de = serde_json::to_value(schemars::schema_for!(NonAsciiBytesTrim)).unwrap();
    assert_eq!(non_ascii_de["maxLength"], json!(68));
    let pad66_e = format!("{}é", " ".repeat(66));
    check_norm_contract::<NonAsciiBytesTrim>(&["é", &pad66_e], &["", &" ".repeat(69)], &["ééé"]);
}

#[test]
fn normalized_string_trim_whitespace_matches_every_unicode_scalar() {
    #[verin::domain(normalize(trim), each_char('a'), chars(0..=1))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UnicodeTrimA(String);

    #[verin::domain(normalize(trim_ascii), each_char('a'), chars(0..=1))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AsciiTrimA(String);

    let uni_schema = serde_json::to_value(schemars::schema_for!(UnicodeTrimA)).unwrap();
    let uni_v = jsonschema::validator_for(&uni_schema).unwrap();
    let ascii_schema = serde_json::to_value(schemars::schema_for!(AsciiTrimA)).unwrap();
    let ascii_v = jsonschema::validator_for(&ascii_schema).unwrap();

    for ch in '\0'..=char::MAX {
        if ch == 'a' {
            continue;
        }
        let s = ch.to_string();
        assert_eq!(
            uni_v.is_valid(&json!(s)),
            ch.is_whitespace(),
            "trim whitespace mismatch for U+{:04X}",
            ch as u32
        );
        assert_eq!(
            ascii_v.is_valid(&json!(s)),
            ch.is_ascii() && (ch as u8).is_ascii_whitespace(),
            "trim_ascii whitespace mismatch for U+{:04X}",
            ch as u32
        );
    }
}

#[test]
fn normalized_string_trim_overlapping_pattern_rejects_long_padding() {
    #[verin::domain(normalize(trim), printable_line, chars(1..=2048))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LongTrimPrintable(String);

    #[verin::domain(normalize(trim_ascii), printable_line, chars(1..=2048))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LongTrimAsciiPrintable(String);

    let padded_inputs = [
        format!("{}\u{0001}", " ".repeat(2_100)),
        format!("a{}a{}\u{0001}", " ".repeat(1_000), " ".repeat(1_000)),
    ];
    for schema in [
        serde_json::to_value(schemars::schema_for!(LongTrimPrintable)).unwrap(),
        serde_json::to_value(schemars::schema_for!(LongTrimAsciiPrintable)).unwrap(),
    ] {
        let v = jsonschema::validator_for(&schema).unwrap();
        for input in &padded_inputs {
            assert!(!v.is_valid(&json!(input)));
        }
    }
}

#[test]
fn normalized_string_map_keys_respect_contract_in_isolated_models() {
    use std::collections::BTreeMap;

    #[verin::domain(normalize(trim), chars(1..=3), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct TrimKey(String);

    #[verin::domain(normalize(ascii_lowercase), chars(1..=3), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct LowerKey(String);

    #[verin::domain(normalize(trim, ascii_uppercase), chars(2..=4), each_char(ascii_uppercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct TrimUpperKey(String);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimKeyMap {
        #[verin(len_entries(1..=4))]
        entries: BTreeMap<TrimKey, u8>,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LowerKeyMap {
        #[verin(len_entries(1..=4))]
        entries: BTreeMap<LowerKey, u8>,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrimUpperKeyMap {
        #[verin(len_entries(1..=4))]
        entries: BTreeMap<TrimUpperKey, u8>,
    }

    let check_map = |de_schema: serde_json::Value,
                     ser_schema: serde_json::Value,
                     raw_ok: &str,
                     canon_ok: &str,
                     bad: &str| {
        assert!(de_schema["properties"]["entries"].get("propertyNames").is_some());
        assert!(ser_schema["properties"]["entries"].get("propertyNames").is_some());
        let de_v = jsonschema::validator_for(&de_schema).unwrap();
        let ser_v = jsonschema::validator_for(&ser_schema).unwrap();
        assert!(de_v.is_valid(&json!({ "entries": { raw_ok: 1 } })));
        assert!(!ser_v.is_valid(&json!({ "entries": { raw_ok: 1 } })));
        assert!(ser_v.is_valid(&json!({ "entries": { canon_ok: 1 } })));
        assert!(!de_v.is_valid(&json!({ "entries": { bad: 1 } })));
        assert!(!ser_v.is_valid(&json!({ "entries": { bad: 1 } })));
    };

    check_map(
        serde_json::to_value(schemars::schema_for!(TrimKeyMap)).unwrap(),
        serialize_schema_json::<TrimKeyMap>(),
        " ab ",
        "ab",
        "12",
    );
    check_map(
        serde_json::to_value(schemars::schema_for!(LowerKeyMap)).unwrap(),
        serialize_schema_json::<LowerKeyMap>(),
        "Ab",
        "ab",
        "12",
    );
    check_map(
        serde_json::to_value(schemars::schema_for!(TrimUpperKeyMap)).unwrap(),
        serialize_schema_json::<TrimUpperKeyMap>(),
        " ab ",
        "AB",
        "a1",
    );
}

#[cfg(feature = "serde")]
#[test]
fn normalized_string_constructive_proptest_soundness() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    #[verin::domain(normalize(trim), chars(1..=4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropTrim(String);

    #[verin::domain(normalize(trim_ascii, ascii_uppercase), chars(1..=4), each_char(ascii_uppercase | ascii_digit))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropTrimAsciiUpper(String);

    #[verin::domain(normalize(ascii_lowercase), bytes(2 | 4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PropLowerDiscrete(String);

    fn validators<T: schemars::JsonSchema>() -> (jsonschema::Validator, jsonschema::Validator) {
        let de =
            jsonschema::validator_for(&serde_json::to_value(schemars::schema_for!(T)).unwrap())
                .unwrap();
        let ser = jsonschema::validator_for(&serialize_schema_json::<T>()).unwrap();
        (de, ser)
    }

    fn flip_case(s: &str, mask: u8, to_upper: bool) -> String {
        s.chars()
            .enumerate()
            .map(|(i, c)| match (((mask >> (i % 8)) & 1) == 1, to_upper) {
                (true, true) => c.to_ascii_uppercase(),
                (true, false) => c.to_ascii_lowercase(),
                (false, _) => c,
            })
            .collect()
    }

    fn assert_roundtrip<T>(
        raw: &str,
        expected: &T,
        canonical: &str,
        de: &jsonschema::Validator,
        ser: &jsonschema::Validator,
    ) where
        T: PartialEq + std::fmt::Debug + serde::de::DeserializeOwned + serde::Serialize,
    {
        let decoded: T = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(&decoded, expected);
        assert!(de.is_valid(&json!(raw)));
        let encoded = serde_json::to_value(&decoded).unwrap();
        assert_eq!(encoded, json!(canonical));
        assert!(ser.is_valid(&encoded));
    }

    let (trim_de, trim_ser) = validators::<PropTrim>();
    let (tau_de, tau_ser) = validators::<PropTrimAsciiUpper>();
    let (ld_de, ld_ser) = validators::<PropLowerDiscrete>();
    let uni_ws = proptest::sample::select(&[' ', '\t', '\n', '\u{000b}', '\u{0085}', '\u{3000}']);
    let ascii_ws = proptest::sample::select(&[' ', '\t', '\n', '\x0c', '\r']);
    let mut runner = TestRunner::new(Config {
        cases: 64,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(
            &(
                any::<PropTrim>(),
                any::<PropTrimAsciiUpper>(),
                any::<PropLowerDiscrete>(),
                proptest::collection::vec(uni_ws.clone(), 0..=8),
                proptest::collection::vec(uni_ws, 0..=8),
                proptest::collection::vec(ascii_ws.clone(), 0..=8),
                proptest::collection::vec(ascii_ws, 0..=8),
                any::<u8>(),
            ),
            |(pt, ptau, pld, u_pre, u_suf, a_pre, a_suf, mask)| {
                let raw_trim = format!(
                    "{}{}{}",
                    u_pre.into_iter().collect::<String>(),
                    pt.as_inner(),
                    u_suf.into_iter().collect::<String>(),
                );
                assert_roundtrip(&raw_trim, &pt, pt.as_inner(), &trim_de, &trim_ser);

                let raw_tau = format!(
                    "{}{}{}",
                    a_pre.into_iter().collect::<String>(),
                    flip_case(ptau.as_inner(), mask, false),
                    a_suf.into_iter().collect::<String>(),
                );
                assert_roundtrip(&raw_tau, &ptau, ptau.as_inner(), &tau_de, &tau_ser);

                let raw_ld = flip_case(pld.as_inner(), mask, true);
                assert_roundtrip(&raw_ld, &pld, pld.as_inner(), &ld_de, &ld_ser);
                Ok(())
            },
        )
        .unwrap();
}

#[test]
fn manual_serde_distinct_vec_schema_omits_unique_items() {
    #[verin::domain(len(2..=2), distinct, manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ManualBytes(Vec<u8>);

    #[cfg(feature = "serde")]
    impl serde::Serialize for ManualBytes {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.as_inner().serialize(serializer)
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for ManualBytes {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let raw = Vec::<u8>::deserialize(deserializer)?;
            Self::try_new(raw).map_err(serde::de::Error::custom)
        }
    }

    let schema = serde_json::to_value(schemars::schema_for!(ManualBytes)).unwrap();
    assert_eq!(schema.get("type").and_then(|v| v.as_str()), Some("array"));
    assert_eq!(schema.get("minItems").and_then(serde_json::Value::as_u64), Some(2));
    assert_eq!(schema.get("maxItems").and_then(serde_json::Value::as_u64), Some(2));
    assert!(
        schema.get("uniqueItems").is_none(),
        "manual_serde distinct vector must not emit uniqueItems: {schema}"
    );
}

mod distinct_vec_json_uniqueness {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    use serde_json::json;

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct BoundedNum(u8);

    #[verin::domain(chars(1..=8), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Slug(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tag {
        Alpha,
        Beta,
    }

    #[verin::domain(len(2..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct DistinctNums(Vec<BoundedNum>);

    #[verin::domain(len(2..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueSlugs(Vec<Slug>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueTags(Vec<Tag>);

    #[verin::domain(len(2..=3), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueOptNums(Vec<Option<BoundedNum>>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueClosedKeyMaps(Vec<BTreeMap<Tag, BoundedNum>>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueKeyedMaps(Vec<BTreeMap<Slug, BoundedNum>>);

    #[verin::domain(1s..=60s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct ShortDur(Duration);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueDurations(Vec<ShortDur>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueRawNestedVecs(Vec<Vec<BoundedNum>>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueSets(Vec<BTreeSet<BoundedNum>>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NestedConcreteVecDomain(Vec<DistinctNums>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecTree(Vec<RecTree>);

    #[verin::domain(len_entries(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecMapTree(BTreeMap<u8, RecMapTree>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecTreeA(Vec<RecTreeB>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecTreeB(Vec<RecTreeA>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenVec<T>(Vec<T>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecGenTree(Vec<GenVec<RecGenTree>>);

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RecModel {
        children: Vec<RecModel>,
    }

    type Decimal = u8;

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct BareDecInt(Decimal);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueBareDecInts(Vec<BareDecInt>);

    #[verin::domain(len(2..=4), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericDistinct<T>(Vec<T>);

    #[verin::domain(1..=10, serde_cfg(all()))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct CfgOnNum(u8);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CfgOnDistinct(Vec<CfgOnNum>);

    #[verin::domain(len(2..=2), distinct, no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NoSerdeBytes(Vec<u8>);

    #[derive(verin::Value, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Sign {
        NegZero,
        PosZero,
    }

    impl verin::WireInjective for Sign {}

    #[cfg(feature = "serde")]
    impl serde::Serialize for Sign {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            match self {
                Self::NegZero => (-0.0_f64).serialize(serializer),
                Self::PosZero => 0.0_f64.serialize(serializer),
            }
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for Sign {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let v = f64::deserialize(deserializer)?;
            if v == 0.0 && v.is_sign_negative() {
                Ok(Self::NegZero)
            } else if v == 0.0 {
                Ok(Self::PosZero)
            } else {
                Err(serde::de::Error::custom("expected signed zero"))
            }
        }
    }

    impl schemars::JsonSchema for Sign {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("Sign")
        }

        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({ "type": "number" })
        }
    }

    #[derive(verin::Value, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    enum UntaggedKey {
        Num(u8),
        Text(String),
    }

    impl verin::WireInjective for UntaggedKey {}

    #[cfg(feature = "serde")]
    impl serde::Serialize for UntaggedKey {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            match self {
                Self::Num(n) => serializer.serialize_str(&n.to_string()),
                Self::Text(s) => serializer.serialize_str(s),
            }
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for UntaggedKey {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let s = String::deserialize(deserializer)?;
            Ok(s.parse::<u8>().map_or(Self::Text(s), Self::Num))
        }
    }

    impl schemars::JsonSchema for UntaggedKey {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("UntaggedKey")
        }

        fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            schemars::json_schema!({ "type": "string" })
        }
    }

    #[verin::domain(1..=10, manual_serde)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct ManualNum(u8);

    impl verin::WireInjective for ManualNum {}

    #[cfg(feature = "serde")]
    impl serde::Serialize for ManualNum {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.as_inner().serialize(serializer)
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for ManualNum {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let raw = u8::deserialize(deserializer)?;
            Self::try_new(raw).map_err(serde::de::Error::custom)
        }
    }

    #[verin::domain(1..=10, serde_cfg(any()))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct CfgOffNum(u8);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctSigns(Vec<Sign>);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctUntaggedMaps(Vec<BTreeMap<UntaggedKey, u8>>);

    #[verin::domain(len(2..=2), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctManualElem(Vec<ManualNum>);

    #[verin::domain(len(2..=2), distinct, no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CfgOffDistinct(Vec<CfgOffNum>);

    #[test]
    fn emits_unique_items_for_proved_json_unique_elements() {
        for (label, schema) in [
            ("DistinctNums", serde_json::to_value(schemars::schema_for!(DistinctNums)).unwrap()),
            ("UniqueSlugs", serde_json::to_value(schemars::schema_for!(UniqueSlugs)).unwrap()),
            ("UniqueTags", serde_json::to_value(schemars::schema_for!(UniqueTags)).unwrap()),
            ("UniqueOptNums", serde_json::to_value(schemars::schema_for!(UniqueOptNums)).unwrap()),
            (
                "UniqueClosedKeyMaps",
                serde_json::to_value(schemars::schema_for!(UniqueClosedKeyMaps)).unwrap(),
            ),
            (
                "UniqueKeyedMaps",
                serde_json::to_value(schemars::schema_for!(UniqueKeyedMaps)).unwrap(),
            ),
            (
                "UniqueDurations",
                serde_json::to_value(schemars::schema_for!(UniqueDurations)).unwrap(),
            ),
            (
                "UniqueRawNestedVecs",
                serde_json::to_value(schemars::schema_for!(UniqueRawNestedVecs)).unwrap(),
            ),
            ("UniqueSets", serde_json::to_value(schemars::schema_for!(UniqueSets)).unwrap()),
            (
                "UniqueBareDecInts",
                serde_json::to_value(schemars::schema_for!(UniqueBareDecInts)).unwrap(),
            ),
            (
                "GenericDistinct<BoundedNum>",
                serde_json::to_value(schemars::schema_for!(GenericDistinct<BoundedNum>)).unwrap(),
            ),
            ("CfgOnDistinct", serde_json::to_value(schemars::schema_for!(CfgOnDistinct)).unwrap()),
            ("NoSerdeBytes", serde_json::to_value(schemars::schema_for!(NoSerdeBytes)).unwrap()),
        ] {
            assert_eq!(
                schema.get("uniqueItems"),
                Some(&json!(true)),
                "{label} must emit uniqueItems: true: {schema}"
            );
        }

        let validator = jsonschema::validator_for(
            &serde_json::to_value(schemars::schema_for!(DistinctNums)).unwrap(),
        )
        .unwrap();
        assert!(validator.is_valid(&json!([1, 2, 3])));
        assert!(!validator.is_valid(&json!([1, 1, 2])));

        let generic_validator = jsonschema::validator_for(
            &serde_json::to_value(schemars::schema_for!(GenericDistinct<BoundedNum>)).unwrap(),
        )
        .unwrap();
        assert!(generic_validator.is_valid(&json!([1, 2])));
        assert!(!generic_validator.is_valid(&json!([2, 2])));
    }

    #[test]
    fn omits_unique_items_for_unproved_or_colliding_wire_elements() {
        let sign_schema = serde_json::to_value(schemars::schema_for!(DistinctSigns)).unwrap();
        let generic_sign_schema =
            serde_json::to_value(schemars::schema_for!(GenericDistinct<Sign>)).unwrap();
        let untagged_schema =
            serde_json::to_value(schemars::schema_for!(DistinctUntaggedMaps)).unwrap();
        let manual_elem_schema =
            serde_json::to_value(schemars::schema_for!(DistinctManualElem)).unwrap();
        let cfg_off_schema = serde_json::to_value(schemars::schema_for!(CfgOffDistinct)).unwrap();
        let nested_concrete_schema =
            serde_json::to_value(schemars::schema_for!(NestedConcreteVecDomain)).unwrap();

        for (label, schema) in [
            ("DistinctSigns", &sign_schema),
            ("GenericDistinct<Sign>", &generic_sign_schema),
            ("DistinctUntaggedMaps", &untagged_schema),
            ("DistinctManualElem", &manual_elem_schema),
            ("CfgOffDistinct", &cfg_off_schema),
            ("NestedConcreteVecDomain", &nested_concrete_schema),
        ] {
            assert!(schema.get("uniqueItems").is_none(), "{label} must omit uniqueItems: {schema}");
        }

        let sign_pair = DistinctSigns::try_new(vec![Sign::NegZero, Sign::PosZero]).unwrap();
        assert_eq!(sign_pair.as_inner(), &[Sign::NegZero, Sign::PosZero]);
        let pair = DistinctUntaggedMaps::try_new(vec![
            BTreeMap::from([(UntaggedKey::Num(1), 7)]),
            BTreeMap::from([(UntaggedKey::Text(String::from("1")), 7)]),
        ])
        .unwrap();
        assert_eq!(pair.as_inner().len(), 2);

        let sign_validator = jsonschema::validator_for(&sign_schema).unwrap();
        let signed_zeros = json!([-0.0, 0.0]);
        assert!(sign_validator.is_valid(&signed_zeros));
        #[cfg(feature = "serde")]
        {
            let decoded: DistinctSigns = serde_json::from_value(signed_zeros).unwrap();
            assert_eq!(decoded, sign_pair);

            let untagged_validator = jsonschema::validator_for(&untagged_schema).unwrap();
            let wire = serde_json::to_value(&pair).unwrap();
            assert!(untagged_validator.is_valid(&wire));
        }
    }

    #[test]
    fn recursive_collection_domains_compile_without_const_cycles() {
        let leaf = RecTree::try_new(vec![]).unwrap();
        let tree = RecTree::try_new(vec![leaf]).unwrap();
        assert_eq!(tree.as_inner().len(), 1);

        let empty_map = RecMapTree::try_new(BTreeMap::new()).unwrap();
        let map_tree = RecMapTree::try_new(BTreeMap::from([(1, empty_map)])).unwrap();
        assert_eq!(map_tree.as_inner().len(), 1);

        let b_leaf = RecTreeB::try_new(vec![]).unwrap();
        let a_node = RecTreeA::try_new(vec![b_leaf]).unwrap();
        assert_eq!(a_node.as_inner().len(), 1);

        let gen_leaf = GenVec::try_new(vec![]).unwrap();
        let gen_tree = RecGenTree::try_new(vec![gen_leaf]).unwrap();
        assert_eq!(gen_tree.as_inner().len(), 1);

        let model_leaf = RecModel::new(vec![]);
        let model_node = RecModel::new(vec![model_leaf]);
        assert_eq!(model_node.children().len(), 1);

        for schema in [
            serde_json::to_value(schemars::schema_for!(RecTree)).unwrap(),
            serde_json::to_value(schemars::schema_for!(RecMapTree)).unwrap(),
            serde_json::to_value(schemars::schema_for!(RecTreeA)).unwrap(),
            serde_json::to_value(schemars::schema_for!(RecGenTree)).unwrap(),
            serde_json::to_value(schemars::schema_for!(RecModel)).unwrap(),
        ] {
            assert!(schema.is_object(), "expected object schema: {schema}");
        }
    }
}

#[test]
fn wide_each_char_domain_compiles_validates_schemas_and_generates() {
    use proptest::strategy::{Strategy as _, ValueTree as _};

    // 129 alternatives (odd width > 128) with non-sorted and repeated non-ASCII literals
    // to pin both balanced CharOr compilation and first-occurrence Unicode sampling hints.
    #[verin::domain(
        chars(1..=3),
        each_char(
            ' ' | '!' | '"' | '#' | '$' | '%' | '&' | '\'' | '(' | ')' | '*' | '+' | ',' | '-'
            | '.' | '/' | '0' | '1' | '2' | '3' | '4' | '5' | '6' | '7' | '8' | '9' | ':' | ';'
            | '<' | '=' | '>' | '?' | '@' | 'A' | 'B' | 'C' | 'D' | 'E' | 'F' | 'G' | 'H' | 'I'
            | 'J' | 'K' | 'L' | 'M' | 'N' | 'O' | 'P' | 'Q' | 'R' | 'S' | 'T' | 'U' | 'V' | 'W'
            | 'X' | 'Y' | 'Z' | '[' | '\\' | ']' | '^' | '_' | '`' | 'a' | 'b' | 'c' | 'd' | 'e'
            | 'f' | 'g' | 'h' | 'i' | 'j' | 'k' | 'l' | 'm' | 'n' | 'o' | 'p' | 'q' | 'r' | 's'
            | 't' | 'u' | 'v' | 'w' | 'x' | 'y' | 'z' | '{' | '|' | '}' | '~' | 'à' | 'ß' | 'Þ'
            | 'Ý' | 'Ü' | 'Û' | 'Ú' | 'Ù' | 'Ø' | '×' | 'Ö' | 'Õ' | 'Ô' | 'Ó' | 'Ò' | 'Ñ' | 'Ð'
            | 'Ï' | 'Î' | 'Í' | 'Ì' | 'Ë' | 'Ê' | 'É' | 'È' | 'Ç' | 'Æ' | 'Å' | 'Ä' | 'Ã' | 'Â'
            | 'Á' | 'À' | 'à'
        )
    )]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct WideAlphabet(String);

    let ascii = WideAlphabet::try_new(String::from(" ~!")).unwrap();
    assert_eq!(ascii.as_str(), " ~!");
    let non_ascii = WideAlphabet::try_new(String::from("Àßà")).unwrap();
    assert_eq!(non_ascii.as_str(), "Àßà");
    assert!(WideAlphabet::try_new(String::from("€")).is_err());

    let schema = WideAlphabet::schema();
    assert!(schema.denotes_str(" ~!"));
    assert!(schema.denotes_str("Àßà"));
    assert!(!schema.denotes_str(""));
    let json_schema = serde_json::to_value(schemars::schema_for!(WideAlphabet)).unwrap();
    assert_eq!(json_schema.get("type"), Some(&json!("string")));

    let expected_non_ascii: Vec<char> = ('À'..='à').rev().collect();
    assert_eq!(WideAlphabet::__str_sample_hint().non_ascii_literals, Some(expected_non_ascii));

    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let strategy = proptest::arbitrary::any::<WideAlphabet>();
    for _ in 0..16 {
        let drawn = strategy.new_tree(&mut runner).unwrap().current();
        assert!((1..=3).contains(&drawn.as_str().chars().count()));
        assert_eq!(WideAlphabet::try_new(drawn.as_str().to_owned()), Ok(drawn));
    }
}

mod wide_model_arbitrary {
    use proptest::strategy::{Strategy as _, ValueTree as _};

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct SmallField(u8);

    #[verin::model]
    #[derive(Debug)]
    struct WideCompositeModel {
        f00: SmallField,
        f01: SmallField,
        f02: SmallField,
        f03: SmallField,
        f04: SmallField,
        f05: SmallField,
        f06: SmallField,
        f07: SmallField,
        f08: SmallField,
        f09: SmallField,
        f10: SmallField,
        f11: SmallField,
        f12: SmallField,
        f13: SmallField,
        f14: SmallField,
        f15: SmallField,
        f16: SmallField,
        f17: SmallField,
        f18: SmallField,
        f19: SmallField,
        f20: SmallField,
        f21: SmallField,
        f22: SmallField,
        f23: SmallField,
        f24: SmallField,
        f25: SmallField,
        f26: SmallField,
        f27: SmallField,
        f28: SmallField,
        f29: SmallField,
        f30: SmallField,
        f31: SmallField,
        f32: SmallField,
        f33: SmallField,
        f34: SmallField,
        f35: SmallField,
        f36: SmallField,
        f37: SmallField,
        f38: SmallField,
        f39: SmallField,
        f40: SmallField,
        f41: SmallField,
        f42: SmallField,
        f43: SmallField,
        f44: SmallField,
        f45: SmallField,
        f46: SmallField,
        f47: SmallField,
        f48: SmallField,
        f49: SmallField,
        f50: SmallField,
        f51: SmallField,
        f52: SmallField,
        f53: SmallField,
        f54: SmallField,
        f55: SmallField,
        f56: SmallField,
        f57: SmallField,
        f58: SmallField,
        f59: SmallField,
        f60: SmallField,
        f61: SmallField,
        f62: SmallField,
        f63: SmallField,
        f64: SmallField,
        f65: SmallField,
        f66: SmallField,
        f67: SmallField,
        f68: SmallField,
        f69: SmallField,
    }

    #[verin::model]
    #[verin::check(OutOfOrder, "f00 <= f63", Self::ordered)]
    #[derive(Debug)]
    struct WideCheckedModel {
        f00: SmallField,
        f01: SmallField,
        f02: SmallField,
        f03: SmallField,
        f04: SmallField,
        f05: SmallField,
        f06: SmallField,
        f07: SmallField,
        f08: SmallField,
        f09: SmallField,
        f10: SmallField,
        f11: SmallField,
        f12: SmallField,
        f13: SmallField,
        f14: SmallField,
        f15: SmallField,
        f16: SmallField,
        f17: SmallField,
        f18: SmallField,
        f19: SmallField,
        f20: SmallField,
        f21: SmallField,
        f22: SmallField,
        f23: SmallField,
        f24: SmallField,
        f25: SmallField,
        f26: SmallField,
        f27: SmallField,
        f28: SmallField,
        f29: SmallField,
        f30: SmallField,
        f31: SmallField,
        f32: SmallField,
        f33: SmallField,
        f34: SmallField,
        f35: SmallField,
        f36: SmallField,
        f37: SmallField,
        f38: SmallField,
        f39: SmallField,
        f40: SmallField,
        f41: SmallField,
        f42: SmallField,
        f43: SmallField,
        f44: SmallField,
        f45: SmallField,
        f46: SmallField,
        f47: SmallField,
        f48: SmallField,
        f49: SmallField,
        f50: SmallField,
        f51: SmallField,
        f52: SmallField,
        f53: SmallField,
        f54: SmallField,
        f55: SmallField,
        f56: SmallField,
        f57: SmallField,
        f58: SmallField,
        f59: SmallField,
        f60: SmallField,
        f61: SmallField,
        f62: SmallField,
        f63: SmallField,
    }

    impl WideCheckedModel {
        fn ordered(&self) -> bool {
            self.f00 <= self.f63
        }
    }

    #[test]
    fn generates_infallible_and_checked_wide_models() {
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let composite = proptest::arbitrary::any::<WideCompositeModel>()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        assert!((1..=10).contains(composite.f00().as_inner()));
        assert!((1..=10).contains(composite.f69().as_inner()));

        let checked =
            proptest::arbitrary::any::<WideCheckedModel>().new_tree(&mut runner).unwrap().current();
        assert!(checked.f00().as_inner() <= checked.f63().as_inner());
    }
}
