//! Integration tests for `verin::verus!` under plain `cargo` (zero Verus dependency).

#![forbid(unsafe_code)]

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Fixed ledger bucket index in `0..4`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerBucket(usize);

verin::verus! {
    fn apply_discount(rate: DiscountRate, price_cents: u64) -> (out: u64)
        ensures
            out <= price_cents,
    {
        let pct = u128::from(*rate.as_inner());
        proof {
            assert((u128::from(price_cents) * pct) / 100 <= u128::from(price_cents)) by (nonlinear_arith)
                requires
                    pct <= 100,
            ;
        }
        let discount = u64::try_from((u128::from(price_cents) * pct) / 100).unwrap_or(0);
        price_cents - discount
    }

    fn bucket_total(totals: &[u64; 4], bucket: LedgerBucket) -> (out: u64)
        ensures
            out == totals[bucket@],
    {
        *bucket.get_from(totals)
    }

    fn pair_sum_diff(a: u64, b: u64) -> (u64, u64)
        requires
            a >= b,
        ensures
            true,
    {
        (a + b, a - b)
    }
}

#[test]
fn verus_macro_executes_cleanly_under_plain_cargo() {
    let rate = DiscountRate::const_new::<25>();
    assert_eq!(apply_discount(rate, 400), 300);

    let totals = [10, 20, 30, 40];
    let bucket = LedgerBucket::const_new::<3>();
    assert_eq!(bucket_total(&totals, bucket), 40);

    assert_eq!(pair_sum_diff(10, 4), (14, 6));
}

#[test]
#[allow(non_camel_case_types)]
fn verus_macro_preserves_nested_macros_ordinary_rust_proof_and_clause_aliases() {
    use core::cell::Cell;

    macro_rules! count_proof_tokens {
        (proof { $v:expr }) => {
            $v
        };
        () => {
            0
        };
    }

    struct proof {
        x: u64,
    }

    type returns = u64;
    type requires = u64;
    type ensures = u64;
    type default_ensures = u64;
    type decreases = u64;
    type recommends = u64;
    type opens_invariants = u64;
    type no_unwind = u64;

    verin::verus! {
        fn nested_macro_delims() -> (u64, u64, u64) {
            (
                count_proof_tokens!(proof { 7 }),
                count_proof_tokens![proof { 7 }],
                count_proof_tokens! { proof { 7 } },
            )
        }

        fn if_proof_and_struct_lit(proof: bool, hits: &Cell<u64>) -> u64 {
            let bump = || {
                hits.set(hits.get() + 1);
                42
            };
            let _ = proof { x: bump() };
            if proof {
                proof { x: bump() }.x
            } else {
                0
            }
        }

        fn ret_returns() -> returns { 1 }
        fn ret_requires() -> requires { 2 }
        fn ret_ensures() -> ensures { 3 }
        fn ret_default_ensures() -> default_ensures { 4 }
        fn ret_decreases() -> decreases { 5 }
        fn ret_recommends() -> recommends { 6 }
        fn ret_opens_invariants() -> opens_invariants { 7 }
        fn ret_no_unwind() -> no_unwind { 8 }
    }

    assert_eq!(count_proof_tokens!(), 0);
    assert_eq!(nested_macro_delims(), (7, 7, 7));

    let hits = Cell::new(0);
    assert_eq!(if_proof_and_struct_lit(true, &hits), 42);
    assert_eq!(hits.get(), 2);
    assert_eq!(if_proof_and_struct_lit(false, &hits), 0);
    assert_eq!(hits.get(), 3);

    assert_eq!(
        (
            ret_returns(),
            ret_requires(),
            ret_ensures(),
            ret_default_ensures(),
            ret_decreases(),
            ret_recommends(),
            ret_opens_invariants(),
            ret_no_unwind(),
        ),
        (1, 2, 3, 4, 5, 6, 7, 8)
    );
}
