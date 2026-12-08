#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use verin::{CharSet, Schema};

#[derive(Arbitrary, Debug)]
struct IntervalInput {
    a1: i64,
    a2: i64,
    b1: i64,
    b2: i64,
    probe: i64,
    mask_a: u128,
    mask_b: u128,
    ch: char,
}

fuzz_target!(|input: IntervalInput| {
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
    assert_eq!(inter.denotes_i128(x), sa.denotes_i128(x) && sb.denotes_i128(x));
    assert_eq!(inter, sb.intersect(&sa));
    assert_eq!(sa.intersect(&sa), sa);

    let ca = CharSet { ascii_mask: input.mask_a, allow_non_ascii: false };
    let cb = CharSet { ascii_mask: input.mask_b, allow_non_ascii: false };
    assert_eq!(ca.union(cb).contains(input.ch), ca.contains(input.ch) || cb.contains(input.ch));
    assert_eq!(ca.intersect(cb).contains(input.ch), ca.contains(input.ch) && cb.contains(input.ch));
});
