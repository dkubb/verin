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
#[derive(Debug, Clone, PartialEq, Eq)]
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

    // All three fields failing: uncapped collects 3, capped at 2 truncates:
    let all3 = BoundedWindow::try_new_all(0, 200, vec![]).unwrap_err();
    assert_eq!(all3.errors().len(), 3);
    assert!(!all3.is_truncated());

    let capped = BoundedWindow::try_new_all_capped(2, 0, 200, vec![]).unwrap_err();
    assert_eq!(capped.errors().len(), 2);
    assert!(capped.is_truncated());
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
