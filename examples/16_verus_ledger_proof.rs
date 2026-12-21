//! Downstream Verus formal verification using the EXACT same domain types.
//!
//! Without the `verus` feature, this code pulls no `vstd` dependency and pays
//! zero runtime overhead. With it, `cargo verus verify` uses the
//! `#[verifier::type_invariant]` emitted for both domain types below to prove
//! arithmetic bounds and array indexing safety with ZERO extra `requires`
//! clauses or runtime checks. Not every domain carries a Verus invariant:
//! floats, durations, UUIDs, and Unicode `trim` stay plain Rust.

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Fixed ledger bucket index in `0..4`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerBucket(usize);

verin::verus! {
    /// Under `cargo verus verify`:
    /// - `rate`'s carried `#[verifier::type_invariant]` gives Z3 `0 <= rate@ <= 100`
    ///   automatically (no `requires` clause on `apply_discount`).
    /// - Z3 proves `discount <= price_cents` and that `price_cents - discount`
    ///   cannot underflow for any `u64`.
    #[allow(clippy::cast_lossless, clippy::cast_possible_truncation)]
    fn apply_discount(rate: DiscountRate, price_cents: u64) -> (out: u64)
        ensures
            out <= price_cents,
    {
        let pct = *rate.as_inner() as u128;
        proof {
            assert(((price_cents as u128) * pct) / 100 <= price_cents as u128) by (nonlinear_arith)
                requires
                    pct <= 100,
            ;
        }
        let discount = ((price_cents as u128) * pct / 100) as u64;
        price_cents - discount
    }

    /// Under `cargo verus verify`:
    /// - `bucket`'s carried `#[verifier::type_invariant]` gives Z3 `0 <= bucket@ < 4`,
    ///   proving `totals[bucket]` is statically in-bounds without a panic branch.
    fn bucket_total(totals: &[u64; 4], bucket: LedgerBucket) -> (out: u64)
        ensures
            out == totals[bucket@],
    {
        *bucket.get_from(totals)
    }
}

fn main() {
    let rate = DiscountRate::const_new::<20>();
    assert_eq!(apply_discount(rate, 500), 400);

    let totals = [100, 250, 400, 900];
    let bucket = LedgerBucket::const_new::<2>();
    assert_eq!(bucket_total(&totals, bucket), 400);
}
