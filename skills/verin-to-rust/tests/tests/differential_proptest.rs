//! Tier-1 differential property tests (known-good constructive generators,
//! known-bad / boundary generators, and arbitrary random inputs) proving exact
//! parity between `verin` and standalone Rust code produced via
//! `skills/verin-to-rust/SKILL.md`.

use proptest::prelude::*;
use verin_to_rust_tests::{
    SerdeErrorCause, assert_carrier_equiv, assert_discount_equiv, assert_edit_span_equiv,
    assert_fare_tier_equiv, assert_git_oid_equiv, assert_order_lines_equiv, assert_ports_equiv,
    assert_raw_json_equiv, assert_source_path_equiv, classify_serde_error, fuzz_step, standalone,
    verin_ref,
};

// Shrinking a prop_oneof union can switch arms and replace a short failing
// string with a 40-char Git ID; shrink the drawn string directly by deletion.
#[derive(Debug)]
struct ByDeletion<S>(S);

impl<S: Strategy<Value = String>> Strategy for ByDeletion<S> {
    type Value = String;
    type Tree = StringDeletions;

    fn new_tree(
        &self,
        runner: &mut proptest::test_runner::TestRunner,
    ) -> prop::strategy::NewTree<Self> {
        use prop::strategy::ValueTree as _;
        self.0.new_tree(runner).map(|tree| StringDeletions {
            text: tree.current(),
            index: 0,
            removed: None,
            retry: false,
        })
    }
}

#[derive(Debug)]
struct StringDeletions {
    text: String,
    // Byte offset of the next candidate deletion or the char awaiting rollback.
    index: usize,
    removed: Option<char>,
    retry: bool,
}

impl prop::strategy::ValueTree for StringDeletions {
    type Value = String;

    fn current(&self) -> String {
        self.text.clone()
    }

    fn simplify(&mut self) -> bool {
        // Deleting a later char can unlock an earlier deletion (e.g. removing '/'
        // in "界/a" lets "界" drop without producing an absolute path). Finish the
        // pass before retrying so a required prefix is not re-probed repeatedly.
        self.retry |= self.removed.take().is_some() && self.index != 0;
        if self.index == self.text.len() {
            if !self.retry {
                return false;
            }
            self.index = 0;
            self.retry = false;
        }
        self.removed = Some(self.text.remove(self.index));
        true
    }

    fn complicate(&mut self) -> bool {
        let Some(ch) = self.removed.take() else { return false };
        self.text.insert(self.index, ch);
        self.index += ch.len_utf8();
        true
    }
}

#[test]
fn by_deletion_shrinks_by_whole_characters() {
    use prop::strategy::ValueTree as _;
    use proptest::test_runner::TestRunner;

    let mut tree =
        ByDeletion(Just("界/a".to_owned())).new_tree(&mut TestRunner::deterministic()).unwrap();
    assert_eq!(tree.current(), "界/a");
    assert!(tree.simplify());
    assert_eq!(tree.current(), "/a");
    assert!(tree.complicate());
    assert_eq!(tree.current(), "界/a");
    assert!(!tree.complicate());

    assert!(tree.simplify());
    assert_eq!(tree.current(), "界a");
    assert!(tree.simplify());
    assert_eq!(tree.current(), "界");
    assert!(tree.complicate());
    assert_eq!(tree.current(), "界a");
    assert!(tree.simplify());
    assert_eq!(tree.current(), "a");
    assert!(tree.simplify());
    assert_eq!(tree.current(), "");
    assert!(!tree.simplify());
    assert!(!tree.complicate());
}

#[test]
fn mixed_boundary_string_keeps_a_single_character_path_failure() {
    use proptest::test_runner::{RngAlgorithm, RngSeed, TestError, TestRunner};

    let mut runner = TestRunner::new(ProptestConfig {
        cases: 512,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(101),
        max_shrink_iters: 2048,
        ..ProptestConfig::default()
    });

    // Simulate a reader that uppercases valid paths and verify shrinking reaches "é".
    let result = runner.run(&mixed_boundary_string(), |raw| {
        if verin_ref::SourcePath::try_new(raw.clone()).is_ok() && raw.to_uppercase() != raw {
            return Err(TestCaseError::fail("case changed"));
        }
        Ok(())
    });
    assert_eq!(result, Err(TestError::Fail("case changed".into(), "é".into())));
}

fn mixed_boundary_string() -> impl Strategy<Value = String> {
    let strings = prop_oneof![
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
        // Parse Proptest's default string pattern once per property.
        proptest::string::string_regex(any::<String>()).expect("valid default string pattern"),
    ];
    ByDeletion(strings)
}

fn strings_with_unicode_other() -> impl Strategy<Value = String> {
    proptest::string::string_regex(r"(?s:.*\p{C}.*)").expect("valid Unicode pattern")
}

#[test]
fn unicode_other_reaches_mixed_newlines_and_supplementary_private_use() {
    use prop::strategy::ValueTree as _;
    use proptest::test_runner::{RngAlgorithm, RngSeed, TestRunner};

    let mut runner = TestRunner::new(ProptestConfig {
        cases: 512,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(42),
        ..ProptestConfig::default()
    });
    let strings = strings_with_unicode_other();
    let mut mixed_newline = false;
    let mut private_use = false;
    for _ in 0..runner.config().cases {
        let text = strings.new_tree(&mut runner).unwrap().current();
        mixed_newline |= text.contains('\n') && text.contains(|c| c != '\n');
        private_use |=
            text.contains(|c| matches!(c, '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'));
    }
    assert!(mixed_newline);
    assert!(private_use);
}

fn edit_span_inputs() -> impl Strategy<Value = (usize, usize, bool)> {
    let point = || prop_oneof![0usize..20, any::<usize>()];
    (point(), point(), any::<bool>(), 0u8..10).prop_map(|(start, end, extra_key, relation)| {
        // Keep half the draws independent; pair the rest near the larger endpoint so
        // equal, adjacent, and usize::MAX spans occur regularly at large coordinates.
        let lower = start.max(end).min(usize::MAX - 1);
        let upper = match relation {
            0 => lower,
            1 | 2 => lower + 1,
            3 | 4 => usize::MAX,
            _ => return (start, end, extra_key),
        };
        if start < end { (lower, upper, extra_key) } else { (upper, lower, extra_key) }
    })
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
    fn diff_carrier_code_known_good_bad_and_random(raw in mixed_boundary_string()) {
        assert_carrier_equiv(&raw);
    }

    #[test]
    fn diff_git_oid_known_good_bad_and_random(raw in mixed_boundary_string()) {
        assert_git_oid_equiv(&raw);
    }

    #[test]
    fn diff_source_path_known_good_bad_and_random(raw in mixed_boundary_string()) {
        assert_source_path_equiv(&raw);
        let reference =
            serde_json::from_value::<verin_ref::SourcePath>(serde_json::Value::String(raw.clone()))
                .map_err(|e| classify_serde_error(&e));
        let owned = read_source_path_string(raw);
        prop_assert_eq!(owned.as_deref(), reference.as_ref().map(AsRef::<str>::as_ref));
    }

    #[test]
    fn diff_fare_tier_and_total_map(
        raw in mixed_boundary_string(),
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
        (start, end, extra_key) in edit_span_inputs(),
    ) {
        let json = if extra_key {
            format!(r#"{{"start":{start},"end":{end},"extra":1}}"#)
        } else {
            format!(r#"{{"end":{end},"start":{start}}}"#)
        };
        assert_edit_span_equiv(start, end, &json);
        assert_compact_endpoints(start, end);
    }

    #[test]
    fn diff_edit_span_json_field_order(
        fields in prop::collection::vec(
            (prop::sample::select(&["start", "end"]), any::<usize>()),
            1..=4,
        ),
    ) {
        // Build raw JSON directly so duplicate keys are preserved verbatim.
        let entries = fields
            .iter()
            .map(|(key, value)| format!(r#""{key}":{value}"#))
            .collect::<Vec<_>>();
        let doc = format!("{{{}}}", entries.join(","));
        let expected = expected_edit_span(&fields);
        prop_assert_eq!(parse_edit_span_map(&doc), expected);
    }

    #[test]
    fn diff_random_raw_bytes_via_fuzz_entrypoint(data in prop::collection::vec(any::<u8>(), 0..=160)) {
        fuzz_step(&data);
    }

    // Proptest's default string pattern excludes Unicode Other. Exercise it at any position.
    #[test]
    fn diff_strings_with_unicode_other(
        raw in strings_with_unicode_other(),
    ) {
        assert_carrier_equiv(&raw);
        assert_git_oid_equiv(&raw);
        assert_source_path_equiv(&raw);
        assert_fare_tier_equiv(&raw, (100, 300, 900));
    }
}

fn edit_span_key_error(key: &str) -> SerdeErrorCause {
    let doc = serde_json::json!({(key): 0}).to_string();
    let error = serde_json::from_str::<standalone::EditSpan>(&doc).unwrap_err();
    classify_serde_error(&error)
}

// Every draw exercises the targeted edge case directly, so 32 cases suffice.
proptest! {
    #![proptest_config(ProptestConfig {
        cases: 32,
        // Shrinking a 64-digit ID can exhaust the default budget before shrinking the offset.
        // Shrinking 67 independent four-byte scalars can exceed 1,200 steps.
        max_shrink_iters: 2048,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn diff_carrier_code_json_character_cap(
        code in any::<verin_ref::CarrierCode>(),
        split in any::<prop::sample::Index>(),
        whitespace in proptest::string::string_regex(r"\s{66}").expect("valid whitespace pattern"),
    ) {
        let lower = code.as_ref().to_ascii_lowercase();
        let padded_json = |len: usize| {
            let padding = len - lower.len();
            let left = split.index(padding + 1);
            let mut spaces = whitespace.chars();
            let mut raw = String::new();
            raw.extend(spaces.by_ref().take(left));
            raw.push_str(&lower);
            raw.extend(spaces.take(padding - left));
            serde_json::to_string(&raw).unwrap()
        };

        let accepted = serde_json::from_str::<standalone::CarrierCode>(&padded_json(67)).unwrap();
        prop_assert_eq!(accepted.as_str(), code.as_ref());
        prop_assert_eq!(
            serde_json::to_string(&accepted).unwrap(),
            serde_json::to_string(code.as_ref()).unwrap(),
        );

        let error = serde_json::from_str::<standalone::CarrierCode>(&padded_json(68)).unwrap_err();
        prop_assert_eq!(classify_serde_error(&error), SerdeErrorCause::StringCharCap);
    }

    #[test]
    fn diff_carrier_code_json_byte_limit(
        chars in prop::collection::vec(prop::char::range('\u{10000}', char::MAX), 67),
    ) {
        let rejection = |raw: &str| {
            let wire = serde_json::to_string(raw).unwrap();
            let error = serde_json::from_str::<standalone::CarrierCode>(&wire).unwrap_err();
            classify_serde_error(&error)
        };
        // 67 four-byte scalars reach 268 bytes where domain validation still runs.
        let mut raw: String = chars.into_iter().collect();
        prop_assert_eq!(rejection(&raw), SerdeErrorCause::CharLen(67));
        raw.push('x');
        prop_assert_eq!(rejection(&raw), SerdeErrorCause::StringCharCap);
    }

    #[test]
    fn diff_git_oid_reports_invalid_low_digit(
        id in any::<verin_ref::GitTreeId>(),
        ch in prop::char::ranges(vec!['\0'..='/', ':'..='`', 'g'..=char::MAX].into()),
        slot in any::<prop::sample::Index>(),
    ) {
        let mut raw = id.as_ref().to_owned();
        let width = ch.len_utf8();
        // Replace exactly enough ASCII digits to preserve byte length, starting at an odd offset.
        let low_digits = (raw.len() - width).div_ceil(2);
        let byte_offset = 2 * slot.index(low_digits) + 1;
        raw.replace_range(byte_offset..byte_offset + width, &ch.to_string());
        prop_assert_eq!(
            standalone::GitTreeId::try_new(&raw),
            Err(standalone::GitTreeIdError::InvalidChar { byte_offset, ch }),
        );
    }

    #[test]
    fn diff_edit_span_json_key_byte_limit(
        wide in prop::char::range('\u{80}', char::MAX),
        // Mix arbitrary text with multibyte-dense keys so bytes exceed chars.
        chars in prop_oneof![
            prop::collection::vec(any::<char>(), 0..=62),
            prop::collection::vec(prop::char::range('\u{80}', char::MAX), 0..=15),
        ],
        slot in any::<prop::sample::Index>(),
        fill in prop::char::range('\0', '\x7f'),
        extra in prop::char::range('\0', '\x7f'),
    ) {
        // Reserve room for one multibyte scalar so 65 bytes fits within <= 64 chars.
        let budget = 64 - wide.len_utf8();
        let mut key = String::new();
        for ch in chars {
            if key.len() + ch.len_utf8() > budget {
                break;
            }
            key.push(ch);
        }
        key.extend(std::iter::repeat_n(fill, budget - key.len()));
        let index = slot.index(key.chars().count() + 1);
        let at = key.char_indices().nth(index).map_or(key.len(), |(i, _)| i);
        key.insert(at, wide);
        let over = format!("{key}{extra}");
        let truncated = format!("{}...", &over[..over.floor_char_boundary(61)]);
        prop_assert_eq!(edit_span_key_error(&key), SerdeErrorCause::UnknownField(key));
        prop_assert_eq!(edit_span_key_error(&over), SerdeErrorCause::UnknownField(truncated));
    }

    #[test]
    fn diff_order_lines_distinct_skus_can_share_quantity(
        sku in any::<u16>(),
        offset in 1u16..=u16::MAX,
        qty in any::<u16>(),
    ) {
        // Nonzero offset guarantees distinct SKUs even across wrapping addition.
        assert_order_lines_equiv(&[(sku, qty), (sku.wrapping_add(offset), qty)]);
    }
}

struct CompactSpan<'a>(&'a [usize]);

impl<'de> serde::Deserializer<'de> for CompactSpan<'_> {
    type Error = serde_json::Error;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: serde::de::Visitor<'de>>(
        self,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        // Keep trailing elements in the sequence so the visitor checks exact arity.
        visitor.visit_seq(serde::de::value::SeqDeserializer::new(self.0.iter().copied()))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
}

fn read_compact_span(fields: &[usize]) -> Result<(usize, usize), SerdeErrorCause> {
    use serde::Deserialize as _;

    let reference = verin_ref::EditSpan::deserialize(CompactSpan(fields))
        .map(|span| (*span.start(), *span.end()))
        .map_err(|error| classify_serde_error(&error));
    let actual = standalone::EditSpan::deserialize(CompactSpan(fields))
        .map(|span| (span.start(), span.end()))
        .map_err(|error| classify_serde_error(&error));
    assert_eq!(actual, reference, "compact fields {fields:?}");
    actual
}

#[test]
fn edit_span_compact_sequence_shape() {
    use SerdeErrorCause::{EditSpanInvariant, InvalidLength, TooManyValues};

    assert_eq!(read_compact_span(&[2, 5]), Ok((2, 5)));
    assert_eq!(read_compact_span(&[2, 2]), Err(EditSpanInvariant));
    assert_eq!(read_compact_span(&[5, 2]), Err(EditSpanInvariant));
    assert_eq!(read_compact_span(&[]), Err(InvalidLength(0)));
    assert_eq!(read_compact_span(&[0]), Err(InvalidLength(1)));
    assert_eq!(read_compact_span(&[2, 5, 7]), Err(TooManyValues));
    assert_eq!(read_compact_span(&[2, 2, 7]), Err(TooManyValues));
    assert_eq!(read_compact_span(&[5, 2, 0, 1]), Err(TooManyValues));
}

fn assert_compact_endpoints(start: usize, end: usize) {
    let expected = (start < end).then_some((start, end)).ok_or(SerdeErrorCause::EditSpanInvariant);
    assert_eq!(read_compact_span(&[start, end]), expected);
}

#[test]
fn edit_span_large_endpoints() {
    let high = usize::from(u16::MAX) + 1;
    for (start, end) in [
        (high, high),
        (high, high + 1),
        (high + 1, high),
        (0, usize::MAX),
        (usize::MAX, 0),
        (usize::MAX - 1, usize::MAX),
        (usize::MAX, usize::MAX - 1),
        (usize::MAX, usize::MAX),
    ] {
        let reversed = format!(r#"{{"end":{end},"start":{start}}}"#);
        assert_edit_span_equiv(start, end, &reversed);
        assert_compact_endpoints(start, end);
    }
}

fn parse_edit_span_map(doc: &str) -> Result<(usize, usize), SerdeErrorCause> {
    serde_json::from_str::<standalone::EditSpan>(doc)
        .map(|span| (span.start(), span.end()))
        .map_err(|error| classify_serde_error(&error))
}

fn expected_edit_span(fields: &[(&str, usize)]) -> Result<(usize, usize), SerdeErrorCause> {
    for (index, &(key, _)) in fields.iter().enumerate() {
        if fields[..index].iter().any(|&(prior, _)| prior == key) {
            return Err(SerdeErrorCause::DuplicateField(key.to_owned()));
        }
    }

    let endpoint = |name: &str| {
        fields
            .iter()
            .find_map(|&(key, value)| (key == name).then_some(value))
            .ok_or_else(|| SerdeErrorCause::MissingField(name.to_owned()))
    };
    let start = endpoint("start")?;
    let end = endpoint("end")?;
    if start < end { Ok((start, end)) } else { Err(SerdeErrorCause::EditSpanInvariant) }
}

#[test]
fn edit_span_json_field_error_priority() {
    use SerdeErrorCause::{DuplicateField, MissingField};

    assert_eq!(parse_edit_span_map("{}"), Err(MissingField("start".into())));
    assert_eq!(parse_edit_span_map(r#"{"end":1}"#), Err(MissingField("start".into())));
    assert_eq!(parse_edit_span_map(r#"{"start":0}"#), Err(MissingField("end".into())));
    assert_eq!(parse_edit_span_map(r#"{"end":5,"start":2}"#), Ok((2, 5)));
    assert_eq!(
        parse_edit_span_map(r#"{"start":0,"end":1,"end":false}"#),
        Err(DuplicateField("end".into()))
    );
}

#[test]
fn edit_span_json_key_distinguishes_byte_and_character_counts() {
    let key = "é".repeat(32);
    let over = format!("{key}x");
    let truncated = format!("{}...", "é".repeat(30));
    assert_eq!(edit_span_key_error(&key), SerdeErrorCause::UnknownField(key));
    assert_eq!(edit_span_key_error(&over), SerdeErrorCause::UnknownField(truncated));

    let escaped = "界".repeat(20) + "\"\\n`";
    assert_eq!(edit_span_key_error(&escaped), SerdeErrorCause::UnknownField(escaped));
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

    let at_cap = format!(r#""{}LH""#, " ".repeat(65));
    let accepted = serde_json::from_str::<standalone::CarrierCode>(&at_cap).unwrap();
    assert_eq!(serde_json::to_string(&accepted).unwrap(), r#""LH""#);
    let over_cap = format!(r#""{}LH""#, " ".repeat(66));
    let error = serde_json::from_str::<standalone::CarrierCode>(&over_cap).unwrap_err();
    assert_eq!(classify_serde_error(&error), SerdeErrorCause::StringCharCap);

    let at_byte_limit = serde_json::to_string(&"🪐".repeat(67)).unwrap();
    let error = serde_json::from_str::<standalone::CarrierCode>(&at_byte_limit).unwrap_err();
    assert_eq!(classify_serde_error(&error), SerdeErrorCause::CharLen(67));

    let mut oid = "0".repeat(40);
    oid.replace_range(1..2, "G");
    assert_eq!(
        standalone::GitTreeId::try_new(&oid),
        Err(standalone::GitTreeIdError::InvalidChar { byte_offset: 1, ch: 'G' }),
    );

    // Singleton order has an empty tail but is still non-empty.
    assert_order_lines_equiv(&[(1, 10)]);

    // Middle-element parity on multi-item OrderLines:
    assert_order_lines_equiv(&[(1, 10), (2, 20), (3, 30)]);
    assert_raw_json_equiv(r#"[{"sku":1,"qty":10},{"sku":2,"qty":20},{"sku":3,"qty":30}]"#);

    // Externally-tagged unit enum objects (accepted by #[derive(Deserialize)], rejected by verin):
    assert_raw_json_equiv(r#"{"economy":null}"#);
    assert_raw_json_equiv(r#"{"business":null}"#);
    assert_raw_json_equiv(r#"{"first":null}"#);

    // Oversized OrderLines with invalid 9th element aborts with CollectionLen(9) without decoding it:
    let nine_with_bad_tail = r#"[{"sku":1,"qty":1},{"sku":2,"qty":1},{"sku":3,"qty":1},{"sku":4,"qty":1},{"sku":5,"qty":1},{"sku":6,"qty":1},{"sku":7,"qty":1},{"sku":8,"qty":1},"bad"]"#;
    assert_raw_json_equiv(nine_with_bad_tail);
    let seq_err =
        serde_json::from_str::<verin_to_rust_tests::standalone::OrderLines>(nine_with_bad_tail)
            .expect_err("9th element must abort with CollectionLen(9) before LineItem decode");
    assert_eq!(classify_serde_error(&seq_err), SerdeErrorCause::CollectionLen(9));

    // Oversized EditSpan key reports bounded unknown_field (distinct from SeqIngressCap/StringCharCap):
    let huge_key = format!(r#"{{"{}":1}}"#, "k".repeat(200));
    assert_raw_json_equiv(&huge_key);
    let key_err = serde_json::from_str::<standalone::EditSpan>(&huge_key).unwrap_err();
    let expected_key = SerdeErrorCause::UnknownField(format!("{}...", "k".repeat(61)));
    assert_eq!(classify_serde_error(&key_err), expected_key);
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

#[test]
fn classifier_preserves_delimiter_bearing_unexpected_payloads() {
    // Quote-aware `InvalidType` / `InvalidValue` preserves complete unexpected payload even
    // when it contains `, expected `, escaped quotes, or location-like suffixes.
    let del_a = serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":"x, expected A","end":2}"#)
        .unwrap_err();
    let del_b = serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":"x, expected B","end":2}"#)
        .unwrap_err();
    let del_nested = serde_json::from_str::<verin_ref::EditSpan>(
        r#"{"start":"x, expected A, expected B","end":2}"#,
    )
    .unwrap_err();
    let del_escaped =
        serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":"x\" , expected A","end":2}"#)
            .unwrap_err();
    let del_loc =
        serde_json::from_str::<verin_ref::EditSpan>(r#"{"start":"x at line 1 column 2","end":2}"#)
            .unwrap_err();
    assert_eq!(
        classify_serde_error(&del_a),
        SerdeErrorCause::InvalidType(r#"string "x, expected A""#.to_owned())
    );
    assert_eq!(
        classify_serde_error(&del_b),
        SerdeErrorCause::InvalidType(r#"string "x, expected B""#.to_owned())
    );
    assert_ne!(classify_serde_error(&del_a), classify_serde_error(&del_b));
    assert_eq!(
        classify_serde_error(&del_nested),
        SerdeErrorCause::InvalidType(r#"string "x, expected A, expected B""#.to_owned())
    );
    assert_eq!(
        classify_serde_error(&del_escaped),
        SerdeErrorCause::InvalidType(r#"string "x\" , expected A""#.to_owned())
    );
    assert_eq!(
        classify_serde_error(&del_loc),
        SerdeErrorCause::InvalidType(r#"string "x at line 1 column 2""#.to_owned())
    );
}

#[test]
fn git_tree_id_mixed_width_ord_parity() {
    // Mixed-width `GitTreeId` `Ord` parity across both directions and shared prefixes.
    let sha1_high = "ff".repeat(20);
    let sha256_low = "00".repeat(32);
    let sha1_prefix = "a".repeat(40);
    let sha256_prefix = "a".repeat(64);
    let pairs = [
        (&sha1_high, &sha256_low),
        (&sha256_low, &sha1_high),
        (&sha1_prefix, &sha256_prefix),
        (&sha256_prefix, &sha1_prefix),
    ];
    for (lhs, rhs) in pairs {
        let vl = verin_ref::GitTreeId::try_new((*lhs).clone()).unwrap();
        let vr = verin_ref::GitTreeId::try_new((*rhs).clone()).unwrap();
        let sl = standalone::GitTreeId::try_new(lhs).unwrap();
        let sr = standalone::GitTreeId::try_new(rhs).unwrap();
        assert_eq!(vl.cmp(&vr), sl.cmp(&sr), "Ord mismatch on ({lhs}, {rhs})");
        assert_eq!(vl.partial_cmp(&vr), sl.partial_cmp(&sr));
    }
}

struct ModeCheckingSerializer {
    human_readable: bool,
    // Compare the calls made by the reference and port in each mode.
    tokens: Vec<Token>,
}

#[derive(Debug, PartialEq)]
enum Token {
    Seq(Option<usize>),
    Element(serde_json::Value),
    Map(Option<usize>),
    Struct(&'static str, usize),
    Key(serde_json::Value),
    Value(serde_json::Value),
    Field(&'static str, serde_json::Value),
    End,
}

#[derive(Debug)]
struct SerErr(String);
impl core::fmt::Display for SerErr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}
impl core::error::Error for SerErr {}
impl serde::ser::Error for SerErr {
    fn custom<T: core::fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct MapRec<'a>(&'a mut ModeCheckingSerializer);
impl serde::ser::SerializeMap for MapRec<'_> {
    type Ok = ();
    type Error = SerErr;
    fn serialize_key<T: ?Sized + serde::Serialize>(&mut self, key: &T) -> Result<(), SerErr> {
        self.0.tokens.push(Token::Key(serde_json::to_value(key).unwrap()));
        Ok(())
    }
    fn serialize_value<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<(), SerErr> {
        self.0.tokens.push(Token::Value(serde_json::to_value(value).unwrap()));
        Ok(())
    }
    fn end(self) -> Result<(), SerErr> {
        self.0.tokens.push(Token::End);
        Ok(())
    }
}

struct StructRec<'a>(&'a mut ModeCheckingSerializer);
impl serde::ser::SerializeStruct for StructRec<'_> {
    type Ok = ();
    type Error = SerErr;
    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SerErr> {
        self.0.tokens.push(Token::Field(key, serde_json::to_value(value).unwrap()));
        Ok(())
    }
    fn end(self) -> Result<(), SerErr> {
        self.0.tokens.push(Token::End);
        Ok(())
    }
}

impl<'a> serde::Serializer for &'a mut ModeCheckingSerializer {
    type Ok = ();
    type Error = SerErr;
    type SerializeSeq = Self;
    type SerializeTuple = serde::ser::Impossible<(), SerErr>;
    type SerializeTupleStruct = serde::ser::Impossible<(), SerErr>;
    type SerializeTupleVariant = serde::ser::Impossible<(), SerErr>;
    type SerializeMap = MapRec<'a>;
    type SerializeStruct = StructRec<'a>;
    type SerializeStructVariant = serde::ser::Impossible<(), SerErr>;

    fn is_human_readable(&self) -> bool {
        self.human_readable
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, SerErr> {
        self.tokens.push(Token::Map(len));
        Ok(MapRec(self))
    }
    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, SerErr> {
        self.tokens.push(Token::Struct(name, len));
        Ok(StructRec(self))
    }
    fn serialize_bool(self, _: bool) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_i8(self, _: i8) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_i16(self, _: i16) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_i32(self, _: i32) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_i64(self, _: i64) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_u8(self, _: u8) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_u16(self, _: u16) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_u32(self, _: u32) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_u64(self, _: u64) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_f32(self, _: f32) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_f64(self, _: f64) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_char(self, _: char) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_str(self, _: &str) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_none(self) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_some<T: ?Sized + serde::Serialize>(self, _: &T) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_unit(self) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
        self,
        _: &'static str,
        _: &T,
    ) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<(), SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, SerErr> {
        self.tokens.push(Token::Seq(len));
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, SerErr> {
        Err(SerErr("unexpected".to_owned()))
    }
}

impl serde::ser::SerializeSeq for &mut ModeCheckingSerializer {
    type Ok = ();
    type Error = SerErr;
    fn serialize_element<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<(), SerErr> {
        self.tokens.push(Token::Element(serde_json::to_value(value).unwrap()));
        Ok(())
    }
    fn end(self) -> Result<(), SerErr> {
        self.tokens.push(Token::End);
        Ok(())
    }
}

mod serialize {
    use super::{ModeCheckingSerializer, Token, standalone, verin_ref};
    use proptest::test_runner::{Config, TestRunner};
    use serde::Serialize;
    use serde_json::json;

    fn runner() -> TestRunner {
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    fn record(value: &impl Serialize, human_readable: bool) -> Vec<Token> {
        let mut serializer = ModeCheckingSerializer { human_readable, tokens: Vec::new() };
        value.serialize(&mut serializer).unwrap();
        serializer.tokens
    }

    fn span(start: usize, end: usize) {
        let reference = verin_ref::EditSpan::try_new(start, end).unwrap();
        let port = standalone::EditSpan::try_new(start, end).unwrap();
        let map = [
            Token::Map(Some(2)),
            Token::Key(json!("start")),
            Token::Value(json!(start)),
            Token::Key(json!("end")),
            Token::Value(json!(end)),
            Token::End,
        ];
        let compact = [
            Token::Struct("EditSpan", 2),
            Token::Field("start", json!(start)),
            Token::Field("end", json!(end)),
            Token::End,
        ];
        assert_eq!(record(&reference, true), map);
        assert_eq!(record(&port, true), map);
        assert_eq!(record(&reference, false), compact);
        assert_eq!(record(&port, false), compact);
    }

    #[test]
    fn span_modes_and_fields() {
        span(4, 6);
    }

    #[test]
    fn span_preserves_both_endpoints() {
        runner()
            .run(&(0..=usize::MAX / 2, 1..=usize::MAX / 2), |(start, width)| {
                span(start, start + width);
                Ok(())
            })
            .unwrap();
    }

    fn lines(sku: u16, quantities: &[u16]) {
        let mut expected = vec![Token::Seq(Some(quantities.len()))];
        let mut reference_items = Vec::new();
        let mut items = Vec::new();
        for (offset, &qty) in (0u16..).zip(quantities) {
            let sku = sku.wrapping_add(offset);
            expected.push(Token::Element(json!({"sku": sku, "qty": qty})));
            items.push(standalone::LineItem { sku, qty });
            reference_items.push(verin_ref::LineItem { sku, qty });
        }
        expected.push(Token::End);
        let reference = verin_ref::OrderLines::try_new(reference_items).unwrap();
        let order = standalone::OrderLines::try_new(items).unwrap();
        for human_readable in [false, true] {
            assert_eq!(record(&reference, human_readable), expected);
            assert_eq!(record(&order, human_readable), expected);
        }
    }

    #[test]
    fn order_lines_header_and_items() {
        let quantities = [10, 20, 30, 40, 50, 60, 70, 80];
        for n in 1..=8 {
            lines(1, &quantities[..n]);
        }
    }

    #[test]
    fn order_lines_preserve_quantities() {
        use proptest::prelude::*;
        runner()
            .run(
                &(any::<u16>(), prop::collection::vec(any::<u16>(), 1..=8)),
                |(sku, quantities)| {
                    lines(sku, &quantities);
                    Ok(())
                },
            )
            .unwrap();
    }
}

#[derive(Debug)]
struct BytesDeErr(String);
impl std::fmt::Display for BytesDeErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for BytesDeErr {}
impl serde::de::Error for BytesDeErr {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct RawBytesDeserializer<'a>(&'a [u8]);
impl<'de> serde::Deserializer<'de> for RawBytesDeserializer<'de> {
    type Error = BytesDeErr;
    fn deserialize_any<V: serde::de::Visitor<'de>>(
        self,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_bytes(self.0)
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

#[test]
fn order_lines_sequence_error_priority_parity() {
    // 1. Duplicate followed by a boolean inside the cap reports the element type error.
    let dup_then_bool = r#"[{"sku":1,"qty":1},{"sku":1,"qty":2},true]"#;
    assert_raw_json_equiv(dup_then_bool);
    let dup_bool_v = serde_json::from_str::<verin_ref::OrderLines>(dup_then_bool).unwrap_err();
    let dup_bool_s = serde_json::from_str::<standalone::OrderLines>(dup_then_bool).unwrap_err();
    assert_eq!(
        classify_serde_error(&dup_bool_v),
        SerdeErrorCause::InvalidType("boolean `true`".to_owned())
    );
    assert_eq!(classify_serde_error(&dup_bool_v), classify_serde_error(&dup_bool_s));

    // 2. Extra (MAX + 1)-th item reports CollectionLen(9) without decoding excess items.
    let nine_with_dup = r#"[{"sku":1,"qty":1},{"sku":1,"qty":2},{"sku":3,"qty":1},{"sku":4,"qty":1},{"sku":5,"qty":1},{"sku":6,"qty":1},{"sku":7,"qty":1},{"sku":8,"qty":1},{"sku":9,"qty":1}]"#;
    assert_raw_json_equiv(nine_with_dup);
    let cap_v = serde_json::from_str::<verin_ref::OrderLines>(nine_with_dup).unwrap_err();
    let cap_s = serde_json::from_str::<standalone::OrderLines>(nine_with_dup).unwrap_err();
    assert_eq!(classify_serde_error(&cap_v), SerdeErrorCause::CollectionLen(9));
    assert_eq!(classify_serde_error(&cap_v), classify_serde_error(&cap_s));

    // The item past the cap is not decoded, so malformed text inside it is ignored.
    let cut_ninth = nine_with_dup.replace(r#"{"sku":9,"qty":1}]"#, "{");
    assert_raw_json_equiv(&cut_ninth);
    let cut_v = serde_json::from_str::<verin_ref::OrderLines>(&cut_ninth).unwrap_err();
    let cut_s = serde_json::from_str::<standalone::OrderLines>(&cut_ninth).unwrap_err();
    assert_eq!(classify_serde_error(&cut_v), SerdeErrorCause::CollectionLen(9));
    assert_eq!(classify_serde_error(&cut_s), SerdeErrorCause::CollectionLen(9));

    // 3. Complete duplicate pair within the cap reports the post-decode duplicate index.
    let dup_pair = r#"[{"sku":7,"qty":1},{"sku":7,"qty":2}]"#;
    assert_raw_json_equiv(dup_pair);
    let dup_pair_v = serde_json::from_str::<verin_ref::OrderLines>(dup_pair).unwrap_err();
    let dup_pair_s = serde_json::from_str::<standalone::OrderLines>(dup_pair).unwrap_err();
    assert!(
        dup_pair_v.to_string().to_ascii_lowercase().contains("duplicate")
            && dup_pair_v.to_string().contains('1'),
        "unexpected verin error: {dup_pair_v}"
    );
    assert!(
        dup_pair_s.to_string().to_ascii_lowercase().contains("duplicate")
            && dup_pair_s.to_string().contains('1'),
        "unexpected standalone error: {dup_pair_s}"
    );
}

fn read_source_path_string(raw: String) -> Result<String, SerdeErrorCause> {
    use serde::Deserialize as _;

    // Borrowing exercises visit_str; consuming exercises visit_string.
    let token = serde_json::Value::String(raw);
    let borrowed =
        standalone::SourcePath::deserialize(&token).map_err(|e| classify_serde_error(&e));
    let owned = standalone::SourcePath::deserialize(token).map_err(|e| classify_serde_error(&e));
    assert_eq!(owned, borrowed);
    owned.map(String::from)
}

#[test]
fn source_path_string_ownership_preserves_results() {
    let path = " Src/界.TxT ";
    assert_eq!(read_source_path_string(path.to_owned()).as_deref(), Ok(path));
    assert_eq!(
        read_source_path_string("src/../lib.rs".to_owned()),
        Err(SerdeErrorCause::PathParentSegment),
    );
    assert_eq!(
        read_source_path_string("界\t".to_owned()),
        Err(SerdeErrorCause::PathForbiddenByte { byte_offset: 3, byte: b'\t' }),
    );
}

fn read_bytes<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    T::deserialize(RawBytesDeserializer(bytes)).map_err(|err| err.0)
}

/// Reads an `EditSpan` whose map keys are delivered as byte slices.
fn read_span<T: serde::de::DeserializeOwned>(names: [&[u8]; 2]) -> Result<T, String> {
    use serde::de::value::{BytesDeserializer, Error, MapDeserializer};

    let entries = names.into_iter().map(BytesDeserializer::<Error>::new).zip([1_usize, 5]);
    T::deserialize(MapDeserializer::new(entries)).map_err(|err| err.to_string())
}

#[test]
fn text_readers_read_byte_tokens_as_text() {
    assert_eq!(read_bytes(b"economy"), Ok(verin_ref::FareTier::Economy));
    assert_eq!(read_bytes(b"economy"), Ok(standalone::FareTier::Economy));
    let code = read_bytes::<verin_ref::CarrierCode>(b" ac ").unwrap();
    assert_eq!(code.as_ref(), "AC");
    let code = read_bytes::<standalone::CarrierCode>(b" ac ").unwrap();
    assert_eq!(code.as_str(), "AC");
    let id = "0".repeat(40);
    let read = read_bytes::<verin_ref::GitTreeId>(id.as_bytes()).unwrap();
    assert_eq!(read.as_ref(), id);
    let read = read_bytes::<standalone::GitTreeId>(id.as_bytes()).unwrap();
    assert_eq!(read.to_string(), id);
    let names: [&[u8]; 2] = [b"start", b"end"];
    assert_eq!(read_span(names), Ok(verin_ref::EditSpan::try_new(1, 5).unwrap()));
    assert_eq!(read_span(names), Ok(standalone::EditSpan::try_new(1, 5).unwrap()));
}

#[test]
fn text_readers_refuse_the_same_byte_tokens() {
    fn errors<V, S>(bytes: &[u8]) -> [String; 2]
    where
        V: serde::de::DeserializeOwned + std::fmt::Debug,
        S: serde::de::DeserializeOwned + std::fmt::Debug,
    {
        [read_bytes::<V>(bytes).unwrap_err(), read_bytes::<S>(bytes).unwrap_err()]
    }
    let not_text = [
        errors::<verin_ref::FareTier, standalone::FareTier>(b"\xff"),
        errors::<verin_ref::CarrierCode, standalone::CarrierCode>(b"\xff"),
        errors::<verin_ref::GitTreeId, standalone::GitTreeId>(b"\xff"),
        [
            read_span::<verin_ref::EditSpan>([b"start", b"\xff"]).unwrap_err(),
            read_span::<standalone::EditSpan>([b"start", b"\xff"]).unwrap_err(),
        ],
    ];
    let too_long = [
        errors::<verin_ref::CarrierCode, standalone::CarrierCode>(&[b'a'; 68]),
        errors::<verin_ref::GitTreeId, standalone::GitTreeId>(&[b'0'; 129]),
    ];
    let near_over_oid = errors::<verin_ref::GitTreeId, standalone::GitTreeId>(&[b'0'; 65]);
    let over_wire_tier = errors::<verin_ref::FareTier, standalone::FareTier>(&[b'a'; 9]);
    let over_key_span = [
        read_span::<verin_ref::EditSpan>([b"start", &[b'a'; 65]]).unwrap_err(),
        read_span::<standalone::EditSpan>([b"start", &[b'a'; 65]]).unwrap_err(),
    ];

    for error in not_text.as_flattened() {
        assert!(error.starts_with("invalid value: byte array"), "{error}");
    }
    for error in too_long.as_flattened() {
        assert!(error.contains("ingress cap"), "{error}");
    }
    for error in &near_over_oid {
        assert!(error.contains("65"), "{error}");
    }
    for error in &over_wire_tier {
        assert_eq!(error, r#"unrecognized closed-set wire value "aaaaaaaaa""#);
    }
    for error in &over_key_span {
        assert_eq!(
            error,
            &format!("unknown field `{}...`, expected `start` or `end`", "a".repeat(61))
        );
    }

    // Valid UTF-8 prefixes past the cap followed by an invalid UTF-8 tail truncate cleanly.
    let mut tier_tail_bad = vec![b'a'; 263];
    tier_tail_bad.push(0xff);
    let tier_trunc =
        format!("unrecognized closed-set wire value {:?}... (truncated)", "a".repeat(64));
    for error in errors::<verin_ref::FareTier, standalone::FareTier>(&tier_tail_bad) {
        assert_eq!(error, tier_trunc);
    }
    let mut span_tail_bad = vec![b'a'; 64];
    span_tail_bad.push(0xff);
    let span_trunc = format!("unknown field `{}...`, expected `start` or `end`", "a".repeat(61));
    for error in [
        read_span::<verin_ref::EditSpan>([b"start", &span_tail_bad]).unwrap_err(),
        read_span::<standalone::EditSpan>([b"start", &span_tail_bad]).unwrap_err(),
    ] {
        assert_eq!(error, span_trunc);
    }
}

#[test]
fn source_path_reads_byte_tokens_as_text_and_preserves_roundtrip_sizes() {
    use serde::Deserialize as _;

    let read = |bytes| {
        let verin = verin_ref::SourcePath::deserialize(RawBytesDeserializer(bytes));
        let standalone = standalone::SourcePath::deserialize(RawBytesDeserializer(bytes));
        (
            verin.map(|path| path.as_ref().to_owned()).map_err(|err| err.0),
            standalone.map(String::from).map_err(|err| err.0),
        )
    };

    // Both accept UTF-8 byte tokens as text and apply path validation.
    let path = Ok("src/lib.rs".to_owned());
    assert_eq!(read(b"src/lib.rs"), (path.clone(), path));
    let (v_parent, s_parent) = read(b"src/../lib.rs");
    assert!(v_parent.unwrap_err().contains("`..`"));
    assert!(s_parent.unwrap_err().contains("`..`"));

    // Invalid UTF-8 byte tokens are rejected by both.
    let (v_bad, s_bad) = read(&[0xff, 0xfe]);
    assert!(v_bad.unwrap_err().starts_with("invalid value: byte array"));
    assert!(s_bad.unwrap_err().starts_with("invalid value: byte array"));

    // Valid string round-trip parity across four representative path sizes.
    for target_len in [8_usize, 64, 512, 4096] {
        let mut path = String::with_capacity(target_len);
        while path.len() + 2 <= target_len {
            if !path.is_empty() {
                path.push('/');
            }
            path.push('a');
        }
        while path.len() < target_len {
            path.push('b');
        }
        assert_eq!(path.len(), target_len);
        assert_source_path_equiv(&path);
        let vp = verin_ref::SourcePath::try_new(path.clone()).unwrap();
        let sp = standalone::SourcePath::try_new(path).unwrap();
        let vj = serde_json::to_string(&vp).unwrap();
        let sj = serde_json::to_string(&sp).unwrap();
        assert_eq!(vj, sj);
        assert_eq!(serde_json::from_str::<verin_ref::SourcePath>(&vj).unwrap(), vp);
        assert_eq!(serde_json::from_str::<standalone::SourcePath>(&sj).unwrap(), sp);
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn diff_git_tree_id_ord_parity(
        a in any::<verin_ref::GitTreeId>(),
        b in any::<verin_ref::GitTreeId>(),
    ) {
        let sa = standalone::GitTreeId::try_new(a.as_ref()).unwrap();
        let sb = standalone::GitTreeId::try_new(b.as_ref()).unwrap();
        prop_assert_eq!(a.cmp(&b), sa.cmp(&sb));
    }

    #[test]
    fn diff_classifier_preserves_delimiter_bearing_unexpected_payloads(
        prefix in proptest::string::string_regex("[a-z0-9]{1,8}").expect("valid pattern"),
        suffix in proptest::string::string_regex("[a-z0-9]{1,8}").expect("valid pattern"),
    ) {
        let payload = format!("{prefix}, expected {suffix} at line 1 column 2");
        let doc = serde_json::json!({"start": payload, "end": 2}).to_string();
        let err = serde_json::from_str::<verin_ref::EditSpan>(&doc).unwrap_err();
        let expected = format!("string {payload:?}");
        prop_assert_eq!(classify_serde_error(&err), SerdeErrorCause::InvalidType(expected));
    }
}

#[test]
fn raw_fare_tier_wire_spellings() {
    for (wire, reference, converted) in [
        (r#""economy""#, verin_ref::FareTier::Economy, standalone::FareTier::Economy),
        (r#""business""#, verin_ref::FareTier::Business, standalone::FareTier::Business),
        (r#""first""#, verin_ref::FareTier::First, standalone::FareTier::First),
    ] {
        assert_eq!(serde_json::from_str::<verin_ref::FareTier>(wire).unwrap(), reference);
        assert_eq!(serde_json::from_str::<standalone::FareTier>(wire).unwrap(), converted);
        assert_raw_json_equiv(wire);
    }
}

#[test]
fn port_json_admission_boundaries() {
    assert!(serde_json::from_str::<verin_ref::Port>("0").is_err());
    assert!(serde_json::from_str::<standalone::Port>("0").is_err());
    assert!(serde_json::from_str::<verin_ref::UserPort>("1023").is_err());
    assert!(serde_json::from_str::<standalone::UserPort>("1023").is_err());

    for (wire, expected) in [("1024", 1024), ("65535", u16::MAX)] {
        assert_eq!(
            *serde_json::from_str::<verin_ref::UserPort>(wire).unwrap().as_inner(),
            expected
        );
        assert_eq!(serde_json::from_str::<standalone::UserPort>(wire).unwrap().get(), expected);
    }
}

fn assert_tree_id_order(left: &verin_ref::GitTreeId, right: &verin_ref::GitTreeId) {
    let expected = left.as_ref().cmp(right.as_ref());
    let a = standalone::GitTreeId::try_new(left.as_ref()).unwrap();
    let b = standalone::GitTreeId::try_new(right.as_ref()).unwrap();
    assert_eq!(left.cmp(right), expected);
    assert_eq!(left.partial_cmp(right), Some(expected));
    assert_eq!(a.cmp(&b), expected);
    assert_eq!(a.partial_cmp(&b), Some(expected));
}

#[test]
fn git_tree_id_order_at_last_digit() {
    let short = verin_ref::GitTreeId::try_new("a".repeat(39) + "b").unwrap();
    let long = verin_ref::GitTreeId::try_new("a".repeat(64)).unwrap();
    assert_tree_id_order(&short, &long);
    assert_tree_id_order(&long, &short);

    for (short, long) in [(40, 40), (64, 64), (40, 64)] {
        // The last shared digit must govern even when the smaller ID is longer.
        let prefix = "0".repeat(short - 1);
        let high = verin_ref::GitTreeId::try_new(format!("{prefix}a")).unwrap();
        let low = verin_ref::GitTreeId::try_new(format!("{prefix}9{}", "f".repeat(long - short)))
            .unwrap();
        assert_tree_id_order(&high, &high);
        assert_tree_id_order(&low, &high);
        assert_tree_id_order(&high, &low);
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        max_local_rejects: 0,
        max_global_rejects: 0,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn diff_git_tree_id_single_digit_order(
        // Draw fixed-width 40-char or 64-char hex IDs directly from random words.
        text in prop_oneof![
            any::<(u128, u32)>().prop_map(|(hi, lo)| format!("{hi:032x}{lo:08x}")),
            any::<(u128, u128)>().prop_map(|(hi, lo)| format!("{hi:032x}{lo:032x}")),
        ],
        slot in any::<prop::sample::Index>(),
        step in 1usize..16,
    ) {
        // Nonzero modular step reaches every distinct hex digit with zero rejects.
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let left = verin_ref::GitTreeId::try_new(text).unwrap();
        let mut digits = left.as_ref().as_bytes().to_vec();
        let index = slot.index(digits.len());
        let old = HEX.iter().position(|&d| d == digits[index]).unwrap();
        digits[index] = HEX[(old + step) % HEX.len()];
        let right = verin_ref::GitTreeId::try_new(String::from_utf8(digits).unwrap()).unwrap();
        assert_tree_id_order(&left, &right);
    }
}

mod try_from {
    use super::{
        mixed_boundary_string,
        standalone::{SourcePath, SourcePathError},
    };

    #[test]
    fn owned_paths() {
        for raw in ["MiX/file", "ß/中"] {
            let path = SourcePath::try_from(raw.to_owned()).unwrap();
            assert_eq!(String::from(path), raw);
        }
        for (raw, error) in [
            ("", SourcePathError::Empty),
            ("a/../b", SourcePathError::ParentSegment),
            ("a/./b", SourcePathError::CurrentSegment),
            ("a//b", SourcePathError::EmptySegment),
            ("C:foo", SourcePathError::AbsoluteRoot),
        ] {
            assert_eq!(SourcePath::try_from(raw.to_owned()), Err(error));
        }
    }

    #[test]
    fn owned_path_round_trip() {
        use proptest::test_runner::{Config, TestRunner};
        TestRunner::new(Config {
            cases: 256,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
        .run(&mixed_boundary_string(), |raw| {
            let path = SourcePath::try_from(raw.clone());
            assert_eq!(path, SourcePath::try_new(raw.clone()));
            if let Ok(value) = path {
                assert_eq!(value.as_str(), raw);
                assert_eq!(String::from(value), raw);
            }
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn fuzz_regression_order_lines_delegates_serde_json_float_and_null_errors() {
    assert_raw_json_equiv("[[44444444444444444444444444444444");
    assert_raw_json_equiv("[null]");
}
