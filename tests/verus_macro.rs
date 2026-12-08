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
