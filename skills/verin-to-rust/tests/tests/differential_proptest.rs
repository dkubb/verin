//! Tier-1 differential property tests (known-good constructive generators,
//! known-bad / boundary generators, and arbitrary random inputs) proving exact
//! parity between `verin` and standalone Rust code produced via
//! `skills/verin-to-rust/SKILL.md`.

use proptest::prelude::*;
use verin_to_rust_tests::{
    SerdeErrorCause, assert_carrier_equiv, assert_discount_equiv, assert_edit_span_equiv,
    assert_fare_tier_equiv, assert_git_oid_equiv, assert_order_lines_equiv, assert_ports_equiv,
    assert_raw_json_equiv, assert_source_path_equiv, classify_serde_error, fuzz_step, verin_ref,
};

fn adversarial_string() -> impl Strategy<Value = String> {
    prop_oneof![
        // Known-good constructive values from `verin`:
        any::<verin_ref::CarrierCode>().prop_map(|c| c.as_ref().to_owned()),
        any::<verin_ref::GitTreeId>().prop_map(|g| g.as_ref().to_owned()),
        any::<verin_ref::SourcePath>().prop_map(|p| p.as_ref().to_owned()),
        any::<verin_ref::FareTier>().prop_map(|t| t.as_str().to_owned()),
        // Known-bad / near-boundary edge cases:
        prop::sample::select(vec![
            String::new(),
            " ".to_owned(),
            "  lh  ".to_owned(),
            "\u{00a0}ab\u{2003}".to_owned(),
            "A".repeat(40),
            "a".repeat(39),
            "a".repeat(41),
            "a".repeat(65),
            " ".repeat(70) + "LH",
            "a/b/c".to_owned(),
            "/abs".to_owned(),
            "a//b".to_owned(),
            "a/./b".to_owned(),
            "a/../b".to_owned(),
            "a\\b".to_owned(),
            "C:foo".to_owned(),
            "a\x00b".to_owned(),
            "a\x7fb".to_owned(),
            "Economy".to_owned(),
        ]),
        // Fully arbitrary Unicode strings:
        any::<String>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn diff_discount_rate_all_u8(raw in any::<u8>()) {
        assert_discount_equiv(raw);
    }

    #[test]
    fn diff_ports_known_good_bad_and_random(
        raw in prop_oneof![
            any::<verin_ref::Port>().prop_map(|p| *p.as_inner()),
            any::<verin_ref::UserPort>().prop_map(|p| *p.as_inner()),
            prop::sample::select(vec![0u16, 1, 1023, 1024, 65534, 65535]),
            any::<u16>(),
        ]
    ) {
        assert_ports_equiv(raw);
    }

    #[test]
    fn diff_carrier_code_known_good_bad_and_random(raw in adversarial_string()) {
        assert_carrier_equiv(&raw);
    }

    #[test]
    fn diff_git_oid_known_good_bad_and_random(raw in adversarial_string()) {
        assert_git_oid_equiv(&raw);
    }

    #[test]
    fn diff_source_path_known_good_bad_and_random(raw in adversarial_string()) {
        assert_source_path_equiv(&raw);
    }

    #[test]
    fn diff_fare_tier_and_total_map(
        raw in adversarial_string(),
        fares in (any::<u32>(), any::<u32>(), any::<u32>()),
    ) {
        assert_fare_tier_equiv(&raw, fares);
    }

    #[test]
    fn diff_order_lines_known_good_bad_and_random(
        items in prop::collection::vec((0u16..16, any::<u16>()), 0..=10),
    ) {
        assert_order_lines_equiv(&items);
    }

    #[test]
    fn diff_edit_span_and_strict_serde(
        start in prop_oneof![0usize..20, any::<usize>()],
        end in prop_oneof![0usize..20, any::<usize>()],
        extra_key in any::<bool>(),
    ) {
        let json = if extra_key {
            format!(r#"{{"start":{start},"end":{end},"extra":1}}"#)
        } else {
            format!(r#"{{"start":{start},"end":{end}}}"#)
        };
        assert_edit_span_equiv(start, end, &json);
    }

    #[test]
    fn diff_random_raw_bytes_via_fuzz_entrypoint(data in prop::collection::vec(any::<u8>(), 0..=160)) {
        fuzz_step(&data);
    }
}

#[test]
fn diff_strict_raw_json_wire_parity_regressions() {
    assert_edit_span_equiv(4, 6, "[4, 6]");
    assert_edit_span_equiv(4, 6, "\r\r [4,\n6   ]      \t\t\t\t\t\t\t\t ");
    assert_edit_span_equiv(1, 5, r#"{"start":1,"start":2,"end":5}"#);
    assert_edit_span_equiv(1, 5, r#"{"start":1,"start":"bad","end":5}"#);
    assert_edit_span_equiv(1, 5, r#"{"start":"bad","end":5}"#);
    assert_edit_span_equiv(1, 5, r#"{"start":1,"end":5,"extra":9}"#);
    assert_edit_span_equiv(1, 5, r#"{"start":1"#);
    assert_edit_span_equiv(5, 1, r#"{"start":5,"end":1}"#);

    // Borrowed CarrierCodeRef must report exact Domain(InvalidChar) priority on "b!", not NotNormalized:
    assert_carrier_equiv("b!");
    assert_carrier_equiv("ab");
    assert_carrier_equiv(" AB ");

    // Middle-element parity on multi-item OrderLines:
    assert_order_lines_equiv(&[(1, 10), (2, 20), (3, 30)]);
    assert_raw_json_equiv(r#"[{"sku":1,"qty":10},{"sku":2,"qty":20},{"sku":3,"qty":30}]"#);

    // Externally-tagged unit enum objects (accepted by #[derive(Deserialize)], rejected by verin):
    assert_raw_json_equiv(r#"{"economy":null}"#);
    assert_raw_json_equiv(r#"{"business":null}"#);
    assert_raw_json_equiv(r#"{"first":null}"#);

    // Oversized OrderLines with invalid 9th element must abort on SeqIngressCap via IgnoredAny:
    let nine_with_bad_tail = r#"[{"sku":1,"qty":1},{"sku":2,"qty":1},{"sku":3,"qty":1},{"sku":4,"qty":1},{"sku":5,"qty":1},{"sku":6,"qty":1},{"sku":7,"qty":1},{"sku":8,"qty":1},"bad"]"#;
    assert_raw_json_equiv(nine_with_bad_tail);
    let seq_err =
        serde_json::from_str::<verin_to_rust_tests::standalone::OrderLines>(nine_with_bad_tail)
            .expect_err("9th element must trigger ingress cap before LineItem decode");
    assert_eq!(classify_serde_error(&seq_err), SerdeErrorCause::SeqIngressCap);

    // Oversized EditSpan key must abort at StringByteCap (strictly distinct from SeqIngressCap and StringCharCap):
    let huge_key = format!(r#"{{"{}":1}}"#, "k".repeat(200));
    assert_raw_json_equiv(&huge_key);
    let key_err = serde_json::from_str::<verin_to_rust_tests::standalone::EditSpan>(&huge_key)
        .expect_err("200-byte key must trigger 64-byte ingress cap");
    assert_eq!(classify_serde_error(&key_err), SerdeErrorCause::StringByteCap);
    assert_ne!(classify_serde_error(&key_err), classify_serde_error(&seq_err));

    let huge_carrier = format!("\"{}\"", "A".repeat(200));
    assert_raw_json_equiv(&huge_carrier);
    let char_err = serde_json::from_str::<verin_ref::CarrierCode>(&huge_carrier).unwrap_err();
    assert_eq!(classify_serde_error(&char_err), SerdeErrorCause::StringCharCap);
    assert_ne!(classify_serde_error(&char_err), classify_serde_error(&key_err));

    // Anchored prefix classification: string value containing "unknown field" must
    // classify as InvalidType with payload, NEVER UnknownField, and distinct overflows stay distinct:
    let spoof_doc = r#"{"start":"unknown field `x`","end":5}"#;
    assert_edit_span_equiv(1, 5, spoof_doc);
    assert_raw_json_equiv(spoof_doc);
    let spoof_v = serde_json::from_str::<verin_ref::EditSpan>(spoof_doc).unwrap_err();
    let spoof_s =
        serde_json::from_str::<verin_to_rust_tests::standalone::EditSpan>(spoof_doc).unwrap_err();
    assert_eq!(
        classify_serde_error(&spoof_v),
        SerdeErrorCause::InvalidType("string \"unknown field `x`\"".to_owned())
    );
    assert_eq!(classify_serde_error(&spoof_v), classify_serde_error(&spoof_s));

    let ovf_256 = serde_json::from_str::<verin_ref::DiscountRate>("256").unwrap_err();
    let ovf_257 = serde_json::from_str::<verin_ref::DiscountRate>("257").unwrap_err();
    assert_eq!(
        classify_serde_error(&ovf_256),
        SerdeErrorCause::InvalidValue("integer `256`".to_owned())
    );
    assert_eq!(
        classify_serde_error(&ovf_257),
        SerdeErrorCause::InvalidValue("integer `257`".to_owned())
    );
    assert_ne!(classify_serde_error(&ovf_256), classify_serde_error(&ovf_257));

    let unk_foo =
        serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":1,"end":5,"foo":1}"#).unwrap_err();
    let unk_bar =
        serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":1,"end":5,"bar":1}"#).unwrap_err();
    assert_eq!(classify_serde_error(&unk_foo), SerdeErrorCause::UnknownField("foo".to_owned()));
    assert_eq!(classify_serde_error(&unk_bar), SerdeErrorCause::UnknownField("bar".to_owned()));

    // Structured error-payload parity across numeric, string, path, closed-set, and collection raw JSON:
    for doc in [
        "101",
        "0",
        "100",
        r#""a""#,
        r#""A!""#,
        r#""a\\b""#,
        r#""coach""#,
        "[]",
        r#"[{"sku":1,"qty":1},{"sku":1,"qty":2}]"#,
        r#"[{"sku":1,"qty":1},{"sku":2,"qty":2},{"sku":1,"qty":3}]"#,
    ] {
        assert_raw_json_equiv(doc);
    }
    let dup1 =
        serde_json::from_str::<verin_ref::OrderLines>(r#"[{"sku":1,"qty":1},{"sku":1,"qty":2}]"#)
            .unwrap_err();
    let dup2 = serde_json::from_str::<verin_ref::OrderLines>(
        r#"[{"sku":1,"qty":1},{"sku":2,"qty":2},{"sku":1,"qty":3}]"#,
    )
    .unwrap_err();
    assert_eq!(classify_serde_error(&dup1), SerdeErrorCause::CollectionDuplicate(1));
    assert_eq!(classify_serde_error(&dup2), SerdeErrorCause::CollectionDuplicate(2));
}
