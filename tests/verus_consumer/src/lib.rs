//! Downstream Verus formal verification consumer for `verin`.
//!
//! Proves that `#[verin::domain]` types automatically carry their
//! `#[verifier::type_invariant]` and `View` (`@`) into downstream `verin::verus!`
//! functions with ZERO extra `requires` clauses, ZERO `unsafe`, and ZERO trigger notes.

#![no_std]
#![forbid(unsafe_code)]

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Fixed ledger bucket index in `0..4`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerBucket(usize);

/// TCP port in `1..=65535`.
#[verin::domain(1..=65535)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Port(u16);

/// Unprivileged TCP port in `1024..=65535` widening cleanly into [`Port`].
#[verin::domain(1024..=65535, widens_to(Port))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPort(u16);

/// Closed set of airline cabin classes with verified `0..3` Verus `View`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabinClass {
    /// Economy seating.
    #[verin(wire = "economy")]
    Economy,
    /// Business seating.
    #[verin(wire = "business")]
    Business,
    /// First-class seating.
    #[verin(wire = "first")]
    First,
}

/// Positive retry count `>= 1`.
#[verin::domain(1..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PositiveCount(i32);

/// Non-positive signed offset `<= 0`.
#[verin::domain(..=0)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonPositive(i32);

verin::verus! {
    /// Downstream proof matching `examples/16_verus_ledger_proof.rs`:
    /// Z3 proves `discount <= price_cents` and zero underflow with ZERO `requires`.
    pub fn apply_discount(rate: DiscountRate, price_cents: u64) -> (out: u64)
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

    /// Downstream proof matching `examples/16_verus_ledger_proof.rs`:
    /// Z3 proves panic-free fixed-array indexing with ZERO `requires`.
    pub fn bucket_total(totals: &[u64; 4], bucket: LedgerBucket) -> (out: u64)
        ensures
            out == totals[bucket@],
    {
        *bucket.get_from(totals)
    }

    /// Downstream proof exercising zero-cost verified `widens_to`:
    /// Z3 proves `UserPort::widen` preserves exact value into `Port`.
    pub fn widen_user_port(port: UserPort) -> (out: Port)
        ensures
            out@ == port@,
    {
        port.widen()
    }

    /// Downstream proof exercising `#[verin::closed_set]` `View` and
    /// panic-free fixed-table indexing with ZERO `requires`.
    pub fn quote_cabin_fare(fares: &[u32; 3], cabin: CabinClass) -> (out: u32)
        ensures
            out == fares[cabin@],
    {
        fares[cabin.verus_index()]
    }

    /// Downstream proof exercising `Within`, `AtLeast`, signed `AtMost`,
    /// `checked_add`, `checked_sub`, and `into_inner`.
    pub fn verified_domain_arithmetic(
        port: UserPort,
        count: PositiveCount,
        offset: NonPositive,
        bucket: LedgerBucket,
    ) -> (out: (u16, i32, i32, bool))
        ensures
            1024 <= out.0 && out.0 <= 65535,
            out.1 >= 1,
            out.2 <= 0,
    {
        let p = port.into_inner();
        let c = count.into_inner();
        let o = offset.into_inner();
        let advanced = bucket.checked_add(1).is_some() || bucket.checked_sub(1).is_some();
        (p, c, o, advanced)
    }
}
