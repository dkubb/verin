//! Integration tests for S5 collection domains and `#[verin::model]`.

use std::collections::BTreeMap;

/// Non-empty unique list of integers.
#[verin::domain(len(1..=3), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueIds(Vec<u16>);

/// Bounded key-value map.
#[verin::domain(len_entries(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallMap(BTreeMap<u8, String>);

/// Product model exercising multi-field validation and capped reports.
#[verin::model]
#[verin::check(EndBeforeStart, "end must be >= start", Self::ordered)]
#[derive(Debug, PartialEq, Eq)]
pub struct BoundedWindow {
    #[verin(1..=100)]
    start: u16,
    #[verin(1..=100)]
    end: u16,
    #[verin(len(1..=2))]
    tags: Vec<u8>,
}

impl BoundedWindow {
    fn ordered(&self) -> bool {
        self.end >= self.start
    }
}

#[test]
fn vec_and_map_domain_types() {
    let mut ids = UniqueIds::try_new(vec![10]).unwrap();
    assert_eq!(*ids.first(), 10);
    assert_eq!(*ids.last(), 10);
    assert_eq!(<UniqueIds as AsRef<[u16]>>::as_ref(&ids), &[10]);
    ids.try_push(20).unwrap();
    assert_eq!(ids.try_push(10), Err(UniqueIdsError::Duplicate { index: 2 }));
    ids.try_push(30).unwrap();
    assert_eq!(ids.try_push(40), Err(UniqueIdsError::Len { actual: 4 }));
    assert_eq!(ids.into_inner(), vec![10, 20, 30]);

    let mut m = BTreeMap::new();
    assert_eq!(SmallMap::try_new(m.clone()), Err(SmallMapError::Len { actual: 0 }));
    m.insert(1, String::from("a"));
    let sm = SmallMap::try_new(m).unwrap();
    assert_eq!(sm.len(), 1);
    assert!(!sm.is_empty());
    assert_eq!(sm.as_inner().len(), 1);
    assert_eq!(sm.into_inner().len(), 1);
}

#[test]
fn exact_length_shorthand_for_collections_and_models() {
    const EXACT_THREE: usize = 3;

    #[verin::domain(len(3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Triple(Vec<u8>);

    #[verin::domain(len(EXACT_THREE), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueTriple(Vec<u8>);

    #[verin::domain(len_entries(2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PairMap(BTreeMap<u8, u8>);

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    struct ExactFields {
        #[verin(len(3))]
        items: Vec<u8>,
        #[verin(len_entries(2))]
        pairs: BTreeMap<u8, u8>,
        #[verin(chars(3))]
        code: String,
        #[verin(bytes(2))]
        tag: String,
    }

    assert_eq!(Triple::try_new(vec![1, 2]), Err(TripleError::Len { actual: 2 }));
    assert_eq!(Triple::try_new(vec![1, 2, 3, 4]), Err(TripleError::Len { actual: 4 }));
    assert_eq!(Triple::try_new(vec![1, 2, 3]).unwrap().as_inner(), &[1, 2, 3]);

    assert_eq!(UniqueTriple::try_new(vec![1, 2]), Err(UniqueTripleError::Len { actual: 2 }));
    assert_eq!(
        UniqueTriple::try_new(vec![1, 2, 1]),
        Err(UniqueTripleError::Duplicate { index: 2 })
    );
    assert_eq!(UniqueTriple::try_new(vec![1, 2, 3]).unwrap().as_inner(), &[1, 2, 3]);

    let one = BTreeMap::from([(1, 10)]);
    let two = BTreeMap::from([(1, 10), (2, 20)]);
    let three = BTreeMap::from([(1, 10), (2, 20), (3, 30)]);
    assert_eq!(PairMap::try_new(one.clone()), Err(PairMapError::Len { actual: 1 }));
    assert_eq!(PairMap::try_new(three), Err(PairMapError::Len { actual: 3 }));
    assert_eq!(PairMap::try_new(two.clone()).unwrap().len(), 2);

    let ok =
        ExactFields::try_new(vec![1, 2, 3], two.clone(), String::from("abc"), String::from("xy"))
            .unwrap();
    assert_eq!(ok.items(), &[1, 2, 3]);
    assert_eq!(ok.pairs(), &two);
    assert_eq!(ok.code(), "abc");
    assert_eq!(ok.tag(), "xy");
    assert!(
        ExactFields::try_new(vec![1, 2], two, String::from("abc"), String::from("xy")).is_err()
    );
    assert!(
        ExactFields::try_new(vec![1, 2, 3], one, String::from("abc"), String::from("xy")).is_err()
    );
}

#[test]
fn model_try_new_try_new_all_and_cap_truncation() {
    let w = BoundedWindow::try_new(5, 10, vec![1]).unwrap();
    assert_eq!(*w.start(), 5);
    assert_eq!(*w.end(), 10);
    assert_eq!(w.tags(), &vec![1]);
    let (s, e, t) = w.into_parts();
    assert_eq!((s, e, t), (5, 10, vec![1]));

    // Cross-field invariant failure in both try_new and try_new_all:
    assert_eq!(BoundedWindow::try_new(20, 10, vec![1]), Err(BoundedWindowError::EndBeforeStart));
    let inv_report = BoundedWindow::try_new_all(20, 10, vec![1]).unwrap_err();
    assert_eq!(inv_report.errors(), &[BoundedWindowError::EndBeforeStart]);
    assert!(!inv_report.is_truncated());

    // Default limit retains all three field errors in declaration order.
    let all3 = BoundedWindow::try_new_all(0, 200, vec![]).unwrap_err();
    assert!(matches!(
        all3.errors(),
        [BoundedWindowError::Start(_), BoundedWindowError::End(_), BoundedWindowError::Tags(_)]
    ));
    assert!(!all3.is_truncated());

    for (limit, retained) in [(0, 1), (1, 1), (2, 2), (3, 3)] {
        let capped = BoundedWindow::try_new_all_capped(limit, 0, 200, vec![]).unwrap_err();
        assert_eq!(capped.errors(), &all3.errors()[..retained]);
        assert_eq!(capped.is_truncated(), retained < all3.errors().len());
    }
}

#[cfg(feature = "chrono")]
#[test]
fn model_date_bounds_match_verin_core_ymd_to_ce_days() {
    use chrono::{Datelike as _, NaiveDate};

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct LeapWindow {
        #[verin(1900-03-01..=2000-02-29)]
        day: NaiveDate,
    }

    // Verify macro-expanded bounds agree exactly with verin_core::ymd_to_ce_days and chrono.
    for (y, m, d, expected_ok) in [
        (1900, 2, 28, false),
        (1900, 3, 1, true),
        (1996, 2, 29, true),
        (2000, 2, 29, true),
        (2000, 3, 1, false),
    ] {
        let date = NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(verin_core::ymd_to_ce_days(y, m, d), Some(date.num_days_from_ce()));
        assert_eq!(LeapWindow::try_new(date).is_ok(), expected_ok);
    }
}

#[test]
fn refined_try_push_rolls_back_element_on_predicate_panic() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use verin::{And, LenItems, Predicate, Refined};

    struct PanicOnLen2;
    impl Predicate<Vec<u8>> for PanicOnLen2 {
        type Error = ();

        fn check(value: &Vec<u8>) -> Result<(), ()> {
            assert!(value.len() < 2, "simulated predicate panic");
            Ok(())
        }
    }

    let mut refined =
        Refined::<Vec<u8>, And<PanicOnLen2, LenItems<1, 2>>>::try_new(vec![42]).unwrap();
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = refined.try_push(99);
    }));
    assert!(res.is_err(), "predicate panic must unwind");
    assert_eq!(
        refined.as_inner(),
        &vec![42],
        "try_push must pop the unvalidated element during unwind"
    );
}

#[test]
fn refined_try_push_restores_capacity_before_panicking_item_drop() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use verin::{Predicate, Refined};

    // Ledger #26: if dropping the rejected item panics during rollback,
    // both elements and original capacity must already be restored.
    #[derive(Debug, PartialEq, Eq, verin::Value)]
    struct PanicDrop {
        id: u8,
        arm: bool,
    }
    impl Drop for PanicDrop {
        fn drop(&mut self) {
            assert!(!self.arm, "simulated panic dropping rejected item");
        }
    }
    struct ExactCap1;
    impl Predicate<Vec<PanicDrop>> for ExactCap1 {
        type Error = usize;

        fn check(value: &Vec<PanicDrop>) -> Result<(), usize> {
            if value.len() <= 1 && value.capacity() <= 1 { Ok(()) } else { Err(value.capacity()) }
        }
    }

    let mut exact =
        Refined::<Vec<PanicDrop>, ExactCap1>::try_new(vec![PanicDrop { id: 1, arm: false }])
            .unwrap();
    let drop_panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = exact.try_push(PanicDrop { id: 2, arm: true });
    }));
    assert!(drop_panic.is_err(), "panicking item drop must unwind");
    assert_eq!(exact.as_inner().len(), 1);
    assert_eq!(exact.as_inner()[0].id, 1);
    assert_eq!(exact.as_inner().capacity(), 1, "capacity must be restored before item drop runs");
    assert_eq!(ExactCap1::check(exact.as_inner()), Ok(()));
}

#[cfg(feature = "proptest")]
#[test]
fn distinct_collections_and_maps_respect_min_len_and_full_carrier_cardinality() {
    use std::collections::{BTreeMap, BTreeSet};

    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    fn id_key(x: &u8) -> &u8 {
        x
    }

    #[verin::domain(len(256..=256), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Permutation(Vec<u8>);

    #[verin::domain(len(256..=256), distinct_by(id_key))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PermutationByKey(Vec<u8>);

    #[verin::domain(len_entries(256..=256))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AllKeys(BTreeMap<u8, u8>);

    let cfg = || Config {
        cases: 8,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..Config::default()
    };

    // Finding 10: bounded_map_strategy::<bool, u8>(2, 2) must always return 2 entries.
    TestRunner::new(Config {
        cases: 128,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..Config::default()
    })
    .run(&verin::testing::bounded_map_strategy::<bool, u8>(2, 2), |m| {
        assert_eq!(m.len(), 2);
        Ok(())
    })
    .unwrap();

    // Finding 11: full-cardinality distinct collections/maps succeed with 0 local rejects.
    TestRunner::new(cfg())
        .run(&any::<Permutation>(), |p| {
            assert_eq!(p.as_inner().len(), 256);
            assert_eq!(p.as_inner().iter().copied().collect::<BTreeSet<u8>>().len(), 256);
            Ok(())
        })
        .unwrap();
    TestRunner::new(cfg())
        .run(&any::<PermutationByKey>(), |p| {
            assert_eq!(p.as_inner().len(), 256);
            assert_eq!(p.as_inner().iter().copied().collect::<BTreeSet<u8>>().len(), 256);
            Ok(())
        })
        .unwrap();
    TestRunner::new(cfg())
        .run(&any::<AllKeys>(), |m| {
            assert_eq!(m.as_inner().len(), 256);
            Ok(())
        })
        .unwrap();
}

#[test]
fn model_supports_raw_keyword_field_identifiers() {
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Keyword {
        #[verin(1..=10)]
        r#type: u8,
    }

    let ok = Keyword::try_new(5).unwrap();
    assert_eq!(*ok.r#type(), 5);
    let err = Keyword::try_new(0).unwrap_err();
    assert!(matches!(err, KeywordError::Type(_)));
    assert!(err.to_string().contains("field `type`"));

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&ok).unwrap();
        assert_eq!(json, r#"{"type":5}"#);
        let roundtrip: Keyword = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip, ok);
    }

    #[cfg(feature = "schemars")]
    {
        let schema = serde_json::to_value(schemars::schema_for!(Keyword)).unwrap();
        assert_eq!(schema["properties"]["type"]["minimum"], serde_json::json!(1));
        assert_eq!(schema["properties"]["type"]["maximum"], serde_json::json!(10));
        assert_eq!(schema["required"], serde_json::json!(["type"]));
    }
}

#[test]
fn aliased_and_shadowed_collections_preserve_exact_schema_and_bounded_sampling() {
    type Octets = Vec<u8>;
    type Lookup = BTreeMap<u16, u8>;

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AliasedModel {
        #[verin(len(128..=128))]
        bytes: Octets,
        #[verin(len_entries(128..=128))]
        table: Lookup,
    }

    #[verin::domain(len(128..=128))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AliasedVecDomain(Octets);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AliasedMapDomain(Lookup);

    let ok_vec = vec![7_u8; 128];
    let ok_map: BTreeMap<u16, u8> = (0_u8..128).map(|k| (u16::from(k), k)).collect();
    assert!(AliasedModel::try_new(ok_vec.clone(), ok_map.clone()).is_ok());
    assert!(AliasedVecDomain::try_new(ok_vec).is_ok());
    assert!(AliasedMapDomain::try_new([(1_u16, 2_u8)].into_iter().collect()).is_ok());

    #[cfg(feature = "schemars")]
    {
        let model_schema = serde_json::to_value(schemars::schema_for!(AliasedModel)).unwrap();
        let model_validator = jsonschema::validator_for(&model_schema).unwrap();
        let mut bad_bytes: Vec<serde_json::Value> = vec![serde_json::json!(1); 127];
        bad_bytes.push(serde_json::json!("bad"));
        let mut good_table = serde_json::Map::new();
        for i in 0..128 {
            good_table.insert(i.to_string(), serde_json::json!(1));
        }
        assert!(
            !model_validator.is_valid(&serde_json::json!({
                "bytes": bad_bytes,
                "table": good_table,
            })),
            "aliased Vec items schema must reject strings: {model_schema}"
        );
        let mut bad_table = good_table.clone();
        bad_table.insert("0".to_owned(), serde_json::json!("bad"));
        assert!(
            !model_validator.is_valid(&serde_json::json!({
                "bytes": vec![1_u8; 128],
                "table": bad_table,
            })),
            "aliased BTreeMap additionalProperties schema must reject strings: {model_schema}"
        );

        let map_dom_schema = serde_json::to_value(schemars::schema_for!(AliasedMapDomain)).unwrap();
        let map_dom_validator = jsonschema::validator_for(&map_dom_schema).unwrap();
        assert!(map_dom_validator.is_valid(&serde_json::json!({"1": 2})));
        assert!(!map_dom_validator.is_valid(&serde_json::json!({"1": "two"})));

        // Shadowed swapped BTreeMap alias resolves true Value type (`u8`, not `String`).
        {
            type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;

            #[verin::domain(len_entries(1..=2), no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            struct SwappedMap(BTreeMap<u8, String>);

            let swapped_schema = serde_json::to_value(schemars::schema_for!(SwappedMap)).unwrap();
            let swapped_validator = jsonschema::validator_for(&swapped_schema).unwrap();
            assert!(swapped_validator.is_valid(&serde_json::json!({"k": 42})));
            assert!(!swapped_validator.is_valid(&serde_json::json!({"k": "not-a-byte"})));
        }
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::arbitrary::any;
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        let cfg = || Config {
            cases: 4,
            max_local_rejects: 0,
            max_global_rejects: 0,
            rng_seed: RngSeed::Fixed(42),
            failure_persistence: None,
            ..Config::default()
        };
        TestRunner::new(cfg())
            .run(&any::<AliasedModel>(), |m| {
                assert_eq!(m.bytes().len(), 128);
                assert_eq!(m.table().len(), 128);
                Ok(())
            })
            .unwrap();
        TestRunner::new(cfg())
            .run(&any::<AliasedVecDomain>(), |v| {
                assert_eq!(v.as_inner().len(), 128);
                Ok(())
            })
            .unwrap();
        TestRunner::new(cfg())
            .run(&any::<AliasedMapDomain>(), |m| {
                assert!((1..=4).contains(&m.as_inner().len()));
                Ok(())
            })
            .unwrap();
    }
}

#[cfg(feature = "schemars")]
#[test]
fn map_length_constraints_preserve_closed_set_key_schemas() {
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Cabin {
        #[verin(wire = "first")]
        FirstClass,
        #[verin(wire = "economy")]
        EconomyClass,
    }

    type CabinSeats = BTreeMap<Cabin, u8>;

    #[verin::domain(len_entries(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CabinAllocation(BTreeMap<Cabin, u8>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CabinManifest {
        #[verin(len_entries(1..=2))]
        seats: CabinSeats,
    }

    let dom_schema = serde_json::to_value(schemars::schema_for!(CabinAllocation)).unwrap();
    let dom_validator = jsonschema::validator_for(&dom_schema).unwrap();
    assert!(dom_validator.is_valid(&serde_json::json!({"first": 1})));
    assert!(dom_validator.is_valid(&serde_json::json!({"first": 1, "economy": 2})));
    assert!(!dom_validator.is_valid(&serde_json::json!({})));
    assert!(!dom_validator.is_valid(&serde_json::json!({"other": 4})));
    assert!(!dom_validator.is_valid(&serde_json::json!({"first": "bad"})));

    let mod_schema = serde_json::to_value(schemars::schema_for!(CabinManifest)).unwrap();
    let mod_validator = jsonschema::validator_for(&mod_schema).unwrap();
    assert!(mod_validator.is_valid(&serde_json::json!({"seats": {"first": 1}})));
    assert!(!mod_validator.is_valid(&serde_json::json!({"seats": {}})));
    assert!(!mod_validator.is_valid(&serde_json::json!({"seats": {"other": 4}})));
    assert!(!mod_validator.is_valid(&serde_json::json!({"seats": {"first": "bad"}})));

    #[cfg(feature = "serde")]
    {
        let valid = CabinAllocation::try_new(
            [(Cabin::FirstClass, 1_u8), (Cabin::EconomyClass, 2_u8)].into_iter().collect(),
        )
        .unwrap();
        let wire = serde_json::to_string(&valid).unwrap();
        let back: CabinAllocation = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, valid);
        assert_eq!(serde_json::to_string(&back).unwrap(), wire);
        assert!(serde_json::from_str::<CabinAllocation>(r#"{"other":4}"#).is_err());
    }
}

#[cfg(feature = "serde")]
#[test]
fn model_compact_sequence_and_named_serde_round_trips() {
    struct NonHumanReadable<D>(D);

    impl<'de, D: serde::Deserializer<'de>> serde::Deserializer<'de> for NonHumanReadable<D> {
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
            self.0.deserialize_any(visitor)
        }
    }

    fn from_compact_seq<T: serde::de::DeserializeOwned>(
        json_array: &str,
    ) -> Result<T, serde_json::Error> {
        let mut de = serde_json::Deserializer::from_str(json_array);
        let value = T::deserialize(NonHumanReadable(&mut de))?;
        de.end()?;
        Ok(value)
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Batch {
        #[verin(1..=4)]
        channel: u8,
        #[verin(len(1..=2))]
        samples: Vec<u8>,
        note: String,
    }

    let model = Batch::try_new(3, vec![5, 7], String::from("ok")).unwrap();

    // Named JSON map bidirectional round-trip: data -> string -> data -> string.
    let named_wire = serde_json::to_string(&model).unwrap();
    let named_back: Batch = serde_json::from_str(&named_wire).unwrap();
    assert_eq!(named_back, model);
    assert_eq!(serde_json::to_string(&named_back).unwrap(), named_wire);

    // Strict JSON object rules reject human-readable JSON arrays for models.
    let seq_wire = r#"[3,[5,7],"ok"]"#;
    assert!(serde_json::from_str::<Batch>(seq_wire).is_err());

    // Compact non-human-readable sequence decoding (MessagePack/bincode) succeeds.
    let seq_back: Batch = from_compact_seq(seq_wire).unwrap();
    assert_eq!(seq_back, model);
    let seq_reencoded =
        serde_json::to_string(&(seq_back.channel(), seq_back.samples(), seq_back.note())).unwrap();
    assert_eq!(seq_reencoded, seq_wire);

    // Compact sequence rejects missing fields, trailing fields, and invalid constraints.
    for bad_seq in
        ["[3]", "[3,[5,7]]", r#"[3,[5,7],"ok",99]"#, r#"[0,[5,7],"ok"]"#, r#"[3,[5,7,9],"ok"]"#]
    {
        assert!(
            from_compact_seq::<Batch>(bad_seq).is_err(),
            "expected compact seq rejection for {bad_seq}"
        );
    }
}

#[test]
fn model_fields_named_like_generated_locals_compile_and_round_trip() {
    #[verin::model]
    #[verin::check(ValidSum, "sum must stay <= 19", |m: &Self| *m.__map() + *m.__collector() <= 19)]
    #[derive(Debug, PartialEq, Eq)]
    struct HygienicModel {
        #[verin(1..=10)]
        __map: u8,
        #[verin(1..=10)]
        __key: u8,
        #[verin(1..=10)]
        __other: u8,
        #[verin(1..=10)]
        __state: u8,
        #[verin(1..=10)]
        __collector: u8,
        #[verin(1..=10)]
        __candidate: u8,
        #[verin(1..=10)]
        __verin_collector: u8,
    }

    assert_eq!(
        HygienicModel::try_new(10, 2, 3, 4, 10, 6, 7).unwrap_err(),
        HygienicModelError::ValidSum
    );
    assert_eq!(
        HygienicModel::try_new_all(10, 2, 3, 4, 10, 6, 7).unwrap_err().errors(),
        &[HygienicModelError::ValidSum]
    );
    HygienicModel::try_new(9, 2, 3, 4, 10, 6, 7).unwrap();
    let ok = HygienicModel::try_new(1, 2, 3, 4, 5, 6, 7).unwrap();
    assert_eq!(*ok.__map(), 1);
    assert_eq!(*ok.__collector(), 5);
    assert_eq!(*ok.__verin_collector(), 7);
    assert!(HygienicModel::try_new_all(0, 2, 3, 4, 5, 6, 7).is_err());

    #[cfg(feature = "serde")]
    {
        let wire = serde_json::to_string(&ok).unwrap();
        let back: HygienicModel = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, ok);
        assert_eq!(serde_json::to_string(&back).unwrap(), wire);
        assert!(serde_json::from_str::<HygienicModel>("[1,2,3,4,5,6,7]").is_err());
    }
}

#[test]
fn refined_distinct_vec_sampling_and_capacity_safe_push_and_clone() {
    use verin::{DomainType, LenItems, Predicate, Refined};

    struct Buffer<const MAX_CAP: usize>;
    impl<const MAX_CAP: usize> Predicate<Vec<u8>> for Buffer<MAX_CAP> {
        type Error = (usize, usize);

        fn check(bytes: &Vec<u8>) -> Result<(), Self::Error> {
            if bytes.len() <= 1 && bytes.capacity() <= MAX_CAP {
                Ok(())
            } else {
                Err((bytes.len(), bytes.capacity()))
            }
        }
    }

    struct Spare;
    impl Predicate<Vec<u8>> for Spare {
        type Error = (usize, usize);

        fn check(bytes: &Vec<u8>) -> Result<(), Self::Error> {
            if bytes.len() < bytes.capacity() {
                Ok(())
            } else {
                Err((bytes.len(), bytes.capacity()))
            }
        }
    }

    fn is_full(bytes: &Vec<u8>) -> &bool {
        if bytes.len() == bytes.capacity() { &true } else { &false }
    }
    fn content(bytes: &Vec<u8>) -> &[u8] {
        bytes.as_slice()
    }

    #[verin::domain(len(2..=2), distinct_by(is_full), no_proptest)]
    #[derive(Debug)]
    struct Pool(Vec<Vec<u8>>);

    #[verin::domain(len(2..=2), distinct_by(content), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Packets(Vec<Vec<u8>>);

    // Ledger #26: rejected try_push restores both elements and allocated capacity.
    let mut full = Refined::<_, Buffer<1>>::try_new(vec![7]).unwrap();
    let (len, cap) = full.try_push(8).unwrap_err();
    assert_eq!(len, 2);
    assert!(cap >= 2);
    assert_eq!(full.as_inner(), &[7]);
    assert_eq!(Buffer::<1>::check(full.as_inner()), Ok(()));

    let mut spare_vec = Vec::with_capacity(2);
    spare_vec.push(7);
    let mut spare = Refined::<_, Buffer<2>>::try_new(spare_vec).unwrap();
    assert_eq!(spare.try_push(8), Err((2, 2)));
    assert_eq!(spare.as_inner(), &[7]);
    assert_eq!(Buffer::<2>::check(spare.as_inner()), Ok(()));

    // Ledger #27: opaque capacity-sensitive predicates and non-Copy distinct_by
    // domains use checked `try_clone()` instead of unsound infallible `Clone`.
    let mut with_spare = Vec::with_capacity(2);
    with_spare.push(7);
    let refined_spare = Refined::<_, Spare>::try_new(with_spare).unwrap();
    assert_eq!(refined_spare.try_clone(), Err((1, 1)));
    assert_eq!(Spare::check(refined_spare.as_inner()), Ok(()));

    let make_buffers = || {
        let mut buf = Vec::with_capacity(2);
        buf.push(8);
        vec![vec![7], buf]
    };
    let pool = Pool::try_new(make_buffers()).unwrap();
    assert_eq!(pool.try_clone().unwrap_err(), PoolError::Duplicate { index: 1 });

    let packets = Packets::try_new(make_buffers()).unwrap();
    let cloned_packets = packets.try_clone().unwrap();
    assert_eq!(cloned_packets, packets);
    assert!(Packets::try_new(cloned_packets.into_inner()).is_ok());

    // Built-in sequence predicates still support infallible Clone.
    let one = Refined::<Vec<u8>, LenItems<1, 1>>::try_new(vec![7]).unwrap();
    assert_eq!(one.clone(), one);

    // Ledger #21: Refined<Vec<u8>, And<LenItems<256, 256>, Distinct>> generates full
    // 256-byte permutations with zero rejections just like the nominal wrapper.
    #[cfg(feature = "proptest")]
    {
        use proptest::arbitrary::any;
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngSeed, TestRunner};
        use verin::{And, Distinct};

        let mut runner = TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(42),
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        });
        let strat = any::<Refined<Vec<u8>, And<LenItems<256, 256>, Distinct>>>();
        let perm = strat.new_tree(&mut runner).unwrap().current();
        assert_eq!(perm.as_inner().len(), 256);
        assert!(Distinct::check(perm.as_inner()).is_ok());
    }
}

#[test]
fn rejected_models_never_invoke_drop_across_all_construction_routes() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static INVALID_CHECK_DROPS: AtomicUsize = AtomicUsize::new(0);
    static VALID_CHECK_DROPS: AtomicUsize = AtomicUsize::new(0);

    #[verin::model]
    #[verin::check(Order, "hi must be >= lo", Self::ordered)]
    #[derive(Debug, PartialEq, Eq)]
    struct CheckedDropModel {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    impl CheckedDropModel {
        fn ordered(&self) -> bool {
            self.hi >= self.lo
        }
    }

    #[verin::model(no_proptest)]
    #[verin::check(Order, "never reached", Self::panic_check)]
    #[derive(Debug)]
    struct PanicDropModel {
        #[verin(1..=10)]
        val: u8,
    }

    impl PanicDropModel {
        fn panic_check(&self) -> bool {
            assert_ne!(self.val, 9, "simulated panic inside check");
            self.val <= 5
        }
    }

    impl Drop for PanicDropModel {
        fn drop(&mut self) {
            if self.val > 5 {
                INVALID_CHECK_DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    impl Drop for CheckedDropModel {
        fn drop(&mut self) {
            if (1..=10).contains(&self.lo) && (1..=10).contains(&self.hi) && self.hi >= self.lo {
                VALID_CHECK_DROPS.fetch_add(1, Ordering::SeqCst);
            } else {
                INVALID_CHECK_DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    assert!(CheckedDropModel::try_new(0, 5).is_err());
    assert!(CheckedDropModel::try_new(8, 2).is_err());
    assert!(CheckedDropModel::try_new_all(0, 5).is_err());
    assert!(CheckedDropModel::try_new_all(8, 2).is_err());
    assert!(CheckedDropModel::try_new_all_capped(1, 8, 2).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| PanicDropModel::try_new(9))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| PanicDropModel::try_new_all(9))).is_err());
    drop(CheckedDropModel::try_new(2, 8).unwrap());
    drop(CheckedDropModel::try_new_all(3, 7).unwrap());
    assert_eq!(INVALID_CHECK_DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(VALID_CHECK_DROPS.load(Ordering::SeqCst), 2);

    #[cfg(feature = "serde")]
    {
        assert!(serde_json::from_str::<CheckedDropModel>(r#"{"lo":8,"hi":2}"#).is_err());
        assert!(serde_json::from_str::<CheckedDropModel>(r#"{"lo":0,"hi":2}"#).is_err());
        let valid: CheckedDropModel = serde_json::from_str(r#"{"lo":2,"hi":8}"#).unwrap();
        drop(valid);
        assert_eq!(INVALID_CHECK_DROPS.load(Ordering::SeqCst), 0);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::arbitrary::any;
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        let mut runner = TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(13),
            failure_persistence: None,
            ..Config::default()
        });
        let strat = any::<CheckedDropModel>();
        for _ in 0..32 {
            let tree = strat.new_tree(&mut runner).unwrap();
            drop(tree.current());
        }
        assert_eq!(INVALID_CHECK_DROPS.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn rejected_field_only_and_owned_models_drop_safely() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static INVALID_FIELD_DROPS: AtomicUsize = AtomicUsize::new(0);
    static VALID_FIELD_DROPS: AtomicUsize = AtomicUsize::new(0);
    static OWNED_FIELD_DROPS: AtomicUsize = AtomicUsize::new(0);

    type PortAlias = u16;

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SmallNum(u8);

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    struct FieldOnlyDropModel {
        #[verin(10..=20)]
        port: PortAlias,
        nested: SmallNum,
    }

    impl Drop for FieldOnlyDropModel {
        fn drop(&mut self) {
            if (10..=20).contains(&self.port) {
                VALID_FIELD_DROPS.fetch_add(1, Ordering::SeqCst);
            } else {
                INVALID_FIELD_DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    #[derive(Debug, PartialEq, Eq, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    struct DropCounter(u8);
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for DropCounter {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("DropCounter")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }
    impl Drop for DropCounter {
        fn drop(&mut self) {
            OWNED_FIELD_DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[verin::model(no_proptest)]
    #[verin::check(NonZero, "payload must be non-zero", |m: &Self| m.payload().0 != 0)]
    #[derive(Debug)]
    struct OwnedFieldModel {
        payload: DropCounter,
    }

    let ok_num = SmallNum::try_new(5).unwrap();
    assert!(FieldOnlyDropModel::try_new(99, ok_num).is_err());
    assert!(FieldOnlyDropModel::try_new_all(99, ok_num).is_err());
    assert!(FieldOnlyDropModel::try_new_all_capped(1, 99, ok_num).is_err());
    drop(FieldOnlyDropModel::try_new(15, ok_num).unwrap());
    assert_eq!(INVALID_FIELD_DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(VALID_FIELD_DROPS.load(Ordering::SeqCst), 1);

    // Non-Copy fields still drop cleanly (no leak) when a cross-field check rejects.
    assert!(OwnedFieldModel::try_new(DropCounter(0)).is_err());
    assert!(OwnedFieldModel::try_new_all(DropCounter(0)).is_err());
    drop(OwnedFieldModel::try_new(DropCounter(1)).unwrap());
    assert_eq!(OWNED_FIELD_DROPS.load(Ordering::SeqCst), 3);
}

#[test]
fn checked_model_copy_and_non_copy_clone_contracts() {
    // Ledger #27: checked models with non-Copy fields re-validate via try_new
    // when cloned, while Copy checked models still derive Clone + Copy cleanly.
    #[verin::model(no_proptest)]
    #[verin::check(NoRoom, "vec must have spare capacity", |b: &Self| b.items().len() < b.items().capacity())]
    #[derive(Debug, PartialEq, Eq)]
    struct Batch {
        #[verin(len(1..=4))]
        items: Vec<u8>,
    }

    #[verin::model]
    #[verin::check(Ordered, "hi >= lo", exec = |lo: &u8, hi: &u8| hi >= lo)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CopySpan {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    let mut raw = Vec::with_capacity(2);
    raw.push(7);
    let batch = Batch::try_new(raw).unwrap();
    assert_eq!(Batch::try_new(batch.items().clone()), Err(BatchError::NoRoom));

    let span = CopySpan::try_new(2, 8).unwrap();
    assert_eq!(span, span);
}

#[test]
#[allow(clippy::too_many_lines, clippy::used_underscore_items)]
fn panicking_model_check_drops_owned_fields_across_all_routes() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Regression guard: caller const `_verin_drop` must never collide with model validation.
    #[allow(non_upper_case_globals)]
    const _verin_drop: usize = 0;

    static UNWIND_DROPS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, PartialEq, Eq, verin::Value)]
    #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
    struct UnwindProbe(u8);
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for UnwindProbe {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("UnwindProbe")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }
    impl Drop for UnwindProbe {
        fn drop(&mut self) {
            UNWIND_DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn check_or_panic(v: u8) -> bool {
        assert!(v != 99, "simulated panic in cross-field check");
        v != 0
    }

    #[verin::model(no_proptest)]
    #[verin::check(NonZero, "payload must be non-zero", |m: &Self| check_or_panic(m.payload().0))]
    #[derive(Debug)]
    struct CheckOnlyOwned {
        payload: UnwindProbe,
    }

    #[verin::model(no_proptest)]
    #[verin::check(NonZero, "payload must be non-zero", |m: &Self| *m.tag() > 0 && check_or_panic(m.payload().0))]
    #[derive(Debug)]
    struct ConstrainedOwned {
        #[verin(1..=10)]
        tag: u8,
        payload: UnwindProbe,
    }

    assert_eq!(_verin_drop, 0);

    // Check-only model: try_new, try_new_all, try_new_all_capped unwind and drop owned field.
    assert!(catch_unwind(AssertUnwindSafe(|| CheckOnlyOwned::try_new(UnwindProbe(99)))).is_err());
    assert!(
        catch_unwind(AssertUnwindSafe(|| CheckOnlyOwned::try_new_all(UnwindProbe(99)))).is_err()
    );
    assert!(
        catch_unwind(AssertUnwindSafe(|| CheckOnlyOwned::try_new_all_capped(1, UnwindProbe(99))))
            .is_err()
    );
    let mut expected = 3;

    // Field-constrained + cross-field-checked model: all 3 constructors drop owned field on unwind.
    assert!(
        catch_unwind(AssertUnwindSafe(|| ConstrainedOwned::try_new(5, UnwindProbe(99)))).is_err()
    );
    assert!(
        catch_unwind(AssertUnwindSafe(|| ConstrainedOwned::try_new_all(5, UnwindProbe(99))))
            .is_err()
    );
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            ConstrainedOwned::try_new_all_capped(1, 5, UnwindProbe(99))
        }))
        .is_err()
    );
    expected += 3;

    #[cfg(feature = "serde")]
    {
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                serde_json::from_str::<CheckOnlyOwned>(r#"{"payload":99}"#)
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                serde_json::from_str::<ConstrainedOwned>(r#"{"tag":5,"payload":99}"#)
            }))
            .is_err()
        );
        expected += 2;
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::strategy::Strategy;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        impl Arbitrary for UnwindProbe {
            type Parameters = ();
            type Strategy = BoxedStrategy<Self>;
            fn arbitrary_with((): Self::Parameters) -> Self::Strategy {
                Just(99_u8).prop_map(Self).boxed()
            }
        }

        #[verin::model]
        #[verin::check(NonZero, "payload must be non-zero", |m: &Self| check_or_panic(m.payload().0))]
        #[derive(Debug)]
        struct ProptestOwned {
            payload: UnwindProbe,
        }

        let mut runner = TestRunner::new_with_rng(
            Config { failure_persistence: None, ..Config::default() },
            TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
        );
        let strat = any::<ProptestOwned>();
        assert!(catch_unwind(AssertUnwindSafe(|| strat.new_tree(&mut runner))).is_err());
        expected += 1;
    }

    assert_eq!(UNWIND_DROPS.load(Ordering::SeqCst), expected);
}

#[cfg(feature = "proptest")]
#[test]
fn distinct_collection_shrinking_terminates_isolates_tail_and_shrinks_fixed_payloads() {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestError, TestRunner};

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueU16s(Vec<u16>);

    #[verin::domain(len(1..=1), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SingleUniqueU16(Vec<u16>);

    #[verin::domain(len(0..=0), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EmptyUnique(Vec<u8>);

    const fn id_u8(v: &u8) -> &u8 {
        v
    }

    #[verin::domain(len(0..=1), distinct_by(id_u8), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SingleUniqueBy(Vec<u8>);

    #[verin::domain(len(0..=2), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PairUnique(Vec<u8>);

    #[verin::domain(len(0..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoolSet(Vec<bool>);

    #[verin::domain(len_entries(1..=1))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SingleEntryMap(BTreeMap<bool, u16>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedMap(BTreeMap<u16, u16>);

    fn unwrap_fail<T: core::fmt::Debug>(err: TestError<T>) -> T {
        match err {
            TestError::Fail(_, val) => Some(val),
            TestError::Abort(_) => None,
        }
        .expect("expected shrunk TestError::Fail")
    }

    // Exhaustive matches prove `EmptyUniqueError`, `SingleUniqueU16Error`, and
    // `SingleUniqueByError` contain ONLY `Len` (zero unreachable `Duplicate`).
    match EmptyUnique::try_new(vec![1]).unwrap_err() {
        EmptyUniqueError::Len { actual } => assert_eq!(actual, 1),
    }
    match SingleUniqueU16::try_new(vec![1, 1]).unwrap_err() {
        SingleUniqueU16Error::Len { actual } => assert_eq!(actual, 2),
    }
    match SingleUniqueBy::try_new(vec![1, 1]).unwrap_err() {
        SingleUniqueByError::Len { actual } => assert_eq!(actual, 2),
    }
    assert_eq!(PairUnique::try_new(vec![1, 1]), Err(PairUniqueError::Duplicate { index: 1 }));
    assert_eq!(PairUnique::try_new(vec![1, 1, 1]), Err(PairUniqueError::Len { actual: 3 }));

    let runner = || {
        TestRunner::new_with_rng(
            Config { failure_persistence: None, cases: 32, ..Config::default() },
            proptest::test_runner::TestRng::from_seed(RngAlgorithm::ChaCha, &[11; 32]),
        )
    };

    // 1. Rejected deletions never cycle: tuple partner shrinks all the way to 100.
    let (shrunk_v, shrunk_partner) = unwrap_fail(
        runner()
            .run(&(any::<UniqueU16s>(), any::<u16>()), |(v, partner)| {
                prop_assert!(v.as_inner().len() < 2 || partner < 100);
                Ok(())
            })
            .unwrap_err(),
    );
    assert_eq!(shrunk_v.as_inner().len(), 2);
    assert_eq!(shrunk_partner, 100);

    let (shrunk_m, shrunk_map_partner) = unwrap_fail(
        runner()
            .run(&(any::<BoundedMap>(), any::<u16>()), |(m, partner)| {
                prop_assert!(m.as_inner().len() < 2 || partner < 100);
                Ok(())
            })
            .unwrap_err(),
    );
    assert_eq!(shrunk_m.as_inner().len(), 2);
    assert_eq!(shrunk_map_partner, 100);

    // 2. Seed byte 11 only draws singletons before failing; pair shrinking is pinned by
    //    `distinct_vec_shrinking_deletes_the_head_of_a_fixed_pair` and
    //    `distinct_vec_shrinking_keeps_only_the_selected_failing_item`.
    let shrunk_tail = unwrap_fail(
        runner()
            .run(&any::<BoolSet>(), |v| {
                prop_assert!(!v.as_inner().contains(&true));
                Ok(())
            })
            .unwrap_err(),
    );
    assert_eq!(shrunk_tail.as_inner(), &[true]);

    // 3. Fixed-length-1 distinct vec and map simplify their payloads to 0.
    let shrunk_vec = unwrap_fail(
        runner()
            .run(&any::<SingleUniqueU16>(), |_| Err(TestCaseError::fail("always")))
            .unwrap_err(),
    );
    assert_eq!(shrunk_vec.as_inner(), &[0]);

    let shrunk_map = unwrap_fail(
        runner().run(&any::<SingleEntryMap>(), |_| Err(TestCaseError::fail("always"))).unwrap_err(),
    );
    assert_eq!(shrunk_map.as_inner().len(), 1);
    assert_eq!(shrunk_map.as_inner().values().copied().next(), Some(0));
}

#[cfg(feature = "proptest")]
#[test]
fn distinct_vec_shrinking_deletes_the_head_of_a_fixed_pair() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestError, TestRng, TestRunner};

    #[verin::domain(len(0..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoolSet(Vec<bool>);

    let mut runner = TestRunner::new_with_rng(
        Config { failure_persistence: None, ..Config::default() },
        TestRng::from_seed(RngAlgorithm::ChaCha, &[5; 32]),
    );
    let tree = any::<BoolSet>().new_tree(&mut runner).unwrap();
    assert_eq!(tree.current().as_inner(), &[false, true]);

    let result = runner.run_one(tree, |v| {
        if v.as_inner().contains(&true) {
            Err(TestCaseError::fail("contains true"))
        } else {
            Ok(())
        }
    });

    assert_eq!(
        result,
        Err(TestError::Fail("contains true".into(), BoolSet::try_new(vec![true]).unwrap()))
    );
}

#[cfg(feature = "proptest")]
#[test]
fn distinct_vec_shrinking_keeps_only_the_selected_failing_item() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestError, TestRunner};

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct U16Set(Vec<u16>);

    let mut runner = TestRunner::new(Config { failure_persistence: None, ..Config::default() });
    for draw in 0..16_usize {
        let tree = std::iter::repeat_with(|| any::<U16Set>().new_tree(&mut runner).unwrap())
            .take(64)
            .find(|t| t.current().as_inner().len() >= 2)
            .expect("64 draws from len(1..=4) must include a vector of two or more items");
        let initial = tree.current();
        let target = initial.as_inner()[draw % initial.as_inner().len()];

        let result = runner.run_one(tree, |v| {
            if v.as_inner().contains(&target) {
                Err(TestCaseError::fail("contains target"))
            } else {
                Ok(())
            }
        });

        assert_eq!(
            result,
            Err(TestError::Fail("contains target".into(), U16Set::try_new(vec![target]).unwrap())),
            "initial {initial:?}"
        );
    }
}

#[verin::model]
#[verin::check(OrderBad, "start must be <= mid", Self::start_le_mid)]
#[verin::check(CapBad, "mid + end must be <= 15", Self::sum_within_cap)]
#[derive(Debug, PartialEq, Eq)]
struct ThreeStage {
    #[verin(1..=10)]
    start: u8,
    #[verin(1..=10)]
    mid: u8,
    #[verin(1..=10)]
    end: u8,
}
impl ThreeStage {
    fn start_le_mid(&self) -> bool {
        self.start <= self.mid
    }
    fn sum_within_cap(&self) -> bool {
        u16::from(self.mid) + u16::from(self.end) <= 15
    }
}

mod capped_model_reports {
    use std::cell::Cell;
    use std::fmt::Debug;

    use verin::RangeError::{AboveMax, BelowMin};

    use super::{ThreeStage, ThreeStageError};

    fn assert_report<T: Debug + PartialEq, E: Debug + PartialEq>(
        result: Result<T, verin::ValidationReport<E>>,
        fields: &T,
        failures: &[E],
        cap: usize,
    ) {
        if failures.is_empty() {
            assert_eq!(&result.unwrap(), fields);
        } else {
            let report = result.unwrap_err();
            let retained = failures.len().min(cap.max(1));
            assert_eq!(report.errors(), &failures[..retained], "{fields:?}, cap {cap}");
            assert_eq!(report.is_truncated(), retained < failures.len(), "{fields:?}, cap {cap}");
        }
    }

    #[test]
    fn self_checks_keep_callers_limit_after_field_validation() {
        for start in 1..=10 {
            for mid in 1..=10 {
                for end in 1..=10 {
                    let mut failures = Vec::new();
                    if start > mid {
                        failures.push(ThreeStageError::OrderBad);
                    }
                    if mid + end > 15 {
                        failures.push(ThreeStageError::CapBad);
                    }
                    assert_eq!(
                        ThreeStage::try_new(start, mid, end).err().as_ref(),
                        failures.first()
                    );
                    for cap in 0..=3 {
                        assert_report(
                            ThreeStage::try_new_all_capped(cap, start, mid, end)
                                .map(ThreeStage::into_parts),
                            &(start, mid, end),
                            &failures,
                            cap,
                        );
                    }
                }
            }
        }
    }

    thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }

    fn record(passed: bool) -> bool {
        CALLS.set(CALLS.get() + 1);
        passed
    }

    const ORDER: fn(&u8, &u8) -> bool = |lo, hi| record(lo <= hi);
    const SUM: fn(&u8, &u8) -> bool = |lo, hi| record(u16::from(*lo) + u16::from(*hi) <= 15);

    #[verin::model(no_proptest)]
    #[verin::check(Order, "order", exec = ORDER)]
    #[verin::check(Sum, "sum", exec = SUM)]
    struct Borrowed {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    #[verin::model(no_proptest)]
    #[verin::check(Order, "order", exec = ORDER, spec = spec_order)]
    #[verin::check(Sum, "sum", exec = SUM, spec = spec_sum)]
    struct WithSpec {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    #[verin::model(no_proptest)]
    #[verin::check(Order, "order", exec = ORDER)]
    #[verin::check(Sum, "sum", Self::sum)]
    struct Mixed {
        #[verin(1..=10)]
        lo: u8,
        #[verin(1..=10)]
        hi: u8,
    }

    impl Mixed {
        fn sum(&self) -> bool {
            SUM(&self.lo, &self.hi)
        }
    }

    fn field_error(value: u8) -> Option<verin::RangeError<u8>> {
        match value {
            0 => Some(BelowMin { value }),
            1..=10 => None,
            _ => Some(AboveMax { value }),
        }
    }

    macro_rules! check_phases {
        ($test:ident, $model:ident, $error:ident) => {
            #[test]
            fn $test() {
                for lo in 0..=11 {
                    for hi in 0..=11 {
                        let mut failures = Vec::new();
                        failures.extend(field_error(lo).map($error::Lo));
                        failures.extend(field_error(hi).map($error::Hi));
                        let fields_valid = failures.is_empty();
                        if fields_valid {
                            if lo > hi {
                                failures.push($error::Order);
                            }
                            if lo + hi > 15 {
                                failures.push($error::Sum);
                            }
                        }
                        CALLS.set(0);
                        assert_eq!($model::try_new(lo, hi).err().as_ref(), failures.first());
                        let fast_calls = if lo > hi { 1 } else { 2 };
                        assert_eq!(CALLS.get(), if fields_valid { fast_calls } else { 0 });

                        for cap in [0, 1, 2, 3, usize::MAX] {
                            CALLS.set(0);
                            let result = $model::try_new_all_capped(cap, lo, hi);
                            assert_eq!(
                                CALLS.get(),
                                if fields_valid { 2 } else { 0 },
                                "{lo}, {hi}, cap {cap}"
                            );
                            assert_report(
                                result.map($model::into_parts),
                                &(lo, hi),
                                &failures,
                                cap,
                            );
                        }
                    }
                }
            }
        };
    }

    check_phases!(borrowed_checks_require_valid_fields, Borrowed, BorrowedError);
    check_phases!(checks_with_specs_require_valid_fields, WithSpec, WithSpecError);
    check_phases!(mixed_checks_require_valid_fields, Mixed, MixedError);

    // Each rule's ordinal is its threshold. The two models exercise the original
    // collector and the fresh collector created after field validation.
    macro_rules! thresholds {
        ($($rule:ident),+ $(,)?) => {
            #[repr(u8)]
            enum Rule { $($rule),+ }

            #[verin::model(no_proptest)]
            $(#[verin::check($rule, "threshold", exec = |n: &u8| record(*n > Rule::$rule as u8))])*
            struct Direct {
                passes: u8,
            }

            #[verin::model(no_proptest)]
            $(#[verin::check($rule, "threshold", |m: &Self| record(m.passes > Rule::$rule as u8))])*
            struct Checked {
                #[verin(0..=65)]
                passes: u8,
            }

            const DIRECT: [DirectError; 65] = [$(DirectError::$rule),+];
            const CHECKED: [CheckedError; 65] = [$(CheckedError::$rule),+];
        };
    }

    thresholds! {
        R0, R1, R2, R3, R4, R5, R6, R7, R8, R9, R10, R11, R12,
        R13, R14, R15, R16, R17, R18, R19, R20, R21, R22, R23, R24, R25,
        R26, R27, R28, R29, R30, R31, R32, R33, R34, R35, R36, R37, R38,
        R39, R40, R41, R42, R43, R44, R45, R46, R47, R48, R49, R50, R51,
        R52, R53, R54, R55, R56, R57, R58, R59, R60, R61, R62, R63, R64,
    }

    macro_rules! check_limits {
        ($test:ident, $model:ident, $rules:ident) => {
            #[test]
            fn $test() {
                for passes in [0, 1, 2, 65] {
                    let failures = &$rules[usize::from(passes)..];
                    CALLS.set(0);
                    assert_eq!($model::try_new(passes).err().as_ref(), failures.first());
                    assert_eq!(CALLS.get(), (usize::from(passes) + 1).min(65));

                    CALLS.set(0);
                    let default = $model::try_new_all(passes).map($model::into_parts);
                    assert_eq!(CALLS.get(), 65);
                    assert_report(default, &passes, failures, 64);
                    for cap in [0, 1, 63, 64, 65, 66, usize::MAX] {
                        CALLS.set(0);
                        let result = $model::try_new_all_capped(cap, passes);
                        assert_eq!(CALLS.get(), 65);
                        assert_report(result.map($model::into_parts), &passes, failures, cap);
                    }
                }
            }
        };
    }

    check_limits!(direct_checks_can_exceed_default_limit, Direct, DIRECT);
    check_limits!(post_field_checks_can_exceed_default_limit, Checked, CHECKED);
}

#[test]
#[allow(clippy::too_many_lines, clippy::items_after_statements)]
fn ownership_ordering_labels_caps_stop_at_cap_and_error_chains() {
    use std::collections::BTreeMap;
    use std::error::Error as _;

    // 1. Collection ownership preserves 4+ distinct interior elements & multi-entry map pairs.
    #[verin::domain(len(1..=6), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FourIds(Vec<u16>);
    let raw_vec = vec![10_u16, 20, 30, 40];
    let four = FourIds::try_new(raw_vec.clone()).unwrap();
    assert_eq!(four.as_inner(), raw_vec.as_slice());
    assert_eq!(four.into_inner(), raw_vec);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThreeMap(BTreeMap<u8, u16>);
    let raw_map = BTreeMap::from([(1_u8, 100_u16), (2, 200), (3, 300)]);
    let three = ThreeMap::try_new(raw_map.clone()).unwrap();
    assert_eq!(three.as_inner(), &raw_map);
    assert_eq!(three.into_inner(), raw_map);

    // 2. Multi-field + multi-check model: distinct field labels, distinct second check message,
    //    and fail-fast order matching report head for both fields and cross-field checks.
    // Isolated field errors carry their own field labels.
    let e_start = ThreeStage::try_new(0, 5, 5).unwrap_err();
    let e_mid = ThreeStage::try_new(5, 0, 5).unwrap_err();
    let e_end = ThreeStage::try_new(5, 5, 99).unwrap_err();
    assert!(e_start.to_string().contains("start") && e_start.to_string().contains('0'));
    assert!(e_mid.to_string().contains("mid") && !e_mid.to_string().contains("start"));
    assert!(e_end.to_string().contains("end") && e_end.to_string().contains("99"));

    // Nested `Either` and `ParseError` `Error::source()` chain checks: immediate downcast type,
    // pointer identity (non-cyclic, no skipped layer), payload, and bounded termination.
    let inner_parse: verin::ParseError<core::num::ParseIntError, verin::RangeError<u8>> =
        verin::ParseError::Parse("abc".parse::<u8>().unwrap_err());
    let wrapped_left: verin::Either<_, verin::BelowMin<u8>> = verin::Either::Left(inner_parse);
    let src_l = wrapped_left.source().unwrap();
    let downed_parse = src_l
        .downcast_ref::<verin::ParseError<core::num::ParseIntError, verin::RangeError<u8>>>()
        .expect("Either::Left::source must borrow immediate ParseError");
    let leaf_parse = downed_parse.source().unwrap();
    assert!(leaf_parse.downcast_ref::<core::num::ParseIntError>().is_some());
    assert!(leaf_parse.source().is_none(), "error chain must terminate");

    let inner_dom: verin::ParseError<core::num::ParseIntError, verin::BelowMin<u8>> =
        verin::ParseError::Domain(verin::BelowMin { value: 0 });
    let wrapped_right: verin::Either<verin::AboveMax<u8>, _> = verin::Either::Right(inner_dom);
    let src_r = wrapped_right.source().unwrap();
    let downed_dom = src_r
        .downcast_ref::<verin::ParseError<core::num::ParseIntError, verin::BelowMin<u8>>>()
        .expect("Either::Right::source must borrow immediate ParseError");
    let leaf_dom = downed_dom.source().unwrap();
    assert_eq!(leaf_dom.downcast_ref::<verin::BelowMin<u8>>(), Some(&verin::BelowMin { value: 0 }));
    assert!(leaf_dom.source().is_none(), "error chain must terminate");

    // Simultaneous field failures: fail-fast matches report head in declaration order.
    let ff_fields = ThreeStage::try_new(0, 0, 99).unwrap_err();
    let rep_fields = ThreeStage::try_new_all(0, 0, 99).unwrap_err();
    assert_eq!(ff_fields, rep_fields.errors()[0]);
    assert_eq!(rep_fields.errors().len(), 3);
    assert!(rep_fields.errors()[1].to_string().contains("mid"));
    assert!(rep_fields.errors()[2].to_string().contains("end"));

    // Second cross-field check alone prints its own distinct message; both together keep order & messages.
    let only_second = ThreeStage::try_new(2, 8, 9).unwrap_err();
    assert_eq!(only_second.to_string(), "mid + end must be <= 15");
    assert!(only_second.source().is_none());
    let ff_checks = ThreeStage::try_new(9, 8, 9).unwrap_err();
    let rep_checks = ThreeStage::try_new_all(9, 8, 9).unwrap_err();
    assert_eq!(ff_checks, rep_checks.errors()[0]);
    assert_eq!(rep_checks.errors().len(), 2);
    assert_eq!(rep_checks.errors()[0].to_string(), "start must be <= mid");
    assert_eq!(rep_checks.errors()[1].to_string(), "mid + end must be <= 15");
    let first = ThreeStage::try_new_all_capped(1, 9, 8, 9).unwrap_err();
    assert_eq!(first.errors(), &[ThreeStageError::OrderBad]);
    assert!(first.is_truncated());

    // 3. Generated scalar, text, and collection formatters report exact values/indices/offsets.
    #[verin::domain(chars(2..=4), each_char(ascii_lowercase))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Code(String);
    let len_err = Code::try_new("a".to_owned()).unwrap_err();
    assert!(len_err.to_string().contains('1'));
    let ch_err = Code::try_new("abZ".to_owned()).unwrap_err();
    assert!(ch_err.to_string().contains('Z') && ch_err.to_string().contains('2'));
    let dup_err = FourIds::try_new(vec![10, 20, 10]).unwrap_err();
    assert!(dup_err.to_string().contains('2'));
    let vec_len_err = FourIds::try_new(vec![]).unwrap_err();
    assert!(vec_len_err.to_string().contains('0'));

    // 4. Compact sequence short/overlong length, model name, and stop-at-cap reader invariants.
    #[cfg(feature = "serde")]
    {
        use serde::de::{self, Deserialize as _, DeserializeSeed, MapAccess, SeqAccess, Visitor};

        // Human-readable JSON rejects array shape naming the exact model.
        let json_arr_err = serde_json::from_str::<ThreeStage>("[1, 2, 3]").unwrap_err().to_string();
        assert!(json_arr_err.contains("ThreeStage"));
        let dup_field_err =
            serde_json::from_str::<ThreeStage>(r#"{"start":1,"mid":2,"mid":3,"end":4}"#)
                .unwrap_err()
                .to_string();
        assert!(dup_field_err.contains("mid"));

        // A compact sequence that is too short or too long is refused with the model name.
        struct CompactSeq<'a>(&'a [u8]);
        impl<'de> de::Deserializer<'de> for CompactSeq<'_> {
            type Error = de::value::Error;
            fn is_human_readable(&self) -> bool {
                false
            }
            fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error> {
                v.visit_seq(de::value::SeqDeserializer::new(self.0.iter().copied()))
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }
        let short_err = ThreeStage::deserialize(CompactSeq(&[1, 2])).unwrap_err().to_string();
        assert!(short_err.contains("ThreeStage") && short_err.contains("invalid length 2"));
        // The reader stops at the first trailing value, so it reports an exact expected count.
        for values in [&[1, 2, 3, 4][..], &[1, 2, 3, 4, 5]] {
            let long_err = ThreeStage::deserialize(CompactSeq(values)).unwrap_err().to_string();
            assert_eq!(long_err, "too many values, expected 3 for struct `ThreeStage`");
        }

        // Counting SeqAccess verifies bounded Vec reader stops immediately at cap without decoding item N+1 as T.
        struct CountingSeq {
            len: usize,
            index: usize,
            typed_decodes: usize,
            raw_polls: usize,
        }
        impl<'de> SeqAccess<'de> for &mut CountingSeq {
            type Error = de::value::Error;
            fn next_element_seed<T: DeserializeSeed<'de>>(
                &mut self,
                seed: T,
            ) -> Result<Option<T::Value>, Self::Error> {
                self.raw_polls += 1;
                if self.index >= self.len {
                    return Ok(None);
                }
                let val = u16::try_from(self.index + 1).unwrap();
                self.index += 1;
                // Only count non-IgnoredAny decodes: use a probe deserializer that tracks value visits.
                struct ProbeU16<'a>(u16, &'a mut usize);
                impl<'de> de::Deserializer<'de> for ProbeU16<'_> {
                    type Error = de::value::Error;
                    fn deserialize_any<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        v.visit_u16(self.0)
                    }
                    fn deserialize_u16<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        *self.1 += 1;
                        v.visit_u16(self.0)
                    }
                    fn deserialize_ignored_any<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        v.visit_unit()
                    }
                    serde::forward_to_deserialize_any! {
                        bool i8 i16 i32 i64 i128 u8 u32 u64 u128 f32 f64 char str string
                        bytes byte_buf option unit unit_struct newtype_struct seq tuple
                        tuple_struct map struct enum identifier
                    }
                }
                seed.deserialize(ProbeU16(val, &mut self.typed_decodes)).map(Some)
            }
        }
        struct SeqDeser<'a>(&'a mut CountingSeq);
        impl<'de> de::Deserializer<'de> for SeqDeser<'_> {
            type Error = de::value::Error;
            fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error> {
                v.visit_seq(self.0)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }
        #[verin::domain(len(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Max2Vec(Vec<u16>);
        let mut seq_over = CountingSeq { len: 5, index: 0, typed_decodes: 0, raw_polls: 0 };
        assert!(Max2Vec::deserialize(SeqDeser(&mut seq_over)).is_err());
        assert_eq!(seq_over.typed_decodes, 2, "must not decode item 3 as u16 past cap");
        assert_eq!(seq_over.raw_polls, 3, "must stop immediately on the 3rd probe");

        // Counting MapAccess verifies bounded BTreeMap reader stops at cap without reading value N+1 or advancing past duplicate keys.
        struct CountingMap<'a> {
            entries: &'a [(u8, u16)],
            index: usize,
            key_typed: usize,
            val_polls: usize,
        }
        impl<'de> MapAccess<'de> for &mut CountingMap<'_> {
            type Error = de::value::Error;
            fn next_key_seed<K: DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, Self::Error> {
                if self.index >= self.entries.len() {
                    return Ok(None);
                }
                let k = self.entries[self.index].0;
                struct ProbeU8<'a>(u8, &'a mut usize);
                impl<'de> de::Deserializer<'de> for ProbeU8<'_> {
                    type Error = de::value::Error;
                    fn deserialize_any<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        v.visit_u8(self.0)
                    }
                    fn deserialize_u8<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        *self.1 += 1;
                        v.visit_u8(self.0)
                    }
                    fn deserialize_ignored_any<V: Visitor<'de>>(
                        self,
                        v: V,
                    ) -> Result<V::Value, Self::Error> {
                        v.visit_unit()
                    }
                    serde::forward_to_deserialize_any! {
                        bool i8 i16 i32 i64 i128 u16 u32 u64 u128 f32 f64 char str string
                        bytes byte_buf option unit unit_struct newtype_struct seq tuple
                        tuple_struct map struct enum identifier
                    }
                }
                seed.deserialize(ProbeU8(k, &mut self.key_typed)).map(Some)
            }
            fn next_value_seed<V: DeserializeSeed<'de>>(
                &mut self,
                seed: V,
            ) -> Result<V::Value, Self::Error> {
                self.val_polls += 1;
                let v = self.entries[self.index].1;
                self.index += 1;
                seed.deserialize(de::value::U16Deserializer::<de::value::Error>::new(v))
            }
        }
        struct MapDeser<'a, 'b>(&'a mut CountingMap<'b>);
        impl<'de> de::Deserializer<'de> for MapDeser<'_, '_> {
            type Error = de::value::Error;
            fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error> {
                v.visit_map(self.0)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }
        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct Max2Map(BTreeMap<u8, u16>);

        let over_entries = [(1, 10), (2, 20), (3, 30), (4, 40)];
        let mut map_over =
            CountingMap { entries: &over_entries, index: 0, key_typed: 0, val_polls: 0 };
        assert!(Max2Map::deserialize(MapDeser(&mut map_over)).is_err());
        assert_eq!(map_over.key_typed, 2, "must not decode key 3 as u8 past cap");
        assert_eq!(map_over.val_polls, 2, "must not read value 3 past cap");

        let dup_entries = [(1, 10), (1, 99), (2, 20)];
        let mut map_dup =
            CountingMap { entries: &dup_entries, index: 0, key_typed: 0, val_polls: 0 };
        assert!(Max2Map::deserialize(MapDeser(&mut map_dup)).is_err());
        assert_eq!(map_dup.val_polls, 1, "must not consume duplicate key's value");
    }
}

#[test]
fn composite_model_composes_existing_verin_types() {
    #[verin::domain(1..=65535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ProducerId(u16);

    #[verin::domain(1..=9_223_372_036_854_775_807)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct LocalSeq(u64);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EventId {
        producer: ProducerId,
        seq: LocalSeq,
    }

    const GENESIS: EventId = EventId::new(ProducerId::const_new::<1>(), LocalSeq::const_new::<1>());
    assert_eq!(*GENESIS.producer().as_inner(), 1);
    assert_eq!(*GENESIS.seq().as_inner(), 1);
    let (p, s) = GENESIS.into_parts();
    assert_eq!(*p.as_inner(), 1);
    assert_eq!(*s.as_inner(), 1);

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&GENESIS).unwrap();
        assert_eq!(json, r#"{"producer":1,"seq":1}"#);
        let round: EventId = serde_json::from_str(&json).unwrap();
        assert_eq!(round, GENESIS);
        // Nested field invariant rejects producer = 0 at deserialize boundary.
        assert!(serde_json::from_str::<EventId>(r#"{"producer":0,"seq":1}"#).is_err());
        // Strict closed-object rejects unknown and missing fields.
        assert!(serde_json::from_str::<EventId>(r#"{"producer":1,"seq":1,"extra":2}"#).is_err());
        assert!(serde_json::from_str::<EventId>(r#"{"producer":1}"#).is_err());
    }

    #[cfg(feature = "schemars")]
    {
        let schema = schemars::schema_for!(EventId);
        let val = serde_json::to_value(&schema).unwrap();
        assert_eq!(val["type"], "object");
        assert_eq!(val["additionalProperties"], false);
        assert!(val["properties"]["producer"].is_object());
        assert!(val["properties"]["seq"].is_object());
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        let mut runner = TestRunner::new_with_rng(
            Config {
                cases: 64,
                max_local_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            },
            TestRng::from_seed(RngAlgorithm::ChaCha, &[42; 32]),
        );
        runner
            .run(&any::<EventId>(), |id| {
                prop_assert!(*id.producer().as_inner() >= 1);
                prop_assert!(*id.seq().as_inner() >= 1);
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn generic_bounded_collections_work_end_to_end() {
    use std::collections::BTreeMap;

    #[verin::domain(len(0..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Context<Item>(Vec<Item>);

    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueItems<Item>(Vec<Item>);

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoundedTable<K, V>(BTreeMap<K, V>);

    let mut ctx = Context::<u16>::try_new(vec![10, 20]).unwrap();
    assert_eq!(ctx.as_inner(), &[10, 20]);
    ctx.try_push(30).unwrap();
    ctx.try_push(40).unwrap();
    assert!(ctx.try_push(50).is_err());
    assert_eq!(ctx.into_inner(), vec![10, 20, 30, 40]);

    let uniq = UniqueItems::<u8>::try_new(vec![1, 2]).unwrap();
    assert_eq!(*uniq.first(), 1);
    assert_eq!(*uniq.last(), 2);
    assert!(UniqueItems::<u8>::try_new(vec![1, 1]).is_err());

    let mut raw_map = BTreeMap::new();
    raw_map.insert("a".to_owned(), 1_u32);
    raw_map.insert("b".to_owned(), 2_u32);
    let table = BoundedTable::try_new(raw_map).unwrap();
    assert_eq!(table.len(), 2);
    assert!(!table.is_empty());

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&uniq).unwrap();
        assert_eq!(json, "[1,2]");
        let round: UniqueItems<u8> = serde_json::from_str(&json).unwrap();
        assert_eq!(round, uniq);
        assert!(serde_json::from_str::<UniqueItems<u8>>("[1,1]").is_err());
        assert!(serde_json::from_str::<Context<u8>>("[1,2,3,4,5]").is_err());

        let tjson = serde_json::to_string(&table).unwrap();
        let tround: BoundedTable<String, u32> = serde_json::from_str(&tjson).unwrap();
        assert_eq!(tround, table);
        assert!(
            serde_json::from_str::<BoundedTable<String, u32>>(r#"{"a":1,"b":2,"c":3,"d":4}"#)
                .is_err()
        );
    }

    #[cfg(feature = "schemars")]
    {
        use schemars::JsonSchema;

        // Distinct generic instantiations produce distinct schema names.
        assert_ne!(Context::<u8>::schema_name(), Context::<String>::schema_name());
        let ctx_u8 = serde_json::to_value(schemars::schema_for!(Context<u8>)).unwrap();
        assert_eq!(ctx_u8["type"], "array");
        assert_eq!(ctx_u8["maxItems"], 4);
        let ctx_str = serde_json::to_value(schemars::schema_for!(Context<String>)).unwrap();
        assert_eq!(ctx_str["type"], "array");
        assert_eq!(ctx_str["maxItems"], 4);

        let tbl_schema =
            serde_json::to_value(schemars::schema_for!(BoundedTable<String, u32>)).unwrap();
        assert_eq!(tbl_schema["type"], "object");
        assert_eq!(tbl_schema["maxProperties"], 3);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        let make_runner = || {
            TestRunner::new_with_rng(
                Config {
                    cases: 32,
                    max_local_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                },
                TestRng::from_seed(RngAlgorithm::ChaCha, &[9; 32]),
            )
        };
        let ctx_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<Context<u8>>(), |c| {
                ctx_calls.set(ctx_calls.get() + 1);
                prop_assert!(c.as_inner().len() <= 4);
                Ok(())
            })
            .unwrap();
        assert_eq!(ctx_calls.get(), 32);
        let uniq_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<UniqueItems<u8>>(), |u| {
                uniq_calls.set(uniq_calls.get() + 1);
                prop_assert!(!u.as_inner().is_empty() && u.as_inner().len() <= 4);
                Ok(())
            })
            .unwrap();
        assert_eq!(uniq_calls.get(), 32);
        let tbl_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<BoundedTable<u8, u16>>(), |t| {
                tbl_calls.set(tbl_calls.get() + 1);
                prop_assert!(t.len() <= 3);
                Ok(())
            })
            .unwrap();
        assert_eq!(tbl_calls.get(), 32);
    }
}

#[cfg(feature = "schemars")]
#[test]
fn generic_total_map_collections_emit_schema_without_key_json_schema_bound() {
    #[verin::closed_set(no_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Slot {
        Alpha,
        Beta,
    }

    #[verin::domain(len(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Rows<K: verin::ClosedSet>(Vec<verin::TotalMap<K, u8>>);

    #[verin::domain(len(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Ids<T>(Vec<T>);

    #[verin::domain(len_entries(1..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Context<V>(std::collections::BTreeMap<String, V>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RowEnvelope {
        rows: Rows<Slot>,
    }

    let is_openapi_key = |name: &str| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    for name in [
        <Rows<Slot> as schemars::JsonSchema>::schema_name(),
        <Context<String> as schemars::JsonSchema>::schema_name(),
        <Ids<Option<u8>> as schemars::JsonSchema>::schema_name(),
        <Ids<(u8, String)> as schemars::JsonSchema>::schema_name(),
        <Ids<()> as schemars::JsonSchema>::schema_name(),
    ] {
        assert!(is_openapi_key(&name), "non-OpenAPI schema_name: {name}");
    }

    let rows_schema = serde_json::to_value(schemars::schema_for!(Rows<Slot>)).unwrap();
    let validator = jsonschema::validator_for(&rows_schema).unwrap();
    assert!(validator.is_valid(&serde_json::json!([{"Alpha": 1, "Beta": 2}])));
    assert!(!validator.is_valid(&serde_json::json!([])));
    assert!(!validator.is_valid(&serde_json::json!([{"Alpha": 1}])));

    let env_schema = serde_json::to_value(schemars::schema_for!(RowEnvelope)).unwrap();
    let env_validator = jsonschema::validator_for(&env_schema).unwrap();
    assert!(env_validator.is_valid(&serde_json::json!({"rows": [{"Alpha": 1, "Beta": 2}]})));
    assert!(!env_validator.is_valid(&serde_json::json!({"rows": []})));
}

#[cfg(feature = "serde")]
#[test]
fn public_capped_serde_helpers_enforce_bounds() {
    use std::collections::BTreeMap;

    use serde::Deserialize;

    struct CustomCappedVec(Vec<u8>);
    impl<'de> Deserialize<'de> for CustomCappedVec {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            verin::serde_caps::deserialize_capped_vec(d, 2).map(Self)
        }
    }

    struct CustomCappedStr(String);
    impl<'de> Deserialize<'de> for CustomCappedStr {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            verin::deserialize_capped_string(d, verin::StrCap::Bytes(3)).map(Self)
        }
    }

    struct CustomCappedMap(BTreeMap<String, u8>);
    impl<'de> Deserialize<'de> for CustomCappedMap {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            verin::deserialize_capped_map(d, 1).map(Self)
        }
    }

    assert_eq!(serde_json::from_str::<CustomCappedVec>("[1,2]").unwrap().0, vec![1, 2]);
    assert!(serde_json::from_str::<CustomCappedVec>("[1,2,3]").is_err());
    assert_eq!(serde_json::from_str::<CustomCappedStr>("\"abc\"").unwrap().0, "abc");
    assert!(serde_json::from_str::<CustomCappedStr>("\"abcd\"").is_err());
    assert_eq!(serde_json::from_str::<CustomCappedMap>(r#"{"a":1}"#).unwrap().0.len(), 1);
    assert!(serde_json::from_str::<CustomCappedMap>(r#"{"a":1,"b":2}"#).is_err());
}

#[test]
fn named_const_bounds_work_for_collections_and_strings() {
    use std::collections::BTreeMap;

    const MAX_ITEMS: usize = 3;
    const MAX_ENTRIES: usize = 2;
    const MAX_CHARS: usize = 4;
    const MAX_BYTES: usize = 5;

    #[verin::domain(len(1..=MAX_ITEMS))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConstVec<Item>(Vec<Item>);

    #[verin::domain(len_entries(0..=MAX_ENTRIES))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConstMap<K, V>(BTreeMap<K, V>);

    #[verin::domain(chars(1..=MAX_CHARS), bytes(1..=MAX_BYTES))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConstStr(String);

    let v = ConstVec::try_new(vec![10_u8, 20, 30]).unwrap();
    assert_eq!(*v.first(), 10);
    assert!(ConstVec::<u8>::try_new(vec![]).is_err());
    assert!(ConstVec::try_new(vec![1_u8, 2, 3, 4]).is_err());

    let mut raw = BTreeMap::new();
    raw.insert("k1".to_owned(), 1_u8);
    raw.insert("k2".to_owned(), 2_u8);
    let m = ConstMap::try_new(raw).unwrap();
    assert_eq!(m.len(), 2);

    let s = ConstStr::try_new("abcd".to_owned()).unwrap();
    assert_eq!(s.as_str(), "abcd");
    assert!(ConstStr::try_new(String::new()).is_err());
    assert!(ConstStr::try_new("abcde".to_owned()).is_err());
    assert!(ConstStr::try_new("ééé".to_owned()).is_err());

    #[cfg(feature = "serde")]
    {
        assert_eq!(serde_json::from_str::<ConstVec<u8>>("[1,2]").unwrap().as_inner(), &[1, 2]);
        assert!(serde_json::from_str::<ConstVec<u8>>("[1,2,3,4]").is_err());
        assert_eq!(serde_json::from_str::<ConstStr>("\"hi\"").unwrap().as_str(), "hi");
        assert!(serde_json::from_str::<ConstStr>("\"abcdef\"").is_err());
    }

    #[cfg(feature = "schemars")]
    {
        let vs = serde_json::to_value(schemars::schema_for!(ConstVec<u8>)).unwrap();
        assert_eq!(vs["minItems"], 1);
        assert_eq!(vs["maxItems"], 3);
        let ms = serde_json::to_value(schemars::schema_for!(ConstMap<String, u8>)).unwrap();
        assert_eq!(ms["maxProperties"], 2);
        let ss = serde_json::to_value(schemars::schema_for!(ConstStr)).unwrap();
        assert_eq!(ss["minLength"], 1);
        assert_eq!(ss["maxLength"], 4);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        let make_runner = || {
            TestRunner::new_with_rng(
                Config {
                    cases: 32,
                    max_local_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                },
                TestRng::from_seed(RngAlgorithm::ChaCha, &[11; 32]),
            )
        };
        let vec_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<ConstVec<u8>>(), |cv| {
                vec_calls.set(vec_calls.get() + 1);
                prop_assert!((1..=MAX_ITEMS).contains(&cv.as_inner().len()));
                Ok(())
            })
            .unwrap();
        assert_eq!(vec_calls.get(), 32);
        let str_calls = core::cell::Cell::new(0_usize);
        make_runner()
            .run(&any::<ConstStr>(), |cs| {
                str_calls.set(str_calls.get() + 1);
                prop_assert!((1..=MAX_CHARS).contains(&cs.as_str().chars().count()));
                prop_assert!((1..=MAX_BYTES).contains(&cs.as_str().len()));
                Ok(())
            })
            .unwrap();
        assert_eq!(str_calls.get(), 32);
    }
}

#[test]
#[allow(
    clippy::items_after_statements,
    clippy::too_many_lines,
    clippy::wildcard_imports,
    unused_parens
)]
fn s14_2_composite_collection_and_serde_caps_soundness_regressions() {
    use std::collections::BTreeMap;

    // Glob import `use verin::*;` must not collide with `use serde::...`.
    #[cfg(feature = "serde")]
    {
        use serde::{Deserialize, Serialize};
        use verin::*;

        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct ExternalSerdeControl(u8);

        let raw = serde_json::to_string(&ExternalSerdeControl(7)).unwrap();
        assert_eq!(serde_json::from_str::<ExternalSerdeControl>(&raw).unwrap().0, 7);
        let _ = serde_caps::CapPolicy::Uncapped;
    }

    // Composite models only reserve `new` and `into_parts`, allowing `try_new*` fields.
    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SmallNum(u8);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CompositeWithTryNewFields {
        try_new: SmallNum,
        try_new_all: SmallNum,
        try_new_all_capped: SmallNum,
    }

    let a = SmallNum::const_new::<1>();
    let b = SmallNum::const_new::<2>();
    let c = SmallNum::const_new::<3>();
    let comp = CompositeWithTryNewFields::new(a, b, c);
    assert_eq!((*comp.try_new(), *comp.try_new_all(), *comp.try_new_all_capped()), (a, b, c));

    // `distinct_by` at `max == 0` / `max == 1` without `wire_key_preserving`
    // does NOT emit unwanted Serde impls (works on non-serde items and allows manual codecs).
    #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
    struct NoSerdeItem(u8);
    impl NoSerdeItem {
        const fn key(&self) -> &u8 {
            &self.0
        }
    }

    #[verin::domain(len(0..=0), distinct_by(NoSerdeItem::key), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ZeroDistinctBy(Vec<NoSerdeItem>);

    #[verin::domain(len(0..=1), distinct_by(NoSerdeItem::key), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct OneDistinctBy(Vec<NoSerdeItem>);

    assert!(ZeroDistinctBy::try_new(vec![]).is_ok());
    assert!(OneDistinctBy::try_new(vec![NoSerdeItem(1)]).is_ok());

    // Raw & parenthesized Vec / BTreeMap / String spellings work uniformly.
    #[verin::domain(len(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RawVec(r#Vec<u8>);

    #[verin::domain(len(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ParenVec((Vec<u8>));

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RawMap(r#BTreeMap<u8, u8>);

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ParenMap((BTreeMap<u8, u8>));

    assert_eq!(RawVec::try_new(vec![1]).unwrap().as_inner(), &[1]);
    assert_eq!(ParenVec::try_new(vec![2]).unwrap().as_inner(), &[2]);
    assert_eq!(RawMap::try_new(BTreeMap::from([(1, 2)])).unwrap().len(), 1);
    assert_eq!(ParenMap::try_new(BTreeMap::from([(1, 2)])).unwrap().len(), 1);

    // Generic collections preserve defaults, allow trailing commas, and infer `Value` on `distinct_by`.
    #[verin::domain(len(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DefaultVec<T = u8>(Vec<T>);

    #[verin::domain(len_entries(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DefaultMap<K = u8, V = K>(BTreeMap<K, V>);

    #[verin::domain(len(0..=4), distinct_by(Self::key, wire_key_preserving), no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct KeyedGeneric<T: Ord>(Vec<T>);
    impl<T: verin::Value + Ord> KeyedGeneric<T> {
        const fn key(item: &T) -> &T {
            item
        }
    }

    let dv: DefaultVec = DefaultVec::try_new(vec![1, 2]).unwrap();
    assert_eq!(dv.as_inner(), &[1, 2]);
    let dm: DefaultMap = DefaultMap::try_new(BTreeMap::from([(1, 2)])).unwrap();
    assert_eq!(dm.len(), 1);
    let kg = KeyedGeneric::try_new(vec![1_u8, 2]).unwrap();
    assert_eq!(kg.as_inner().len(), 2);
    assert!(KeyedGeneric::try_new(vec![1_u8, 1]).is_err());

    // Model cap errors and unconstrained/composite field errors attach field context.
    #[cfg(feature = "serde")]
    {
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct LabelledCaps {
            #[verin(bytes(1..=2))]
            first: String,
            #[verin(bytes(1..=2))]
            second: String,
            #[verin(len(1..=2))]
            items: Vec<u8>,
            #[verin(len_entries(1..=2))]
            meta: BTreeMap<String, u8>,
        }

        let first_cap = serde_json::from_str::<LabelledCaps>(
            r#"{"first":"toolong","second":"ok","items":[1],"meta":{"a":1}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(first_cap.contains("field `first`"), "expected field `first`: {first_cap}");

        let second_cap = serde_json::from_str::<LabelledCaps>(
            r#"{"first":"ok","second":"toolong","items":[1],"meta":{"a":1}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(second_cap.contains("field `second`"), "expected field `second`: {second_cap}");

        let vec_cap = serde_json::from_str::<LabelledCaps>(
            r#"{"first":"ok","second":"ok","items":[1,2,3],"meta":{"a":1}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(vec_cap.contains("field `items`"), "expected field `items`: {vec_cap}");

        let map_cap = serde_json::from_str::<LabelledCaps>(
            r#"{"first":"ok","second":"ok","items":[1],"meta":{"a":1,"b":2,"c":3}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(map_cap.contains("field `meta`"), "expected field `meta`: {map_cap}");

        let map_dup = serde_json::from_str::<LabelledCaps>(
            r#"{"first":"ok","second":"ok","items":[1],"meta":{"a":1,"a":2}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(map_dup.contains("field `meta`"), "expected field `meta`: {map_dup}");
        assert!(map_dup.contains("duplicate map key"), "expected duplicate diagnostic: {map_dup}");

        #[cfg(feature = "schemars")]
        {
            let caps_schema = serde_json::to_value(schemars::schema_for!(LabelledCaps)).unwrap();
            assert!(caps_schema["properties"]["first"].is_object());
        }

        let comp_err = serde_json::from_str::<CompositeWithTryNewFields>(
            r#"{"try_new":1,"try_new_all":99,"try_new_all_capped":2}"#,
        );
        assert!(comp_err.is_err());

        // Generic collections with defaults/trailing commas/distinct_by round-trip via Serde.
        let vec_rt: DefaultVec = serde_json::from_str("[1,2]").unwrap();
        assert_eq!(vec_rt, dv);
        let map_rt: DefaultMap = serde_json::from_str(r#"{"1":2}"#).unwrap();
        assert_eq!(map_rt, dm);
        let kg_rt: KeyedGeneric<u8> = serde_json::from_str("[1,2]").unwrap();
        assert_eq!(kg_rt, kg);
    }

    #[cfg(feature = "schemars")]
    {
        let comp_schema =
            serde_json::to_value(schemars::schema_for!(CompositeWithTryNewFields)).unwrap();
        assert!(comp_schema["properties"]["try_new"].is_object());
        let vec_schema = serde_json::to_value(schemars::schema_for!(DefaultVec)).unwrap();
        assert_eq!(vec_schema["maxItems"], 3);
        let map_schema = serde_json::to_value(schemars::schema_for!(DefaultMap)).unwrap();
        assert_eq!(map_schema["maxProperties"], 3);
        let kg_schema = serde_json::to_value(schemars::schema_for!(KeyedGeneric<u8>)).unwrap();
        assert_eq!(kg_schema["maxItems"], 4);
        assert_eq!(serde_json::to_value(schemars::schema_for!(RawVec)).unwrap()["maxItems"], 2);
        assert_eq!(serde_json::to_value(schemars::schema_for!(ParenVec)).unwrap()["maxItems"], 2);
        assert_eq!(
            serde_json::to_value(schemars::schema_for!(RawMap)).unwrap()["maxProperties"],
            2
        );
        assert_eq!(
            serde_json::to_value(schemars::schema_for!(ParenMap)).unwrap()["maxProperties"],
            2
        );
    }
}

#[cfg(feature = "serde")]
#[test]
fn aliased_map_values_keep_the_enclosing_model_path() {
    #[derive(
        serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord, verin::Value,
    )]
    #[serde(transparent)]
    struct CustomKey(String);

    #[verin::domain(1..=5)]
    #[derive(Debug, PartialEq, Eq)]
    struct RoutePort(u8);

    #[verin::model]
    #[derive(Debug, PartialEq, Eq)]
    struct RouteEntry {
        port: RoutePort,
    }

    type NestedGroups = BTreeMap<String, BTreeMap<String, BTreeMap<CustomKey, RouteEntry>>>;

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct RouteConfig {
        groups: NestedGroups,
    }

    let make_json = |port| serde_json::json!({"groups":{"a":{"b":{"c":{"port":port}}}}});
    let ok: RouteConfig = serde_json::from_value(make_json(3)).unwrap();
    assert_eq!(serde_json::to_value(ok).unwrap(), make_json(3));
    let err = serde_json::from_value::<RouteConfig>(make_json(0)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "field `groups`: field `port`: value 0 is below the allowed minimum"
    );
}

#[cfg(feature = "serde")]
#[test]
#[allow(clippy::too_many_lines)]
fn nested_and_nominal_model_serde_errors_preserve_field_identity() {
    use std::collections::BTreeMap;

    struct Compact<D>(D);
    impl<'de, D: serde::Deserializer<'de>> serde::de::IntoDeserializer<'de, D::Error> for Compact<D> {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self {
            self
        }
    }

    impl<'de, D: serde::Deserializer<'de>> serde::Deserializer<'de> for Compact<D> {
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
            self.0.deserialize_any(visitor)
        }
    }
    fn from_compact<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, serde_json::Error> {
        let mut de = serde_json::Deserializer::from_str(raw);
        let value = T::deserialize(Compact(&mut de))?;
        de.end()?;
        Ok(value)
    }

    #[verin::domain(1..=65535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[verin::domain(bytes(1..=8))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SmallText(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Status {
        #[verin(wire = "ok")]
        Ok,
        #[verin(wire = "err")]
        Err,
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Pair {
        from: Port,
        to: Port,
    }

    #[verin::model]
    #[verin::check(
        Inverted,
        "from must precede to",
        exec = |from: &Port, to: &Port| from.as_inner() < to.as_inner()
    )]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CheckedPair {
        from: Port,
        to: Port,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Outer {
        left: Pair,
        right: Pair,
        checked: CheckedPair,
        route: Option<Pair>,
        boxed: Box<Port>,
        list: Vec<Port>,
        by_key: BTreeMap<String, Pair>,
        text_a: SmallText,
        text_b: SmallText,
        tag_a: Status,
        tag_b: Status,
        plain: u8,
    }

    // Nominal Pair: JSON and compact sequence (MessagePack-style) identify BOTH `from` and `to`.
    let e_from = serde_json::from_str::<Pair>(r#"{"from":0,"to":1}"#).unwrap_err().to_string();
    assert!(
        e_from.contains("field `from`: ")
            && e_from.contains("value 0 is below the allowed minimum"),
        "{e_from}"
    );
    assert!(!e_from.contains("field `to`: "), "{e_from}");

    let e_to = serde_json::from_str::<Pair>(r#"{"from":1,"to":0}"#).unwrap_err().to_string();
    assert!(
        e_to.contains("field `to`: ") && e_to.contains("value 0 is below the allowed minimum"),
        "{e_to}"
    );
    assert!(!e_to.contains("field `from`: "), "{e_to}");

    let seq_from = from_compact::<Pair>("[0, 1]").unwrap_err().to_string();
    assert!(
        seq_from.contains("field `from`: ")
            && seq_from.contains("value 0 is below the allowed minimum"),
        "{seq_from}"
    );
    assert!(!seq_from.contains("field `to`: "), "{seq_from}");
    let seq_to = from_compact::<Pair>("[1, 0]").unwrap_err().to_string();
    assert!(
        seq_to.contains("field `to`: ") && seq_to.contains("value 0 is below the allowed minimum"),
        "{seq_to}"
    );
    assert!(!seq_to.contains("field `from`: "), "{seq_to}");
    assert_eq!(
        from_compact::<Pair>("[1, 2]").unwrap(),
        Pair::new(Port::const_new::<1>(), Port::const_new::<2>())
    );

    // CheckedPair: field failure carries field label; cross-field failure carries check message.
    let chk_from =
        serde_json::from_str::<CheckedPair>(r#"{"from":0,"to":1}"#).unwrap_err().to_string();
    assert!(
        chk_from.contains("field `from`: ")
            && chk_from.contains("value 0 is below the allowed minimum"),
        "{chk_from}"
    );
    let chk_cross =
        serde_json::from_str::<CheckedPair>(r#"{"from":3,"to":1}"#).unwrap_err().to_string();
    assert!(chk_cross.contains("from must precede to"), "{chk_cross}");

    // Valid Outer round-trips through JSON cleanly.
    let valid_outer = r#"{"left":{"from":1,"to":2},"right":{"from":3,"to":4},"checked":{"from":1,"to":5},"route":{"from":2,"to":3},"boxed":7,"list":[1,2],"by_key":{"k":{"from":1,"to":2}},"text_a":"hi","text_b":"yo","tag_a":"ok","tag_b":"err","plain":9}"#;
    let parsed: Outer = serde_json::from_str(valid_outer).unwrap();
    assert_eq!(*parsed.plain(), 9);
    assert_eq!(
        serde_json::from_str::<Outer>(&serde_json::to_string(&parsed).unwrap()).unwrap(),
        parsed
    );

    // Nested Pair inside Outer distinguishes `left.to` vs `right.to`, plus cross-field `checked`,
    // `Option<Pair>`, `Box<Port>`, `Vec<Port>`, `BTreeMap<_, Pair>`, `SmallText`, and `ClosedSet`.
    for (needle_label, needle_cause, json) in [
        (
            "field `left`: field `to`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(r#""left":{"from":1,"to":2}"#, r#""left":{"from":1,"to":0}"#),
        ),
        (
            "field `right`: field `to`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(r#""right":{"from":3,"to":4}"#, r#""right":{"from":3,"to":0}"#),
        ),
        (
            "field `checked`: ",
            "from must precede to",
            valid_outer.replace(r#""checked":{"from":1,"to":5}"#, r#""checked":{"from":5,"to":1}"#),
        ),
        (
            "field `route`: field `from`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(r#""route":{"from":2,"to":3}"#, r#""route":{"from":0,"to":3}"#),
        ),
        (
            "field `boxed`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(r#""boxed":7"#, r#""boxed":0"#),
        ),
        (
            "field `list`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(r#""list":[1,2]"#, r#""list":[1,0]"#),
        ),
        (
            "field `by_key`: key `k`: field `from`: ",
            "value 0 is below the allowed minimum",
            valid_outer.replace(
                r#""by_key":{"k":{"from":1,"to":2}}"#,
                r#""by_key":{"k":{"from":0,"to":2}}"#,
            ),
        ),
        (
            "field `text_a`: ",
            "byte length 9 is out of allowed range",
            valid_outer.replace(r#""text_a":"hi""#, r#""text_a":"123456789""#),
        ),
        (
            "field `text_b`: ",
            "byte length 9 is out of allowed range",
            valid_outer.replace(r#""text_b":"yo""#, r#""text_b":"123456789""#),
        ),
        (
            "field `text_a`: ",
            "ingress cap",
            valid_outer.replace(r#""text_a":"hi""#, &format!(r#""text_a":"{}""#, "a".repeat(200))),
        ),
        (
            "field `tag_a`: ",
            r#"unrecognized closed-set wire value "toolong""#,
            valid_outer.replace(r#""tag_a":"ok""#, r#""tag_a":"toolong""#),
        ),
        (
            "field `tag_b`: ",
            "unrecognized",
            valid_outer.replace(r#""tag_b":"err""#, r#""tag_b":"no""#),
        ),
    ] {
        let err = serde_json::from_str::<Outer>(&json).unwrap_err().to_string();
        assert!(err.contains(needle_label), "expected `{needle_label}` in `{err}`");
        assert!(err.contains(needle_cause), "expected `{needle_cause}` in `{err}`");
    }

    // Native Serde EOF/syntax error categories propagate untouched.
    let eof = serde_json::from_str::<Pair>(r#"{"from":"#).unwrap_err();
    assert!(eof.is_eof(), "expected native EOF category: {eof}");
    let syntax = serde_json::from_str::<Pair>(r#"{"from": !}"#).unwrap_err();
    assert!(syntax.is_syntax(), "expected native syntax category: {syntax}");

    // Nominal UUID (37-byte cap) & URL (2,049-byte cap) preserve field identity in BOTH positions.
    #[cfg(all(feature = "serde", feature = "uuid"))]
    {
        #[verin::domain(uuid_v4)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct EntityUuid(uuid::Uuid);

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct UuidPair {
            left: EntityUuid,
            right: EntityUuid,
        }

        let ok_uuid = "00000000-0000-4000-8000-000000000001";
        let long_uuid = "00000000-0000-4000-8000-000000000001x";
        let el = serde_json::from_str::<UuidPair>(&format!(
            r#"{{"left":"{long_uuid}","right":"{ok_uuid}"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(
            el.contains("field `left`: ")
                && el.contains("input is not a canonical 36-byte hyphenated UUID"),
            "{el}"
        );
        let er = serde_json::from_str::<UuidPair>(&format!(
            r#"{{"left":"{ok_uuid}","right":"{long_uuid}"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(
            er.contains("field `right`: ")
                && er.contains("input is not a canonical 36-byte hyphenated UUID"),
            "{er}"
        );
        let ebad = serde_json::from_str::<UuidPair>(&format!(
            r#"{{"left":"{ok_uuid}","right":"not-a-uuid"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(ebad.contains("field `right`: "), "{ebad}");
    }

    #[cfg(all(feature = "serde", feature = "url"))]
    {
        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct WebhookUrl(url::Url);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct UrlPair {
            left: WebhookUrl,
            right: WebhookUrl,
        }

        let ok_url = "https://example.com/";
        let long_url = format!("https://example.com/{}", "a".repeat(2029));
        assert_eq!(long_url.len(), 2049);
        let el = serde_json::from_str::<UrlPair>(&format!(
            r#"{{"left":"{long_url}","right":"{ok_url}"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(el.contains("field `left`: ") && el.contains("ingress cap"), "{el}");
        let er = serde_json::from_str::<UrlPair>(&format!(
            r#"{{"left":"{ok_url}","right":"{long_url}"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(er.contains("field `right`: ") && er.contains("ingress cap"), "{er}");
        let ebad = serde_json::from_str::<UrlPair>(&format!(
            r#"{{"left":"{ok_url}","right":"ftp://example.com/"}}"#
        ))
        .unwrap_err()
        .to_string();
        assert!(ebad.contains("field `right`: "), "{ebad}");
    }

    // Trailing generic commas in generic Serde collections (L135).
    #[rustfmt::skip]
    #[verin::domain(len(0..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TrailingGenericVec<T = u8,>(Vec<T>);

    let tgv: TrailingGenericVec = serde_json::from_str("[1,2]").unwrap();
    assert_eq!(tgv.as_inner(), &[1, 2]);

    // Capped Vec/Map domains, inline constrained Vec/Map fields, standard containers,
    // map keys, oversized nested keys, binary UUID length errors, and custom DeserializeRule.
    {
        use std::borrow::Cow;
        use std::collections::{BTreeMap, BTreeSet};

        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct SmallPort(u16);

        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum KeyCode {
            #[verin(wire = "aa")]
            Aa,
            #[verin(wire = "bb")]
            Bb,
        }

        #[verin::domain(len(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PortList(Vec<SmallPort>);

        #[verin::domain(len_entries(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct KeyedRoutes(BTreeMap<KeyCode, SmallPort>);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct NestedInner {
            port: SmallPort,
            #[verin(1..=10)]
            priority: u8,
        }

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct ContainerHost {
            left_list: PortList,
            right_list: PortList,
            #[verin(len(1..=4))]
            inline_vec: Vec<SmallPort>,
            #[verin(len_entries(1..=4))]
            inline_map: BTreeMap<KeyCode, SmallPort>,
            keyed_routes: KeyedRoutes,
            key_only_map: BTreeMap<KeyCode, u8>,
            port_set: BTreeSet<SmallPort>,
            port_arr: [SmallPort; 2],
            port_tuple: (SmallPort, u8),
            port_res: Result<SmallPort, SmallPort>,
            port_box_slice: Box<[SmallPort]>,
            port_cow: Cow<'static, [SmallPort]>,
            left_nested: NestedInner,
            right_nested: NestedInner,
        }

        let base_json = serde_json::json!({
            "left_list": [1],
            "right_list": [2],
            "inline_vec": [3],
            "inline_map": {"aa": 4},
            "keyed_routes": {"aa": 5},
            "key_only_map": {"aa": 9},
            "port_set": [1, 2],
            "port_arr": [1, 2],
            "port_tuple": [1, 9],
            "port_res": {"Ok": 1},
            "port_box_slice": [1],
            "port_cow": [1],
            "left_nested": {"port": 1, "priority": 3},
            "right_nested": {"port": 2, "priority": 4}
        });
        let ok_host: ContainerHost = serde_json::from_value(base_json.clone()).unwrap();
        assert_eq!(ok_host.port_tuple().1, 9);

        let check_labeled_err =
            |mut val: serde_json::Value, key: &str, bad: serde_json::Value, expect: &str| {
                val[key] = bad;
                let err = serde_json::from_value::<ContainerHost>(val).unwrap_err().to_string();
                assert!(err.contains(expect), "expected `{expect}` in `{err}`");
            };

        check_labeled_err(
            base_json.clone(),
            "right_list",
            serde_json::json!([0]),
            "field `right_list`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "inline_vec",
            serde_json::json!([0]),
            "field `inline_vec`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "inline_map",
            serde_json::json!({"xx": 1}),
            "field `inline_map`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "keyed_routes",
            serde_json::json!({"xx": 1}),
            "field `keyed_routes`: ",
        );
        for field in ["inline_map", "keyed_routes"] {
            let mut bad_val = base_json.clone();
            bad_val[field]["aa"] = 0.into();
            let err = serde_json::from_value::<ContainerHost>(bad_val).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("field `{field}`: key `aa`: value 0 is below the allowed minimum")
            );
        }
        check_labeled_err(
            base_json.clone(),
            "key_only_map",
            serde_json::json!({"xx": 1}),
            "field `key_only_map`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_set",
            serde_json::json!([0]),
            "field `port_set`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_arr",
            serde_json::json!([1, 0]),
            "field `port_arr`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_tuple",
            serde_json::json!([0, 1]),
            "field `port_tuple`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_res",
            serde_json::json!({"Ok": 0}),
            "field `port_res`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_res",
            serde_json::json!({"Err": 0}),
            "field `port_res`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_box_slice",
            serde_json::json!([0]),
            "field `port_box_slice`: ",
        );
        check_labeled_err(
            base_json.clone(),
            "port_cow",
            serde_json::json!([0]),
            "field `port_cow`: ",
        );

        for parent in ["left_nested", "right_nested"] {
            let mut bad_prio = base_json.clone();
            bad_prio[parent]["priority"] = 0.into();
            let err = serde_json::from_value::<ContainerHost>(bad_prio).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("field `{parent}`: field `priority`: value 0 is below the allowed minimum")
            );
        }

        // Compact positional-sequence nested models preserve both outer and inner field names.
        {
            use serde::Deserialize as _;
            use serde::de::value::{Error, SeqDeserializer};

            #[verin::model(no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct CompactRow {
                port: SmallPort,
                #[verin(1..=10)]
                priority: u8,
            }

            #[verin::model(no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct CompactPair {
                left: CompactRow,
                right: CompactRow,
            }

            let make_compact = |rows: [[u8; 2]; 2]| {
                let seqs = rows
                    .into_iter()
                    .map(|row| Compact(SeqDeserializer::<_, Error>::new(row.into_iter())));
                Compact(SeqDeserializer::new(seqs))
            };
            let ok_rows = [[1, 3], [2, 4]];
            let expected = CompactPair::new(
                CompactRow::try_new(SmallPort::try_new(1).unwrap(), 3).unwrap(),
                CompactRow::try_new(SmallPort::try_new(2).unwrap(), 4).unwrap(),
            );
            assert_eq!(CompactPair::deserialize(make_compact(ok_rows)).unwrap(), expected);

            for (row_idx, parent) in ["left", "right"].into_iter().enumerate() {
                for (col_idx, field) in ["port", "priority"].into_iter().enumerate() {
                    let mut bad_rows = ok_rows;
                    bad_rows[row_idx][col_idx] = 0;
                    let err = CompactPair::deserialize(make_compact(bad_rows)).unwrap_err();
                    assert_eq!(
                        err.to_string(),
                        format!(
                            "field `{parent}`: field `{field}`: value 0 is below the allowed minimum"
                        )
                    );
                }
            }
        }

        // Oversized 65-byte key in nested model preserves enclosing field path.
        let long_key = "a".repeat(65);
        let mut over = base_json.clone();
        let mut obj = serde_json::Map::new();
        obj.insert(long_key, serde_json::json!(1));
        over["right_nested"] = serde_json::Value::Object(obj);
        let over_err = serde_json::from_value::<ContainerHost>(over).unwrap_err().to_string();
        assert_eq!(
            over_err,
            format!(
                "field `right_nested`: unknown field `{}...`, expected `port` or `priority`",
                "a".repeat(61)
            )
        );

        // Custom `DeserializeRule` delegating to public `deserialize_raw_field_label`.
        {
            struct Custom3Byte;
            impl verin::Predicate<String> for Custom3Byte {
                type Error =
                    <verin::StrRule<verin::LenBytes<1, 3>> as verin::Predicate<String>>::Error;
                fn check(v: &String) -> Result<(), Self::Error> {
                    <verin::StrRule<verin::LenBytes<1, 3>> as verin::Predicate<String>>::check(v)
                }
            }
            impl<'de> verin::DeserializeRule<'de, String> for Custom3Byte {
                const CAP_POLICY: verin::serde_caps::CapPolicy = <verin::StrRule<
                    verin::LenBytes<1, 3>,
                > as verin::DeserializeRule<'de, String>>::CAP_POLICY;
                fn deserialize_raw<D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
                    <verin::StrRule<verin::LenBytes<1, 3>> as verin::DeserializeRule<'de, String>>::deserialize_raw(d)
                }
                fn deserialize_raw_field_label<D: serde::Deserializer<'de>>(
                    d: D,
                    label: verin::FieldLabel<'_>,
                ) -> Result<String, D::Error> {
                    <verin::StrRule<verin::LenBytes<1, 3>> as verin::DeserializeRule<'de, String>>::deserialize_raw_field_label(d, label)
                }
            }
            impl verin::SerializeRule<String> for Custom3Byte {}
            #[verin::model(no_schemars, no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct CustomLeaf {
                tag: verin::Refined<String, Custom3Byte>,
            }
            #[verin::model(no_schemars, no_proptest)]
            #[derive(Debug, PartialEq, Eq)]
            struct CustomPair {
                left: CustomLeaf,
                right: CustomLeaf,
            }
            let custom_err = serde_json::from_str::<CustomPair>(
                r#"{"left":{"tag":"abc"},"right":{"tag":"abcd"}}"#,
            )
            .unwrap_err()
            .to_string();
            assert!(
                custom_err.contains("field `right`: field `tag`: ")
                    && custom_err.contains("ingress cap"),
                "{custom_err}"
            );
        }
    }

    #[cfg(all(feature = "serde", feature = "uuid"))]
    {
        #[verin::domain(uuid_v4)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct BinUuid4(uuid::Uuid);

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct BinUuidLeaf {
            id: BinUuid4,
        }

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct BinUuidOuter {
            left: BinUuidLeaf,
            right: BinUuidLeaf,
        }

        // Minimal non-human-readable Serde deserializer feeding raw byte slices to nested UUID fields.
        struct RawBytesDe(Vec<u8>);
        impl<'de> serde::Deserializer<'de> for RawBytesDe {
            type Error = serde::de::value::Error;
            fn is_human_readable(&self) -> bool {
                false
            }
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                v: V,
            ) -> Result<V::Value, Self::Error> {
                v.visit_bytes(&self.0)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }
        struct LeafMapDe(Option<Vec<u8>>);
        impl<'de> serde::de::MapAccess<'de> for LeafMapDe {
            type Error = serde::de::value::Error;
            fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, Self::Error> {
                if self.0.is_some() {
                    seed.deserialize(serde::de::IntoDeserializer::into_deserializer("id")).map(Some)
                } else {
                    Ok(None)
                }
            }
            fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: V,
            ) -> Result<V::Value, Self::Error> {
                seed.deserialize(RawBytesDe(self.0.take().unwrap_or_default()))
            }
        }
        impl<'de> serde::Deserializer<'de> for LeafMapDe {
            type Error = serde::de::value::Error;
            fn is_human_readable(&self) -> bool {
                false
            }
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                v: V,
            ) -> Result<V::Value, Self::Error> {
                v.visit_map(self)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }
        struct OuterMapDe(std::vec::IntoIter<(&'static str, Vec<u8>)>, Option<Vec<u8>>);
        impl<'de> serde::de::MapAccess<'de> for OuterMapDe {
            type Error = serde::de::value::Error;
            fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, Self::Error> {
                match self.0.next() {
                    Some((k, bytes)) => {
                        self.1 = Some(bytes);
                        seed.deserialize(serde::de::IntoDeserializer::into_deserializer(k))
                            .map(Some)
                    }
                    None => Ok(None),
                }
            }
            fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: V,
            ) -> Result<V::Value, Self::Error> {
                seed.deserialize(LeafMapDe(self.1.take()))
            }
        }
        impl<'de> serde::Deserializer<'de> for OuterMapDe {
            type Error = serde::de::value::Error;
            fn is_human_readable(&self) -> bool {
                false
            }
            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                v: V,
            ) -> Result<V::Value, Self::Error> {
                v.visit_map(self)
            }
            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }

        let valid_v4 = uuid::Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000")
            .unwrap()
            .as_bytes()
            .to_vec();
        for bad_len in [0_usize, 15_usize, 17_usize] {
            let left_err = <BinUuidOuter as serde::Deserialize>::deserialize(OuterMapDe(
                vec![("left", vec![0u8; bad_len]), ("right", valid_v4.clone())].into_iter(),
                None,
            ))
            .unwrap_err()
            .to_string();
            assert!(
                left_err.contains("field `left`: field `id`: ")
                    && left_err.contains(&format!("invalid length {bad_len}"))
                    && left_err.contains("16-byte"),
                "{left_err}"
            );

            let right_err = <BinUuidOuter as serde::Deserialize>::deserialize(OuterMapDe(
                vec![("left", valid_v4.clone()), ("right", vec![0u8; bad_len])].into_iter(),
                None,
            ))
            .unwrap_err()
            .to_string();
            assert!(
                right_err.contains("field `right`: field `id`: ")
                    && right_err.contains(&format!("invalid length {bad_len}"))
                    && right_err.contains("16-byte"),
                "{right_err}"
            );
        }
    }
}

/// Model `Deserialize` for tuple and `Result` fields mixing constrained values
/// with ordinary siblings across every supported width and arm.
#[cfg(feature = "serde")]
mod deserialize {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    #[verin::domain(1..=5)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct Port(u8);

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct Cell {
        socket: Port,
    }

    /// Plain string newtype implementing `Value` without `DeserializeLabeled`.
    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq, verin::Value)]
    #[serde(transparent)]
    pub struct Name(String);

    /// Layout `a` places `Port` on even indices and `b` on odd indices so both
    /// fields together exercise every position at widths 2..=8.
    #[allow(dead_code)]
    mod siblings {
        use super::{Name, Port};

        macro_rules! sibling_model {
            ($model:ident, $s:ty) => {
                #[verin::model(no_proptest, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                pub struct $model {
                    w2a: (Port, $s),
                    w2b: ($s, Port),
                    w3a: (Port, $s, Port),
                    w3b: ($s, Port, $s),
                    w4a: (Port, $s, Port, $s),
                    w4b: ($s, Port, $s, Port),
                    w5a: (Port, $s, Port, $s, Port),
                    w5b: ($s, Port, $s, Port, $s),
                    w6a: (Port, $s, Port, $s, Port, $s),
                    w6b: ($s, Port, $s, Port, $s, Port),
                    w7a: (Port, $s, Port, $s, Port, $s, Port),
                    w7b: ($s, Port, $s, Port, $s, Port, $s),
                    w8a: (Port, $s, Port, $s, Port, $s, Port, $s),
                    w8b: ($s, Port, $s, Port, $s, Port, $s, Port),
                    ok: Result<Port, $s>,
                    err: Result<$s, Port>,
                }
            };
        }

        sibling_model!(StringSiblings, String);
        sibling_model!(BoxedSiblings, Box<str>);
        sibling_model!(NameSiblings, Name);
    }

    use siblings::{BoxedSiblings, NameSiblings, StringSiblings};

    #[derive(Clone, Copy, Debug)]
    enum Target {
        Slot { width: usize, pos: usize },
        Arm { ok: bool },
    }

    fn document(port: u8, text: &str, port_arm: bool) -> Value {
        let mut doc = serde_json::Map::new();
        for width in 2..=8 {
            for (layout, even) in [("a", true), ("b", false)] {
                let slot = |pos: usize| {
                    if pos.is_multiple_of(2) == even { json!(port) } else { json!(text) }
                };
                doc.insert(format!("w{width}{layout}"), (0..width).map(slot).collect());
            }
        }
        let (ok, err) = if port_arm {
            (json!({ "Ok": port }), json!({ "Err": port }))
        } else {
            (json!({ "Err": text }), json!({ "Ok": text }))
        };
        doc.insert("ok".to_owned(), ok);
        doc.insert("err".to_owned(), err);
        Value::Object(doc)
    }

    fn corrupt(doc: &mut Value, target: Target, bad: u8) -> String {
        match target {
            Target::Slot { width, pos } => {
                let field = format!("w{width}{}", if pos % 2 == 0 { "a" } else { "b" });
                doc[&field][pos] = json!(bad);
                field
            }
            Target::Arm { ok } => {
                let (field, tag) = if ok { ("ok", "Ok") } else { ("err", "Err") };
                doc[field] = json!({ tag: bad });
                field.to_owned()
            }
        }
    }

    fn error_of<M: DeserializeOwned + std::fmt::Debug>(doc: Value) -> String {
        serde_json::from_value::<M>(doc).unwrap_err().to_string()
    }

    fn round_trips<M: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug>(
        doc: &Value,
    ) -> bool {
        let typed: M = serde_json::from_value(doc.clone()).unwrap();
        let wire = serde_json::to_value(&typed).unwrap();
        wire == *doc && serde_json::from_value::<M>(wire).unwrap() == typed
    }

    const ERRORS: [fn(Value) -> String; 3] =
        [error_of::<StringSiblings>, error_of::<BoxedSiblings>, error_of::<NameSiblings>];

    const ROUND_TRIPS: [fn(&Value) -> bool; 3] =
        [round_trips::<StringSiblings>, round_trips::<BoxedSiblings>, round_trips::<NameSiblings>];

    fn cause(bad: u8) -> String {
        if bad == 0 {
            "value 0 is below the allowed minimum".to_owned()
        } else {
            format!("value {bad} exceeds the allowed maximum")
        }
    }

    fn expected_path(field: &str, target: Target, bad: u8) -> String {
        match target {
            Target::Slot { pos, .. } => format!("field `{field}`: index {pos}: {}", cause(bad)),
            Target::Arm { .. } => format!("field `{field}`: {}", cause(bad)),
        }
    }

    #[test]
    fn every_tuple_slot_and_result_arm_keeps_path_for_every_sibling_kind() {
        let slots =
            (2..=8).flat_map(|width| (0..width).map(move |pos| Target::Slot { width, pos }));
        let targets: Vec<Target> =
            slots.chain([true, false].map(|ok| Target::Arm { ok })).collect();
        let cases = ERRORS.iter().enumerate().flat_map(|(kind, error)| {
            targets.iter().flat_map(move |&target| [0, 6].map(|bad| (kind, error, target, bad)))
        });

        let wrong: Vec<_> = cases
            .filter_map(|(kind, error, target, bad)| {
                let mut doc = document(3, "k", true);
                let field = corrupt(&mut doc, target, bad);
                let found = error(doc);
                (found != expected_path(&field, target, bad)).then_some((kind, target, bad, found))
            })
            .collect();

        assert!(wrong.is_empty(), "{} cases lost the path: {wrong:?}", wrong.len());
    }

    #[test]
    fn ordinary_sibling_keeps_path_of_nested_model() {
        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Picks {
            cells: (Name, u8, Cell),
            pick: Result<Name, Cell>,
        }
        let docs = [
            json!({ "cells": ["k", 1, { "socket": 0 }], "pick": { "Ok": "k" } }),
            json!({ "cells": ["k", 1, { "socket": 3 }], "pick": { "Err": { "socket": 0 } } }),
        ];

        let errors = docs.map(error_of::<Picks>);

        assert_eq!(
            errors,
            [
                "field `cells`: index 2: field `socket`: value 0 is below the allowed minimum",
                "field `pick`: field `socket`: value 0 is below the allowed minimum",
            ]
        );
    }

    #[test]
    fn valid_documents_round_trip_for_every_sibling_kind() {
        let docs = [document(1, "", true), document(5, "xyz", false)];

        let observed = ROUND_TRIPS.map(|check| docs.each_ref().map(check));

        assert_eq!(observed, [[true; 2]; 3]);
    }

    #[cfg(feature = "proptest")]
    #[test]
    fn every_tuple_slot_and_result_arm_keeps_field_path() {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        let slot = (2_usize..=8)
            .prop_flat_map(|width| (Just(width), 0..width))
            .prop_map(|(width, pos)| Target::Slot { width, pos });
        let target = prop_oneof![slot, any::<bool>().prop_map(|ok| Target::Arm { ok })];
        let bad = prop_oneof![Just(0_u8), 6_u8..=u8::MAX];
        let draws = (0_usize..ERRORS.len(), 1_u8..=5, "[a-z]{0,3}", any::<bool>(), target, bad);
        let config = Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };

        TestRunner::new(config)
            .run(&draws, |(kind, port, text, port_arm, target, bad)| {
                let mut doc = document(port, &text, port_arm);
                let field = corrupt(&mut doc, target, bad);

                let error = ERRORS[kind](doc);

                prop_assert_eq!(error, expected_path(&field, target, bad));
                Ok(())
            })
            .unwrap();
    }

    mod collection_paths {
        use std::collections::BTreeMap;

        use serde_json::{Value, json};
        use verin::{LenEntries, LenItems, Refined};

        use super::{Cell, cause, error_of, round_trips};

        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Code {
            #[verin(wire = "ok")]
            Ok,
            #[verin(wire = "no")]
            No,
        }

        #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Table<K = Code, V = Cell>(BTreeMap<K, V>);

        #[verin::domain(len(1..=2), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Batch<T = Cell>(Vec<T>);

        /// Text with ordinary Serde only.
        #[derive(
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
        struct Text(String);

        /// Custom item rule that consumes the field label in `deserialize_raw_field_label`.
        struct Even;
        impl verin::Predicate<u8> for Even {
            type Error = &'static str;
            fn check(raw: &u8) -> Result<(), Self::Error> {
                raw.is_multiple_of(2).then_some(()).ok_or("odd")
            }
        }
        impl<'de> verin::DeserializeRule<'de, u8> for Even {
            const CAP_POLICY: verin::serde_caps::CapPolicy = verin::serde_caps::CapPolicy::Uncapped;
            fn deserialize_raw<D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
                Self::deserialize_raw_field_label(d, verin::FieldLabel::None)
            }
            fn deserialize_raw_field_label<D: serde::Deserializer<'de>>(
                d: D,
                label: verin::FieldLabel<'_>,
            ) -> Result<u8, D::Error> {
                let raw = serde::Deserialize::deserialize(d)?;
                <Self as verin::Predicate<u8>>::check(&raw)
                    .map(|()| raw)
                    .map_err(|reason| label.format_err(reason))
            }
        }
        impl verin::SerializeRule<u8> for Even {}

        /// Custom collection rule with a non-sequence wire format (comma-separated string).
        struct Joined;
        impl verin::Predicate<Vec<u8>> for Joined {
            type Error = &'static str;
            fn check(raw: &Vec<u8>) -> Result<(), Self::Error> {
                (!raw.is_empty()).then_some(()).ok_or("empty")
            }
        }
        impl<'de> verin::DeserializeRule<'de, Vec<u8>> for Joined {
            const CAP_POLICY: verin::serde_caps::CapPolicy = verin::serde_caps::CapPolicy::Uncapped;
            fn deserialize_raw<D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
                let text: String = serde::Deserialize::deserialize(d)?;
                text.split(',').map(|n| n.parse().map_err(serde::de::Error::custom)).collect()
            }
        }
        impl verin::SerializeRule<Vec<u8>> for Joined {}

        type Rows = BTreeMap<Code, Cell>;
        type Checked = Refined<Rows, LenEntries<1, 2>>;

        macro_rules! pair {
            ($name:ident, $ty:ty) => {
                #[verin::model(no_proptest, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct $name {
                    left: $ty,
                    right: $ty,
                }
            };
        }

        pair!(Direct, Rows);
        pair!(DefaultMap, Table);
        pair!(ExplicitMap, Table<Code, Cell>);
        pair!(CheckedMap, Checked);
        pair!(PlainValues, BTreeMap<Code, Text>);
        pair!(TextValues, Table<Code, Text>);
        pair!(TextKeys, Refined<BTreeMap<Text, Cell>, LenEntries<1, 2>>);
        pair!(DefaultVec, Batch);
        pair!(ExplicitVec, Batch<Cell>);
        pair!(CheckedVec, Refined<Vec<Cell>, LenItems<1, 2>>);
        type List<T> = Refined<Vec<T>, LenItems<1, 2>>;
        pair!(Lists, List<List<Cell>>);
        pair!(Tables, Batch<Table>);
        pair!(MapLists, Table<Code, Batch>);
        pair!(MapTables, Table<Code, Checked>);
        pair!(CodeToText, Table<Code, BTreeMap<Text, Cell>>);
        pair!(CodeToCode, Table<Code, BTreeMap<Code, Text>>);
        pair!(TextToText, Table<Text, BTreeMap<Text, Cell>>);
        pair!(TextToCode, Table<Text, BTreeMap<Code, Text>>);
        pair!(ListOfText, Batch<BTreeMap<Text, Cell>>);
        pair!(ListOfCode, Batch<BTreeMap<Code, Text>>);
        pair!(PlainLists, BTreeMap<Code, List<Cell>>);
        pair!(PlainTextLists, BTreeMap<Text, List<Cell>>);
        pair!(PlainTables, BTreeMap<Code, Checked>);
        pair!(PlainOuter, Table<Text, Batch>);
        pair!(PlainInner, Batch<Table<Text, Cell>>);
        pair!(PlainLeaf, Batch<Table<Code, Text>>);
        pair!(Unique, Refined<Vec<Code>, verin::Distinct>);
        pair!(Nested, Table<Code, Rows>);
        pair!(OptionalMap, Option<Table>);
        pair!(OptionalVec, Option<Batch>);
        pair!(Batches, Vec<Batch>);
        pair!(PlainRule, Vec<Refined<u8, Even>>);
        pair!(JoinedList, Refined<Vec<u8>, Joined>);
        pair!(CheckedRule, Refined<Vec<Refined<u8, Even>>, LenItems<1, 2>>);

        #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Concrete(BTreeMap<Code, Cell>);

        pair!(Nominal, Concrete);

        #[verin::model(no_proptest, no_schemars)]
        #[derive(Debug, PartialEq, Eq)]
        struct Inline {
            #[verin(len_entries(1..=2))]
            left: Rows,
            #[verin(len_entries(1..=2))]
            right: Rows,
        }

        // Binary deserializer that supports both map-encoded and positional-seq models.
        #[derive(Clone, Copy)]
        struct Binary<'a> {
            value: &'a Value,
            compact: bool,
        }

        impl<'de> serde::de::IntoDeserializer<'de, serde_json::Error> for Binary<'de> {
            type Deserializer = Self;

            fn into_deserializer(self) -> Self {
                self
            }
        }

        impl<'de> serde::Deserializer<'de> for Binary<'de> {
            type Error = serde_json::Error;

            fn is_human_readable(&self) -> bool {
                false
            }

            fn deserialize_struct<V: serde::de::Visitor<'de>>(
                self,
                _: &'static str,
                fields: &'static [&'static str],
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                if self.compact && fields.iter().all(|key| self.value.get(key).is_some()) {
                    let values = fields.iter().map(|key| Self { value: &self.value[key], ..self });
                    visitor.visit_seq(serde::de::value::SeqDeserializer::new(values))
                } else {
                    self.deserialize_any(visitor)
                }
            }

            fn deserialize_option<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_some(self)
            }

            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                use serde::de::value::{MapDeserializer, SeqDeserializer};

                match self.value {
                    Value::Object(map) => visitor.visit_map(MapDeserializer::new(
                        map.iter().map(|(k, value)| (k.as_str(), Self { value, ..self })),
                    )),
                    Value::Array(seq) => visitor.visit_seq(SeqDeserializer::new(
                        seq.iter().map(|value| Self { value, ..self }),
                    )),
                    value => value.deserialize_any(visitor),
                }
            }

            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct
                map enum identifier ignored_any
            }
        }

        fn check<M>(good: &Value, bad: &Value, reason: &str)
        where
            M: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug,
        {
            let layouts = |left: &Value, right: &Value| {
                [(json!({"left": left, "right": right}), false), (json!([left, right]), true)]
            };
            let [(valid, _), _] = layouts(good, good);
            assert!(round_trips::<M>(&valid));
            let expected: M = serde_json::from_value(valid).unwrap();
            for (value, compact) in &layouts(good, good) {
                assert_eq!(M::deserialize(Binary { value, compact: *compact }).unwrap(), expected);
            }
            for (side, left, right) in [("left", bad, good), ("right", good, bad)] {
                let message = format!("field `{side}`: {reason}");
                let docs = layouts(left, right);
                for (value, compact) in &docs {
                    let err = M::deserialize(Binary { value, compact: *compact }).unwrap_err();
                    assert_eq!(err.to_string(), message);
                }
                let [(doc, _), _] = docs;
                assert_eq!(error_of::<M>(doc), message);
            }
        }

        fn items(good: u8, bad: u8, key: &str) {
            let reason = format!("field `socket`: {}", cause(bad));
            let keyed = format!("key `{key}`: {reason}");
            let ok_only = format!("key `ok`: {reason}");
            let ok_keyed = format!("key `ok`: {keyed}");
            let indexed = format!("index 0: {reason}");
            let indexed_keyed = format!("index 0: {keyed}");
            let double_indexed = format!("index 0: {indexed}");
            let ok_indexed = format!("key `ok`: {indexed}");
            let row = json!({"socket": good});
            let invalid = json!({"socket": bad});
            let map = json!({key: row});
            let wrong = json!({key: invalid});
            check::<Direct>(&map, &wrong, &keyed);
            check::<Inline>(&map, &wrong, &keyed);
            check::<Nominal>(&map, &wrong, &keyed);
            check::<Nested>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_only);
            check::<DefaultMap>(&map, &wrong, &keyed);
            check::<ExplicitMap>(&map, &wrong, &keyed);
            check::<CheckedMap>(&map, &wrong, &keyed);
            check::<OptionalMap>(&map, &wrong, &keyed);
            check::<TextKeys>(&map, &wrong, &keyed);
            check::<Tables>(&json!([map]), &json!([wrong]), &indexed_keyed);
            check::<PlainInner>(&json!([map]), &json!([wrong]), &indexed_keyed);
            check::<MapTables>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_keyed);
            check::<CodeToText>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_only);
            check::<PlainTables>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_keyed);
            check::<TextToText>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_only);
            check::<ListOfText>(&json!([map]), &json!([wrong]), &indexed);
            let seq = json!([row]);
            let wrong = json!([invalid]);
            check::<DefaultVec>(&seq, &wrong, &indexed);
            check::<ExplicitVec>(&seq, &wrong, &indexed);
            check::<CheckedVec>(&seq, &wrong, &indexed);
            check::<OptionalVec>(&seq, &wrong, &indexed);
            check::<Batches>(&json!([seq]), &json!([wrong]), &double_indexed);
            check::<Lists>(&json!([seq]), &json!([wrong]), &double_indexed);
            check::<MapLists>(&json!({"ok": seq}), &json!({"ok": wrong}), &ok_indexed);
            check::<PlainOuter>(&json!({"ok": seq}), &json!({"ok": wrong}), &ok_indexed);
            check::<PlainLists>(&json!({"ok": seq}), &json!({"ok": wrong}), &ok_indexed);
            check::<PlainTextLists>(&json!({"ok": seq}), &json!({"ok": wrong}), &ok_indexed);
        }

        fn keys(key: &str) {
            let reason = format!("unrecognized closed-set wire value {key:?}");
            let ok_reason = format!("key `ok`: {reason}");
            let indexed = format!("index 0: {reason}");
            let map = json!({"ok": {"socket": 1}});
            let wrong = json!({key: {"socket": 0}});
            check::<Direct>(&map, &wrong, &reason);
            check::<Inline>(&map, &wrong, &reason);
            check::<Nominal>(&map, &wrong, &reason);
            check::<Nested>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_reason);
            check::<DefaultMap>(&map, &wrong, &reason);
            check::<ExplicitMap>(&map, &wrong, &reason);
            check::<CheckedMap>(&map, &wrong, &reason);
            check::<OptionalMap>(&map, &wrong, &reason);
            check::<Tables>(&json!([map]), &json!([wrong]), &indexed);
            check::<MapTables>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_reason);
            check::<MapLists>(&json!({"ok": [{"socket": 1}]}), &json!({key: []}), &reason);
            check::<PlainLists>(&json!({"ok": [{"socket": 1}]}), &json!({key: []}), &reason);
            check::<PlainTables>(&json!({"ok": map}), &json!({"ok": wrong}), &ok_reason);
            let text = json!({"no": "x"});
            let wrong = json!({key: "x"});
            check::<PlainValues>(&text, &wrong, &reason);
            check::<TextValues>(&text, &wrong, &reason);
            check::<PlainLeaf>(&json!([text]), &json!([wrong]), &indexed);
            check::<CodeToCode>(&json!({"ok": text}), &json!({"ok": wrong}), &ok_reason);
            check::<TextToCode>(&json!({"ok": text}), &json!({"ok": wrong}), &ok_reason);
            check::<ListOfCode>(&json!([text]), &json!([wrong]), &indexed);
            check::<Unique>(&json!(["ok"]), &json!([key]), &indexed);
        }

        mod tests {
            mod deserialize {
                use super::super::*;

                #[test]
                fn invalid_key_precedes_invalid_value() {
                    keys("xx");
                    keys("éa");
                }

                #[test]
                fn nested_item_keeps_both_fields() {
                    items(1, 0, "ok");
                    for (key, preview) in [
                        ("x".repeat(65), format!("{}...", "x".repeat(61))),
                        ("é".repeat(33), format!("{}...", "é".repeat(30))),
                    ] {
                        let bad = json!({key: 1});
                        let row = json!({"socket": 1});
                        let reason = format!("unknown field `{preview}`, expected `socket`");
                        check::<CheckedVec>(
                            &json!([row]),
                            &json!([bad]),
                            &format!("index 0: {reason}"),
                        );
                        check::<CheckedMap>(
                            &json!({"ok": row}),
                            &json!({"ok": bad}),
                            &format!("key `ok`: {reason}"),
                        );
                    }
                }

                #[cfg(all(feature = "serde", feature = "uuid"))]
                #[test]
                fn uuid_bytes_keep_the_parent_and_child() {
                    use serde::Deserialize;
                    use serde::de::value::{
                        BytesDeserializer, Error, MapDeserializer, SeqDeserializer,
                    };

                    #[verin::domain(uuid_v4, no_proptest, no_schemars)]
                    #[derive(Debug, PartialEq, Eq)]
                    struct Id(uuid::Uuid);

                    #[verin::model(no_proptest, no_schemars)]
                    #[derive(Debug, PartialEq, Eq)]
                    struct Account {
                        id: Id,
                    }

                    pair!(Accounts, Batch<Account>);
                    let good = uuid::Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0001);
                    let batches = |bytes| {
                        let id = BytesDeserializer::<Error>::new(bytes);
                        let account = MapDeserializer::new([("id", id)].into_iter());
                        SeqDeserializer::new([account].into_iter())
                    };
                    let bytes = [0; 32];
                    for len in (0..=32).filter(|&n| n != 16) {
                        for side in ["left", "right"] {
                            let mut fields = [good.as_bytes().as_slice(); 2];
                            fields[usize::from(side == "right")] = &bytes[..len];
                            let wire = MapDeserializer::new(
                                ["left", "right"].into_iter().zip(fields.map(batches)),
                            );
                            let error = Accounts::deserialize(wire).unwrap_err();
                            assert_eq!(
                                error.to_string(),
                                format!(
                                    "field `{side}`: index 0: field `id`: invalid length {len}, expected a 16-byte RFC 9562 UUID"
                                )
                            );
                        }
                    }
                }

                #[test]
                fn short_checked_collection_names_its_field() {
                    let row = json!({"socket": 1});
                    let reason = "collection length 0 is out of allowed range";
                    check::<CheckedMap>(&json!({"ok": row}), &json!({}), reason);
                    check::<CheckedVec>(&json!([row]), &json!([]), reason);
                }

                #[test]
                fn custom_collection_rule_keeps_its_wire_format() {
                    let read = |doc: Value| serde_json::from_value::<JoinedList>(doc);
                    let pair = read(json!({"left": "1,2", "right": "3"})).unwrap();
                    assert_eq!(pair.left().as_inner(), &[1, 2]);
                    assert_eq!(pair.right().as_inner(), &[3]);
                    assert!(read(json!({"left": [1, 2], "right": "3"})).is_err());
                }

                #[test]
                fn custom_item_rule_receives_field_label() {
                    check::<PlainRule>(&json!([2]), &json!([3]), "index 0: odd");
                    check::<CheckedRule>(&json!([2]), &json!([3]), "index 0: odd");
                }

                #[test]
                fn duplicate_and_overflow_precede_trailing_items() {
                    for (entries, reason) in [
                        (r#""ok":{"socket":1},"ok":0"#, "duplicate map key"),
                        (
                            r#""ok":{"socket":1},"no":{"socket":1},"xx":0"#,
                            "map entry count exceeds ingress cap",
                        ),
                    ] {
                        let wire = format!(r#"{{"left":{{{entries}}}}}"#);
                        let error = serde_json::from_str::<DefaultMap>(&wire).unwrap_err();
                        assert!(
                            error
                                .to_string()
                                .starts_with(&format!("field `left`: {reason} at line"))
                        );
                    }
                    let row = json!({"socket": 1});
                    check::<CheckedVec>(
                        &json!([row]),
                        &json!([row, row, 0]),
                        "collection length 3 is out of allowed range",
                    );
                }
            }
        }

        mod proptests {
            mod deserialize {
                use proptest::test_runner::{Config, TestRunner};

                #[test]
                fn only_the_corrupted_side_is_named() {
                    let mut runner = TestRunner::new(Config {
                        cases: 64,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    runner
                        .run(
                            &(1u8..=5, 6u8..=255, "[A-Z]{1,4}", proptest::bool::ANY),
                            |(good, bad, key, first)| {
                                super::super::items(good, bad, if first { "ok" } else { "no" });
                                super::super::keys(&key);
                                Ok(())
                            },
                        )
                        .unwrap();
                }
            }
        }
    }
}

/// Model fields can own text as `String`, `Box<str>`, or `Cow<'static, str>`.
mod owned_strings {
    use std::borrow::Cow;

    macro_rules! model {
        ($name:ident, $text:ty) => {
            #[verin::model]
            #[derive(Debug, PartialEq, Eq)]
            struct $name {
                #[verin(chars(1..=2))]
                text: $text,
                #[verin(bytes(1..=4))]
                tag: $text,
            }
        };
    }
    model!(Plain, String);
    model!(Boxed, Box<str>);
    model!(Shared, Cow<'static, str>);

    #[cfg(feature = "serde")]
    fn read<M: serde::de::DeserializeOwned + serde::Serialize>(
        text: &str,
        tag: &str,
    ) -> Result<String, String> {
        let wire = serde_json::json!({"text": text, "tag": tag}).to_string();
        serde_json::from_str::<M>(&wire)
            .map(|model| serde_json::to_string(&model).unwrap())
            .map_err(|error| error.to_string())
    }

    #[cfg(feature = "serde")]
    fn agree(text: &str, tag: &str) {
        let expected = read::<Plain>(text, tag);
        let valid = (1..=2).contains(&text.chars().count()) && (1..=4).contains(&tag.len());
        assert_eq!(expected.is_ok(), valid);
        assert_eq!(read::<Boxed>(text, tag), expected);
        assert_eq!(read::<Shared>(text, tag), expected);
    }

    mod tests {
        #[test]
        fn checked_like_string() {
            let texts = [("", false), ("é", true), ("🦀🦀", true), ("abc", false)];
            let tags = [("", false), ("abcd", true), ("🦀", true), ("ééé", false)];
            for (text, short) in texts {
                for (tag, small) in tags {
                    let valid = short && small;
                    assert_eq!(super::Plain::try_new(text.into(), tag.into()).is_ok(), valid);
                    assert_eq!(super::Boxed::try_new(text.into(), tag.into()).is_ok(), valid);
                    assert_eq!(super::Shared::try_new(text.into(), tag.into()).is_ok(), valid);
                }
            }
        }

        #[cfg(feature = "serde")]
        #[test]
        fn read_like_string() {
            for text in ["", "é", "éé", "ééé", "🦀🦀🦀🦀🦀"] {
                super::agree(text, "ok");
                super::agree("é", text);
            }
        }

        #[cfg(feature = "schemars")]
        #[test]
        fn schema_matches_string() {
            let [plain, boxed, shared] = [
                schemars::schema_for!(super::Plain),
                schemars::schema_for!(super::Boxed),
                schemars::schema_for!(super::Shared),
            ]
            .map(|schema| schema.get("properties").cloned().unwrap());
            assert_eq!(plain["text"]["maxLength"], 2);
            assert_eq!(boxed, plain);
            assert_eq!(shared, plain);
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn sampled_like_string() {
            use proptest::strategy::{Strategy as _, ValueTree as _};
            fn sample<M: proptest::arbitrary::Arbitrary>(
                show: fn(&M) -> [String; 2],
            ) -> Vec<[String; 2]> {
                let mut runner = proptest::test_runner::TestRunner::deterministic();
                (0..16)
                    .map(|_| {
                        show(
                            &proptest::arbitrary::any::<M>()
                                .new_tree(&mut runner)
                                .unwrap()
                                .current(),
                        )
                    })
                    .collect()
            }
            let plain = sample::<super::Plain>(|m| [m.text().clone(), m.tag().clone()]);
            assert_eq!(
                sample::<super::Boxed>(|m| [m.text().to_string(), m.tag().to_string()]),
                plain
            );
            assert_eq!(
                sample::<super::Shared>(|m| [m.text().to_string(), m.tag().to_string()]),
                plain
            );
        }

        /// Unqualified `StrRule` calls remain unambiguous.
        #[test]
        fn str_rule_trait_calls_stay_unambiguous() {
            use verin::PredicateSchema as _;
            type Rule = verin::StrRule<verin::NonEmpty>;
            #[cfg(feature = "serde")]
            {
                use verin::DeserializeRule as _;
                assert_eq!(Rule::CAP_POLICY, <Rule as verin::DeserializeRule<String>>::CAP_POLICY);
            }
            assert_eq!(Rule::schema(), <Rule as verin::PredicateSchema<String>>::schema());
        }
    }

    #[cfg(feature = "serde")]
    mod proptests {
        use proptest::test_runner::{Config, TestRunner};

        #[test]
        fn read_like_string() {
            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("[aé🦀]{0,4}", "[aé🦀]{0,4}"), |(text, tag)| {
                    super::agree(&text, &tag);
                    Ok(())
                })
                .unwrap();
        }
    }
}

mod map_length_limits {
    use std::collections::BTreeMap;

    #[test]
    fn aliased_map_can_swap_key_and_value_parameters() {
        type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;

        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug)]
        struct Swapped(BTreeMap<bool, u8>);

        let map = BTreeMap::from([(0, true), (1, false), (2, true)]);
        assert_eq!(map.len(), 3);
        assert!(matches!(Swapped::try_new(map), Err(SwappedError::Len { actual: 3 })));
    }

    #[test]
    fn map_length_errors_remain_when_key_cardinality_fits_range() {
        #[verin::domain(len_entries(0..=2))]
        #[derive(Debug)]
        struct Flags(BTreeMap<bool, bool>);
        #[verin::model]
        #[derive(Debug)]
        struct Record {
            #[verin(len_entries(0..=2))]
            flags: BTreeMap<bool, bool>,
            #[verin(len_entries(0..=1))]
            single: BTreeMap<bool, bool>,
        }
        #[verin::domain(len_entries(0..=1), no_serde)]
        #[derive(Debug)]
        struct Slot(BTreeMap<(), u8>);
        #[verin::domain(len_entries(0..=0), no_serde)]
        #[derive(Debug)]
        struct Empty(BTreeMap<(), u8>);

        let _ = FlagsError::Len { actual: 3 };
        let _ = RecordError::Flags(verin::LenError { actual: 3 });
        let _ = SlotError::Len { actual: 2 };
        for first in [None, Some(false), Some(true)] {
            for second in [None, Some(false), Some(true)] {
                let map = BTreeMap::from_iter(
                    first.map(|v| (false, v)).into_iter().chain(second.map(|v| (true, v))),
                );
                assert!(Flags::try_new(map.clone()).is_ok());
                let result = Record::try_new(map.clone(), map);
                if first.is_some() && second.is_some() {
                    assert!(matches!(
                        result,
                        Err(RecordError::Single(verin::LenError { actual: 2 }))
                    ));
                } else {
                    let record = result.unwrap();
                    assert_eq!(record.flags(), record.single());
                    assert_eq!(record.flags().get(&false).copied(), first);
                    assert_eq!(record.flags().get(&true).copied(), second);
                }
            }
        }
        assert!(Slot::try_new(BTreeMap::new()).is_ok());
        assert!(Empty::try_new(BTreeMap::new()).is_ok());
        for value in u8::MIN..=u8::MAX {
            let map = BTreeMap::from([((), value)]);
            assert!(Slot::try_new(map.clone()).is_ok());
            assert!(matches!(Empty::try_new(map), Err(EmptyError::Len { actual: 1 })));
        }
    }
}

mod collection_keys {
    use proptest::test_runner::{Config, TestRunner};
    use verin::{DomainType, Predicate};

    type Row = (u8, u8);
    type Items<T> = Vec<T>;

    struct Checker;
    macro_rules! hidden {
        () => {
            Checker
        };
    }
    trait Bound<M> {}
    impl Bound<Checker> for Row {}

    trait Key<Owner> {
        fn key(&self) -> &u8;
    }

    impl<Owner> Key<Owner> for Row {
        fn key(&self) -> &u8 {
            if std::any::type_name::<Owner>() == std::any::type_name::<Bounded<Row>>() {
                &self.0
            } else {
                &self.1
            }
        }
    }

    #[verin::domain(len(1..=2), distinct_by(T::key, wire_key_preserving), no_proptest)]
    struct Bounded<T>(Vec<T>)
    where
        T: Key<Self>;

    #[verin::domain(distinct_by(<T as Key<Self>>::key, wire_key_preserving), no_proptest)]
    struct Aliased<T: Key<Self> + Bound<hidden!()>>(Items<T>);

    trait Source {
        type Item;
    }

    struct Rows;
    impl Source for Rows {
        type Item = Row;
    }

    #[verin::domain(distinct_by(Self::key), no_proptest)]
    struct Projected<T: Source<Item = Row>>(Vec<T::Item>);

    impl<T: Source<Item = Row>> Projected<T> {
        fn key(row: &Row) -> &u8 {
            &row.1
        }
    }

    trait Project {
        fn key<T>(row: &(u8, u8, T)) -> &u8;
    }

    #[verin::domain(distinct_by(<Self as Project>::key, wire_key_preserving), no_proptest)]
    struct Defaulted<T: verin::Value = u8>(Vec<(u8, u8, T)>);

    impl<F: verin::Value> Project for Defaulted<F> {
        fn key<T>(row: &(u8, u8, T)) -> &u8 {
            if size_of::<F>() == 1 { &row.0 } else { &row.1 }
        }
    }

    #[verin::domain(len(0..=1), distinct_by(<Self as Project>::key), no_proptest)]
    struct Single<T: verin::Value>(Vec<(u8, u8, T)>);

    #[verin::domain(len(0..=1), distinct_by(<Named<T> as Project>::key), no_proptest)]
    struct Named<T: verin::Value>(Vec<(u8, u8, T)>);

    impl<F: verin::Value> Project for Single<F> {
        fn key<T>(row: &(u8, u8, T)) -> &u8 {
            &row.0
        }
    }

    impl<F: verin::Value> Project for Named<F> {
        fn key<T>(row: &(u8, u8, T)) -> &u8 {
            &row.0
        }
    }

    fn check_pair(a: Row, b: Row) {
        macro_rules! check {
            ($domain:ty, $error:ident, $left:expr, $right:expr, $duplicate:expr) => {{
                type D = $domain;
                let raw = vec![$left, $right];
                let expected = $duplicate.then_some($error::Duplicate { index: 1 });
                assert_eq!(D::try_new(raw.clone()).err(), expected);
                assert_eq!(<D as DomainType>::try_new(raw.clone()).err(), expected);
                assert_eq!(D::try_from(raw.clone()).err(), expected);
                assert_eq!(<D as DomainType>::Predicate::check(&raw).is_err(), $duplicate);
                #[cfg(feature = "serde")]
                {
                    let json = serde_json::to_string(&raw).unwrap();
                    assert_eq!(serde_json::from_str::<D>(&json).is_err(), $duplicate);
                }
                let mut rows = D::try_new(vec![$left]).unwrap();
                assert_eq!(rows.try_push($right).err(), expected);
                assert_eq!(rows.into_inner(), if $duplicate { vec![$left] } else { raw });
            }};
        }
        assert_eq!(<Row as Key<Bounded<Row>>>::key(&a), &a.0);
        check!(Bounded<Row>, BoundedError, a, b, a.0 == b.0);
        check!(Aliased<Row>, AliasedError, a, b, a.1 == b.1);
        check!(Defaulted<u16>, DefaultedError, (a.0, a.1, 0u16), (b.0, b.1, 0u16), a.1 == b.1);
        let mut rows = Projected::<Rows>::try_new(vec![a]).unwrap();
        assert_eq!(rows.try_push(b).is_err(), a.1 == b.1);
        assert_eq!(rows.into_inner(), if a.1 == b.1 { vec![a] } else { vec![a, b] });
    }

    mod tests {
        #[cfg(feature = "proptest")]
        mod arbitrary {
            use proptest::prelude::*;
            use proptest::strategy::ValueTree;
            use proptest::test_runner::{Config, RngSeed, TestRunner};

            trait Key<Owner> {
                fn key(&self) -> &u8;
            }

            #[verin::domain(len(2..=2), distinct_by(T::key), no_serde, no_schemars)]
            #[derive(Debug)]
            struct Batch<T: verin::Value + Key<Self>>(Vec<T>);

            #[verin::domain(len(2..=2), distinct_by(T::key), no_serde, no_schemars)]
            #[derive(Debug)]
            struct Named<T: verin::Value + Key<Named<T>>>(Vec<T>);

            impl<Owner> Key<Owner> for [u8; 1] {
                fn key(&self) -> &u8 {
                    let owner = std::any::type_name::<Owner>();
                    if owner == std::any::type_name::<Batch<Self>>()
                        || owner == std::any::type_name::<Named<Self>>()
                    {
                        &self[0]
                    } else {
                        &0
                    }
                }
            }

            #[test]
            fn draws_distinct_bytes_for_declared_owner() {
                type Byte = [u8; 1];
                let runner = || {
                    TestRunner::new(Config {
                        cases: 1,
                        // Replay the same draws for both owners.
                        rng_seed: RngSeed::Fixed(818_491),
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    })
                };
                let batch = any::<Batch<Byte>>().new_tree(&mut runner()).unwrap().current();
                let named = any::<Named<Byte>>().new_tree(&mut runner()).unwrap().current();
                let rows = batch.into_inner();
                assert_eq!(rows.len(), 2);
                assert_ne!(rows[0], rows[1]);
                assert_eq!(rows, named.into_inner());
            }
        }

        mod try_push {
            use super::super::{Named, Single};

            #[test]
            fn singleton_keeps_owner_arguments() {
                let mut single = Single::<u16>::try_new(vec![]).unwrap();
                let mut named = Named::<u16>::try_new(vec![]).unwrap();
                for (row, expected) in [((1, 2, 3), true), ((4, 5, 6), false)] {
                    assert_eq!(single.try_push(row).is_ok(), expected);
                    assert_eq!(named.try_push(row).is_ok(), expected);
                }
                assert_eq!(single.as_inner(), &[(1, 2, 3)]);
                assert_eq!(single.as_inner(), named.as_inner());
            }

            #[test]
            fn compares_both_columns_and_preserves_rejected_state() {
                let rows = [(0, 0), (0, 1), (1, 0), (1, 1)];
                for a in rows {
                    for b in rows {
                        super::super::check_pair(a, b);
                    }
                }
            }
        }
    }

    mod proptests {
        mod try_push {
            use super::super::{Config, TestRunner, check_pair};

            #[test]
            fn checks_declared_owner() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0u8..4, 0u8..4, 0u8..4, 0u8..4), |(a, b, c, d)| {
                        check_pair((a, b), (c, d));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

mod collection_carriers {
    use std::collections::BTreeMap as Map;
    use std::marker::PhantomData;

    type Vec<T> = std::vec::Vec<Option<T>>;
    type BTreeMap<K, V> = Map<V, K>;

    #[verin::domain(len(1..=3), distinct)]
    #[derive(Debug)]
    struct Optional<T>(Vec<T>);

    #[verin::domain(len(1..=3))]
    #[derive(Debug)]
    struct Bounded<T>(Vec<T>);

    #[verin::domain(len_entries(1..=2))]
    #[derive(Debug)]
    struct Swapped<K, V>(BTreeMap<K, V>);

    mod projected {
        pub(super) trait Kind {
            type Item;
        }

        pub(super) struct Number;
        impl Kind for Number {
            type Item = u8;
        }

        type BTreeMap<K, V> = super::Map<K, <V as Kind>::Item>;

        #[verin::domain(len_entries(1..=2))]
        pub(super) struct Table<K, V: Kind>(BTreeMap<K, V>);
    }

    #[derive(verin::Value)]
    struct Tagged<T, Owner>(T, PhantomData<fn() -> Owner>);

    #[verin::domain(len(1..=2), no_proptest)]
    struct Batch<T: verin::Value>(std::vec::Vec<Tagged<T, Self>>);

    #[verin::domain(len_entries(1..=2), no_proptest)]
    struct Table<T: verin::Value>(Map<u8, Tagged<T, Self>>);

    fn check_carriers(a: u8, b: u8) {
        let mut raw = vec![None, Some(a)];
        let mut rows = Optional::<u8>::try_new(raw.clone()).unwrap();
        let mut bounded = Bounded::<u8>::try_new(raw.clone()).unwrap();
        bounded.try_push(Some(b)).unwrap();
        assert_eq!(bounded.into_inner(), vec![None, Some(a), Some(b)]);
        let duplicate = raw.contains(&Some(b));
        assert_eq!(rows.try_push(Some(b)).is_err(), duplicate);
        if !duplicate {
            raw.push(Some(b));
        }
        let slice: &[Option<u8>] = rows.as_ref();
        assert_eq!(slice, raw);
        assert_eq!(rows.first(), &None);
        assert_eq!(rows.last(), raw.last().unwrap());
        let entries = Map::from([(u16::from(a), b)]);
        let table = projected::Table::<u16, projected::Number>::try_new(entries.clone()).unwrap();
        assert_eq!(table.as_inner(), &entries);
        assert_eq!(Swapped::<u8, u16>::try_new(entries.clone()).unwrap().into_inner(), entries);
        let tag = Tagged::<u8, Batch<u8>>(a, PhantomData);
        let mut tags = Batch::try_new(vec![tag]).unwrap();
        tags.try_push(Tagged(b, PhantomData)).unwrap();
        assert_eq!(tags.last().0, b);
        let entry = Tagged::<u8, Table<u8>>(b, PhantomData);
        assert_eq!(Table::try_new(Map::from([(a, entry)])).unwrap().as_inner()[&a].0, b);
    }

    mod tests {
        mod try_push {
            #[test]
            fn uses_stored_payload() {
                super::super::check_carriers(1, 1);
                super::super::check_carriers(1, 2);
            }
        }
    }

    mod proptests {
        mod try_push {
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn agrees_with_plain_collections() {
                let mut runner = TestRunner::new(Config {
                    cases: 64,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&(0u8..4, 0u8..4), |(a, b)| {
                        super::super::check_carriers(a, b);
                        Ok(())
                    })
                    .unwrap();
            }
        }

        #[cfg(feature = "proptest")]
        mod arbitrary {
            use super::super::Swapped;
            use proptest::prelude::*;
            use proptest::test_runner::{Config, TestRunner};

            #[test]
            fn generates_entries_in_storage_order() {
                let mut runner = TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&any::<Swapped<u8, u16>>(), |table| {
                        let raw: std::collections::BTreeMap<u16, u8> = table.into_inner();
                        prop_assert!((1..=2).contains(&raw.len()));
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

mod collection_lengths {
    use std::collections::BTreeMap;

    struct Limits<T>(std::marker::PhantomData<T>);

    macro_rules! owner {
        (Self) => {
            Rows<u16>
        };
    }

    #[verin::domain(len(Limits::<Rows<u16>>::N..=Limits::<owner!(Self)>::N), no_proptest)]
    struct Rows<T: verin::Value = u8>(Vec<T>);

    impl<T: verin::Value> Limits<Rows<T>> {
        const N: usize = size_of::<T>();
    }

    #[verin::domain(len_entries(Limits::<Table<u16>>::N..=Limits::<Table<u16>>::N))]
    #[derive(Debug)]
    struct Table<T: verin::Value = u8>(BTreeMap<u8, T>);

    impl<T: verin::Value> Limits<Table<T>> {
        const N: usize = size_of::<T>();
    }

    struct Limit<const N: usize>;
    impl<const N: usize> Limit<N> {
        const N: usize = N;
    }

    #[verin::domain(len(0..=Limit::<{
        struct Local;
        impl Local {
            const WIDTH: usize = 2;
            const N: usize = Self::WIDTH;
        }
        Local::N
    }>::N))]
    #[derive(Debug)]
    struct Nested<T: verin::Value>(Vec<T>);

    #[verin::domain(len(0..=Limit::<{
        let _ = stringify!(type Batch = Other;);
        Self::N
    }>::N))]
    #[derive(Debug)]
    struct Batch(Vec<u16>);

    impl Batch {
        const N: usize = 2;
    }

    mod tests {
        mod try_new {
            use super::super::{Batch, Nested, Rows, Table};

            #[test]
            fn concrete_lengths_use_selected_owner() {
                for n in 0u8..=3 {
                    let raw = vec![1u16; usize::from(n)];
                    let map = (0..n).map(|i| (i, 1u16)).collect();
                    let expected = raw.len() == size_of::<u16>();
                    assert_eq!(Table::<u16>::try_new(map).is_ok(), expected);
                    assert_eq!(Rows::try_new(raw.clone()).is_ok(), expected);
                    assert_eq!(Batch::try_new(raw.clone()).is_ok(), n <= 2);
                    assert_eq!(Nested::try_new(raw).is_ok(), n <= 2);
                }
            }
        }
    }
}

#[cfg(feature = "proptest")]
mod model_fields {
    use proptest::arbitrary::any;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::{Config, TestRunner};

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Fields {
        #[verin(chars(1..=1))]
        letter: String,
        #[verin(non_empty)]
        name: String,
        #[verin(bytes(4..=4))]
        code: String,
        #[verin(chars(0..=66))]
        text: String,
        #[verin(bytes(0..=66))]
        bytes: String,
    }

    fn runner(cases: u32) -> TestRunner {
        TestRunner::new(Config {
            cases,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    #[derive(Default)]
    struct Seen {
        widths: [bool; 4],
        counts: [bool; 4],
        lengths: [bool; 3],
        lowercase_ascii_at_17: usize,
    }

    impl Seen {
        fn observe(&mut self, value: &Fields) {
            assert_eq!(value.letter().chars().count(), 1);
            assert_eq!(value.code().len(), 4);
            assert!((1..=65).contains(&value.name().chars().count()));
            assert!(value.text().chars().count() <= 66);
            assert!(value.bytes().len() <= 66);
            self.lowercase_ascii_at_17 += usize::from(
                value.name().len() == 17 && value.name().bytes().all(|b| b.is_ascii_lowercase()),
            );
            self.widths[value.letter().len() - 1] = true;
            self.counts[value.code().chars().count() - 1] = true;
            self.lengths[0] |= value.name().len() == 18 && value.name().is_ascii();
            self.lengths[1] |= value.text().len() == 65;
            self.lengths[2] |= value.bytes().len() == 65;
        }

        fn verify(&self) {
            // Half the draws use the lowercase ASCII sampler over 1..=17.
            assert!(self.lowercase_ascii_at_17 >= 128);
            assert_eq!(self.widths, [true; 4]);
            assert_eq!(self.counts, [true; 4]);
            assert_eq!(self.lengths, [true; 3]);
        }
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Long {
        #[verin(chars(1048577..=1048577))]
        text: String,
    }

    fn check_long(value: &Long) {
        assert_eq!(value.text().len(), 1_048_577);
        assert!(value.text().bytes().all(|b| b.is_ascii_lowercase()));
    }

    fn check_shrink(rng: &mut TestRunner) {
        let letter = verin::__private::text_field_strategy::<String>(1, Some(1), 0, None);
        for _ in 0..128 {
            let mut tree = letter.new_tree(rng).unwrap();
            let mut steps = 0;
            while tree.simplify() {
                steps += 1;
            }
            assert_eq!(tree.current(), "a");
            assert!(steps <= 5, "{steps}");
        }
        let strategy = verin::__private::text_field_strategy::<String>(0, Some(16), 0, None);
        for _ in 0..128 {
            let mut tree = strategy.new_tree(rng).unwrap();
            while !tree.current().is_empty() {
                assert!(tree.simplify());
            }
            assert!(!tree.simplify());
        }
    }

    mod tests {
        mod arbitrary_with {
            use super::super::*;

            #[test]
            fn keeps_ascii_only_lengths() {
                check_long(&any::<Long>().new_tree(&mut runner(1)).unwrap().current());
            }

            #[test]
            fn cannot_leave_the_empty_failure() {
                check_shrink(&mut runner(128));
            }

            #[test]
            fn reaches_accepted_fields() {
                let model = any::<Fields>();
                let mut rng = runner(4096);
                let mut seen = Seen::default();
                for _ in 0..4096 {
                    seen.observe(&model.new_tree(&mut rng).unwrap().current());
                }
                seen.verify();
            }
        }
    }

    mod proptests {
        mod arbitrary_with {
            use super::super::*;
            use std::cell::RefCell;

            #[test]
            fn samples_ascii_only_lengths() {
                runner(1)
                    .run(&any::<Long>(), |value| {
                        check_long(&value);
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            fn keeps_the_selected_shrink_tree() {
                runner(4)
                    .run(&any::<u64>(), |seed| {
                        let mut config = runner(128).config().clone();
                        config.rng_seed = proptest::test_runner::RngSeed::Fixed(seed);
                        check_shrink(&mut TestRunner::new(config));
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            fn samples_the_constructor_domain() {
                let seen = RefCell::new(Seen::default());
                runner(4096)
                    .run(&any::<Fields>(), |value| {
                        seen.borrow_mut().observe(&value);
                        Ok(())
                    })
                    .unwrap();
                seen.into_inner().verify();
            }
        }
    }
}

#[cfg(feature = "proptest")]
mod recursive_models {
    use proptest::arbitrary::{Arbitrary, any};
    use proptest::strategy::{Just, NewTree, Strategy, ValueTree};
    use proptest::test_runner::{Config, TestRunner};
    use std::cell::Cell;

    thread_local! {
        static BUILDS: Cell<usize> = const { Cell::new(0) };
        static DRAWS: Cell<usize> = const { Cell::new(0) };
    }

    #[derive(Debug, Clone, Copy, PartialEq, verin::Value)]
    struct Marker(usize);

    impl Arbitrary for Marker {
        type Parameters = ();
        type Strategy = Self;
        fn arbitrary_with((): ()) -> Self {
            BUILDS.set(BUILDS.get() + 1);
            assert!(BUILDS.get() <= 5);
            Self(0)
        }
    }

    impl Strategy for Marker {
        type Tree = Just<Self>;
        type Value = Self;
        fn new_tree(&self, _: &mut TestRunner) -> NewTree<Self> {
            DRAWS.set(DRAWS.get() + 1);
            assert!(DRAWS.get() <= 1 + 4 + 4 * 8);
            Ok(Just(Self(DRAWS.get())))
        }
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug, PartialEq)]
    struct Node {
        marker: Marker,
        #[verin(len(0..=4))]
        children: Vec<Self>,
    }

    impl Node {
        fn depth(&self) -> usize {
            let _ = self.marker();
            assert!(self.children().len() <= 4);
            self.children().iter().map(Self::depth).max().unwrap_or(0) + 1
        }
    }

    fn runner(cases: u32) -> TestRunner {
        TestRunner::new(Config {
            cases,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Slot {
        #[verin(wire = "one")]
        One,
    }

    type Slots<T> = verin::TotalMap<Slot, Option<T>>;

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Chain {
        marker: Marker,
        children: Slots<Box<Self>>,
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Left {
        marker: Marker,
        children: Slots<Option<Box<Right>>>,
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Right {
        children: Slots<Box<Left>>,
    }

    fn chains(rng: &mut TestRunner) {
        BUILDS.set(0);
        let chain = any::<Chain>();
        assert_eq!(BUILDS.get(), 0);
        let mut depths = [false; 5];
        for _ in 0..512 {
            DRAWS.set(0);
            let value = chain.new_tree(rng).unwrap().current();
            let mut node = &value;
            let mut edges = 0;
            while let Some(next) = &node.children()[Slot::One] {
                edges += 1;
                node = next;
            }
            assert_eq!(node.marker().0, edges + 1);
            depths[edges] = true;
        }
        assert_eq!(depths, [true; 5]);
        assert_eq!(BUILDS.get(), 5);

        BUILDS.set(0);
        let pair = any::<Left>();
        let mut shapes = [false; 3];
        for _ in 0..512 {
            DRAWS.set(0);
            let value = pair.new_tree(rng).unwrap().current();
            match &value.children()[Slot::One] {
                None => shapes[0] = true,
                Some(None) => shapes[1] = true,
                Some(Some(right)) => {
                    shapes[2] = true;
                    if let Some(left) = &right.children()[Slot::One] {
                        assert_eq!(left.marker().0, 2);
                    }
                }
            }
            assert!(DRAWS.get() <= 5);
        }
        assert_eq!(shapes, [true; 3]);
    }

    #[derive(Debug, Clone, Copy, verin::Value)]
    struct Reenter;

    impl Arbitrary for Reenter {
        type Parameters = ();
        type Strategy = Self;

        fn arbitrary_with((): ()) -> Self {
            Self
        }
    }

    impl Strategy for Reenter {
        type Tree = Just<Self>;
        type Value = Self;

        fn new_tree(&self, rng: &mut TestRunner) -> NewTree<Self> {
            DRAWS.set(DRAWS.get() + 1);
            if DRAWS.get() < 6 {
                let mut config = runner(64).config().clone();
                config.rng_seed =
                    proptest::test_runner::RngSeed::Fixed(any::<u64>().new_tree(rng)?.current());
                reenter(&mut TestRunner::new(config));
            }
            Ok(Just(Self))
        }
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Nested {
        #[verin(len(0..=1))]
        items: Vec<Reenter>,
    }

    fn reenter(rng: &mut TestRunner) {
        let strategy = any::<Nested>();
        assert!((0..64).any(|_| !strategy.new_tree(rng).unwrap().current().items().is_empty()));
    }

    fn sample(rng: &mut TestRunner) {
        BUILDS.set(0);
        let model = any::<Node>();
        assert_eq!(BUILDS.get(), 0);
        let mut roots = [false; 5];
        let mut deepest = 0;
        for _ in 0..64 {
            DRAWS.set(0);
            let mut tree = model.new_tree(rng).unwrap();
            let value = tree.current();
            roots[value.children().len()] = true;
            deepest = deepest.max(value.depth());
            let draws = DRAWS.get();
            assert!(draws <= 1 + 4 + 4 * 8);
            if !value.children().is_empty() {
                let builds = BUILDS.get();
                assert!(tree.simplify());
                assert!(tree.current().children().len() < value.children().len());
                for _ in 0..3 {
                    if tree.current() == value {
                        break;
                    }
                    assert!(tree.complicate());
                }
                assert_eq!(tree.current(), value);
                assert_eq!((BUILDS.get(), DRAWS.get()), (builds, draws));
                DRAWS.set(0);
                let mut tree = model.new_tree(rng).unwrap();
                let draws = DRAWS.get();
                for _ in 0..3 {
                    tree.simplify();
                }
                assert_eq!(tree.current().children().as_slice(), []);
                assert_eq!(DRAWS.get(), draws);
            }
        }
        assert!(roots[0] && roots[4]);
        assert_eq!(deepest, 5);
        assert_eq!(BUILDS.get(), 5);
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Three {
        marker: Marker,
        #[verin(len(3..=3))]
        children: Vec<Option<Box<Self>>>,
    }

    impl Three {
        fn size(&self, depth: usize) -> usize {
            assert!(depth <= 5);
            assert_eq!(self.children().len(), 3);
            1 + self.children().iter().flatten().map(|child| child.size(depth + 1)).sum::<usize>()
        }
    }

    fn triples(rng: &mut TestRunner) {
        BUILDS.set(0);
        let strategy = any::<Three>();
        assert_eq!(BUILDS.get(), 0);
        let mut largest = 0;
        for _ in 0..64 {
            DRAWS.set(0);
            let root = strategy.new_tree(rng).unwrap().current();
            assert_eq!(root.marker().0, 1);
            assert_eq!(root.size(1), DRAWS.get());
            assert!(DRAWS.get() <= 1 + 3 + 3 * 8);
            largest = largest.max(DRAWS.get());
        }
        assert!(largest > 5);
        assert_eq!(BUILDS.get(), 5);
    }

    thread_local! {
        static LEFT: Cell<usize> = const { Cell::new(5) };
    }

    #[derive(Debug, Clone, Copy, verin::Value)]
    struct Countdown(usize);

    impl Arbitrary for Countdown {
        type Parameters = ();
        type Strategy = Self;
        fn arbitrary_with((): ()) -> Self {
            Self(0)
        }
    }

    impl Strategy for Countdown {
        type Tree = Just<Self>;
        type Value = Self;
        fn new_tree(&self, rng: &mut TestRunner) -> NewTree<Self> {
            let left = LEFT.get();
            if left == 0 {
                return Ok(Just(Self(0)));
            }
            LEFT.set(left - 1);
            let children =
                verin::__private::bounded_vec_strategy::<Self>(0, 1).new_tree(rng)?.current();
            LEFT.set(left);
            Ok(Just(Self(children.first().map_or(0, |child| child.0 + 1))))
        }
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Row {
        #[verin(len(0..=32))]
        items: Vec<Countdown>,
    }

    fn countdowns(rng: &mut TestRunner) {
        let row = any::<Row>();
        let mut depths = [false; 6];
        let mut late = false;
        for _ in 0..128 {
            let value = row.new_tree(rng).unwrap().current();
            for (index, item) in value.items().iter().enumerate() {
                depths[item.0] = true;
                late |= index >= 8 && item.0 > 0;
            }
        }
        assert!(late);
        assert_eq!(depths, [true; 6]);
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Forest {
        marker: Marker,
        #[verin(len(3..=3))]
        children: Vec<Slots<Box<Self>>>,
    }

    impl Forest {
        fn size(&self, depth: usize) -> usize {
            assert!(depth <= 5);
            assert_eq!(self.children().len(), 3);
            1 + self
                .children()
                .iter()
                .filter_map(|map| map[Slot::One].as_ref())
                .map(|child| child.size(depth + 1))
                .sum::<usize>()
        }
    }

    fn forests(rng: &mut TestRunner) {
        BUILDS.set(0);
        let strategy = any::<Forest>();
        let mut largest = 0;
        for _ in 0..64 {
            DRAWS.set(0);
            let root = strategy.new_tree(rng).unwrap().current();
            assert_eq!(root.marker().0, 1);
            assert_eq!(root.size(1), DRAWS.get());
            largest = largest.max(DRAWS.get());
        }
        assert!((6..=28).contains(&largest));
        assert_eq!(BUILDS.get(), 5);
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Timed {
        clock: Countdown,
        #[verin(len(0..=1))]
        children: Vec<Self>,
    }

    fn clocks(rng: &mut TestRunner) {
        let strategy = any::<Timed>();
        let mut longest = 0;
        for _ in 0..2048 {
            let root = strategy.new_tree(rng).unwrap().current();
            let mut node = &root;
            for depth in 1..=5 {
                if depth == 5 {
                    assert!(node.children().is_empty());
                    longest = longest.max(node.clock().0);
                }
                let Some(next) = node.children().first() else { break };
                node = next;
            }
        }
        assert!(longest > 0);
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug, PartialEq)]
    struct Endless {
        guard: Guard,
        #[verin(len(1..=1))]
        children: Vec<Self>,
    }

    #[derive(Debug, Clone, Copy, verin::Value, PartialEq)]
    struct Guard;

    impl Arbitrary for Guard {
        type Parameters = ();
        type Strategy = Just<Self>;
        fn arbitrary_with((): ()) -> Self::Strategy {
            BUILDS.set(BUILDS.get() + 1);
            assert!(BUILDS.get() <= 34);
            Just(Self)
        }
    }

    fn endless(rng: &mut TestRunner) {
        BUILDS.set(0);
        let error = any::<Endless>().new_tree(rng).err().unwrap();
        assert!(error.to_string().contains("recursive_models::Endless`"));
        assert!(error.to_string().contains("custom strategy"));
        assert_eq!(BUILDS.get(), 33);
    }

    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Chain9 {
        #[verin(len(1..=1))]
        links: Vec<Link>,
    }

    /// Draws the model again until the ninth link.
    #[derive(Debug, Clone, Copy, verin::Value)]
    struct Link;

    impl Arbitrary for Link {
        type Parameters = ();
        type Strategy = Self;
        fn arbitrary_with((): ()) -> Self {
            Self
        }
    }

    impl Strategy for Link {
        type Tree = Just<Self>;
        type Value = Self;

        fn new_tree(&self, rng: &mut TestRunner) -> NewTree<Self> {
            DRAWS.set(DRAWS.get() + 1);
            if DRAWS.get() < 9 {
                let inner = any::<Chain9>().new_tree(rng)?.current();
                assert_eq!(inner.links().len(), 1);
            }
            Ok(Just(Self))
        }
    }

    fn finite_chain(rng: &mut TestRunner) {
        DRAWS.set(0);
        assert_eq!(any::<Chain9>().new_tree(rng).unwrap().current().links().len(), 1);
        assert_eq!(DRAWS.get(), 9);
    }

    /// A limited model draws a vector on another runner, which has no limit.
    #[verin::model(no_serde, no_schemars)]
    #[derive(Debug)]
    struct Outer {
        probe: Probe,
        #[verin(len(0..=1))]
        children: Vec<Self>,
    }

    #[derive(Debug, Clone, Copy, verin::Value)]
    struct Probe(bool);

    impl Arbitrary for Probe {
        type Parameters = ();
        type Strategy = Self;
        fn arbitrary_with((): ()) -> Self {
            Self(false)
        }
    }

    impl Strategy for Probe {
        type Tree = Just<Self>;
        type Value = Self;

        fn new_tree(&self, _: &mut TestRunner) -> NewTree<Self> {
            let strategy = any::<Leaves>();
            let mut other = runner(64);
            let full = (0..64)
                .any(|_| !strategy.new_tree(&mut other).unwrap().current().as_inner().is_empty());
            Ok(Just(Self(full)))
        }
    }

    #[verin::domain(len(0..=1), no_serde, no_schemars)]
    #[derive(Debug)]
    struct Leaves(Vec<u8>);

    fn separate_limits(rng: &mut TestRunner) {
        let strategy = any::<Outer>();
        let mut deepest = 0;
        for _ in 0..512 {
            let root = strategy.new_tree(rng).unwrap().current();
            let (mut node, mut depth) = (&root, 1);
            loop {
                assert!(node.probe().0);
                let Some(next) = node.children().first() else { break };
                (node, depth) = (next, depth + 1);
            }
            deepest = deepest.max(depth);
        }
        assert_eq!(deepest, 5);
    }

    mod caller {
        use super::*;

        trait Extension {
            fn with_model_leaf(self, _: u8);
            fn bounded_vec_strategy(self, _: u8);
        }

        impl<T> Extension for T {
            fn with_model_leaf(self, _: u8) {}
            fn bounded_vec_strategy(self, _: u8) {}
        }

        #[verin::model(no_serde, no_schemars)]
        #[derive(Debug)]
        struct Plain {
            value: u8,
            #[verin(len(1..=1))]
            bytes: Vec<u8>,
        }

        pub(super) fn check(rng: &mut TestRunner) {
            let plain = any::<Plain>().new_tree(rng).unwrap().current();
            ().with_model_leaf(*plain.value());
            ().bounded_vec_strategy(0);
            assert_eq!(plain.bytes().len(), 1);
        }
    }

    mod tests {
        mod arbitrary_with {
            use super::super::*;
            #[test]
            fn nested_maps() {
                forests(&mut runner(64));
            }
            #[test]
            fn handwritten_field() {
                clocks(&mut runner(2048));
            }
            #[test]
            fn required_cycle() {
                endless(&mut runner(1));
            }
            #[test]
            fn finite_handwritten_cycle() {
                finite_chain(&mut runner(1));
            }
            #[test]
            fn nested_runner() {
                separate_limits(&mut runner(512));
            }
            #[test]
            fn blanket_methods() {
                caller::check(&mut runner(1));
            }
            #[test]
            fn releases_frames_on_unwind() {
                use std::panic::{AssertUnwindSafe, catch_unwind};

                let mut rng = runner(64);
                BUILDS.set(0);
                let strategy = any::<Node>();
                for _ in 0..4 {
                    DRAWS.set(37);
                    assert!(
                        catch_unwind(AssertUnwindSafe(|| strategy.new_tree(&mut rng))).is_err()
                    );
                }
                assert!((0..64).any(|_| {
                    DRAWS.set(0);
                    !strategy.new_tree(&mut rng).unwrap().current().children().is_empty()
                }));
            }

            #[test]
            fn fills_required_vectors_at_limit() {
                triples(&mut runner(64));
            }

            #[test]
            fn preserves_finite_draws() {
                countdowns(&mut runner(128));
            }

            #[test]
            fn reaches_five_handwritten_steps() {
                let mut rng = runner(1024);
                let mut steps = [false; 6];
                for _ in 0..1024 {
                    steps[Countdown(0).new_tree(&mut rng).unwrap().current().0] = true;
                }
                assert_eq!(steps, [true; 6]);
            }

            #[test]
            fn completes_optional_total_maps() {
                chains(&mut runner(512));
            }

            #[test]
            fn keeps_nested_runners_independent() {
                DRAWS.set(0);
                reenter(&mut runner(64));
                assert_eq!(DRAWS.get(), 6);
            }

            #[test]
            fn shares_children_and_shrinks_to_leaf() {
                sample(&mut runner(64));
            }

            #[test]
            fn fills_required_btree_map_leaves_at_limit() {
                use std::collections::BTreeMap;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct NestedMapLeaf {
                    #[verin(len(0..=1))]
                    next: Vec<Self>,
                    #[verin(len(1..=1))]
                    groups: Vec<BTreeMap<u8, u8>>,
                }

                let mut rng = TestRunner::deterministic();
                let strategy = any::<NestedMapLeaf>();
                let mut reached_limit = false;
                for _ in 0..256 {
                    let root = strategy.new_tree(&mut rng).unwrap().current();
                    let mut cur = &root;
                    let mut depth = 1;
                    while let Some(child) = cur.next().first() {
                        cur = child;
                        depth += 1;
                    }
                    assert!(depth <= 5);
                    if depth == 5 {
                        reached_limit = true;
                        assert_eq!(cur.groups().as_slice(), [BTreeMap::<u8, u8>::new()]);
                        break;
                    }
                }
                assert!(reached_limit);
            }

            #[test]
            fn fills_required_btree_set_leaves_at_limit() {
                use std::collections::BTreeSet;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct NestedSetLeaf {
                    #[verin(len(0..=1))]
                    next: Vec<Self>,
                    #[verin(len(1..=1))]
                    sets: Vec<BTreeSet<u8>>,
                }

                let mut rng = TestRunner::deterministic();
                let strategy = any::<NestedSetLeaf>();
                let mut reached_limit = false;
                for _ in 0..256 {
                    let root = strategy.new_tree(&mut rng).unwrap().current();
                    let mut cur = &root;
                    let mut depth = 1;
                    while let Some(child) = cur.next().first() {
                        cur = child;
                        depth += 1;
                    }
                    assert!(depth <= 5);
                    if depth == 5 {
                        reached_limit = true;
                        assert_eq!(cur.sets().as_slice(), [BTreeSet::<u8>::new()]);
                        break;
                    }
                }
                assert!(reached_limit);
            }

            #[test]
            fn fills_required_vec_leaves_at_limit() {
                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct NestedVecLeaf {
                    #[verin(len(0..=1))]
                    next: Vec<Self>,
                    #[verin(len(1..=1))]
                    buckets: Vec<Vec<u8>>,
                }

                let mut rng = TestRunner::deterministic();
                let strategy = any::<NestedVecLeaf>();
                let mut reached_limit = false;
                for _ in 0..256 {
                    let root = strategy.new_tree(&mut rng).unwrap().current();
                    let mut cur = &root;
                    let mut depth = 1;
                    while let Some(child) = cur.next().first() {
                        cur = child;
                        depth += 1;
                    }
                    assert!(depth <= 5);
                    if depth == 5 {
                        reached_limit = true;
                        assert_eq!(cur.buckets().as_slice(), [Vec::<u8>::new()]);
                        break;
                    }
                }
                assert!(reached_limit);
            }
        }

        mod unconstrained_recursive {
            use std::borrow::Cow;
            use std::collections::{BTreeMap, BTreeSet};

            use proptest::arbitrary::{Arbitrary, any};
            use proptest::strategy::{Strategy, ValueTree};
            use proptest::test_runner::TestRunner;

            use super::super::Slot;

            #[cfg(feature = "serde")]
            fn assert_json_roundtrip<T>(value: &T)
            where
                T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
            {
                let json = serde_json::to_string(value).unwrap();
                let decoded: T = serde_json::from_str(&json).unwrap();
                assert_eq!(&decoded, value);
            }

            #[cfg(not(feature = "serde"))]
            fn assert_json_roundtrip<T: PartialEq + std::fmt::Debug>(value: &T) {
                let _ = value;
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct OptBoxNode {
                next: Option<Box<Self>>,
            }

            impl OptBoxNode {
                fn depth(&self) -> usize {
                    1 + self.next().as_deref().map_or(0, Self::depth)
                }
            }

            type AliasNext = Option<Box<AliasOptBoxNode>>;

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct AliasOptBoxNode {
                next: AliasNext,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct VecNode {
                kids: Vec<Self>,
            }

            impl VecNode {
                fn depth(&self) -> usize {
                    1 + self.kids().iter().map(Self::depth).max().unwrap_or(0)
                }
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MapBoxNode {
                kids: BTreeMap<u8, Box<Self>>,
            }

            impl MapBoxNode {
                fn depth(&self) -> usize {
                    1 + self.kids().values().map(|c| c.depth()).max().unwrap_or(0)
                }
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct OptVecNode {
                kids: Option<Vec<Self>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct VecOptBoxNode {
                kids: Vec<Option<Box<Self>>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
            struct SetNode {
                kids: BTreeSet<Self>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MutualA {
                b: Option<Box<MutualB>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MutualB {
                a: Option<Box<MutualA>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct BoxStrModel {
                text: Box<str>,
                next: Option<Box<Self>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct TupleNode {
                pair: (u8, Option<Box<Self>>),
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct ArrayOptNode {
                slots: [Option<Box<Self>>; 2],
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct ArrayVecNode {
                slots: [Vec<Self>; 1],
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq, Clone)]
            struct CowSliceNode {
                kids: Cow<'static, [Self]>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct TotalMapNode {
                slots: verin::TotalMap<Slot, Option<Box<Self>>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct ResOkBranch {
                branch: Result<Box<Self>, u8>,
                tag: u8,
            }

            impl ResOkBranch {
                fn depth(&self) -> usize {
                    match self.branch() {
                        Ok(child) => 1 + child.depth(),
                        Err(_) => 1,
                    }
                }
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct ResErrBranch {
                branch: Result<u8, Box<Self>>,
                tag: u8,
            }

            impl ResErrBranch {
                fn depth(&self) -> usize {
                    match self.branch() {
                        Ok(_) => 1,
                        Err(child) => 1 + child.depth(),
                    }
                }
            }

            type AliasedCowChild = Result<Cow<'static, u8>, Box<CowResNode>>;

            #[verin::model(no_schemars)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            struct CowResNode {
                branch: AliasedCowChild,
                tag: u8,
            }

            impl CowResNode {
                fn depth(&self) -> usize {
                    match self.branch() {
                        Ok(_) => 1,
                        Err(child) => 1 + child.depth(),
                    }
                }
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct TwoResFields {
                left: Result<u8, Box<Self>>,
                right: Result<u8, Box<Self>>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct ResVecNode {
                branch: Result<Vec<Self>, u8>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct BoxResultVecNode {
                tag: u8,
                branch: Box<Result<Vec<Self>, u8>>,
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct RequiredBoxCycle {
                tag: u8,
                inner: Box<Self>,
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct BothResultCycle {
                branch: Result<Box<Self>, Box<Self>>,
            }

            #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
            struct Hand(u8);

            impl Arbitrary for Hand {
                type Parameters = ();
                type Strategy = proptest::strategy::Map<proptest::num::u8::Any, fn(u8) -> Self>;

                fn arbitrary_with((): ()) -> Self::Strategy {
                    any::<u8>().prop_map(Self)
                }
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MixedHandVecTupleNode {
                pair: (Hand, Vec<Self>),
            }

            impl MixedHandVecTupleNode {
                fn depth(&self) -> usize {
                    1 + self.pair().1.iter().map(Self::depth).max().unwrap_or(0)
                }
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MixedHandTupleNode {
                pair: (Hand, Option<Box<Self>>),
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct MixedHandMapTupleNode {
                kids: BTreeMap<u8, (Hand, Vec<Self>)>,
            }

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq, Clone)]
            struct CowHandTupleNode {
                pair: Cow<'static, (Hand, Option<Box<Self>>)>,
            }

            impl CowHandTupleNode {
                fn depth(&self) -> usize {
                    1 + self.pair().1.as_deref().map_or(0, Self::depth)
                }
            }

            type AliasedMixedPair = (Hand, Vec<AliasedPairNode>);

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct AliasedPairNode {
                pair: AliasedMixedPair,
            }

            type AliasedMixedResult = Result<Box<AliasedResultNode>, Hand>;

            #[verin::model(no_serde, no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct AliasedResultNode {
                branch: AliasedMixedResult,
            }

            fn assert_result_shrinks_exhaustively<T, S, FArm, FDepth>(
                strategy: &S,
                arm: FArm,
                depth: FDepth,
                max_draws: usize,
                max_steps: usize,
            ) where
                S: proptest::strategy::Strategy<Value = T>,
                FArm: Fn(&T) -> bool,
                FDepth: Fn(&T) -> usize,
            {
                let mut rng = TestRunner::deterministic();
                let mut exhausted_ok = false;
                let mut exhausted_err = false;
                for _ in 0..max_draws {
                    let mut tree = strategy.new_tree(&mut rng).unwrap();
                    let start = tree.current();
                    let start_arm = arm(&start);
                    let start_depth = depth(&start);
                    let mut steps = 0_usize;
                    while tree.simplify() {
                        steps += 1;
                        assert!(steps <= max_steps);
                        let cur = tree.current();
                        assert_eq!(arm(&cur), start_arm);
                        assert!(depth(&cur) <= start_depth);
                    }
                    let final_val = tree.current();
                    assert_eq!(arm(&final_val), start_arm);
                    assert!(depth(&final_val) <= start_depth);
                    if start_arm {
                        exhausted_ok = true;
                    } else {
                        exhausted_err = true;
                    }
                }
                assert!(exhausted_ok);
                assert!(exhausted_err);
            }

            #[verin::model(no_schemars)]
            #[verin::check(TooShort, "need at least 17 items", |m: &Self| m.items().len() >= 17)]
            #[derive(Debug, PartialEq, Eq)]
            struct AtLeastSeventeen {
                items: Vec<u8>,
            }

            #[verin::model(no_schemars)]
            #[derive(Debug, PartialEq, Eq)]
            struct PlainVecModel {
                items: Vec<u8>,
            }

            #[test]
            fn unconstrained_recursive_shapes_build_draw_bounded_trees_and_round_trip() {
                let mut rng = TestRunner::deterministic();
                let opt_s = any::<OptBoxNode>();
                let alias_s = any::<AliasOptBoxNode>();
                let vec_s = any::<VecNode>();
                let map_s = any::<MapBoxNode>();
                let opt_vec_s = any::<OptVecNode>();
                let vec_opt_s = any::<VecOptBoxNode>();
                let set_s = any::<SetNode>();
                let mut_s = any::<MutualA>();
                let bstr_s = any::<BoxStrModel>();

                let mut saw_opt_child = false;
                let mut saw_vec_child = false;
                let mut saw_map_child = false;
                for _ in 0..32 {
                    let v = opt_s.new_tree(&mut rng).unwrap().current();
                    assert!(v.depth() <= 5);
                    saw_opt_child |= v.next().is_some();
                    assert_json_roundtrip(&v);

                    let a = alias_s.new_tree(&mut rng).unwrap().current();
                    assert_json_roundtrip(&a);

                    let vn = vec_s.new_tree(&mut rng).unwrap().current();
                    assert!(vn.depth() <= 5);
                    saw_vec_child |= !vn.kids().is_empty();
                    assert_json_roundtrip(&vn);

                    let mn = map_s.new_tree(&mut rng).unwrap().current();
                    assert!(mn.depth() <= 5);
                    saw_map_child |= !mn.kids().is_empty();
                    assert_json_roundtrip(&mn);

                    assert_json_roundtrip(&opt_vec_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&vec_opt_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&set_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&mut_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&bstr_s.new_tree(&mut rng).unwrap().current());
                }
                assert!(saw_opt_child);
                assert!(saw_vec_child);
                assert!(saw_map_child);
            }

            #[test]
            fn composite_mixed_sibling_and_aliased_recursive_carriers_build_and_draw() {
                let mut rng = TestRunner::deterministic();
                let tup_s = any::<TupleNode>();
                let arr_opt_s = any::<ArrayOptNode>();
                let arr_vec_s = any::<ArrayVecNode>();
                let cow_s = any::<CowSliceNode>();
                let total_s = any::<TotalMapNode>();
                let two_res_s = any::<TwoResFields>();
                let res_vec_s = any::<ResVecNode>();
                let box_res_s = any::<BoxResultVecNode>();
                let hand_vec_s = any::<MixedHandVecTupleNode>();
                let hand_opt_s = any::<MixedHandTupleNode>();
                let mix_map_s = any::<MixedHandMapTupleNode>();
                let cow_hand_s = any::<CowHandTupleNode>();
                let aliased_pair_s = any::<AliasedPairNode>();
                let aliased_res_s = any::<AliasedResultNode>();

                let mut saw_cow_hand_child = false;
                for _ in 0..24 {
                    assert_json_roundtrip(&tup_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&arr_opt_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&arr_vec_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&cow_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&total_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&two_res_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&res_vec_s.new_tree(&mut rng).unwrap().current());
                    assert_json_roundtrip(&box_res_s.new_tree(&mut rng).unwrap().current());

                    let hv = hand_vec_s.new_tree(&mut rng).unwrap().current();
                    assert!(hv.depth() <= 5);
                    drop(hand_opt_s.new_tree(&mut rng).unwrap().current());
                    drop(mix_map_s.new_tree(&mut rng).unwrap().current());
                    let ch = cow_hand_s.new_tree(&mut rng).unwrap().current();
                    assert!(ch.depth() <= 5);
                    saw_cow_hand_child |= ch.pair().1.is_some();
                }
                assert!(saw_cow_hand_child);
                // Opaque aliases combining a handwritten sibling with a recursive collection or
                // mixing `Result` with a recursive branch still build `any::<Self>()` lazily
                // without overflowing the stack, while falling back to ordinary `Arbitrary`
                // (most collection draws hit the recursion limit and mixed `Result` aliases do
                // not get bounded-depth draws or arm-preserving shrinking; write the container
                // or `Result` directly to get those guarantees).
                drop(aliased_pair_s);
                drop(aliased_res_s);

                // Uninhabited cycles return a recursion-limit error instead of overflowing stack.
                assert!(any::<RequiredBoxCycle>().new_tree(&mut rng).is_err());
                assert!(any::<BothResultCycle>().new_tree(&mut rng).is_err());
            }

            #[test]
            fn result_ok_recursive_orientation_shrinks_and_complicates_within_arm() {
                let mut rng = TestRunner::deterministic();
                let s = any::<ResOkBranch>();
                let mut proved_ok = false;
                let mut proved_err = false;
                for _ in 0..128 {
                    let mut tree = s.new_tree(&mut rng).unwrap();
                    let orig = tree.current();
                    assert!(orig.depth() <= 5);
                    match orig.branch() {
                        Ok(child) if !proved_ok && *child.tag() > 0 => {
                            let start_depth = orig.depth();
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_ok());
                            assert!(simplified.depth() <= start_depth);
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_ok());
                            assert!(back.depth() <= start_depth);
                            assert_ne!(back.branch(), simplified.branch());
                            proved_ok = true;
                        }
                        Err(leaf) if !proved_err && *leaf > 0 => {
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_err());
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_err());
                            assert_ne!(back.branch(), simplified.branch());
                            proved_err = true;
                        }
                        _ => {}
                    }
                    if proved_ok && proved_err {
                        break;
                    }
                }
                assert!(proved_ok);
                assert!(proved_err);
                assert_result_shrinks_exhaustively(
                    &s,
                    |node| node.branch().is_ok(),
                    ResOkBranch::depth,
                    32,
                    256,
                );
            }

            #[test]
            fn result_err_recursive_orientation_shrinks_and_complicates_within_arm() {
                let mut rng = TestRunner::deterministic();
                let s = any::<ResErrBranch>();
                let mut proved_ok = false;
                let mut proved_err = false;
                for _ in 0..128 {
                    let mut tree = s.new_tree(&mut rng).unwrap();
                    let orig = tree.current();
                    assert!(orig.depth() <= 5);
                    match orig.branch() {
                        Ok(leaf) if !proved_ok && *leaf > 0 => {
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_ok());
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_ok());
                            assert_ne!(back.branch(), simplified.branch());
                            proved_ok = true;
                        }
                        Err(child) if !proved_err && *child.tag() > 0 => {
                            let start_depth = orig.depth();
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_err());
                            assert!(simplified.depth() <= start_depth);
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_err());
                            assert!(back.depth() <= start_depth);
                            assert_ne!(back.branch(), simplified.branch());
                            proved_err = true;
                        }
                        _ => {}
                    }
                    if proved_ok && proved_err {
                        break;
                    }
                }
                assert!(proved_ok);
                assert!(proved_err);
                assert_result_shrinks_exhaustively(
                    &s,
                    |node| node.branch().is_ok(),
                    ResErrBranch::depth,
                    32,
                    256,
                );
            }

            #[test]
            fn aliased_cow_result_shrinks_and_complicates_within_arm() {
                // Aliased `Result<Cow<'static, u8>, Box<Self>>` uses generalized `Cow`
                // `RecursiveField` and preserves arms during shrinking.
                let mut rng = TestRunner::deterministic();
                let cow_s = any::<CowResNode>();
                let mut cow_ok = false;
                let mut cow_err = false;
                for _ in 0..128 {
                    let mut tree = cow_s.new_tree(&mut rng).unwrap();
                    let orig = tree.current();
                    assert!(orig.depth() <= 5);
                    match orig.branch() {
                        Ok(leaf) if !cow_ok && **leaf > 0 => {
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_ok());
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_ok());
                            assert_ne!(back.branch(), simplified.branch());
                            cow_ok = true;
                        }
                        Err(child) if !cow_err && *child.tag() > 0 => {
                            let start_depth = orig.depth();
                            assert!(tree.simplify());
                            let simplified = tree.current();
                            assert!(simplified.branch().is_err());
                            assert!(simplified.depth() <= start_depth);
                            assert_ne!(simplified.branch(), orig.branch());
                            assert!(tree.complicate());
                            let back = tree.current();
                            assert!(back.branch().is_err());
                            assert!(back.depth() <= start_depth);
                            assert_ne!(back.branch(), simplified.branch());
                            cow_err = true;
                        }
                        _ => {}
                    }
                    if cow_ok && cow_err {
                        break;
                    }
                }
                assert!(cow_ok);
                assert!(cow_err);
                assert_result_shrinks_exhaustively(
                    &cow_s,
                    |node| node.branch().is_ok(),
                    CowResNode::depth,
                    32,
                    256,
                );
            }

            #[test]
            fn unconstrained_vec_honors_default_size_range_including_len_17_checks() {
                let mut rng = TestRunner::deterministic();
                let max_default = proptest::collection::SizeRange::default().end_incl();
                let plain = any::<PlainVecModel>();
                for _ in 0..32 {
                    assert!(
                        plain.new_tree(&mut rng).unwrap().current().items().len() <= max_default
                    );
                }
                if max_default >= 17 {
                    let checked = any::<AtLeastSeventeen>();
                    let value = checked.new_tree(&mut rng).unwrap().current();
                    assert!(value.items().len() >= 17);
                    assert!(value.items().len() <= max_default);
                    assert_json_roundtrip(&value);
                }
            }

            mod shadowed_proptest_containers {
                use proptest::arbitrary::{Arbitrary, any};
                use proptest::strategy::Strategy;
                use proptest::test_runner::TestRunner;

                type Vec<T> = std::vec::Vec<Option<T>>;
                type BTreeMap<K, V> = std::collections::BTreeMap<V, K>;
                type Result<E, T> = std::result::Result<T, E>;

                #[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
                struct Box<T>(T);

                impl<T: Arbitrary + 'static> Arbitrary for Box<T> {
                    type Parameters = ();
                    type Strategy = proptest::strategy::BoxedStrategy<Self>;

                    fn arbitrary_with((): ()) -> Self::Strategy {
                        any::<T>().prop_map(Self).boxed()
                    }
                }

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct ShadowedArbModel {
                    vec_opt: Vec<u8>,
                    swapped_map: BTreeMap<u8, u16>,
                    swapped_res: Result<u16, u8>,
                    custom_box: Box<u8>,
                }

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct ShadowedRecursiveVec {
                    kids: Vec<Self>,
                }

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct ShadowedConstrainedVec {
                    #[verin(len(1..=2))]
                    items: Vec<u8>,
                    #[verin(len_entries(1..=2))]
                    entries: BTreeMap<u8, u16>,
                }

                #[test]
                fn shadowed_container_names_compile_and_draw_cleanly() {
                    let mut rng = TestRunner::deterministic();
                    let s = any::<ShadowedArbModel>();
                    let rs = any::<ShadowedRecursiveVec>();
                    let cs = any::<ShadowedConstrainedVec>();
                    for _ in 0..16 {
                        drop(s.new_tree(&mut rng).unwrap());
                        drop(rs.new_tree(&mut rng).unwrap());
                        let drawn = cs.new_tree(&mut rng).unwrap().current();
                        assert!((1..=2).contains(&drawn.items().len()));
                        assert!((1..=2).contains(&drawn.entries().len()));
                    }
                }
            }

            mod constrained_recursive_vectors {
                use std::borrow::Cow;

                use proptest::arbitrary::any;
                use proptest::strategy::{Strategy, ValueTree};
                use proptest::test_runner::TestRunner;

                use super::Hand;

                type AliasOptHand = Option<Hand>;
                type OptHandVecAlias = Vec<Option<Hand>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct ConstrainedHandOptNode {
                    #[verin(len(2..=2))]
                    direct: Vec<Option<Hand>>,
                    #[verin(len(2..=2))]
                    aliased_elem: Vec<AliasOptHand>,
                    #[verin(len(2..=2))]
                    aliased_vec: OptHandVecAlias,
                    next: Option<Box<Self>>,
                }

                impl ConstrainedHandOptNode {
                    fn depth(&self) -> usize {
                        1 + self.next().as_deref().map_or(0, Self::depth)
                    }
                }

                type VecChildRes = Result<u8, Box<ConstrainedVecResNode>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct ConstrainedVecResNode {
                    #[verin(len(1..=1))]
                    kids: Vec<VecChildRes>,
                }

                impl ConstrainedVecResNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .iter()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                type CowVecChild = Result<Cow<'static, u8>, Box<ConstrainedVecCowNode>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct ConstrainedVecCowNode {
                    #[verin(len(1..=1))]
                    kids: Vec<CowVecChild>,
                }

                impl ConstrainedVecCowNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .iter()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                #[test]
                fn constrained_third_party_option_vectors_retain_model_leaf() {
                    let mut rng = TestRunner::deterministic();
                    let s = any::<ConstrainedHandOptNode>();
                    let mut reached_limit = false;
                    for _ in 0..64 {
                        let root = s.new_tree(&mut rng).unwrap().current();
                        assert!(root.depth() <= 5);
                        assert_eq!(root.direct().len(), 2);
                        assert_eq!(root.aliased_elem().len(), 2);
                        assert_eq!(root.aliased_vec().len(), 2);
                        let mut cur = &root;
                        let mut d = 1;
                        while let Some(child) = cur.next().as_deref() {
                            cur = child;
                            d += 1;
                        }
                        if d == 5 {
                            reached_limit = true;
                            assert_eq!(cur.direct().as_slice(), [None, None]);
                            assert_eq!(cur.aliased_elem().as_slice(), [None, None]);
                            assert_eq!(cur.aliased_vec().as_slice(), [None, None]);
                        }
                    }
                    assert!(reached_limit);
                }

                #[test]
                fn constrained_vec_aliased_result_shrinks_and_complicates_within_arm() {
                    let mut rng = TestRunner::deterministic();
                    let s = any::<ConstrainedVecResNode>();
                    let mut proved_ok = false;
                    let mut proved_err = false;
                    for _ in 0..128 {
                        let mut tree = s.new_tree(&mut rng).unwrap();
                        let orig = tree.current();
                        assert!(orig.depth() <= 5);
                        assert_eq!(orig.kids().len(), 1);
                        let start_depth = orig.depth();
                        let orig_elem = orig.kids()[0].clone();
                        let expect_ok = orig_elem.is_ok();
                        if (expect_ok && proved_ok) || (!expect_ok && proved_err) {
                            continue;
                        }
                        while tree.simplify() {
                            let cur = tree.current();
                            let cur_elem = &cur.kids()[0];
                            assert_eq!(cur_elem.is_ok(), expect_ok);
                            assert!(cur.depth() <= start_depth);
                            if *cur_elem != orig_elem {
                                assert!(tree.complicate());
                                let back = tree.current();
                                let back_elem = &back.kids()[0];
                                assert_eq!(back_elem.is_ok(), expect_ok);
                                assert!(back.depth() <= start_depth);
                                assert_ne!(back_elem, cur_elem);
                                if expect_ok {
                                    proved_ok = true;
                                } else {
                                    proved_err = true;
                                }
                                break;
                            }
                        }
                        if proved_ok && proved_err {
                            break;
                        }
                    }
                    assert!(proved_ok);
                    assert!(proved_err);
                    super::assert_result_shrinks_exhaustively(
                        &s,
                        |node| node.kids()[0].is_ok(),
                        ConstrainedVecResNode::depth,
                        32,
                        256,
                    );
                }

                #[test]
                fn constrained_vec_aliased_cow_result_shrinks_and_complicates_within_arm() {
                    let mut rng = TestRunner::deterministic();
                    let s = any::<ConstrainedVecCowNode>();
                    let mut proved_ok = false;
                    let mut proved_err = false;
                    for _ in 0..128 {
                        let mut tree = s.new_tree(&mut rng).unwrap();
                        let orig = tree.current();
                        assert!(orig.depth() <= 5);
                        assert_eq!(orig.kids().len(), 1);
                        let start_depth = orig.depth();
                        let orig_elem = orig.kids()[0].clone();
                        let expect_ok = orig_elem.is_ok();
                        if (expect_ok && proved_ok) || (!expect_ok && proved_err) {
                            continue;
                        }
                        while tree.simplify() {
                            let cur = tree.current();
                            let cur_elem = &cur.kids()[0];
                            assert_eq!(cur_elem.is_ok(), expect_ok);
                            assert!(cur.depth() <= start_depth);
                            if *cur_elem != orig_elem {
                                assert!(tree.complicate());
                                let back = tree.current();
                                let back_elem = &back.kids()[0];
                                assert_eq!(back_elem.is_ok(), expect_ok);
                                assert!(back.depth() <= start_depth);
                                assert_ne!(back_elem, cur_elem);
                                if expect_ok {
                                    proved_ok = true;
                                } else {
                                    proved_err = true;
                                }
                                break;
                            }
                        }
                        if proved_ok && proved_err {
                            break;
                        }
                    }
                    assert!(proved_ok);
                    assert!(proved_err);
                    super::assert_result_shrinks_exhaustively(
                        &s,
                        |node| node.kids()[0].is_ok(),
                        ConstrainedVecCowNode::depth,
                        32,
                        256,
                    );
                }
            }

            mod constrained_recursive_maps {
                use std::borrow::Cow;
                use std::collections::BTreeMap;

                use proptest::arbitrary::any;
                use proptest::strategy::{Strategy, ValueTree};
                use proptest::test_runner::TestRunner;

                use super::Hand;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct ConstrainedMapResNode {
                    #[verin(len_entries(1..=1))]
                    kids: BTreeMap<u8, Result<u8, Box<Self>>>,
                }

                impl ConstrainedMapResNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .values()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                type ChildRes = Result<u8, Box<AliasedConstrainedMapNode>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct AliasedConstrainedMapNode {
                    #[verin(len_entries(1..=1))]
                    kids: BTreeMap<u8, ChildRes>,
                }

                impl AliasedConstrainedMapNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .values()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                type MapResAlias = BTreeMap<u8, Result<u8, Box<MapAliasConstrainedNode>>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct MapAliasConstrainedNode {
                    #[verin(len_entries(1..=1))]
                    kids: MapResAlias,
                }

                impl MapAliasConstrainedNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .values()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                type CowMapChild = Result<Cow<'static, u8>, Box<ConstrainedMapCowNode>>;

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, Clone, PartialEq, Eq)]
                struct ConstrainedMapCowNode {
                    #[verin(len_entries(1..=1))]
                    kids: BTreeMap<u8, CowMapChild>,
                }

                impl ConstrainedMapCowNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .kids()
                            .values()
                            .filter_map(|v| v.as_ref().err().map(|c| c.depth()))
                            .max()
                            .unwrap_or(0)
                    }
                }

                #[verin::model(no_serde, no_schemars)]
                #[derive(Debug, PartialEq, Eq)]
                struct ConstrainedMixedMapNode {
                    #[verin(len_entries(0..=3))]
                    mixed: BTreeMap<u8, (Hand, Vec<Self>)>,
                }

                impl ConstrainedMixedMapNode {
                    fn depth(&self) -> usize {
                        1 + self
                            .mixed()
                            .values()
                            .flat_map(|(_, xs)| xs.iter().map(Self::depth))
                            .max()
                            .unwrap_or(0)
                    }
                }

                fn assert_map_arm_shrinks<M, T>(
                    depth_of: fn(&M) -> usize,
                    val_of: fn(&M) -> &Result<T, Box<M>>,
                ) where
                    M: proptest::arbitrary::Arbitrary + core::fmt::Debug + PartialEq + Clone,
                    T: core::fmt::Debug + PartialEq + Clone,
                {
                    let mut rng = TestRunner::deterministic();
                    let s = any::<M>();
                    let mut proved_ok = false;
                    let mut proved_err = false;
                    for _ in 0..128 {
                        let mut tree = s.new_tree(&mut rng).unwrap();
                        let orig = tree.current();
                        let start_depth = depth_of(&orig);
                        assert!(start_depth <= 5);
                        let orig_val = val_of(&orig).clone();
                        let expect_ok = orig_val.is_ok();
                        if (expect_ok && proved_ok) || (!expect_ok && proved_err) {
                            continue;
                        }
                        while tree.simplify() {
                            let cur = tree.current();
                            let cur_val = val_of(&cur);
                            assert_eq!(cur_val.is_ok(), expect_ok);
                            assert!(depth_of(&cur) <= start_depth);
                            if *cur_val != orig_val {
                                assert!(tree.complicate());
                                let back = tree.current();
                                let back_val = val_of(&back);
                                assert_eq!(back_val.is_ok(), expect_ok);
                                assert!(depth_of(&back) <= start_depth);
                                assert_ne!(back_val, cur_val);
                                if expect_ok {
                                    proved_ok = true;
                                } else {
                                    proved_err = true;
                                }
                                break;
                            }
                        }
                        if proved_ok && proved_err {
                            break;
                        }
                    }
                    assert!(proved_ok);
                    assert!(proved_err);
                    super::assert_result_shrinks_exhaustively(
                        &s,
                        |m| val_of(m).is_ok(),
                        depth_of,
                        32,
                        256,
                    );
                }

                #[test]
                fn constrained_map_direct_aliased_whole_alias_and_cow_shrink_within_arm() {
                    assert_map_arm_shrinks::<ConstrainedMapResNode, u8>(
                        ConstrainedMapResNode::depth,
                        |m| m.kids().values().next().unwrap(),
                    );
                    assert_map_arm_shrinks::<AliasedConstrainedMapNode, u8>(
                        AliasedConstrainedMapNode::depth,
                        |m| m.kids().values().next().unwrap(),
                    );
                    assert_map_arm_shrinks::<MapAliasConstrainedNode, u8>(
                        MapAliasConstrainedNode::depth,
                        |m| m.kids().values().next().unwrap(),
                    );
                    assert_map_arm_shrinks::<ConstrainedMapCowNode, Cow<'static, u8>>(
                        ConstrainedMapCowNode::depth,
                        |m| m.kids().values().next().unwrap(),
                    );

                    let mut rng = TestRunner::deterministic();
                    let mixed_s = any::<ConstrainedMixedMapNode>();
                    for _ in 0..24 {
                        let drawn = mixed_s.new_tree(&mut rng).unwrap().current();
                        assert!(drawn.depth() <= 5);
                        assert!(drawn.mixed().len() <= 3);
                    }
                }
            }
        }
    }

    mod proptests {
        mod arbitrary_with {
            use super::super::*;
            use proptest::test_runner::RngSeed;

            #[test]
            fn bounds_recursive_work() {
                runner(16)
                    .run(&any::<u64>(), |seed| {
                        let mut config = runner(64).config().clone();
                        config.rng_seed = RngSeed::Fixed(seed);
                        let mut rng = TestRunner::new(config);
                        sample(&mut rng);
                        triples(&mut rng);
                        forests(&mut rng);
                        clocks(&mut rng);
                        endless(&mut rng);
                        finite_chain(&mut rng);
                        caller::check(&mut rng);
                        countdowns(&mut rng);
                        chains(&mut rng);
                        DRAWS.set(0);
                        reenter(&mut rng);
                        assert_eq!(DRAWS.get(), 6);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn nested_mixed_maps_in_models_preserve_field_labels_and_native_serde_categories() {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize};
    use serde_json::error::Category;
    use verin::Value;

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Port(u16);

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, Value)]
    struct PlainWrap {
        port: Port,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for PlainWrap {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("PlainWrap")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            Port::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InnerModel {
        port: Port,
    }

    type DeepGroups = BTreeMap<String, BTreeMap<Port, Option<Box<Vec<BTreeMap<Port, PlainWrap>>>>>>;

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct NestedMapsModel {
        simple: BTreeMap<String, BTreeMap<Port, u8>>,
        deep: DeepGroups,
        by_plain: BTreeMap<String, InnerModel>,
    }

    // 1. Two-level mixed map `BTreeMap<String, BTreeMap<Port, u8>>` keeps `field `simple`: key `a`:`.
    let err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{"a":{"0":1}},"deep":{},"by_plain":{}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "field `simple`: key `a`: value 0 is below the allowed minimum at line 1 column 19"
    );

    // 2. Reported failing shape: plain map -> refined map -> Option -> Box -> Vec -> refined map -> third-party struct.
    let deep_key_err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{},"deep":{"a":{"1":[{"0":{"port":2}}]}},"by_plain":{}}"#,
    )
    .unwrap_err();
    assert_eq!(
        deep_key_err.to_string(),
        "field `deep`: value 0 is below the allowed minimum at line 1 column 35"
    );

    let deep_struct_err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{},"deep":{"a":{"1":[{"2":{"port":0}}]}},"by_plain":{}}"#,
    )
    .unwrap_err();
    assert_eq!(
        deep_struct_err.to_string(),
        "field `deep`: value 0 is below the allowed minimum at line 1 column 50"
    );

    // 3. Nested `#[verin::model]` inside a plain-keyed map composes outer and inner field labels.
    let nested_model_val_err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{},"deep":{},"by_plain":{"k":{"port":0}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_model_val_err.to_string(),
        "field `by_plain`: key `k`: field `port`: value 0 is below the allowed minimum at line 1 column 49"
    );

    let nested_model_missing_err =
        serde_json::from_str::<NestedMapsModel>(r#"{"simple":{},"deep":{},"by_plain":{"k":{}}}"#)
            .unwrap_err();
    assert_eq!(
        nested_model_missing_err.to_string(),
        "field `by_plain`: key `k`: missing field `port` at line 1 column 41"
    );

    // 4. Native Serde syntax and EOF errors stay unprefixed; carrier type errors keep labels.
    let syntax_err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{"a":{"1":!}},"deep":{},"by_plain":{}}"#,
    )
    .unwrap_err();
    assert_eq!(syntax_err.classify(), Category::Syntax);
    assert!(!syntax_err.to_string().contains("field `simple`"));

    let eof_err = serde_json::from_str::<NestedMapsModel>(r#"{"simple":{"a":{"1":1"#).unwrap_err();
    assert_eq!(eof_err.classify(), Category::Eof);
    assert!(!eof_err.to_string().contains("field `simple`"));

    let type_err = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{"a":{"1":"bad"}},"deep":{},"by_plain":{}}"#,
    )
    .unwrap_err();
    assert_eq!(type_err.classify(), Category::Data);
    let want = "field `simple`: key `a`: key `1`: invalid type:";
    assert!(type_err.to_string().starts_with(want), "{type_err}");

    // 5. Valid deeply nested payload succeeds.
    let ok = serde_json::from_str::<NestedMapsModel>(
        r#"{"simple":{"a":{"1":2}},"deep":{"a":{"1":[{"2":{"port":3}}]}},"by_plain":{"k":{"port":4}}}"#,
    )
    .unwrap();
    assert_eq!(ok.simple()["a"][&Port::try_new(1).unwrap()], 2);
    assert_eq!(
        ok.deep()["a"][&Port::try_new(1).unwrap()].as_deref().unwrap()[0]
            [&Port::try_new(2).unwrap()]
            .port,
        Port::try_new(3).unwrap()
    );
    assert_eq!(ok.by_plain()["k"].port(), &Port::try_new(4).unwrap());
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_preserves_wrapped_error_cause() {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, verin::Value)]
    struct Wrapped(u8);
    impl<'de> Deserialize<'de> for Wrapped {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            u8::deserialize(d)
                .map(Wrapped)
                .map_err(|err| D::Error::custom(format!("reading byte: {err}")))
        }
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for Wrapped {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("Wrapped")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct WrappedModel {
        payload: Wrapped,
        port: Port,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, verin::Value)]
    struct AltWrapped(u8);
    impl<'de> Deserialize<'de> for AltWrapped {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            u8::deserialize(d)
                .map(AltWrapped)
                .map_err(|err| D::Error::custom(format!("alt: {err:#}")))
        }
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for AltWrapped {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("AltWrapped")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct AltWrappedModel {
        payload: AltWrapped,
        port: Port,
    }

    // Bug 1: third-party Deserialize wrapping an inner deserializer error keeps the real cause text.
    let wrapped_type_err =
        serde_json::from_str::<WrappedModel>(r#"{"payload":"bad","port":1}"#).unwrap_err();
    assert_eq!(
        wrapped_type_err.to_string(),
        "field `payload`: reading byte: invalid type: string \"bad\", expected u8 at line 1 column 16"
    );

    let wrapped_range_err =
        serde_json::from_str::<WrappedModel>(r#"{"payload":256,"port":1}"#).unwrap_err();
    assert_eq!(
        wrapped_range_err.to_string(),
        "field `payload`: reading byte: invalid value: integer `256`, expected u8 at line 1 column 14"
    );

    // Formatting `{err:#}` inside a third-party `Deserialize` must stay plain text.
    let alt_err =
        serde_json::from_str::<AltWrappedModel>(r#"{"payload":"bad","port":1}"#).unwrap_err();
    assert_eq!(
        alt_err.to_string(),
        "field `payload`: alt: invalid type: string \"bad\", expected u8 at line 1 column 16"
    );
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_preserves_nested_model_structural_errors() {
    use serde::{Deserialize, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    // Bug 2: structural Serde errors below two nested models keep no field label.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
    struct PlainLeaf {
        n: u8,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for PlainLeaf {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("PlainLeaf")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Inner {
        leaf: PlainLeaf,
        port: Port,
    }

    #[derive(Debug, Deserialize, Serialize, verin::Value)]
    struct PlainWrapper {
        inner: Inner,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for PlainWrapper {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("PlainWrapper")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            Inner::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct Outer {
        wrapper: PlainWrapper,
        port: Port,
    }

    let nested_structural_err = serde_json::from_str::<Outer>(
        r#"{"wrapper":{"inner":{"leaf":{"n":256},"port":1}},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_structural_err.to_string(),
        "field `wrapper`: field `leaf`: invalid value: integer `256`, expected u8 at line 1 column 37"
    );

    let nested_type_err = serde_json::from_str::<Outer>(
        r#"{"wrapper":{"inner":{"leaf":{"n":"bad"},"port":1}},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_type_err.to_string(),
        "field `wrapper`: field `leaf`: invalid type: string \"bad\", expected u8 at line 1 column 38"
    );

    // Domain error below two nested models still composes both field labels.
    let nested_domain_err = serde_json::from_str::<Outer>(
        r#"{"wrapper":{"inner":{"leaf":{"n":1},"port":0}},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_domain_err.to_string(),
        "field `wrapper`: field `port`: value 0 is below the allowed minimum at line 1 column 46"
    );
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_preserves_nested_model_length_and_variant_errors() {
    use serde::{Deserialize, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
    enum Kind {
        A,
    }
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
    struct TupleAndEnumLeaf {
        pair: (u8, u8),
        kind: Kind,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for TupleAndEnumLeaf {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("TupleAndEnumLeaf")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct InnerDetail {
        leaf: TupleAndEnumLeaf,
        port: Port,
    }

    #[derive(Debug, Deserialize, Serialize, verin::Value)]
    struct DetailWrapper {
        inner: InnerDetail,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for DetailWrapper {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("DetailWrapper")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            InnerDetail::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct OuterDetail {
        wrapper: DetailWrapper,
        port: Port,
    }

    let nested_len_err = serde_json::from_str::<OuterDetail>(
        r#"{"wrapper":{"inner":{"leaf":{"pair":[1],"kind":"A"},"port":1}},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_len_err.to_string(),
        "field `wrapper`: field `leaf`: invalid length 1, expected a tuple of size 2 at line 1 column 39"
    );

    let nested_variant_err = serde_json::from_str::<OuterDetail>(
        r#"{"wrapper":{"inner":{"leaf":{"pair":[1,2],"kind":"Z"},"port":1}},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        nested_variant_err.to_string(),
        "field `wrapper`: field `leaf`: unknown variant `Z`, expected `A` at line 1 column 53"
    );
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_keeps_first_native_error() {
    use core::fmt;
    use serde::de::{Error as _, MapAccess, SeqAccess, Visitor};
    use serde::{Deserialize, Deserializer, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[derive(Debug, Serialize, verin::Value)]
    struct KeepFirstSeq;
    impl<'de> Deserialize<'de> for KeepFirstSeq {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct KeepFirstSeqVisitor;
            impl<'de> Visitor<'de> for KeepFirstSeqVisitor {
                type Value = KeepFirstSeq;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a sequence of bytes")
                }
                fn visit_seq<A: SeqAccess<'de>>(
                    self,
                    mut seq: A,
                ) -> Result<KeepFirstSeq, A::Error> {
                    let Err(first) = seq.next_element::<u8>() else {
                        return Err(A::Error::custom("first element parsed"));
                    };
                    drop(seq.next_element::<u8>());
                    Err(first)
                }
            }
            d.deserialize_seq(KeepFirstSeqVisitor)
        }
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for KeepFirstSeq {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("KeepFirstSeq")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            Vec::<u8>::json_schema(generator)
        }
    }

    #[derive(Debug, Serialize, verin::Value)]
    struct KeepFirstMap;
    impl<'de> Deserialize<'de> for KeepFirstMap {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct KeepFirstMapVisitor;
            impl<'de> Visitor<'de> for KeepFirstMapVisitor {
                type Value = KeepFirstMap;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a map of string to byte")
                }
                fn visit_map<A: MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<KeepFirstMap, A::Error> {
                    let Err(first) = map.next_entry::<String, u8>() else {
                        return Err(A::Error::custom("first entry parsed"));
                    };
                    drop(map.next_entry::<String, u8>());
                    Err(first)
                }
            }
            d.deserialize_map(KeepFirstMapVisitor)
        }
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for KeepFirstMap {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("KeepFirstMap")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct KeepFirstSeqModel {
        payload: KeepFirstSeq,
        port: Port,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct KeepFirstMapModel {
        payload: KeepFirstMap,
        port: Port,
    }

    let seq_err =
        serde_json::from_str::<KeepFirstSeqModel>(r#"{"payload":[256,257],"port":1}"#).unwrap_err();
    let expected = "field `payload`: invalid value: integer `256`, expected u8";
    assert!(seq_err.to_string().starts_with(expected), "{seq_err}");

    let map_err =
        serde_json::from_str::<KeepFirstMapModel>(r#"{"payload":{"a":256,"b":257},"port":1}"#)
            .unwrap_err();
    assert!(map_err.to_string().starts_with(expected), "{map_err}");
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_allows_arbitrary_field_names() {
    use serde::{Deserialize, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[derive(Debug, Deserialize, Serialize, verin::Value)]
    struct ProbeNamedField {
        #[serde(rename = "\0__verin_erased_probe__")]
        value: u8,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for ProbeNamedField {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("ProbeNamedField")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct ProbeNamedFieldModel {
        payload: ProbeNamedField,
        port: Port,
    }

    #[derive(Debug, Deserialize, Serialize, verin::Value)]
    #[serde(deny_unknown_fields)]
    struct StrictLeaf {
        ok: u8,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for StrictLeaf {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("StrictLeaf")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct StrictLeafModel {
        payload: StrictLeaf,
        port: Port,
    }

    let field_err =
        serde_json::from_str::<ProbeNamedFieldModel>(r#"{"payload":{},"port":1}"#).unwrap_err();
    assert_eq!(
        field_err.to_string(),
        "field `payload`: missing field `\0__verin_erased_probe__` at line 1 column 13"
    );

    // Wire keys resembling internal sentinels (including the live custom tag) must never be
    // stripped or reinterpreted.
    let spoof_err = serde_json::from_str::<StrictLeafModel>(
        r#"{"payload":{"\u0000__verin_uf__3:abcxyz":1},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        spoof_err.to_string(),
        "field `payload`: unknown field `\0__verin_uf__3:abcxyz`, expected `ok` at line 1 column 40"
    );

    let live_tag_err = serde_json::from_str::<StrictLeafModel>(
        r#"{"payload":{"\u0000__verin_c0\u0000":1},"port":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        live_tag_err.to_string(),
        "field `payload`: unknown field `\0__verin_c0\0`, expected `ok` at line 1 column 36"
    );
}

#[cfg(feature = "serde")]
mod nested_model_format_de {
    use core::fmt;
    use serde::de::{
        self, DeserializeSeed, Deserializer, Expected, MapAccess, Unexpected, Visitor,
    };

    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct FormatErr(pub(super) String);

    impl fmt::Display for FormatErr {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl core::error::Error for FormatErr {}

    impl de::Error for FormatErr {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(format!("{msg}"))
        }

        fn invalid_type(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
            Self(format!("IT:{unexp}:{exp}"))
        }

        fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
            Self(format!("UF:{field}:{}", expected.join(",")))
        }

        fn missing_field(field: &'static str) -> Self {
            Self(format!("MF:{field}"))
        }

        fn duplicate_field(field: &'static str) -> Self {
            Self(format!("DF:{field}"))
        }
    }

    #[derive(Clone, Copy)]
    pub(super) enum Val {
        U16(u16),
        Str(&'static str),
        Map(&'static [(&'static str, Val)]),
    }

    struct ValMap(&'static [(&'static str, Val)], Option<Val>);

    impl<'de> MapAccess<'de> for ValMap {
        type Error = FormatErr;

        fn next_key_seed<K: DeserializeSeed<'de>>(
            &mut self,
            seed: K,
        ) -> Result<Option<K::Value>, FormatErr> {
            match self.0.split_first() {
                Some(((k, v), rest)) => {
                    self.0 = rest;
                    self.1 = Some(*v);
                    seed.deserialize(Val::Str(k)).map(Some)
                }
                None => Ok(None),
            }
        }

        fn next_value_seed<V: DeserializeSeed<'de>>(
            &mut self,
            seed: V,
        ) -> Result<V::Value, FormatErr> {
            seed.deserialize(self.1.take().unwrap())
        }
    }

    impl<'de> Deserializer<'de> for Val {
        type Error = FormatErr;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, FormatErr> {
            match self {
                Self::U16(n) => visitor.visit_u16(n),
                Self::Str(s) => visitor.visit_str(s),
                Self::Map(entries) => visitor.visit_map(ValMap(entries, None)),
            }
        }

        fn deserialize_newtype_struct<V: Visitor<'de>>(
            self,
            _name: &'static str,
            visitor: V,
        ) -> Result<V::Value, FormatErr> {
            visitor.visit_newtype_struct(self)
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct seq tuple tuple_struct map
            struct enum identifier ignored_any
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_preserves_nested_generated_model_and_total_map_field_errors() {
    use nested_model_format_de::Val;
    use serde::{Deserialize, Serialize};
    use verin::TotalMap;

    #[verin::closed_set(no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ScoreKey {
        #[verin(wire = "a")]
        A,
        #[verin(wire = "b")]
        B,
    }

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Child {
        ok: Port,
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Mid {
        child: Child,
        scores: TotalMap<ScoreKey, Port>,
    }

    #[derive(Debug, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
    struct PlainWrap<T>(T);

    #[cfg(feature = "schemars")]
    impl<T: schemars::JsonSchema> schemars::JsonSchema for PlainWrap<T> {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("PlainWrap")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            T::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct Outer {
        wrap: PlainWrap<Mid>,
    }

    const VALID_SCORES: Val = Val::Map(&[("a", Val::U16(1)), ("b", Val::U16(2))]);
    const VALID_CHILD: Val = Val::Map(&[("ok", Val::U16(7))]);

    let ok = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[("child", VALID_CHILD), ("scores", VALID_SCORES)]),
    )]))
    .unwrap();
    assert_eq!(ok.wrap.0.child.ok.into_inner(), 7);

    let child_unknown = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[("child", Val::Map(&[("extra", Val::U16(1))])), ("scores", VALID_SCORES)]),
    )]))
    .unwrap_err();
    assert_eq!(child_unknown.0, "field `wrap`: field `child`: UF:extra:ok");

    let child_missing = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[("child", Val::Map(&[])), ("scores", VALID_SCORES)]),
    )]))
    .unwrap_err();
    assert_eq!(child_missing.0, "field `wrap`: field `child`: MF:ok");

    let child_dup = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[
            ("child", Val::Map(&[("ok", Val::U16(1)), ("ok", Val::U16(2))])),
            ("scores", VALID_SCORES),
        ]),
    )]))
    .unwrap_err();
    assert_eq!(child_dup.0, "field `wrap`: field `child`: DF:ok");

    let map_missing = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[("child", VALID_CHILD), ("scores", Val::Map(&[("a", Val::U16(1))]))]),
    )]))
    .unwrap_err();
    assert_eq!(map_missing.0, "field `wrap`: field `scores`: MF:b");

    let child_type = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[("child", Val::U16(99)), ("scores", VALID_SCORES)]),
    )]))
    .unwrap_err();
    assert_eq!(child_type.0, "field `wrap`: field `child`: IT:integer `99`:struct `Child`");

    let map_dup = Outer::deserialize(Val::Map(&[(
        "wrap",
        Val::Map(&[
            ("child", VALID_CHILD),
            ("scores", Val::Map(&[("a", Val::U16(1)), ("a", Val::U16(2))])),
        ]),
    )]))
    .unwrap_err();
    assert_eq!(map_dup.0, "field `wrap`: field `scores`: DF:a");
}

#[cfg(feature = "serde")]
#[test]
fn labeled_adapter_supports_flattened_structs_inside_models() {
    use serde::{Deserialize, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct FlatInner {
        port: Port,
    }

    #[derive(Debug, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
    struct FlatOuter {
        #[serde(flatten)]
        inner: FlatInner,
        tag: u8,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for FlatOuter {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("FlatOuter")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            u8::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug, PartialEq, Eq)]
    struct FlatModel {
        payload: FlatOuter,
        port: Port,
    }

    let ok =
        serde_json::from_str::<FlatModel>(r#"{"payload":{"port":7,"tag":2},"port":3}"#).unwrap();
    assert_eq!(ok.payload().inner.port().into_inner(), 7);
    assert_eq!(ok.payload().tag, 2);

    let domain_err =
        serde_json::from_str::<FlatModel>(r#"{"payload":{"port":0,"tag":2},"port":3}"#)
            .unwrap_err();
    assert_eq!(
        domain_err.to_string(),
        "field `payload`: field `port`: value 0 is below the allowed minimum at line 1 column 29"
    );

    let structural_err =
        serde_json::from_str::<FlatModel>(r#"{"payload":{"port":"bad","tag":2},"port":3}"#)
            .unwrap_err();
    assert_eq!(
        structural_err.to_string(),
        "field `payload`: field `port`: invalid type: string \"bad\", expected u16 at line 1 column 33"
    );
}

#[cfg(feature = "serde")]
#[test]
fn recursive_model_deserialization_handles_deep_nesting() {
    use serde::{Deserialize, Serialize};

    #[verin::domain(1..=100, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Port(u16);

    #[derive(Debug, Deserialize, Serialize, verin::Value)]
    struct PlainLink {
        child: Box<RecPlain>,
    }
    #[cfg(feature = "schemars")]
    impl schemars::JsonSchema for PlainLink {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            std::borrow::Cow::Borrowed("PlainLink")
        }
        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            Port::json_schema(generator)
        }
    }

    #[verin::model(no_proptest)]
    #[derive(Debug)]
    struct RecPlain {
        port: Port,
        link: Option<PlainLink>,
    }

    // Build a 55-deep chain crossing a third-party `PlainLink` at every level
    // (110 JSON nesting levels, close to serde_json's default limit of 128).
    // Flat O(1) adapter depth keeps stack and forwarding linear.
    const DEPTH: usize = 55;
    let build_json = |leaf_port: &str| {
        let mut s = format!(r#"{{"port":{leaf_port},"link":null}}"#);
        for _ in 0..DEPTH {
            s = format!(r#"{{"port":1,"link":{{"child":{s}}}}}"#);
        }
        s
    };

    let ok = serde_json::from_str::<RecPlain>(&build_json("7")).unwrap();
    let mut cur = &ok;
    let mut depth = 0;
    while let Some(link) = cur.link() {
        cur = &link.child;
        depth += 1;
    }
    assert_eq!(depth, DEPTH);
    assert_eq!(*cur.port().as_inner(), 7);

    // Leaf domain error keeps the nested field labels with exact position.
    let leaf_domain_json = build_json("0");
    let leaf_domain_err = serde_json::from_str::<RecPlain>(&leaf_domain_json).unwrap_err();
    let expected_prefix = "field `link`: ".repeat(DEPTH);
    let expected_domain_col = DEPTH * r#"{"port":1,"link":{"child":"#.len() + r#"{"port":0"#.len();
    assert_eq!(
        leaf_domain_err.to_string(),
        format!(
            "{expected_prefix}field `port`: value 0 is below the allowed minimum at line 1 column {expected_domain_col}"
        )
    );

    // Leaf structural error across 55 nested labeled boundaries preserves the full field path.
    let leaf_structural_json = build_json("70000");
    let leaf_structural_err = serde_json::from_str::<RecPlain>(&leaf_structural_json).unwrap_err();
    let expected_struct_col =
        DEPTH * r#"{"port":1,"link":{"child":"#.len() + r#"{"port":70000"#.len();
    assert_eq!(
        leaf_structural_err.to_string(),
        format!(
            "{expected_prefix}field `port`: invalid value: integer `70000`, expected u16 at line 1 column {expected_struct_col}"
        )
    );
}

#[cfg(feature = "serde")]
#[test]
fn direct_duration_url_uuid_and_date_fields_preserve_model_field_labels() {
    use core::time::Duration;

    #[verin::model(no_schemars, no_proptest)]
    #[derive(Debug)]
    struct DirectDuration {
        item: Duration,
    }

    for bad in [
        r#"{"item":{"secs":1}}"#,
        r#"{"item":{"secs":1,"nanos":0,"extra":1}}"#,
        r#"{"item":{"secs":1,"secs":2,"nanos":0}}"#,
        r#"{"item":{"secs":18446744073709551615,"nanos":1000000000}}"#,
    ] {
        let err = serde_json::from_str::<DirectDuration>(bad).unwrap_err().to_string();
        assert!(err.starts_with("field `item`: "), "expected label for {bad}, got: {err}");
    }

    #[cfg(all(feature = "serde", feature = "url"))]
    {
        #[verin::model(no_schemars, no_proptest)]
        #[derive(Debug)]
        struct DirectUrl {
            item: url::Url,
        }

        #[verin::model(no_schemars, no_proptest)]
        #[derive(Debug)]
        struct NestedUrl {
            items: Vec<Option<url::Url>>,
        }

        let err = serde_json::from_str::<DirectUrl>(r#"{"item":"x"}"#).unwrap_err().to_string();
        assert!(
            err.starts_with("field `item`: relative URL without a base"),
            "unexpected url err: {err}"
        );
        let nested =
            serde_json::from_str::<NestedUrl>(r#"{"items":[null,"x"]}"#).unwrap_err().to_string();
        assert!(
            nested.starts_with("field `items`: index 1: relative URL without a base"),
            "unexpected nested url err: {nested}"
        );
    }

    #[cfg(all(feature = "serde", feature = "uuid"))]
    {
        #[verin::model(no_schemars, no_proptest)]
        #[derive(Debug)]
        struct DirectUuid {
            item: uuid::Uuid,
        }

        let err = serde_json::from_str::<DirectUuid>(r#"{"item":"bad"}"#).unwrap_err().to_string();
        assert!(err.starts_with("field `item`: "), "unexpected uuid err: {err}");
    }

    #[cfg(all(feature = "serde", feature = "chrono"))]
    {
        #[verin::model(no_schemars, no_proptest)]
        #[derive(Debug)]
        struct DirectDate {
            item: chrono::NaiveDate,
        }

        let err = serde_json::from_str::<DirectDate>(r#"{"item":"bad"}"#).unwrap_err().to_string();
        assert!(err.starts_with("field `item`: "), "unexpected date err: {err}");
    }

    #[cfg(all(feature = "serde", feature = "decimal"))]
    {
        #[verin::model(no_schemars, no_proptest)]
        #[derive(Debug)]
        struct DirectDecimal {
            item: rust_decimal::Decimal,
        }

        let err =
            serde_json::from_str::<DirectDecimal>(r#"{"item":"bad"}"#).unwrap_err().to_string();
        assert!(
            err.starts_with("field `item`: "),
            "decimal decode error must carry field label: {err}"
        );
    }
}

#[cfg(feature = "serde")]
#[test]
fn model_with_total_map_serde_round_trips_and_enforces_strict_keys() {
    #[verin::closed_set(no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Tier {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
    }

    #[verin::domain(1..=10_000, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Price(u32);

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Fares {
        raw: verin::TotalMap<Tier, u32>,
        prices: verin::TotalMap<Tier, Price>,
        optional: Option<verin::TotalMap<Tier, u32>>,
    }

    fn assert_wire<T: verin::WireInjective + verin::NonNullWire>() {}
    fn assert_opt_wire<T: verin::WireInjective>() {}

    struct FailWriter {
        remaining: usize,
    }

    impl std::io::Write for FailWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.remaining == 0 {
                return Err(std::io::Error::other("write failed"));
            }
            self.remaining -= 1;
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    assert_wire::<verin::TotalMap<Tier, u32>>();
    assert_opt_wire::<Option<verin::TotalMap<Tier, u32>>>();

    let raw = verin::TotalMap::try_new([(Tier::Economy, 100), (Tier::Business, 400)]).unwrap();

    let mut fail_start = FailWriter { remaining: 0 };
    assert!(serde_json::to_writer(&mut fail_start, &raw).is_err());
    let mut fail_entry = FailWriter { remaining: 1 };
    assert!(serde_json::to_writer(&mut fail_entry, &raw).is_err());
    let mut ok_writer = FailWriter { remaining: 64 };
    serde_json::to_writer(&mut ok_writer, &raw).unwrap();

    let prices = verin::TotalMap::try_new([
        (Tier::Economy, Price::try_new(100).unwrap()),
        (Tier::Business, Price::try_new(400).unwrap()),
    ])
    .unwrap();
    let fares = Fares::new(raw.clone(), prices, Some(raw));
    let json = serde_json::to_string(&fares).unwrap();
    assert_eq!(
        json,
        r#"{"raw":{"economy":100,"business":400},"prices":{"economy":100,"business":400},"optional":{"economy":100,"business":400}}"#
    );
    assert_eq!(serde_json::from_str::<Fares>(&json).unwrap(), fares);

    let missing = serde_json::from_str::<Fares>(
        r#"{"raw":{"economy":100},"prices":{"economy":100,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(missing.contains("field `raw`: missing field `business`"), "{missing}");

    let dup = serde_json::from_str::<Fares>(
        r#"{"raw":{"economy":100,"economy":200},"prices":{"economy":100,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(dup.contains("field `raw`: duplicate field `economy`"), "{dup}");

    let unknown = serde_json::from_str::<Fares>(
        r#"{"raw":{"first":100,"business":400},"prices":{"economy":100,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(unknown.contains("field `raw`: unrecognized closed-set wire value"), "{unknown}");

    let late_unknown = serde_json::from_str::<Fares>(
        r#"{"raw":{"economy":100,"business":400,"extra":1},"prices":{"economy":100,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        late_unknown.contains("field `raw`: unrecognized closed-set wire value"),
        "{late_unknown}"
    );

    let late_dup = serde_json::from_str::<Fares>(
        r#"{"raw":{"economy":100,"business":400,"economy":"bad"},"prices":{"economy":100,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(late_dup.contains("field `raw`: duplicate field `economy`"), "{late_dup}");

    let invalid_val = serde_json::from_str::<Fares>(
        r#"{"raw":{"economy":100,"business":400},"prices":{"economy":0,"business":400},"optional":null}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(invalid_val.starts_with("field `prices`: "), "{invalid_val}");
}

#[test]
#[allow(clippy::option_option)]
fn wire_injective_markers_and_no_serde_distinct_work_without_serde_feature() {
    #[verin::closed_set(no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tier {
        #[verin(wire = "a")]
        A,
        #[verin(wire = "b")]
        B,
    }

    #[verin::domain(1..=10, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Rank(u8);

    #[verin::domain(len(0..=2), distinct, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UniqueRanks(Vec<Rank>);

    #[verin::domain(len(0..=2), distinct, no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InMemoryNestedOption(Vec<Option<Option<u8>>>);

    fn assert_wire<T: verin::WireInjective + verin::NonNullWire>() {}
    assert_wire::<Tier>();
    assert_wire::<Rank>();
    assert_wire::<UniqueRanks>();

    let ok = UniqueRanks::try_new(vec![Rank::const_new::<1>(), Rank::const_new::<2>()]).unwrap();
    assert_eq!(ok.as_inner().len(), 2);
    let mem = InMemoryNestedOption::try_new(vec![None, Some(None)]).unwrap();
    assert_eq!(mem.as_inner().len(), 2);
    assert!(InMemoryNestedOption::try_new(vec![Some(None), Some(None)]).is_err());
}

#[test]
fn borrowed_string_views_and_generic_collections_propagate_boundary_flags() {
    #[verin::domain(chars(2..=4), borrowed = TagRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Tag(String);

    #[verin::domain(len(0..=2), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericList<T>(Vec<T>);

    #[verin::domain(len_entries(0..=2), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericMap<K, V>(std::collections::BTreeMap<K, V>);

    assert_eq!(<Tag as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(
        <TagRef<'static> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_BORROWED | verin::__private::VALUE_FLAG_NO_SCHEMARS
    );
    assert_eq!(
        <GenericList<Tag> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST
    );
    assert_eq!(
        <GenericList<&'static str> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_BORROWED | verin::__private::VALUE_FLAG_NO_PROPTEST
    );
    assert_eq!(
        <GenericMap<u8, Tag> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST
    );
    assert_eq!(
        <GenericMap<u8, &'static str> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_BORROWED | verin::__private::VALUE_FLAG_NO_PROPTEST
    );

    #[verin::domain(1..=9, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoPropDigit(u8);

    #[verin::domain(len(0..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualProptestList<T>(Vec<T>);

    #[verin::domain(len_entries(0..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualProptestMap<K, V>(std::collections::BTreeMap<K, V>);

    assert_eq!(<GenericManualProptestList<NoPropDigit> as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(
        <GenericManualProptestMap<u8, NoPropDigit> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        0
    );
    assert_eq!(
        <GenericManualProptestList<&'static str> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_BORROWED
    );
    assert_eq!(
        <GenericManualProptestMap<u8, &'static str> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_BORROWED
    );

    #[verin::model(no_proptest, no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BorrowedOptOut {
        label: &'static str,
    }
    assert_eq!(*BorrowedOptOut::new("ok").label(), "ok");
    assert_eq!(
        <BorrowedOptOut as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST | verin::__private::VALUE_FLAG_NO_SERDE
    );
}

#[test]
fn serde_opt_out_and_manual_generic_collections_propagate_boundary_flags() {
    #[verin::domain(1..=9, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoPropDigit(u8);

    #[verin::domain(1..=9, no_serde)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct NoSerdeDom(u8);

    #[verin::domain(1..=9, no_proptest, no_serde)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoPropOrSerdeDom(u8);

    #[verin::domain(1..=9, serde_cfg(false))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DisabledSerdeDom(u8);

    #[verin::domain(1..=9, serde_cfg(true))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EnabledSerdeDom(u8);

    fn key_byte(v: &u8) -> &u8 {
        v
    }

    #[verin::domain(len(0..=2), distinct_by(key_byte))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InMemoryDistinct(Vec<u8>);

    #[verin::domain(len(0..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualProptestList<T>(Vec<T>);

    #[verin::domain(len_entries(0..=2), manual_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualProptestMap<K, V>(std::collections::BTreeMap<K, V>);

    #[verin::domain(len(0..=2), manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualSerdeList<T>(Vec<T>);

    #[verin::domain(len_entries(0..=2), manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualSerdeMap<K, V>(std::collections::BTreeMap<K, V>);

    assert_eq!(
        <NoSerdeDom as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(
        <DisabledSerdeDom as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(<EnabledSerdeDom as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(
        <InMemoryDistinct as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(<GenericManualSerdeList<NoSerdeDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<GenericManualSerdeMap<u8, NoSerdeDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(
        <GenericManualSerdeList<NoPropDigit> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST
    );
    assert_eq!(
        <GenericManualProptestMap<NoSerdeDom, NoPropDigit> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(
        <GenericManualProptestList<NoPropOrSerdeDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(
        <GenericManualSerdeList<NoPropOrSerdeDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST
    );
}

#[test]
fn schemars_opt_out_and_manual_generic_collections_propagate_boundary_flags() {
    #[verin::domain(1..=9, no_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoSchemaDom(u8);

    #[verin::domain(1..=9, no_serde)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoSerdeDom(u8);

    #[verin::domain(1..=9, no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoPropDigit(u8);

    #[verin::domain(1..=9, schemars_cfg(false))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct DisabledSchemaDom(u8);

    #[verin::domain(1..=9, schemars_cfg(true))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct EnabledSchemaDom(u8);

    #[verin::domain(len(0..=2), manual_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualSchemaList<T>(Vec<T>);

    #[verin::domain(len_entries(0..=2), manual_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualSchemaMap<K, V>(std::collections::BTreeMap<K, V>);

    assert_eq!(
        <NoSchemaDom as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SCHEMARS
    );
    assert_eq!(
        <DisabledSchemaDom as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SCHEMARS
    );
    assert_eq!(<EnabledSchemaDom as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(<GenericManualSchemaList<NoSchemaDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS, 0);
    assert_eq!(
        <GenericManualSchemaMap<u8, NoSchemaDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        0
    );
    assert_eq!(
        <GenericManualSchemaList<NoSerdeDom> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_SERDE
    );
    assert_eq!(
        <GenericManualSchemaList<NoPropDigit> as verin::Value>::__VERIN_BOUNDARY_FLAGS,
        verin::__private::VALUE_FLAG_NO_PROPTEST
    );
}

#[cfg(feature = "serde")]
#[test]
fn manual_serde_domains_and_distinct_by_round_trip_inside_default_models() {
    #[verin::domain(1..=9, manual_serde)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CustomDigit(u8);

    impl serde::Serialize for CustomDigit {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_u8(*self.as_inner())
        }
    }

    impl<'de> serde::Deserialize<'de> for CustomDigit {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            Self::try_new(u8::deserialize(d)?).map_err(serde::de::Error::custom)
        }
    }

    fn key_u8(x: &u8) -> &u8 {
        x
    }

    #[verin::domain(len(1..=2), distinct_by(key_u8), manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CustomDistinct(Vec<u8>);

    impl serde::Serialize for CustomDistinct {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            self.as_inner().serialize(s)
        }
    }

    impl<'de> serde::Deserialize<'de> for CustomDistinct {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            Self::try_new(Vec::<u8>::deserialize(d)?).map_err(serde::de::Error::custom)
        }
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Envelope {
        digit: CustomDigit,
        items: CustomDistinct,
    }

    let env = Envelope::new(
        CustomDigit::try_new(4).unwrap(),
        CustomDistinct::try_new(vec![1, 2]).unwrap(),
    );
    let json = serde_json::to_string(&env).unwrap();
    assert_eq!(serde_json::from_str::<Envelope>(&json).unwrap(), env);
}

#[test]
#[allow(clippy::option_option)]
fn generic_distinct_domains_honor_wire_injective_and_opt_outs_across_features() {
    #[verin::domain(len(0..=3), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinct<T>(Vec<T>);

    #[verin::domain(len(0..=1), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinctSingle<T>(Vec<T>);

    #[verin::domain(distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinctUnbounded<T>(Vec<T>);

    #[verin::domain(len(0..=3), distinct, no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinctNoSerde<T>(Vec<T>);

    #[verin::domain(len(0..=3), distinct, serde_cfg(false), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinctCfgOff<T>(Vec<T>);

    #[verin::domain(len(0..=3), distinct, serde_cfg(true), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenDistinctCfgOn<T>(Vec<T>);

    // In-memory `try_new` / `try_from` over non-wire-injective types still compiles
    // across all Cargo feature sets.
    let raw_nested = vec![None, Some(None), Some(Some(7_u8))];
    let in_mem = GenDistinct::try_new(raw_nested.clone()).unwrap();
    assert_eq!(in_mem.as_inner(), &raw_nested);
    assert_eq!(GenDistinct::try_from(raw_nested).unwrap(), in_mem);
    assert!(GenDistinct::try_new(vec![Some(None::<u8>), Some(None)]).is_err());

    let single = GenDistinctSingle::try_new(vec![Some(None::<u8>)]).unwrap();
    assert_eq!(single.as_inner().len(), 1);
    let unbounded = GenDistinctUnbounded::try_new(vec![None, Some(None::<u8>)]).unwrap();
    assert_eq!(unbounded.as_inner().len(), 2);

    // Wire-injective instantiations work in default models and nested containers.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct WireModel {
        direct: GenDistinct<u8>,
        optional: Option<GenDistinct<Option<u8>>>,
        list: Vec<GenDistinctSingle<u8>>,
        map: BTreeMap<u8, GenDistinctUnbounded<u8>>,
    }

    let model = WireModel::new(
        GenDistinct::try_new(vec![1, 2]).unwrap(),
        Some(GenDistinct::try_new(vec![None, Some(3)]).unwrap()),
        vec![GenDistinctSingle::try_new(vec![4]).unwrap()],
        BTreeMap::from([(1, GenDistinctUnbounded::try_new(vec![5, 6]).unwrap())]),
    );
    assert_eq!(model.direct().as_inner(), &[1, 2]);
    assert_eq!(model.list().len(), 1);

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&model).unwrap();
        assert_eq!(serde_json::from_str::<WireModel>(&json).unwrap(), model);
    }

    // Opting out with `no_serde` or disabled `serde_cfg` allows non-wire-injective
    // elements inside `no_serde` models across all feature sets.
    #[verin::model(no_serde, no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InMemoryModel {
        direct: GenDistinctNoSerde<Option<Option<u8>>>,
        nested: Option<Vec<GenDistinctCfgOff<Option<Option<u8>>>>>,
    }

    let mem_model = InMemoryModel::new(
        GenDistinctNoSerde::try_new(vec![None, Some(None)]).unwrap(),
        Some(vec![GenDistinctCfgOff::try_new(vec![None, Some(None)]).unwrap()]),
    );
    assert_eq!(mem_model.direct().as_inner().len(), 2);

    #[verin::model(no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CfgOnModel {
        items: GenDistinctCfgOn<u8>,
    }

    let cfg_on = CfgOnModel::new(GenDistinctCfgOn::try_new(vec![1, 2]).unwrap());
    assert_eq!(cfg_on.items().as_inner(), &[1, 2]);
}

#[cfg(feature = "serde")]
#[test]
fn serde_rule_errors_format_with_display_across_domains() {
    use std::collections::BTreeMap;

    #[verin::domain(3..=200, no_proptest, no_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Num(u8);

    #[verin::domain(len(1..=2), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConcreteSeq(Vec<Num>);

    #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ConcreteMap(BTreeMap<String, Num>);

    #[verin::domain(len(1..=2), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericSeq<T>(Vec<T>);

    #[verin::domain(len_entries(1..=2), no_proptest, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericMap<K: Ord, V>(BTreeMap<K, V>);

    assert_eq!(
        serde_json::from_str::<Num>("1").unwrap_err().to_string(),
        "value 1 is below the allowed minimum"
    );
    assert_eq!(
        serde_json::from_str::<Num>("201").unwrap_err().to_string(),
        "value 201 exceeds the allowed maximum"
    );
    assert_eq!(
        serde_json::from_str::<ConcreteSeq>("[]").unwrap_err().to_string(),
        "collection length 0 is out of allowed range"
    );
    assert_eq!(
        serde_json::from_str::<ConcreteMap>("{}").unwrap_err().to_string(),
        "collection length 0 is out of allowed range"
    );
    assert_eq!(
        serde_json::from_str::<GenericSeq<u8>>("[]").unwrap_err().to_string(),
        "collection length 0 is out of allowed range"
    );
    assert_eq!(
        serde_json::from_str::<GenericMap<String, u8>>("{}").unwrap_err().to_string(),
        "collection length 0 is out of allowed range"
    );
}

#[cfg(feature = "serde")]
#[test]
fn carrier_type_errors_preserve_nested_model_and_container_field_labels() {
    use std::collections::BTreeMap;

    #[verin::domain(3..=200, no_proptest, no_schemars)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Num(u8);

    #[verin::closed_set(no_proptest)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Tier {
        #[verin(wire = "economy")]
        Economy,
        #[verin(wire = "business")]
        Business,
        #[verin(wire = "first-class")]
        First,
    }

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct Inner {
        #[verin(0..=3)]
        q: u8,
        k: Num,
    }

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct Outer {
        i: Inner,
        t: verin::TotalMap<Tier, Num>,
        v: Vec<Num>,
        m: BTreeMap<String, Num>,
        plain: u8,
        pair: (u8, Num),
    }

    let valid = r#"{"i":{"q":0,"k":3},"t":{"economy":3,"business":3,"first-class":3},"v":[3],"m":{"a":3},"plain":1,"pair":[1,3]}"#;
    assert!(serde_json::from_str::<Outer>(valid).is_ok());

    for (expected, json) in [
        (
            "field `i`: field `k`: invalid value: integer `300`, expected u8",
            valid.replace(r#""k":3"#, r#""k":300"#),
        ),
        (
            "field `i`: field `q`: invalid value: integer `300`, expected u8",
            valid.replace(r#""q":0"#, r#""q":300"#),
        ),
        (
            "field `t`: key `first-class`: invalid value: integer `300`, expected u8",
            valid.replace(r#""first-class":3"#, r#""first-class":300"#),
        ),
        (
            "field `v`: index 0: invalid value: integer `300`, expected u8",
            valid.replace(r#""v":[3]"#, r#""v":[300]"#),
        ),
        (
            "field `m`: key `a`: invalid value: integer `300`, expected u8",
            valid.replace(r#""m":{"a":3}"#, r#""m":{"a":300}"#),
        ),
        (
            "field `plain`: invalid type: string \"bad\", expected u8",
            valid.replace(r#""plain":1"#, r#""plain":"bad""#),
        ),
        (
            "field `pair`: invalid length 1, expected a tuple of size 2",
            valid.replace(r#""pair":[1,3]"#, r#""pair":[1]"#),
        ),
        (
            "field `i`: invalid type: integer `42`, expected struct `Inner`",
            valid.replace(r#""i":{"q":0,"k":3}"#, r#""i":42"#),
        ),
    ] {
        let err = serde_json::from_str::<Outer>(&json).unwrap_err();
        assert_eq!(err.classify(), serde_json::error::Category::Data);
        assert!(err.to_string().starts_with(expected), "expected `{expected}`, got `{err}`");
    }
}

#[cfg(feature = "serde")]
#[test]
fn expected_numeric_key_preserves_syntax_category() {
    use std::collections::BTreeMap;

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq, Eq)]
    struct NumericKeys {
        m: BTreeMap<u8, u8>,
    }

    let err = serde_json::from_str::<NumericKeys>(r#"{"m":{"abc":1}}"#).unwrap_err();
    assert!(err.is_syntax(), "expected Category::Syntax, got {:?}: {err}", err.classify());
}

#[test]
fn recursive_collection_domains_compile_and_construct_without_const_cycles() {
    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Tree(Vec<Tree>);

    #[verin::domain(len_entries(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MapTree(BTreeMap<u8, MapTree>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TreeA(Vec<TreeB>);

    #[verin::domain(len(0..=4), no_proptest)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TreeB(Vec<TreeA>);

    let leaf = Tree::try_new(vec![]).unwrap();
    assert_eq!(Tree::try_new(vec![leaf]).unwrap().as_inner().len(), 1);

    let empty = MapTree::try_new(BTreeMap::new()).unwrap();
    assert_eq!(MapTree::try_new(BTreeMap::from([(7, empty)])).unwrap().as_inner().len(), 1);

    let b = TreeB::try_new(vec![]).unwrap();
    assert_eq!(TreeA::try_new(vec![b]).unwrap().as_inner().len(), 1);
}

#[test]
fn core_net_addresses_work_in_distinct_domains() {
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctIps(Vec<IpAddr>);

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctV4s(Vec<Ipv4Addr>);

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctV6s(Vec<Ipv6Addr>);

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctSockV4s(Vec<SocketAddrV4>);

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctOptIps(Vec<Option<IpAddr>>);

    #[verin::domain(len(0..=4), distinct, no_serde, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InMemorySockV6s(Vec<SocketAddrV6>);

    #[verin::domain(len(0..=4), distinct, no_serde, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct InMemorySocks(Vec<SocketAddr>);

    let v4 = Ipv4Addr::LOCALHOST;
    let v4_b = Ipv4Addr::new(10, 0, 0, 1);
    let v6 = Ipv6Addr::LOCALHOST;
    let v6_b = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    let ip_v4 = IpAddr::V4(v4);
    let ip_v6 = IpAddr::V6(v6);
    let sock_v4 = SocketAddrV4::new(v4, 8080);
    let sock_v4_b = SocketAddrV4::new(v4_b, 8443);
    let sock_v6_a = SocketAddrV6::new(v6, 8080, 1, 0);
    let sock_v6_b = SocketAddrV6::new(v6, 8080, 2, 0);
    let sock_a = SocketAddr::V6(sock_v6_a);
    let sock_b = SocketAddr::V6(sock_v6_b);

    let ips = DistinctIps::try_new(vec![ip_v4, ip_v6]).unwrap();
    assert_eq!(ips.as_inner().as_slice(), &[ip_v4, ip_v6]);
    assert!(DistinctIps::try_new(vec![ip_v4, ip_v4]).is_err());

    let v4s = DistinctV4s::try_new(vec![v4, v4_b]).unwrap();
    assert_eq!(v4s.as_inner().len(), 2);
    assert!(DistinctV4s::try_new(vec![v4, v4]).is_err());

    let v6s = DistinctV6s::try_new(vec![v6, v6_b]).unwrap();
    assert_eq!(v6s.as_inner().len(), 2);
    assert!(DistinctV6s::try_new(vec![v6, v6]).is_err());

    let sock_v4s = DistinctSockV4s::try_new(vec![sock_v4, sock_v4_b]).unwrap();
    assert_eq!(sock_v4s.as_inner().len(), 2);
    assert!(DistinctSockV4s::try_new(vec![sock_v4, sock_v4]).is_err());

    let opt_ips = DistinctOptIps::try_new(vec![None, Some(ip_v4), Some(ip_v6)]).unwrap();
    assert_eq!(opt_ips.as_inner().len(), 3);
    assert!(DistinctOptIps::try_new(vec![None, None]).is_err());

    // Distinct SocketAddrV6/SocketAddr vectors remain allowed in memory with `no_serde`.
    assert!(InMemorySockV6s::try_new(vec![sock_v6_a, sock_v6_b]).is_ok());
    assert!(InMemorySockV6s::try_new(vec![sock_v6_a, sock_v6_a]).is_err());
    assert!(InMemorySocks::try_new(vec![sock_a, sock_b]).is_ok());
    assert!(InMemorySocks::try_new(vec![sock_a, sock_a]).is_err());

    #[cfg(feature = "serde")]
    {
        let ips_json = serde_json::to_string(&ips).unwrap();
        assert_eq!(ips_json, r#"["127.0.0.1","::1"]"#);
        assert_eq!(serde_json::from_str::<DistinctIps>(&ips_json).unwrap(), ips);
        assert!(serde_json::from_str::<DistinctIps>(r#"["127.0.0.1","127.0.0.1"]"#).is_err());

        assert_eq!(
            serde_json::from_str::<DistinctV4s>(&serde_json::to_string(&v4s).unwrap()).unwrap(),
            v4s
        );
        assert_eq!(
            serde_json::from_str::<DistinctV6s>(&serde_json::to_string(&v6s).unwrap()).unwrap(),
            v6s
        );
        assert_eq!(
            serde_json::from_str::<DistinctSockV4s>(&serde_json::to_string(&sock_v4s).unwrap())
                .unwrap(),
            sock_v4s
        );
        assert_eq!(
            serde_json::from_str::<DistinctOptIps>(&serde_json::to_string(&opt_ips).unwrap())
                .unwrap(),
            opt_ips
        );
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        let config = Config {
            cases: 16,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };
        TestRunner::new(config)
            .run(&any::<DistinctIps>(), |sample| {
                prop_assert!(sample.as_inner().len() <= 4);
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn core_net_addresses_work_in_models() {
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

    #[verin::domain(len(0..=4), distinct, no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DistinctIps(Vec<IpAddr>);

    #[verin::model(no_schemars)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NetworkEndpoints {
        ip: IpAddr,
        v4: Ipv4Addr,
        v6: Ipv6Addr,
        sock_v4: SocketAddrV4,
        sock_v6: SocketAddrV6,
        sock: SocketAddr,
        allowlist: DistinctIps,
    }

    let v4 = Ipv4Addr::LOCALHOST;
    let v6 = Ipv6Addr::LOCALHOST;
    let ip_v4 = IpAddr::V4(v4);
    let sock_v4 = SocketAddrV4::new(v4, 8080);
    let sock_v6 = SocketAddrV6::new(v6, 8080, 1, 0);
    let sock = SocketAddr::V6(sock_v6);
    let ips = DistinctIps::try_new(vec![ip_v4, IpAddr::V6(v6)]).unwrap();

    let model = NetworkEndpoints::new(ip_v4, v4, v6, sock_v4, sock_v6, sock, ips.clone());
    assert_eq!(*model.ip(), ip_v4);
    assert_eq!(*model.v4(), v4);
    assert_eq!(*model.v6(), v6);
    assert_eq!(*model.sock_v4(), sock_v4);
    assert_eq!(*model.sock_v6(), sock_v6);
    assert_eq!(*model.sock(), sock);
    assert_eq!(model.allowlist(), &ips);

    #[cfg(feature = "serde")]
    {
        let model_no_flow = NetworkEndpoints::new(
            ip_v4,
            v4,
            v6,
            sock_v4,
            SocketAddrV6::new(v6, 8080, 0, 0),
            SocketAddr::V4(sock_v4),
            ips,
        );
        let model_json = serde_json::to_string(&model_no_flow).unwrap();
        assert_eq!(serde_json::from_str::<NetworkEndpoints>(&model_json).unwrap(), model_no_flow);
    }

    #[cfg(feature = "proptest")]
    {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        let config = Config {
            cases: 16,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        };
        TestRunner::new(config)
            .run(&any::<NetworkEndpoints>(), |sample| {
                prop_assert!(sample.allowlist().as_inner().len() <= 4);
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn macro_types_set_and_clear_non_json_map_key_flags() {
    use core::time::Duration;
    use std::collections::BTreeMap;

    #[verin::domain(1..=9)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Digit(u8);

    #[verin::domain(chars(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Label(String);

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Mode {
        #[verin(wire = "a")]
        A,
    }

    #[verin::domain(1ms..=5s)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Timeout(Duration);

    #[verin::domain(0.0..=1.0)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Ratio(f64);

    #[verin::domain(finite)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FiniteF32(f32);

    #[verin::domain(len(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Items(Vec<u8>);

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Table(BTreeMap<u8, u8>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct CompModel {
        d: Digit,
    }

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct CheckedModel {
        #[verin(1..=9)]
        d: u8,
    }

    #[verin::model(manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct ManualModel {
        d: Digit,
    }

    #[cfg(feature = "serde")]
    impl serde::Serialize for ManualModel {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_u8(*self.d().as_inner())
        }
    }

    #[cfg(feature = "serde")]
    impl<'de> serde::Deserialize<'de> for ManualModel {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            Ok(Self::new(Digit::deserialize(d)?))
        }
    }

    #[verin::domain(len_entries(0..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericMap<K, V>(BTreeMap<K, V>);

    #[verin::domain(len_entries(0..=2), manual_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GenericManualSerdeMap<K, V>(BTreeMap<K, V>);

    const {
        assert!(!<Digit as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(!<Label as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(!<Mode as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(!<Ratio as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(!<FiniteF32 as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(!<ManualModel as verin::Value>::__VERIN_NON_JSON_MAP_KEY);

        assert!(<Timeout as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(<Items as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(<Table as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(<CompModel as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        assert!(<CheckedModel as verin::Value>::__VERIN_NON_JSON_MAP_KEY);

        assert!(<GenericMap<u8, u8> as verin::Value>::__VERIN_BOUNDARY_FLAGS == 0);
        assert!(
            <GenericMap<Option<u8>, u8> as verin::Value>::__VERIN_BOUNDARY_FLAGS
                == verin::__private::VALUE_FLAG_NON_JSON_MAP_KEY
        );
        assert!(
            <GenericManualSerdeMap<Option<u8>, u8> as verin::Value>::__VERIN_BOUNDARY_FLAGS == 0
        );
    }
}

#[test]
fn boundary_domain_types_keep_non_json_map_key_clear() {
    #[cfg(feature = "decimal")]
    {
        #[verin::domain(0.0..=10.0)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct DecRange(rust_decimal::Decimal);

        const {
            assert!(!<DecRange as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        }
    }

    #[cfg(feature = "chrono")]
    {
        #[verin::domain(2025-01-01..=2025-12-31)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct DayKey(chrono::NaiveDate);

        const {
            assert!(!<DayKey as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        }
    }

    #[cfg(feature = "url")]
    {
        #[verin::domain(http_url)]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct HookUrl(url::Url);

        const {
            assert!(!<HookUrl as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        }
    }

    #[cfg(feature = "uuid")]
    {
        #[verin::domain(uuid_v4)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct EntityId(uuid::Uuid);

        const {
            assert!(!<EntityId as verin::Value>::__VERIN_NON_JSON_MAP_KEY);
        }
    }
}

#[test]
fn btree_map_len_entries_accepts_exact_cardinality_boundaries() {
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tri {
        A,
        B,
        C,
    }

    #[verin::domain(0..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Small(u8);

    #[verin::domain(1ns..=2ns)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct TwoNanos(core::time::Duration);

    #[verin::domain(len_entries(2..=2))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BoolMap2(BTreeMap<bool, u8>);

    #[verin::domain(len_entries(256..=256))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct U8Map256(BTreeMap<u8, u8>);

    #[verin::domain(len_entries(3..=3))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TriMap3(BTreeMap<Tri, u8>);

    #[verin::domain(len_entries(11..=11))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SmallMap11(BTreeMap<Small, u8>);

    #[verin::domain(len_entries(2..=2), no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoNanosMap2(BTreeMap<TwoNanos, u8>);

    mod swapped {
        type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

        #[verin::domain(len_entries(300..=300))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SwappedMap300(BTreeMap<bool, u16>);
    }

    assert_eq!(BoolMap2::try_new(BTreeMap::from([(false, 1), (true, 2)])).unwrap().len(), 2);
    assert_eq!(U8Map256::try_new((0_u8..=255).map(|k| (k, k)).collect()).unwrap().len(), 256);
    assert_eq!(
        TriMap3::try_new(BTreeMap::from([(Tri::A, 1), (Tri::B, 2), (Tri::C, 3)])).unwrap().len(),
        3
    );
    assert_eq!(
        SmallMap11::try_new((0_u8..=10).map(|k| (Small::try_new(k).unwrap(), k)).collect())
            .unwrap()
            .len(),
        11
    );
    assert_eq!(
        TwoNanosMap2::try_new(BTreeMap::from([
            (TwoNanos::const_from_nanos::<1>(), 1),
            (TwoNanos::const_from_nanos::<2>(), 2),
        ]))
        .unwrap()
        .len(),
        2
    );
    assert_eq!(
        swapped::SwappedMap300::try_new((0_u16..300).map(|k| (k, k % 2 == 0)).collect())
            .unwrap()
            .len(),
        300
    );

    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::domain(2026-01-01..=2026-01-02)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct TwoDays(NaiveDate);

        #[verin::domain(len_entries(2..=2))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct TwoDaysMap2(BTreeMap<TwoDays, u8>);

        assert_eq!(
            TwoDaysMap2::try_new(BTreeMap::from([
                (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(), 1),
                (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap(), 2),
            ]))
            .unwrap()
            .len(),
            2
        );
    }
}

#[test]
fn distinct_vec_accepts_exact_cardinality_boundaries() {
    #[verin::domain(1..=3)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Three(u8);

    #[verin::domain(1ns..=2ns)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct TwoNanos(core::time::Duration);

    #[verin::domain(len(3..=3), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThreeOfThree(Vec<Three>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoBools(Vec<bool>);

    #[verin::domain(len(2..=2), distinct)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TwoTwoNanos(Vec<TwoNanos>);

    let vals = vec![Three::const_new::<1>(), Three::const_new::<2>(), Three::const_new::<3>()];
    assert_eq!(ThreeOfThree::try_new(vals).unwrap().as_inner().len(), 3);
    assert_eq!(TwoBools::try_new(vec![false, true]).unwrap().as_inner().len(), 2);
    assert_eq!(
        TwoTwoNanos::try_new(vec![
            TwoNanos::const_from_nanos::<1>(),
            TwoNanos::const_from_nanos::<2>(),
        ])
        .unwrap()
        .as_inner()
        .len(),
        2
    );

    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::domain(2026-01-01..=2026-01-02)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct TwoDays(NaiveDate);

        #[verin::domain(len(2..=2), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct TwoTwoDays(Vec<TwoDays>);

        assert_eq!(
            TwoTwoDays::try_new(vec![
                TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(),
                TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap(),
            ])
            .unwrap()
            .as_inner()
            .len(),
            2
        );
    }
}

#[test]
fn model_len_entries_accepts_exact_cardinality_boundaries() {
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tri {
        A,
        B,
        C,
    }

    #[verin::domain(0..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Small(u8);

    #[verin::domain(1ns..=2ns)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct TwoNanos(core::time::Duration);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ExactModelMaps {
        #[verin(len_entries(2..=2))]
        bools: BTreeMap<bool, u8>,
        #[verin(len_entries(256..=256))]
        bytes: BTreeMap<u8, u8>,
        #[verin(len_entries(3..=3))]
        tris: BTreeMap<Tri, u8>,
        #[verin(len_entries(11..=11))]
        smalls: BTreeMap<Small, u8>,
    }

    #[verin::model(no_serde)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ExactDurationModelMap {
        #[verin(len_entries(2..=2))]
        nanos: BTreeMap<TwoNanos, u8>,
    }

    mod swapped {
        type BTreeMap<V, K> = std::collections::BTreeMap<K, V>;

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SwappedModelMap {
            #[verin(len_entries(300..=300))]
            entries: BTreeMap<bool, u16>,
        }
    }

    let model = ExactModelMaps::try_new(
        BTreeMap::from([(false, 1), (true, 2)]),
        (0_u8..=255).map(|k| (k, k)).collect(),
        BTreeMap::from([(Tri::A, 1), (Tri::B, 2), (Tri::C, 3)]),
        (0_u8..=10).map(|k| (Small::try_new(k).unwrap(), k)).collect(),
    )
    .unwrap();
    let dur_model = ExactDurationModelMap::try_new(BTreeMap::from([
        (TwoNanos::const_from_nanos::<1>(), 1),
        (TwoNanos::const_from_nanos::<2>(), 2),
    ]))
    .unwrap();
    assert_eq!(model.bools().len(), 2);
    assert_eq!(model.bytes().len(), 256);
    assert_eq!(model.tris().len(), 3);
    assert_eq!(model.smalls().len(), 11);
    assert_eq!(dur_model.nanos().len(), 2);
    let swapped =
        swapped::SwappedModelMap::try_new((0_u16..300).map(|k| (k, k % 2 == 0)).collect()).unwrap();
    assert_eq!(swapped.entries().len(), 300);

    #[cfg(feature = "chrono")]
    {
        use chrono::NaiveDate;

        #[verin::domain(2026-01-01..=2026-01-02)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        struct TwoDays(NaiveDate);

        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct ExactDateModelMap {
            #[verin(len_entries(2..=2))]
            days: BTreeMap<TwoDays, u8>,
        }

        let date_model = ExactDateModelMap::try_new(BTreeMap::from([
            (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap(), 1),
            (TwoDays::try_new(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap(), 2),
        ]))
        .unwrap();
        assert_eq!(date_model.days().len(), 2);
    }
}

/// Characterization of known bug BH-6: the compile-time refusal of
/// collapsing `Option` payloads (README "Nullable `Option` payloads") does not
/// extend to `#[derive(verin::Value)]` types whose serde form is `null`, so a
/// model field `Option<T>` over one compiles and its `Some(...)` and `None`
/// share the wire value `null`. The fix for BH-6 replaces these tests with a
/// compile-fail test of the refusal.
#[cfg(feature = "serde")]
mod known_bug_bh6_option_over_null_derived {
    #[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
    pub struct Unit;

    #[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
    pub struct UnitNewtype(());

    #[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
    pub struct OptionNewtype(Option<u8>);

    #[derive(Debug, Clone, PartialEq, verin::Value, serde::Serialize, serde::Deserialize)]
    #[serde(transparent)]
    pub struct TransparentOption(Option<u8>);

    #[verin::model(no_proptest, no_schemars)]
    #[derive(Debug, PartialEq)]
    pub struct Collapsing {
        unit: Option<Unit>,
        unit_newtype: Option<UnitNewtype>,
        option_newtype: Option<OptionNewtype>,
        transparent: Option<TransparentOption>,
    }

    const ALL_NULL: &str =
        r#"{"unit":null,"unit_newtype":null,"option_newtype":null,"transparent":null}"#;

    #[test]
    fn some_values_serialize_as_null() {
        let some = Collapsing::new(
            Some(Unit),
            Some(UnitNewtype(())),
            Some(OptionNewtype(None)),
            Some(TransparentOption(None)),
        );

        let wire = serde_json::to_string(&some).unwrap();

        assert_eq!(wire, ALL_NULL);
    }

    #[test]
    fn null_wire_decodes_as_none() {
        let decoded: Collapsing = serde_json::from_str(ALL_NULL).unwrap();

        assert_eq!(decoded, Collapsing::new(None, None, None, None));
    }
}
