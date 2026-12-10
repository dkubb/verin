#![no_main]

use std::sync::LazyLock;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use verin::{CharSet, Schema, parse_uuid_version};

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FuzzUuidV7(uuid::Uuid);

static UUID_V7_VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let raw =
        serde_json::to_value(schemars::schema_for!(FuzzUuidV7)).expect("serialize uuid schema");
    jsonschema::validator_for(&raw).expect("compile uuid schema")
});

#[derive(Arbitrary, Debug)]
struct OracleInput {
    a1: i64,
    a2: i64,
    b1: i64,
    b2: i64,
    probe: i64,
    mask_a: u128,
    mask_b: u128,
    ch: char,
    min_chars: u8,
    max_chars: u8,
    probe_str: String,
}

fuzz_target!(|input: OracleInput| {
    let sa = Schema::IntInterval {
        min: i128::from(input.a1.min(input.a2)),
        max: i128::from(input.a1.max(input.a2)),
    };
    let sb = Schema::IntInterval {
        min: i128::from(input.b1.min(input.b2)),
        max: i128::from(input.b1.max(input.b2)),
    };
    let inter = sa.intersect(&sb);
    let x = i128::from(input.probe);
    let denotes_int = inter.denotes_i128(x);
    assert_eq!(denotes_int, sa.denotes_i128(x) && sb.denotes_i128(x));
    assert_eq!(inter, sb.intersect(&sa));
    assert_eq!(sa.intersect(&sa), sa);

    // 3-way parity: Schema::denotes_i128 == jsonschema(schema_to_schemars(&inter)).
    let int_json = serde_json::Value::from(verin::__private::schema_to_schemars(&inter));
    let int_validator = jsonschema::validator_for(&int_json).expect("compile int schema");
    assert_eq!(int_validator.is_valid(&serde_json::json!(input.probe)), denotes_int);

    let ca = CharSet { ascii_mask: input.mask_a, allow_non_ascii: false };
    let cb = CharSet { ascii_mask: input.mask_b, allow_non_ascii: false };
    assert_eq!(ca.union(cb).contains(input.ch), ca.contains(input.ch) || cb.contains(input.ch));
    assert_eq!(ca.intersect(cb).contains(input.ch), ca.contains(input.ch) && cb.contains(input.ch));

    // String schema parity against jsonschema for printable ASCII character classes.
    let printable_mask = ca.ascii_mask & CharSet::PRINTABLE_LINE.ascii_mask;
    if printable_mask != 0 && input.probe_str.len() <= 64 {
        let min_c = usize::from(input.min_chars % 16);
        let max_c = min_c + usize::from(input.max_chars % 16);
        let str_schema = Schema::Str {
            min_chars: min_c,
            max_chars: Some(max_c),
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet { ascii_mask: printable_mask, allow_non_ascii: false },
            opaque: false,
        };
        let str_json = serde_json::Value::from(verin::__private::schema_to_schemars(&str_schema));
        let str_validator = jsonschema::validator_for(&str_json).expect("compile str schema");
        assert_eq!(
            str_validator.is_valid(&serde_json::Value::String(input.probe_str.clone())),
            str_schema.denotes_str(&input.probe_str)
        );
    }

    // RFC 9562 UUID v7 parity: runtime parse_uuid_version::<7> == compiled JSON Schema.
    if input.probe_str.len() <= 64 {
        assert_eq!(
            UUID_V7_VALIDATOR.is_valid(&serde_json::Value::String(input.probe_str.clone())),
            parse_uuid_version::<7>(&input.probe_str).is_ok()
        );
    }
});
