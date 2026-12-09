//! Downstream Verus formal verification consumer for `verin`.
//!
//! Proves that `#[verin::domain]` types automatically carry their
//! `#[verifier::type_invariant]` and `View` (`@`) into downstream `verin::verus!`
//! functions with ZERO extra `requires` clauses, ZERO `unsafe`, and ZERO trigger notes.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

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

/// Private closed set verifying `closed spec fn view` and `unreachable_pub`
/// compatibility under `cargo-verus` (regression guard for `rti` `Status`/`SuiteClass`).
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InternalStatus {
    /// Completed cleanly.
    #[verin(wire = "ok")]
    Ok,
    /// Terminated with failure.
    #[verin(wire = "fail")]
    Fail,
}

/// Crate-scoped model referencing another model (`EditSpan`), verifying
/// `use super::*;` and `pub(crate)` visibility inside `emit_model_verus`.
#[verin::model]
#[verin::check(
    TooWide,
    "width must not exceed limit",
    exec = Self::check_within_limit,
    spec = Self::spec_within_limit
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoundedSpan {
    /// Verified half-open span.
    span: EditSpan,
    /// Maximum permitted width.
    limit: usize,
}

/// Non-positive signed offset `<= 0`.
#[verin::domain(..=0)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonPositive(i32);

/// Non-`Copy` `Clone` numeric domain exercising verified `Clone` emission.
#[verin::domain(..=100)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonCopyRate(u8);

/// Non-trivial byte patch exercising `verin::bytes_eq` inside a Verus-verified
/// `#[verin::model]` invariant over `Vec<u8>` fields.
#[verin::model]
#[verin::check(
    Unchanged,
    "patch replacement must differ from original",
    exec = Self::check_changed,
    spec = Self::spec_changed
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytePatch {
    /// Original bytes.
    original: Vec<u8>,
    /// Replacement bytes.
    replacement: Vec<u8>,
}

/// Half-open byte span with Verus-verified `start < end` type invariant.
#[verin::model]
#[verin::check(
    EmptyOrInverted,
    "span must satisfy start < end",
    exec = Self::check_nonempty,
    spec = Self::spec_nonempty
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditSpan {
    /// First byte offset (inclusive).
    start: usize,
    /// End byte offset (exclusive).
    end: usize,
}

verin::verus! {
    impl BytePatch {
        /// Specification predicate enforcing `original@ != replacement@`.
        pub open spec fn spec_changed(original: Vec<u8>, replacement: Vec<u8>) -> bool {
            original@ != replacement@
        }

        /// Executable predicate matching [`Self::spec_changed`] via [`verin::bytes_eq`].
        #[inline]
        fn check_changed(original: &[u8], replacement: &[u8]) -> (out: bool)
            ensures
                out == (original@ != replacement@),
        {
            !verin::bytes_eq(original, replacement)
        }

        /// Prove downstream callers observe `original@ != replacement@` with ZERO `requires`.
        #[inline]
        #[must_use]
        pub fn differs(&self) -> (out: bool)
            ensures
                out,
                self.spec_original()@ != self.spec_replacement()@,
        {
            !verin::bytes_eq(self.original().as_slice(), self.replacement().as_slice())
        }
    }

    impl EditSpan {
        /// Specification predicate enforcing `start < end`.
        pub open spec fn spec_nonempty(start: usize, end: usize) -> bool {
            start < end
        }

        /// Executable predicate matching [`Self::spec_nonempty`].
        #[inline]
        fn check_nonempty(start: &usize, end: &usize) -> (out: bool)
            ensures
                out == Self::spec_nonempty(*start, *end),
        {
            *start < *end
        }

        /// Panic-free span width proving `end - start >= 1` with ZERO `requires`.
        #[inline]
        #[must_use]
        pub fn width(&self) -> (out: usize)
            ensures
                out >= 1,
                out == self.spec_end() - self.spec_start(),
        {
            let lo = *self.start();
            let hi = *self.end();
            hi - lo
        }

        /// Const accessor exercising `const fn` Verus getters (`E0015` regression guard).
        #[inline]
        #[must_use]
        pub const fn as_endpoints(&self) -> (usize, usize) {
            (*self.start(), *self.end())
        }

        /// Shift both endpoints by `offset`, preserving `start < end` without overflow.
        #[inline]
        #[must_use]
        pub fn shift(self, offset: usize) -> (out: Option<Self>)
            ensures
                match out {
                    Some(shifted) =>
                        shifted.spec_start() == self.spec_start() + offset
                        && shifted.spec_end() == self.spec_end() + offset,
                    None => self.spec_end() + offset > usize::MAX,
                },
        {
            let (lo, hi) = self.into_parts();
            match (lo.checked_add(offset), hi.checked_add(offset)) {
                (Some(s), Some(e)) => Self::try_new(s, e).ok(),
                _ => None,
            }
        }
    }

    impl BoundedSpan {
        /// Spec predicate enforcing `span` width <= `limit`.
        pub(crate) closed spec fn spec_within_limit(span: EditSpan, limit: usize) -> bool {
            span.spec_end() - span.spec_start() <= limit
        }

        /// Exec predicate matching [`Self::spec_within_limit`].
        #[inline]
        fn check_within_limit(span: &EditSpan, limit: &usize) -> (out: bool)
            ensures
                out == Self::spec_within_limit(*span, *limit),
        {
            (*span.end() - *span.start()) <= *limit
        }
    }

    /// Touch private `InternalStatus` and `BoundedSpan` in a verified function.
    pub fn check_internal_verus_items() -> (out: usize)
        ensures
            out < 2,
    {
        let status = InternalStatus::Ok;
        let _ = BoundedSpan::try_new;
        status.verus_index()
    }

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
