//! Downstream Verus formal verification consumer for `verin`.
//!
//! Proves that `#[verin::domain]` types automatically carry their
//! `#[verifier::type_invariant]` and `View` (`@`) into downstream `verin::verus!`
//! functions with ZERO extra `requires` clauses, ZERO `unsafe`, and ZERO trigger notes.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
#[cfg(verus_keep_ghost)]
use vstd::prelude::{int, nat, old};
#[cfg(verus_keep_ghost)]
use vstd::utf8::encode_utf8;

/// Percentage discount in `0..=100`.
#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

/// Bounded two-sided byte range in `10..=20`.
#[verin::domain(10..=20)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band(u8);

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

/// Ephemeral TCP port in `49152..=65535` widening into both [`Port`] and [`UserPort`].
#[verin::domain(49152..=65535, widens_to(Port, UserPort))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EphemeralPort(u16);

/// Closed set of airline cabin classes with verified `0..3` Verus `View`.
#[verin::closed_set(spec_wire_bytes)]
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

/// Verified ASCII flight code string domain (`bytes(2..=4)` + `each_char(...)` + borrowed view).
#[verin::domain(bytes(2..=4), each_char(ascii_uppercase | ascii_digit), borrowed = FlightCodeRef)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightCode(String);

/// Verified Unicode character-length string domain (`chars(2..=8)`).
#[verin::domain(chars(2..=8))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayLabel(String);

/// Verified normalized relative path without roots or `..` segments
/// (`normal_relative_path`).
#[verin::domain(normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeRelPath(String);

/// Verified bounded, pairwise-distinct `Vec<u16>` domain (`len(1..=4), distinct`).
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallIds(Vec<u16>);

/// Verified bounded non-`Copy` `Vec<String>` domain (`len(1..=8)`).
#[verin::domain(len(1..=8))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonEmptyTags(Vec<String>);

/// Bounded `Vec<u16>` domain without `distinct` (`len(1..=4)`).
#[verin::domain(len(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readings(Vec<u16>);

/// Verified unbounded pairwise-distinct `Vec<u32>` domain (`distinct`).
#[verin::domain(distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueNums(Vec<u32>);

/// Plain-Rust fallback for `Vec<String>` with `distinct` (`String` lacks `obeys_concrete_eq`).
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueTags(Vec<String>);

/// Non-`Clone` custom value type exercising plain-Rust fallback for `Vec<T>` and `#[verin::model]`.
#[derive(Debug, PartialEq, Eq, verin::Value)]
pub struct NonCloneItem(pub u16);

/// Plain-Rust fallback for `Vec<NonCloneItem>` (`NonCloneItem` is neither Verus-builtin nor `Clone`).
#[verin::domain(len(1..=4), no_proptest)]
#[derive(Debug, PartialEq, Eq)]
pub struct NonCloneItems(Vec<NonCloneItem>);

/// Plain-Rust fallback for `BTreeMap<String, u64>` (`String` lacks `key_obeys_cmp_spec`).
#[verin::domain(len_entries(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringKeyMap(BTreeMap<String, u64>);

/// Plain-Rust fallback for `BTreeMap<bool, u64>` (`bool` lacks `OrdSpecImpl` in `vstd`).
#[verin::domain(len_entries(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagMap(BTreeMap<bool, u64>);

/// Plain-Rust fallback for `BTreeMap<char, u64>` (`char` lacks `group_laws_cmp` in `vstd`).
#[verin::domain(len_entries(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharMap(BTreeMap<char, u64>);

/// Plain-Rust fallback for `#[verin::model]` with `BTreeMap<bool, u64>` field.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagCounts {
    #[verin(len_entries(1..=2))]
    flags: BTreeMap<bool, u64>,
}

/// Verified bounded pairwise-distinct `Vec<char>` domain (`char` obeys `group_laws_eq`).
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueChars(Vec<char>);

/// Plain-Rust fallback for a `#[verin::model]` mixing a Verus-eligible field with a non-Verus field.
#[verin::model(no_proptest)]
#[derive(Debug, PartialEq, Eq)]
pub struct MixedModel {
    #[verin(1..=100)]
    score: u16,
    extra: NonCloneItem,
}

/// Verified slug domain exercising ASCII `CharLiteral` (`'-'`) via `AsciiByte<45>`.
#[verin::domain(bytes(1..=16), each_char(ascii_lowercase | '-'))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlugCode(String);

/// Verified normalized string domain (`trim_ascii`, `ascii_uppercase`).
#[verin::domain(bytes(2..=4), each_char(ascii_uppercase), normalize(trim_ascii, ascii_uppercase))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedCode(String);

/// Multi-clause string domains exercising error-variant deduplication under both plain and Verus modes.
#[verin::domain(non_empty, normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonEmptyRelPath(String);

/// Multi-clause string domain deduplicating `InvalidChar` across `printable_line` and `each_char`.
#[verin::domain(printable_line, each_char(ascii_lowercase | ' '))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowerLine(String);

/// Multi-clause string domain deduplicating `ByteLen` across `bytes(range)` and `bytes(a | b)`.
#[verin::domain(bytes(1..=64), bytes(40 | 64))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestHex(String);

/// Wrapper struct proving `TotalMap<CabinClass, u32>` derives `Debug`, `Clone`,
/// `PartialEq`, `Eq`, and `Hash` identically under plain `cargo` and `cargo-verus`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FareSheet(pub verin::TotalMap<CabinClass, u32>);

/// Helper outside `verus!` proving `TotalMap::try_new` and `Index<CabinClass>`
/// compile identically under both plain `cargo` and `cargo-verus`.
#[must_use]
pub fn try_fare_sheet_lookup(entries: [(CabinClass, u32); 3], cabin: CabinClass) -> Option<u32> {
    let sheet = FareSheet(verin::TotalMap::try_new(entries).ok()?);
    Some(sheet.0[cabin])
}

/// Compile-time `const` construction and `const fn as_inner` parity check.
pub const DEFAULT_DISCOUNT: DiscountRate = DiscountRate::const_new::<20>();

/// `const fn` accessor exercising numeric `const fn as_inner` parity.
#[must_use]
pub const fn discount_pct(rate: &DiscountRate) -> u8 {
    *rate.as_inner()
}

/// Dual-mode parity check for `closed_set::{verus_parse_bytes, refined_index}`,
/// multi-target `widens_to` `widen<T>()`, and `IndexBelow::get_mut_from`.
#[must_use]
pub fn dual_mode_api_parity(
    ephem: EphemeralPort,
    idx: LedgerBucket,
    arr: &mut [u32; 4],
    raw: &[u8],
) -> (Port, u32, Option<verin::Refined<usize, verin::IndexBelow<3>>>) {
    let port: Port = ephem.widen();
    let slot = idx.get_mut_from(arr);
    *slot = *slot + 1;
    let parsed_idx = CabinClass::verus_parse_bytes(raw).map(CabinClass::refined_index);
    (port, *slot, parsed_idx)
}

/// Verified `#[verin::model]` whose field names collide with internal macro bindings.
#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HygienicModel {
    #[verin(1..=10)]
    max_errors: usize,
    #[verin(1..=10)]
    collector: usize,
    #[verin(1..=10)]
    res: usize,
    #[verin(1..=10)]
    out: usize,
    #[verin(1..=10)]
    rep: usize,
}

/// Verified bounded `BTreeMap<u32, u64>` domain (`len_entries(1..=4)`).
#[verin::domain(len_entries(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallMap(BTreeMap<u32, u64>);

/// Non-trivial byte patch exercising `verin::bytes_eq` inside a Verus-verified
/// `#[verin::model]` invariant over `Vec<u8>` fields.
#[verin::model]
#[verin::check(
    Unchanged,
    "patch replacement must differ from original",
    exec = Self::check_changed,
    spec = Self::spec_changed
)]
#[derive(Debug, PartialEq, Eq)]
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

/// Field-constrained `#[verin::model]` covering numeric, `Vec`, `BTreeMap`, and
/// `String` (`bytes`, `chars`, `non_empty`) constraints under Verus.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRecord {
    #[verin(1..=100)]
    score: u16,
    #[verin(1..)]
    attempts: u32,
    #[verin(..=10)]
    retries: u8,
    #[verin(len(1..=4))]
    tags: Vec<u16>,
    #[verin(len_entries(1..=4))]
    meta: BTreeMap<u32, u64>,
    #[verin(bytes(2..=16))]
    code: String,
    #[verin(chars(1..=8))]
    title: String,
    #[verin(non_empty)]
    note: String,
}

/// Combined field-constrained + `exec/spec` cross-field `#[verin::model]`.
#[verin::model]
#[verin::check(
    EndBeforeStart,
    "end must be >= start",
    exec = Self::check_ordered,
    spec = Self::spec_ordered
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundedWindow {
    #[verin(1..=100)]
    start: u16,
    #[verin(1..=100)]
    end: u16,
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

    /// A pair of bytes.
    pub type BytePair = (u8, u8);

    /// Returns the larger byte of a pair (`tests/verus_macro.rs` runs the same body).
    pub fn larger_byte(pair: BytePair) -> (out: u8)
        ensures
            out >= pair.0,
            out >= pair.1,
    {
        if pair.0 < pair.1 { pair.1 } else { pair.0 }
    }

    /// A checked specification function verified for recommends/overflow.
    pub open spec(checked) fn is_positive(x: u8) -> bool {
        x > 0
    }

    /// Uses [`is_positive`] (`tests/verus_macro.rs` runs the same body).
    pub fn clamp_positive(x: u8) -> (out: u8)
        ensures
            is_positive(out),
    {
        if x == 0 { 1 } else { x }
    }

    /// A proof-only counter struct.
    pub ghost struct GhostCounter {
        /// Current count.
        pub value: int,
    }

    impl GhostCounter {
        /// Next count value.
        pub open spec fn next(self) -> int {
            self.value + 1
        }
    }

    /// Uses [`GhostCounter`] (`tests/verus_macro.rs` runs the same body).
    pub fn step_counter(x: u8) -> (out: u8)
        requires
            x < 255,
        ensures
            out == (GhostCounter { value: x as int }).next(),
    {
        x + 1
    }

    /// Struct with an explicit `exec` field mode.
    pub struct Gauge {
        /// Current level.
        pub exec level: u8,
    }

    /// Tuple struct with an explicit `exec` mode before a rooted path type.
    pub struct Rise(pub exec ::core::primitive::u8);

    /// Adds [`Gauge`] and [`Rise`] (`tests/verus_macro.rs` runs the same body).
    pub fn raised(gauge: &Gauge, rise: &Rise) -> (out: u8)
        requires
            gauge.level + rise.0 <= 255,
        ensures
            out == gauge.level + rise.0,
    {
        gauge.level + rise.0
    }

    /// Length of the selected slice (`tests/verus_macro.rs` runs the same body).
    pub fn selected_len(first: bool, a: &[u8], b: &[u8]) -> (out: usize)
        ensures
            out == if first { a } else { b }@.len(),
    {
        if first { a.len() } else { b.len() }
    }

    /// Exercises `isnt`, `has`, and `hasnt` word operators after an `if`/`else` block (`tests/verus_macro.rs` runs the same body).
    pub fn one_or_two(first: bool) -> (out: u8)
        ensures
            if first { Some(out) } else { None } isnt None <==> first,
            if first { vstd::set::Set::empty().insert(1u8) } else { vstd::set::Set::empty().insert(2u8) } has out,
            if first { vstd::set::Set::empty().insert(2u8) } else { vstd::set::Set::empty().insert(1u8) } hasnt out,
    {
        if first { 1 } else { 2 }
    }

    /// Splits a byte into two named halves (`tests/verus_macro.rs` runs the same body).
    pub fn split_halves(x: u8) -> ((low, high): (u8, u8))
        ensures
            low + high == x,
            low <= high,
    {
        (x / 2, x - x / 2)
    }

    /// Invokes an executable closure carrying a Verus contract (`tests/verus_macro.rs` runs the same body).
    pub fn add_one_twice(x: u8) -> (out: u8)
        requires
            x < 254,
        ensures
            out == x + 2,
    {
        let add_one = |n: u8| -> (sum: u8)
            requires
                n < 255,
            ensures
                sum == n + 1,
        {
            n + 1
        };
        let once = add_one(x);
        add_one(once)
    }

    /// Proves that numeric `try_new` errors preserve the rejected value and missed bound.
    pub fn rejected_band(raw: u8) -> (out: (Option<u8>, Option<u8>))
        ensures
            out.0 == if raw < 10 { Some(raw) } else { None::<u8> },
            out.1 == if raw > 20 { Some(raw) } else { None::<u8> },
    {
        match Band::try_new(raw) {
            Ok(_) => (None, None),
            Err(BandError::BelowMin { value }) => (Some(value), None),
            Err(BandError::AboveMax { value }) => (None, Some(value)),
        }
    }

    /// Proves exact error values for one-sided ranges and index domains.
    pub fn rejected_number(rate: u8, count: i32, bucket: usize) -> (out: (u8, i32, usize))
        requires
            rate > 100,
            count < 1,
            bucket >= 4,
        ensures
            out == (rate, count, bucket),
    {
        match (
            DiscountRate::try_new(rate),
            PositiveCount::try_new(count),
            LedgerBucket::try_new(bucket),
        ) {
            (
                Err(DiscountRateError::AboveMax { value: rate }),
                Err(PositiveCountError::BelowMin { value: count }),
                Err(LedgerBucketError::OutOfRange { value: bucket }),
            ) => (rate, count, bucket),
            _ => {
                proof {
                    assert(false);
                }
                (0, 0, 0)
            }
        }
    }

    /// Proves that `BTreeMap` domain rejection preserves the map entry count.
    pub fn map_length_error(raw: BTreeMap<u32, u64>) -> (out: Option<usize>)
        ensures
            out matches Some(actual) ==> actual as nat == raw@.len() && !(1 <= actual <= 4),
            raw@.len() > 4 ==> out.is_some(),
    {
        match SmallMap::try_new(raw) {
            Err(SmallMapError::Len { actual }) => Some(actual),
            Ok(_) => None,
        }
    }

    /// Proves that string domain errors report the exact UTF-8 byte length.
    pub fn code_length_error(raw: String) -> (out: Option<usize>)
        ensures
            out matches Some(actual) ==> actual as int == encode_utf8(raw@).len(),
            encode_utf8(raw@).len() < 2 ==> out.is_some(),
    {
        match FlightCode::try_new(raw) {
            Err(FlightCodeError::ByteLen { actual }) => Some(actual),
            _ => None,
        }
    }

    /// Proves the same exact byte-length error contract on the borrowed view.
    pub fn code_ref_length_error(raw: &str) -> (out: Option<usize>)
        ensures
            out matches Some(actual) ==> actual as int == encode_utf8(raw@).len(),
            encode_utf8(raw@).len() < 2 ==> out.is_some(),
    {
        match FlightCodeRef::try_new(raw) {
            Err(FlightCodeError::ByteLen { actual }) => Some(actual),
            _ => None,
        }
    }

    /// Ghost statements beside executable code (`tests/verus_macro.rs` runs the same body).
    pub fn ghost_statements(start: u8) -> (out: u8)
        requires
            start < 255,
        ensures
            out == start + 1,
    {
        let mut next = start;
        let ghost before = next;
        let tracked _token = ();
        next += 1;
        assert(next == before + 1);
        assert(next > before) by {
            assert(before < before + 1);
        }
        let mut steps: u8 = 0;
        while steps < 2
            invariant
                steps <= 2,
                next == before + 1,
            decreases 2 - steps,
        {
            let ghost seen = steps;
            steps += 1;
            assert(steps == seen + 1);
        }
        next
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

    /// Downstream proof exercising verified `const_new::<N>()` and panic-free
    /// `IndexBelow::set_in` mutation with ZERO `requires`.
    pub fn set_bucket_and_default_rate(totals: &mut [u64; 4], bucket: LedgerBucket, val: u64) -> (out: DiscountRate)
        ensures
            final(totals)@ == old(totals)@.update(bucket@, val),
            out@ == 20,
    {
        bucket.set_in(totals, val);
        DiscountRate::const_new::<20>()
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
            out.3 <==> (bucket@ == 1 || bucket@ == 2),
    {
        let p = port.into_inner();
        let c = count.into_inner();
        let o = offset.into_inner();
        let interior = bucket.checked_add(1).is_some() && bucket.checked_sub(1).is_some();
        (p, c, o, interior)
    }

    /// Downstream proof exercising automatic Verus `String` domain verification:
    /// Z3 proves panic-free indexing of `as_str().as_bytes()[0]` and exact ASCII class
    /// membership with ZERO `requires`, including through zero-cost `FlightCodeRef`.
    pub fn first_flight_code_byte(code: &FlightCode) -> (out: u8)
        ensures
            out == code@[0],
            (b'A' <= out && out <= b'Z') || (b'0' <= out && out <= b'9'),
    {
        let view = code.as_domain_ref();
        let bytes = view.as_str().as_bytes();
        bytes[0]
    }

    /// Downstream proof exercising zero-allocation `FlightCodeRef::try_new(&str)`.
    pub fn parse_flight_code_ref<'a>(raw: &'a str) -> (out: Option<u8>)
        ensures
            out matches Some(b) ==> (
                b == encode_utf8(raw@)[0]
                && ((b'A' <= b && b <= b'Z') || (b'0' <= b && b <= b'9'))
            ),
            out.is_some() <==> (
                2 <= encode_utf8(raw@).len() && encode_utf8(raw@).len() <= 4
                && (forall|i: int|
                    0 <= i && i < encode_utf8(raw@).len() ==> (
                        (b'A' <= #[trigger] encode_utf8(raw@)[i] && encode_utf8(raw@)[i] <= b'Z')
                        || (b'0' <= encode_utf8(raw@)[i] && encode_utf8(raw@)[i] <= b'9')
                    ))
            ),
    {
        match FlightCodeRef::try_new(raw) {
            Ok(view) => Some(view.as_str().as_bytes()[0]),
            Err(_) => None,
        }
    }

    /// Downstream proof exercising automatic Verus `chars(2..=8)` (`LenChars`) verification:
    /// Z3 proves `2 <= unicode_len <= 8` with ZERO `requires`.
    pub fn display_label_chars(label: &DisplayLabel) -> (out: usize)
        ensures
            2 <= out && out <= 8,
            out as nat == label.spec_chars().len(),
    {
        use vstd::string::StrSliceExecFns;
        label.as_str().unicode_len()
    }

    /// Downstream proof exercising automatic Verus `normal_relative_path` verification:
    /// Z3 proves the path is non-empty, not rooted at `/`, has no backslash, and no control bytes
    /// with ZERO `requires`.
    pub fn first_safe_path_byte(path: &SafeRelPath) -> (out: u8)
        ensures
            out == path@[0],
            out != b'/',
            out != b'\\',
            out >= 0x20,
            out != 0x7F,
    {
        let bytes = path.as_str().as_bytes();
        bytes[0]
    }

    /// Downstream proof exercising automatic Verus `Vec<T>` `len(1..=4), distinct` verification:
    /// Z3 proves panic-free `first()` / `last()` and strict distinctness `first != last`
    /// whenever `ids@.len() >= 2` with ZERO `requires`.
    pub fn small_ids_endpoints(ids: &SmallIds) -> (out: (u16, u16))
        ensures
            out.0 == ids@[0],
            out.1 == ids@[ids@.len() - 1],
            ids@.len() >= 2 ==> out.0 != out.1,
    {
        let a = *ids.first();
        let b = *ids.last();
        (a, b)
    }

    /// Downstream proof exercising verified atomic `try_push` on `SmallIds` with ZERO `requires`.
    pub fn append_small_id(ids: &mut SmallIds, id: u16) -> (out: bool)
        ensures
            1 <= final(ids)@.len() && final(ids)@.len() <= 4,
            out ==> final(ids)@ == old(ids)@.push(id),
            !out ==> final(ids)@ == old(ids)@,
    {
        ids.try_push(id).is_ok()
    }

    /// Downstream proof exercising exact `SmallIdsError::Len` priority over `Duplicate`
    /// on oversized duplicate inputs in both `try_new` and `try_push`.
    pub fn small_ids_oversized_duplicate_is_len_err(ids: &mut SmallIds) -> (out: (usize, usize))
        requires
            old(ids)@.len() == 4,
        ensures
            final(ids)@ == old(ids)@,
            out.0 == 5,
            out.1 == 5,
    {
        let mut raw: Vec<u16> = Vec::new();
        raw.push(7);
        raw.push(7);
        raw.push(7);
        raw.push(7);
        raw.push(7);
        let new_actual = match SmallIds::try_new(raw) {
            Ok(_) => {
                proof {
                    assert(false);
                }
                0
            }
            Err(SmallIdsError::Len { actual }) => actual,
            Err(SmallIdsError::Duplicate { .. }) => {
                proof {
                    assert(false);
                }
                0
            }
        };
        let dup_elem = *ids.first();
        let push_actual = match ids.try_push(dup_elem) {
            Ok(()) => {
                proof {
                    assert(false);
                }
                0
            }
            Err(SmallIdsError::Len { actual }) => actual,
            Err(SmallIdsError::Duplicate { .. }) => {
                proof {
                    assert(false);
                }
                0
            }
        };
        (new_actual, push_actual)
    }

    /// Downstream proof exercising exact `try_new_all` / `try_new_all_capped`
    /// error count and truncation postconditions on `BoundedWindow`.
    pub fn bounded_window_report_truncation() -> (out: (usize, bool, usize, bool))
        ensures
            out.0 == 2,
            !out.1,
            out.2 == 1,
            out.3,
    {
        let (all_len, all_trunc) = match BoundedWindow::try_new_all(0, 200) {
            Ok(_) => {
                proof {
                    assert(false);
                }
                (0, false)
            }
            Err(rep) => (rep.errors().len(), rep.is_truncated()),
        };
        let (cap_len, cap_trunc) = match BoundedWindow::try_new_all_capped(1, 0, 200) {
            Ok(_) => {
                proof {
                    assert(false);
                }
                (0, false)
            }
            Err(rep) => (rep.errors().len(), rep.is_truncated()),
        };
        (all_len, all_trunc, cap_len, cap_trunc)
    }

    /// Downstream proof exercising verified `len(1..=8)` on non-`Copy` `Vec<String>` and `Clone`.
    pub fn clone_first_tag(tags: &NonEmptyTags) -> (out: usize)
        ensures
            1 <= out && out <= 8,
    {
        let cloned = tags.clone();
        let _first = cloned.first();
        cloned.as_inner().len()
    }

    /// Proves that cloning a bounded numeric vector preserves exact sequence equality.
    pub fn same_readings(readings: &Readings) -> (out: Readings)
        ensures
            out@ == readings@,
    {
        readings.clone()
    }

    /// Downstream proof exercising verified `distinct` on `Vec<u32>`.
    pub fn unique_nums_first_two_differ(nums: &UniqueNums) -> (out: Option<(u32, u32)>)
        ensures
            out.is_some() <==> nums@.len() >= 2,
            out matches Some((a, b)) ==> (a == nums@[0] && b == nums@[1] && a != b),
    {
        let v = nums.as_inner();
        if v.len() >= 2 {
            Some((v[0], v[1]))
        } else {
            None
        }
    }

    /// Downstream proof exercising multi-target `widens_to(Port, UserPort)`.
    pub fn widen_ephemeral_port(p: EphemeralPort) -> (out: (Port, UserPort))
        ensures
            out.0@ == p@,
            out.1@ == p@,
    {
        (p.widen_to_port(), p.widen_to_user_port())
    }

    /// Downstream proof exercising ASCII `CharLiteral` (`'-'`) in `each_char(...)`.
    pub fn first_slug_byte(slug: &SlugCode) -> (out: u8)
        ensures
            out == slug@[0],
            (b'a' <= out && out <= b'z') || out == b'-',
    {
        slug.as_str().as_bytes()[0]
    }

    /// Downstream proof exercising verified normalization (`trim_ascii`, `ascii_uppercase`) on `NormalizedCode`.
    pub fn first_normalized_code_byte(code: &NormalizedCode) -> (out: u8)
        ensures
            out == code@[0],
            b'A' <= out && out <= b'Z',
    {
        let _ = NormalizedCode::try_new;
        code.as_str().as_bytes()[0]
    }

    /// Verified helper doubling a fare with wrapping arithmetic.
    fn double_u32(v: u32) -> (res: u32)
        ensures
            res == v.wrapping_mul(2),
    {
        v.wrapping_mul(2)
    }

    /// Verified helper mapping each [`CabinClass`] to its default fare.
    fn cabin_default_fare(cabin: CabinClass) -> (fare: u32)
        ensures
            fare == match cabin {
                CabinClass::Economy => 100u32,
                CabinClass::Business => 300u32,
                CabinClass::First => 900u32,
            },
    {
        match cabin {
            CabinClass::Economy => 100u32,
            CabinClass::Business => 300u32,
            CabinClass::First => 900u32,
        }
    }

    /// Downstream proof exercising verified `TotalMap<CabinClass, u32>` parity (`verus_try_from_pairs`, `from_fn`, `map`, `Clone`).
    pub fn build_and_double_cabin_fares(
        eco: u32,
        biz: u32,
        first: u32,
    ) -> (out: Option<verin::TotalMap<CabinClass, u32>>)
        ensures
            out matches Some(tbl)
                && tbl@.len() == 3
                && tbl@[0] == eco.wrapping_mul(2)
                && tbl@[1] == biz.wrapping_mul(2)
                && tbl@[2] == first.wrapping_mul(2),
    {
        let mut pairs: Vec<(CabinClass, u32)> = Vec::new();
        pairs.push((CabinClass::Economy, eco));
        pairs.push((CabinClass::Business, biz));
        pairs.push((CabinClass::First, first));
        proof {
            use verin::__private::__verus_internal::VerusClosedSet;
            assert(pairs@[0].0.spec_index() == 0);
            assert(pairs@[1].0.spec_index() == 1);
            assert(pairs@[2].0.spec_index() == 2);
        }
        match verin::TotalMap::verus_try_from_pairs(pairs) {
            Ok(tbl) => {
                proof {
                    assert(tbl@[0] == eco);
                    assert(tbl@[1] == biz);
                    assert(tbl@[2] == first);
                }
                let cloned = tbl.clone();
                let doubled = cloned.map(double_u32);
                Some(doubled)
            }
            Err(_err) => {
                proof {
                    use verin::__private::__verus_internal::VerusClosedSet;
                    match _err {
                        verin::TotalMapError::DuplicateKey(_) => {
                            assert(pairs@[0].0.spec_index() == 0);
                            assert(pairs@[1].0.spec_index() == 1);
                            assert(pairs@[2].0.spec_index() == 2);
                            assert(false);
                        }
                        verin::TotalMapError::MissingKey(miss) => {
                            match miss {
                                CabinClass::Economy => {
                                    assert(pairs@[0].0.spec_index() == miss.spec_index());
                                }
                                CabinClass::Business => {
                                    assert(pairs@[1].0.spec_index() == miss.spec_index());
                                }
                                CabinClass::First => {
                                    assert(pairs@[2].0.spec_index() == miss.spec_index());
                                }
                            }
                            assert(false);
                        }
                    }
                }
                None
            }
        }
    }

    /// Downstream proof exercising verified `TotalMap::from_fn`.
    pub fn default_cabin_fares() -> (out: verin::TotalMap<CabinClass, u32>)
        ensures
            out@.len() == 3,
            out@[0] == 100u32,
            out@[1] == 300u32,
            out@[2] == 900u32,
    {
        verin::TotalMap::from_fn(cabin_default_fare)
    }

    /// Downstream proof exercising verified `BTreeMap<u32, u64>` (`len(1..=4)` + verified `Clone`).
    pub fn small_map_size(map: &SmallMap) -> (out: usize)
        ensures
            1 <= out && out <= 4,
            out as nat == map@.len(),
    {
        let cloned = map.clone();
        cloned.len()
    }

    /// Proves that cloning a bounded numeric map preserves exact map equality.
    pub fn same_map(map: &SmallMap) -> (out: SmallMap)
        ensures
            out@ == map@,
    {
        map.clone()
    }

    /// Downstream proof exercising real verified `TotalMap<CabinClass, u32>` O(1) lookup.
    pub fn lookup_cabin_price(prices: &verin::TotalMap<CabinClass, u32>, cabin: CabinClass) -> (out: u32)
        ensures
            out == prices@[cabin@],
    {
        *prices.get(cabin)
    }

    /// Downstream proof exercising verified `#[verin::model]` `try_new_all` returning
    /// a proved-non-empty `ValidationReport` on rejection.
    pub fn make_span_all(start: usize, end: usize) -> (out: Result<EditSpan, usize>)
        ensures
            out matches Ok(span) ==> (span.spec_start() == start && span.spec_end() == end && start < end),
            out matches Err(count) ==> (count >= 1 && start >= end),
    {
        match EditSpan::try_new_all(start, end) {
            Ok(span) => Ok(span),
            Err(report) => Err(report.errors().len()),
        }
    }

    impl BoundedWindow {
        /// Spec predicate enforcing `end >= start`.
        pub open spec fn spec_ordered(start: u16, end: u16) -> bool {
            end >= start
        }

        /// Exec predicate matching [`Self::spec_ordered`].
        #[inline]
        fn check_ordered(start: &u16, end: &u16) -> (out: bool)
            ensures
                out == Self::spec_ordered(*start, *end),
        {
            *end >= *start
        }

        /// Prove panic-free `end - start` within `0..=99` with ZERO `requires`.
        #[inline]
        #[must_use]
        pub fn span_delta(&self) -> (out: u16)
            ensures
                out <= 99,
                out == self.spec_end() - self.spec_start(),
        {
            *self.end() - *self.start()
        }
    }

    /// Downstream proof exercising field-constrained `VerifiedRecord` getters with ZERO `requires`.
    pub fn inspect_verified_record(rec: &VerifiedRecord) -> (out: (u16, usize, usize, u8, u8))
        ensures
            out.0 == rec.spec_score(),
            1 <= out.0 && out.0 <= 100,
            out.1 as nat == rec.spec_tags()@.len(),
            1 <= out.1 && out.1 <= 4,
            out.2 as nat == rec.spec_meta()@.len(),
            1 <= out.2 && out.2 <= 4,
            out.3 == encode_utf8(rec.spec_note()@)[0],
            out.4 == encode_utf8(rec.spec_code()@)[0],
    {
        let score = *rec.score();
        let tags_len = rec.tags().len();
        let meta_len = rec.meta().len();
        let first_note_byte = rec.note().as_str().as_bytes()[0];
        let _ = rec.tags()[0];
        let first_code_byte = rec.code().as_str().as_bytes()[0];
        let _ = rec.attempts();
        let _ = rec.retries();
        let _ = rec.title();
        (score, tags_len, meta_len, first_note_byte, first_code_byte)
    }

    /// Downstream proof exercising verified `Clone::clone` postconditions on
    /// `#[verin::model]` with scalar, `Vec`, `BTreeMap`, and `String` fields.
    pub fn clone_verified_record(rec: &VerifiedRecord) -> (out: VerifiedRecord)
        ensures
            out.spec_score() == rec.spec_score(),
            out.spec_attempts() == rec.spec_attempts(),
            out.spec_retries() == rec.spec_retries(),
            out.spec_tags()@ == rec.spec_tags()@,
            out.spec_meta()@ == rec.spec_meta()@,
            out.spec_code()@ == rec.spec_code()@,
            out.spec_title()@ == rec.spec_title()@,
            out.spec_note()@ == rec.spec_note()@,
    {
        rec.clone()
    }

    /// Downstream proof verifying exact error variant identity and declaration
    /// order on `BoundedWindow::try_new` and `BoundedWindow::try_new_all`.
    pub fn prove_model_report_ordering() {
        let fast_field = BoundedWindow::try_new(0, 200);
        proof {
            assert(fast_field matches Result::Err(BoundedWindowError::Start(_)));
            assert(!(fast_field matches Result::Err(BoundedWindowError::End(_))));
        }

        let fast_check = BoundedWindow::try_new(10, 5);
        proof {
            assert(fast_check matches Result::Err(BoundedWindowError::EndBeforeStart));
        }
        let _ = (&fast_field, &fast_check);

        let both_fields = BoundedWindow::try_new_all(0, 200);
        proof {
            assert(both_fields matches Result::Err(_));
        }
        if let Result::Err(rep) = both_fields {
            proof {
                assert(rep@.len() == 2);
                assert(rep@[0] matches BoundedWindowError::Start(_));
                assert(rep@[1] matches BoundedWindowError::End(_));
                assert(!(rep@[0] matches BoundedWindowError::End(_)));
            }
            let _ = rep;
        }

        let capped_fields = BoundedWindow::try_new_all_capped(1, 0, 200);
        if let Result::Err(rep) = capped_fields {
            proof {
                assert(rep@.len() == 1);
                assert(rep.spec_is_truncated());
                assert(rep@[0] matches BoundedWindowError::Start(_));
            }
            let _ = rep;
        }

        let cross_check = BoundedWindow::try_new_all(10, 5);
        if let Result::Err(rep) = cross_check {
            proof {
                assert(rep@.len() == 1);
                assert(rep@[0] == BoundedWindowError::EndBeforeStart);
            }
            let _ = rep;
        }
    }
}

/// Regression module ensuring Verus-mode macro expansions remain immune to local
/// `Option`/`Result`/`Some`/`None` shadows, `enum VerusClosedSet`, and internal
/// model local-name collisions.
#[allow(dead_code, non_camel_case_types, unused_imports)]
mod verus_hygiene_regression {
    use alloc::collections::BTreeMap;

    type Option = ();
    type Result = ();
    enum ShadowOpt {
        Some,
        None,
    }
    use ShadowOpt::{None, Some};

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum VerusClosedSet {
        #[verin(wire = "a")]
        A,
    }

    #[verin::domain(index_below(4))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct HygienicIdx(usize);

    #[verin::domain(1..=10)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct HygienicNum(u8);

    #[verin::domain(bytes(1..=4), borrowed = HygienicStrRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct HygienicStr(alloc::string::String);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct HygienicMap(BTreeMap<u32, u64>);

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct HygienicModel {
        #[verin(1..=10)]
        __verin_max_errors: u8,
        #[verin(1..=10)]
        __verin_collector: u8,
        #[verin(1..=10)]
        __verin_out: u8,
        #[verin(1..=10)]
        err_tag: u8,
        #[verin(1..=10)]
        expected_err_tags: u8,
        #[verin(1..=10)]
        __verin_matches: u8,
        #[verin(1..=10)]
        __verin_push_step: u8,
        #[verin(1..=10)]
        verin_type_invariant: u8,
    }

    verin::verus! {
        pub(super) open spec fn spec_check(v: u8) -> bool {
            v % 2 == 0
        }

        fn check(v: &u8) -> (out: bool)
            ensures
                out == spec_check(*v),
        {
            *v % 2 == 0
        }
    }

    #[verin::model]
    #[verin::check(Odd, "must be even", exec = check, spec = spec_check)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CallbackHygieneModel {
        #[verin(1..=10)]
        check: u8,
    }

    #[verin::model]
    #[verin::check(Bad, "bad", exec = check, spec = spec_check)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CallbackNameCollisionModel {
        check: u8,
    }
}

/// Regression module ensuring private and `pub(crate)` domains and models do not
/// leak `pub` methods or fail Verus / Rust visibility checks.
mod visibility_regression {
    use alloc::collections::BTreeMap;
    use alloc::vec::Vec;
    #[cfg(verus_keep_ghost)]
    use vstd::prelude::nat;

    #[verin::domain(1..=100)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PrivateWide(u16);

    #[verin::domain(10..=50, widens_to(PrivateWide))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct PrivateNarrow(u16);

    #[verin::domain(index_below(4))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct CrateIdx(usize);

    #[verin::domain(bytes(2..=4), each_char(ascii_uppercase), borrowed = PrivateCodeRef)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PrivateCode(alloc::string::String);

    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PrivateVec(Vec<u16>);

    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct CrateMap(BTreeMap<u32, u64>);

    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PrivateModel {
        #[verin(1..=100)]
        score: u16,
    }

    verin::verus! {
        #[allow(dead_code)]
        fn check_private_domains(
            n: PrivateNarrow,
            idx: CrateIdx,
            arr: &[u8; 4],
            code: &PrivateCode,
            items: &PrivateVec,
            map: &CrateMap,
            model: &PrivateModel,
        ) -> (out: (u16, u8, usize, usize, u16))
            ensures
                out.0 == n@,
                10 <= out.0 && out.0 <= 50,
                out.1 == arr[idx@],
                out.2 as nat == items@.len(),
                1 <= out.2 && out.2 <= 4,
                out.3 as nat == map@.len(),
                1 <= out.3 && out.3 <= 4,
                out.4 == model.spec_score(),
                1 <= out.4 && out.4 <= 100,
        {
            let _ = *n.as_inner();
            let w: PrivateWide = n.widen();
            let elem = *idx.get_from(arr);
            let _ = code.as_domain_ref();
            let vlen = items.as_inner().len();
            let mlen = map.len();
            let s = *model.score();
            (*w.as_inner(), elem, vlen, mlen, s)
        }
    }
}

/// Regression module covering Codex proof-consumer hygiene, relative paths,
/// getter collision allocation, `Self` in field types, and 1-byte closed-set wires.
#[allow(dead_code, non_camel_case_types, unreachable_pub)]
mod proof_consumer_hygiene_regressions {
    // 1. Model field type referencing `Self::SIZE` defined via `vstd::prelude::verus!`.
    mod vstd_self_model {
        verin::verus! {
            pub(crate) open spec fn spec_first_zero(v: [u8; 2]) -> bool {
                v[0] == 0
            }

            fn check_first_zero(v: &[u8; 2]) -> (out: bool)
                ensures
                    out == spec_first_zero(*v),
            {
                v[0] == 0
            }
        }

        #[verin::model]
        #[verin::check(Bad, "first byte must be zero", exec = check_first_zero, spec = spec_first_zero)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        struct SelfSizedModel {
            data: [u8; Self::SIZE],
        }

        #[cfg(verus_keep_ghost)]
        vstd::prelude::verus! {
            impl SelfSizedModel {
                pub const SIZE: usize = 2;
            }
        }
        #[cfg(not(verus_keep_ghost))]
        impl SelfSizedModel {
            pub const SIZE: usize = 2;
        }
    }

    // 2. Legal error variants literally named `spec_err_tag` / `spec_expected_err_tags`,
    //    plus a closed-set variant literally named `spec_wire_bytes`.
    verin::verus! {
        pub open spec fn spec_nz(v: u8) -> bool {
            v != 0
        }

        fn check_nz(v: &u8) -> (out: bool)
            ensures
                out == spec_nz(*v),
        {
            *v != 0
        }
    }

    #[verin::model]
    #[verin::check(spec_err_tag, "must be non-zero", exec = check_nz, spec = spec_nz)]
    #[verin::check(spec_expected_err_tags, "must also be non-zero", exec = check_nz, spec = spec_nz)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TagVariantCollisionModel {
        #[verin(1..=10)]
        val: u8,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WireBytesVariantCollision {
        #[verin(wire = "economy")]
        spec_wire_bytes,
        #[verin(wire = "business")]
        Business,
        #[verin(wire = "first")]
        First,
    }

    // 3. Spec getter permutation collisions (`x`, `x_`, `spec_x`) and associated
    //    `Self::spec_check` callback alongside field `check`.
    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SpecGetterPermutationA {
        #[verin(1..=9)]
        x: u8,
        x_: u8,
        spec_x: u8,
    }

    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SpecGetterPermutationB {
        spec_x: u8,
        x_: u8,
        #[verin(1..=9)]
        x: u8,
    }

    #[verin::model]
    #[verin::check(Bad, "must be even", exec = Self::is_even, spec = Self::spec_check)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct AssociatedSpecCallbackModel {
        #[verin(1..=10)]
        check: u8,
    }

    verin::verus! {
        impl AssociatedSpecCallbackModel {
            pub(crate) open spec fn spec_check(v: u8) -> bool {
                v % 2 == 0
            }

            fn is_even(v: &u8) -> (out: bool)
                ensures
                    out == Self::spec_check(*v),
            {
                *v % 2 == 0
            }
        }
    }

    // 4. Relative `super::` paths in model checks, widening targets, Vec, and BTreeMap.
    mod parent_paths {
        pub use alloc::collections::BTreeMap;
        pub use alloc::vec::Vec;

        verin::verus! {
            pub(crate) open spec fn spec_even(v: u8) -> bool {
                v % 2 == 0
            }

            pub(crate) fn check_even(v: &u8) -> (out: bool)
                ensures
                    out == spec_even(*v),
            {
                *v % 2 == 0
            }
        }

        #[verin::domain(1..=90)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Wide(u8);

        mod child {
            #[verin::model]
            #[verin::check(Bad, "must be even", exec = super::check_even, spec = super::spec_even)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            struct SuperCheckedModel {
                #[verin(1..=20)]
                val: u8,
            }

            #[verin::domain(1..=20, widens_to(super::Wide))]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct SuperNarrow(u8);

            #[verin::domain(len(1..=20))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct SuperVec(super::Vec<u8>);

            #[verin::domain(len_entries(1..=20))]
            #[derive(Debug, PartialEq, Eq)]
            pub struct SuperMap(super::BTreeMap<u8, u8>);
        }
    }

    // 5. One-byte and mixed-length closed-set wire injectivity proofs.
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum OneByteAsc {
        #[verin(wire = "a")]
        A,
        #[verin(wire = "b")]
        B,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum OneByteDesc {
        #[verin(wire = "b")]
        B,
        #[verin(wire = "a")]
        A,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum OneBytePrivate {
        #[verin(wire = "X")]
        X,
        #[verin(wire = "Y")]
        Y,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MixedLengthWires {
        #[verin(wire = "a")]
        ShortA,
        #[verin(wire = "z")]
        ShortZ,
        #[verin(wire = "alpha")]
        LongAlpha,
        #[verin(wire = "ab")]
        MidAb,
    }

    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SharedPrefixWires {
        #[verin(wire = "prefix_0")]
        Zero,
        #[verin(wire = "prefix_1")]
        One,
        #[verin(wire = "prefix_2")]
        Two,
    }
}

/// Verified `struct`, `enum`, `const`, `ghost struct`, and iterative loops
/// inside `verin::verus!` under `#[deny(missing_docs)]`.
#[deny(missing_docs)]
pub mod verus_items_and_loops {
    #[cfg(verus_keep_ghost)]
    use vstd::prelude::int;

    verin::verus! {
        /// Maximum step count verified in specs and exec code.
        pub const MAX_STEPS: usize = 16;

        /// Ghost-only model struct stripped under plain `cargo`.
        pub ghost struct StepGhostModel {
            /// Logical count.
            pub count: int,
        }

        /// Lifecycle action enum whose Verus-synthesized helpers stay warning-free.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum LifecycleAction {
            /// Remain idle.
            Idle,
            /// Advance by a bounded delta.
            Step(u8),
            /// Halt with an error code.
            Halt {
                /// Numeric halt code.
                code: u8,
            },
        }

        impl LifecycleAction {
            /// Returns `true` when this action is [`LifecycleAction::Idle`].
            pub fn is_idle_action(&self) -> (out: bool)
                ensures
                    out == (*self is Idle),
            {
                matches!(self, LifecycleAction::Idle)
            }
        }

        /// Outcome record defined once inside `verin::verus!`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct TransitionOutcome {
            /// Chosen action.
            pub action: LifecycleAction,
            /// Whether the machine is still active.
            pub active: bool,
        }

        /// Sum `0..n` using an iterative `while` loop with `invariant` and `decreases`.
        pub fn sum_up_to(n: u32) -> (out: u64)
            requires
                n <= 1000,
            ensures
                out <= (n as u64) * 1000,
        {
            let mut i: u32 = 0;
            let mut acc: u64 = 0;
            while i < n
                invariant
                    i <= n,
                    n <= 1000,
                    acc <= (i as u64) * 1000,
                decreases
                    n - i,
            {
                acc = acc + (i as u64);
                i = i + 1;
            }
            acc
        }

        /// Count matching bytes using a `for` loop with named Verus iterator and `invariant`.
        pub fn count_zeros(slice: &[u8]) -> (out: usize)
            ensures
                out <= slice.len(),
        {
            let mut count: usize = 0;
            for idx in it: 0..slice.len()
                invariant
                    count <= idx,
                    it.index == idx,
            {
                if slice[idx] == 0 {
                    count = count + 1;
                }
            }
            count
        }

        /// Find the first index `>= start` reaching `limit` using `loop` with `invariant_except_break`, `ensures`, and `decreases`.
        pub fn advance_until(start: u32, limit: u32) -> (out: u32)
            requires
                start <= limit,
            ensures
                out == limit,
        {
            let mut cur = start;
            loop
                invariant_except_break
                    cur <= limit,
                ensures
                    cur == limit,
                decreases
                    limit - cur,
            {
                if cur == limit {
                    break;
                }
                cur = cur + 1;
            }
            cur
        }
    }
}

/// Composite `Copy` model composed purely of existing `#[verin::domain]` types.
#[verin::model]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompositeEventId {
    producer: Port,
    bucket: LedgerBucket,
}

/// Compile-time `const fn new` parity check for composite models.
pub const DEFAULT_EVENT_ID: CompositeEventId =
    CompositeEventId::new(Port::const_new::<80>(), LedgerBucket::const_new::<0>());

/// Composite non-`Copy` `Clone` model composed of existing `verin` string, closed-set, and vec types.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeFlightRecord {
    code: FlightCode,
    cabin: CabinClass,
    tags: NonEmptyTags,
}

/// Model without rules whose fields can change in place.
#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceLog {
    current: Option<(u64, Vec<u64>)>,
    bucket: LedgerBucket,
}

verin::verus! {
    /// Proves an edit through `&mut` to a field, and that the domain in the
    /// other field keeps its own invariant.
    pub fn add_evidence(mut log: EvidenceLog, id: u64) -> (out: (EvidenceLog, usize))
        ensures
            out.1 < 4,
            out.0.spec_bucket() == log.spec_bucket(),
            log.spec_current() matches Some(old) ==> {
                &&& out.0.spec_current() matches Some(new)
                &&& new.1@ == old.1@.push(id)
            },
    {
        if let Some((_, evidence)) = &mut log.current {
            evidence.push(id);
        }
        let bucket = *log.bucket().as_inner();
        (log, bucket)
    }
}

verin::verus! {
    /// Proves that a composite `#[verin::model]` preserves all nested domain
    /// `#[verifier::type_invariant]`s without duplicating primitive constraints.
    pub fn composite_event_id_preserves_invariants(id: CompositeEventId) -> (out: (u16, usize))
        ensures
            1 <= out.0 && out.0 <= 65535,
            out.1 < 4,
    {
        (*id.producer().as_inner(), *id.bucket().as_inner())
    }

    /// Proves that a composite `#[verin::model]` supports verified `new`, `clone`, and `into_parts`.
    pub fn composite_flight_record_roundtrip(
        code: FlightCode,
        cabin: CabinClass,
        tags: NonEmptyTags,
    ) -> (out: CabinClass)
        ensures
            out == cabin,
    {
        let rec = CompositeFlightRecord::new(code, cabin, tags);
        let cloned = rec.clone();
        let (_c, cab, _t) = cloned.into_parts();
        cab
    }
}

/// Generic bounded `Vec<Item>` domain carrying `self@.len() <= 256` into Verus.
#[verin::domain(len(0..=256))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericContext<Item>(Vec<Item>);

/// Generic bounded `BTreeMap<u32, V>` domain carrying `self@.len() <= 16` into Verus.
#[verin::domain(len_entries(0..=16))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericIntTable<V>(BTreeMap<u32, V>);

/// Generic bounded `BTreeMap<K, V>` domain (plain-Rust fallback for arbitrary `K`).
#[verin::domain(len_entries(0..=8))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericAnyMap<K, V>(BTreeMap<K, V>);

verin::verus! {
    /// Proves that a generic bounded `Vec<Item>` domain carries `self@.len() <= 256` into Z3.
    pub fn generic_context_len_bounded<Item: verin::Value>(ctx: &GenericContext<Item>) -> (out: usize)
        ensures
            out == ctx@.len(),
            out <= 256,
    {
        ctx.as_inner().len()
    }

    /// Proves that generic `try_push` preserves `0..=256` when `Item: Clone`.
    pub fn generic_context_push<Item: verin::Value + Clone>(
        ctx: &mut GenericContext<Item>,
        item: Item,
    ) -> (out: Result<(), GenericContextError>)
        ensures
            final(ctx)@.len() <= 256,
            out is Ok ==> final(ctx)@.len() == old(ctx)@.len() + 1,
    {
        ctx.try_push(item)
    }

    /// Proves that cloning a generic bounded vector preserves the per-index `cloned` relation.
    pub fn generic_context_clone<Item: verin::Value + Clone>(
        ctx: &GenericContext<Item>,
    ) -> (out: GenericContext<Item>)
        ensures
            out@.len() == ctx@.len(),
            forall|i: int| 0 <= i < ctx@.len() ==> vstd::pervasive::cloned(ctx@[i], #[trigger] out@[i]),
    {
        ctx.clone()
    }

    /// Proves that a generic `BTreeMap<u32, V>` domain carries `self@.len() <= 16` into Z3.
    pub fn generic_int_table_len<V: verin::Value>(table: &GenericIntTable<V>) -> (out: usize)
        ensures
            out <= 16,
    {
        table.len()
    }

    /// Proves that cloning a generic bounded map preserves the per-key value `cloned` relation.
    pub fn generic_int_table_clone<V: verin::Value + Clone>(
        table: &GenericIntTable<V>,
    ) -> (out: GenericIntTable<V>)
        ensures
            out@.dom() == table@.dom(),
            forall|key: u32| table@.dom().contains(key) ==>
                vstd::pervasive::cloned(table@[key], #[trigger] out@[key]),
    {
        table.clone()
    }
}

verin::verus! {
    /// Shared named upper bound for `ConstPlaceId`.
    pub const MAX_PLACES: u16 = 256;

    /// Shared named index bound for `ConstSlotIndex`.
    pub const MAX_SLOTS: usize = 8;

    /// Shared named collection length bound for `ConstItems` and `ConstTable`.
    pub const MAX_CONST_ITEMS: usize = 32;

    /// Shared named character length bound for `ConstLabel`.
    pub const MAX_LABEL_CHARS: usize = 16;
}

/// Numeric domain using a named `const` upper bound (`1..=MAX_PLACES`).
#[verin::domain(1..=MAX_PLACES)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstPlaceId(u16);

/// Index domain using a named `const` bound (`index_below(MAX_SLOTS)`).
#[verin::domain(index_below(MAX_SLOTS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstSlotIndex(usize);

/// Generic collection domain using a named `const` upper bound (`len(0..=MAX_CONST_ITEMS)`).
#[verin::domain(len(0..=MAX_CONST_ITEMS))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstItems<Item>(Vec<Item>);

/// Map domain using a named `const` upper bound (`len_entries(0..=MAX_CONST_ITEMS)`).
#[verin::domain(len_entries(0..=MAX_CONST_ITEMS))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstTable<V>(BTreeMap<u32, V>);

/// String domain using a named `const` upper bound (`chars(1..=MAX_LABEL_CHARS)`).
#[verin::domain(chars(1..=MAX_LABEL_CHARS))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstLabel(String);

verin::verus! {
    /// Proves that `ConstPlaceId` carries `1 <= self@ <= MAX_PLACES` into Z3.
    pub fn const_place_id_within_limit(id: ConstPlaceId) -> (out: u16)
        ensures
            1 <= out && out <= MAX_PLACES,
    {
        *id.as_inner()
    }

    /// Proves that `ConstSlotIndex` safely indexes `[u8; MAX_SLOTS]`.
    pub fn const_slot_lookup(idx: ConstSlotIndex, slots: &[u8; MAX_SLOTS]) -> (out: u8)
        ensures
            out == slots[idx@],
    {
        *idx.get_from(slots)
    }

    /// Proves that `ConstItems<Item>` carries `self@.len() <= MAX_CONST_ITEMS`.
    pub fn const_items_bounded<Item: verin::Value>(items: &ConstItems<Item>) -> (out: usize)
        ensures
            out <= MAX_CONST_ITEMS,
    {
        items.as_inner().len()
    }

    /// Proves that `ConstTable<V>` carries `self@.len() <= MAX_CONST_ITEMS`.
    pub fn const_table_bounded<V: verin::Value>(table: &ConstTable<V>) -> (out: usize)
        ensures
            out <= MAX_CONST_ITEMS,
    {
        table.len()
    }

    /// Proves that `ConstLabel` carries `1 <= chars.len() <= MAX_LABEL_CHARS`.
    pub fn const_label_non_empty(label: &ConstLabel) -> (out: &str)
        ensures
            1 <= out@.len() && out@.len() <= MAX_LABEL_CHARS,
    {
        label.as_str()
    }
}

/// Unsigned non-zero domain (`1..=100`) auto-canonicalized to `AtMost<100>`.
#[verin::domain(1..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonZeroPercent(core::num::NonZeroU8);

/// Signed non-zero domain (`-10..=10`) using generic `core::num::NonZero<i16>`.
#[verin::domain(-10..=10)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonZeroDelta(core::num::NonZero<i16>);

verin::verus! {
    /// Proves `NonZeroPercent` preserves `1 <= out <= 100` and `const_new` in Z3.
    pub fn nonzero_percent_bounds(pct: NonZeroPercent) -> (out: u8)
        ensures
            1 <= out && out <= 100,
    {
        let _half = NonZeroPercent::const_new::<50>();
        pct.into_inner().get()
    }

    /// Proves `NonZeroDelta` carries `-10 <= out <= 10 && out != 0` into Z3.
    pub fn nonzero_delta_bounds(delta: NonZeroDelta) -> (out: i16)
        ensures
            -10i16 <= out && out <= 10i16 && out != 0i16,
    {
        let _neg = NonZeroDelta::const_new::<-3>();
        let _pos = NonZeroDelta::const_new::<3>();
        delta.as_inner().get()
    }
}

/// Parent-scope constant shadowed inside `s14_nested` to verify `super::CAP` resolution.
pub mod s14_scope {
    use alloc::vec::Vec;

    verin::verus! {
        /// Outer capacity observed by `s14_nested::super::CAP`.
        pub const CAP: usize = 6;

        /// Named constant literally named `N` to verify `const_new` parameter hygiene.
        pub const N: u16 = 12;

        /// Named index constant literally named `N` in a sub-module.
        pub const IDX_N: usize = 4;
    }

    /// Numeric domain bounded by a constant literally named `N`.
    #[verin::domain(1..=N)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BoundedByN(u16);

    /// Index domain bounded by `IDX_N`.
    #[verin::domain(index_below(IDX_N))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct IndexByN(usize);

    /// Composite model using raw keyword identifier `r#type`.
    #[allow(non_camel_case_types)]
    #[verin::model]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct r#type {
        /// Inner bounded field.
        bound: BoundedByN,
    }

    /// Submodule isolating `pub enum r#type` from `struct r#type`.
    pub mod raw_enum {
        verin::verus! {
            /// Public enum with raw keyword identifier `r#type`.
            #[allow(non_camel_case_types)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum r#type {
                /// Single payload variant.
                Val(u8),
            }
        }
    }

    verin::verus! {
        /// Disabled `pub enum` must not leave a dangling re-export under Verus.
        #[cfg(false)]
        pub enum DisabledPublicEnum {
            /// Never compiled.
            Never,
        }

        /// Active branch of mutually exclusive `cfg` `pub enum`.
        #[cfg(all())]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CfgBranchEnum {
            /// Active variant.
            On,
        }

        /// Inactive branch of mutually exclusive `cfg` `pub enum`.
        #[cfg(any())]
        pub enum CfgBranchEnum {
            /// Inactive variant.
            Off,
        }

        /// Proves `const_new` works with a named bound literally called `N`.
        pub fn prove_named_n_const_new() -> (out: u16)
            ensures
                out == 12,
        {
            let v = BoundedByN::const_new::<12>();
            *v.as_inner()
        }
    }

    /// Regression (BH-13): caller `struct N` alongside integer/index domains.
    pub mod caller_struct_n {
        /// Unrelated sibling struct named `N`.
        pub struct N;

        /// Integer domain in the same module as `struct N`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Band(u8);

        /// Index domain in the same module as `struct N`.
        #[verin::domain(index_below(4))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Slot(usize);

        verin::verus! {
            /// Proves `const_new` compiles and verifies alongside `struct N`.
            pub fn prove_struct_n() -> (out: (u8, usize))
                ensures
                    out.0 == 5,
                    out.1 == 2,
            {
                let b = Band::const_new::<5>();
                let s = Slot::const_new::<2>();
                (*b.as_inner(), *s.as_inner())
            }
        }
    }

    /// Regression (BH-13): caller `enum N` alongside an integer domain.
    pub mod caller_enum_n {
        /// Unrelated sibling enum named `N`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum N {
            /// Single variant.
            A,
        }

        /// Integer domain in the same module as `enum N`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Band(u8);

        verin::verus! {
            /// Proves `const_new` compiles and verifies alongside `enum N`.
            pub fn prove_enum_n() -> (out: u8)
                ensures
                    out == 7,
            {
                *Band::const_new::<7>().as_inner()
            }
        }
    }

    /// Regression (BH-13): imported type `use inner::N` alongside an integer domain.
    pub mod caller_import_n {
        /// Helper module exporting a type named `N`.
        pub mod inner {
            /// Imported type named `N`.
            pub struct N;
        }

        pub use inner::N;

        /// Integer domain in the same module as `use inner::N`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Band(u8);

        verin::verus! {
            /// Proves `const_new` compiles and verifies alongside `use inner::N`.
            pub fn prove_import_n() -> (out: u8)
                ensures
                    out == 9,
            {
                *Band::const_new::<9>().as_inner()
            }
        }
    }

    /// Regression (BH-13): hostile `struct __VERIN_VALUE` in the same module.
    pub mod caller_struct_verin_value {
        /// Hostile type matching the internal const parameter name.
        #[allow(non_camel_case_types)]
        pub struct __VERIN_VALUE;

        /// Integer domain in the same module as `struct __VERIN_VALUE`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Band(u8);

        verin::verus! {
            /// Proves braced `{ __VERIN_VALUE }` avoids E0747 even with `struct __VERIN_VALUE`.
            pub fn prove_struct_verin_value() -> (out: u8)
                ensures
                    out == 4,
            {
                *Band::const_new::<4>().as_inner()
            }
        }
    }

    /// Regression (BH-10): 12-field, 11-check model and 12-field inline-constrained model
    /// verifying `try_new`, `try_new_all`, and `try_new_all_capped` in linear Z3 rlimit.
    pub mod linear_model_checks {
        /// 12-field monotonically ordered model with 11 cross-field `#[verin::check]` rules.
        #[verin::model]
        #[verin::check(O1, "a1 <= a2", exec = Self::c1, spec = Self::s1)]
        #[verin::check(O2, "a2 <= a3", exec = Self::c2, spec = Self::s2)]
        #[verin::check(O3, "a3 <= a4", exec = Self::c3, spec = Self::s3)]
        #[verin::check(O4, "a4 <= a5", exec = Self::c4, spec = Self::s4)]
        #[verin::check(O5, "a5 <= a6", exec = Self::c5, spec = Self::s5)]
        #[verin::check(O6, "a6 <= a7", exec = Self::c6, spec = Self::s6)]
        #[verin::check(O7, "a7 <= a8", exec = Self::c7, spec = Self::s7)]
        #[verin::check(O8, "a8 <= a9", exec = Self::c8, spec = Self::s8)]
        #[verin::check(O9, "a9 <= a10", exec = Self::c9, spec = Self::s9)]
        #[verin::check(O10, "a10 <= a11", exec = Self::c10, spec = Self::s10)]
        #[verin::check(O11, "a11 <= a12", exec = Self::c11, spec = Self::s11)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Chain12 {
            a1: u8,
            a2: u8,
            a3: u8,
            a4: u8,
            a5: u8,
            a6: u8,
            a7: u8,
            a8: u8,
            a9: u8,
            a10: u8,
            a11: u8,
            a12: u8,
        }

        verin::verus! {
            impl Chain12 {
                /// Spec check 1.
                pub closed spec fn s1(a1: u8, a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a1 <= a2 }
                /// Spec check 2.
                pub closed spec fn s2(_a1: u8, a2: u8, a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a2 <= a3 }
                /// Spec check 3.
                pub closed spec fn s3(_a1: u8, _a2: u8, a3: u8, a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a3 <= a4 }
                /// Spec check 4.
                pub closed spec fn s4(_a1: u8, _a2: u8, _a3: u8, a4: u8, a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a4 <= a5 }
                /// Spec check 5.
                pub closed spec fn s5(_a1: u8, _a2: u8, _a3: u8, _a4: u8, a5: u8, a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a5 <= a6 }
                /// Spec check 6.
                pub closed spec fn s6(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, a6: u8, a7: u8, _a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a6 <= a7 }
                /// Spec check 7.
                pub closed spec fn s7(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, a7: u8, a8: u8, _a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a7 <= a8 }
                /// Spec check 8.
                pub closed spec fn s8(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, a8: u8, a9: u8, _a10: u8, _a11: u8, _a12: u8) -> bool { a8 <= a9 }
                /// Spec check 9.
                pub closed spec fn s9(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, a9: u8, a10: u8, _a11: u8, _a12: u8) -> bool { a9 <= a10 }
                /// Spec check 10.
                pub closed spec fn s10(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, a10: u8, a11: u8, _a12: u8) -> bool { a10 <= a11 }
                /// Spec check 11.
                pub closed spec fn s11(_a1: u8, _a2: u8, _a3: u8, _a4: u8, _a5: u8, _a6: u8, _a7: u8, _a8: u8, _a9: u8, _a10: u8, a11: u8, a12: u8) -> bool { a11 <= a12 }

                fn c1(a1: &u8, a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s1(*a1, *a2, *_a3, *_a4, *_a5, *_a6, *_a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a1 <= *a2 }
                fn c2(_a1: &u8, a2: &u8, a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s2(*_a1, *a2, *a3, *_a4, *_a5, *_a6, *_a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a2 <= *a3 }
                fn c3(_a1: &u8, _a2: &u8, a3: &u8, a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s3(*_a1, *_a2, *a3, *a4, *_a5, *_a6, *_a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a3 <= *a4 }
                fn c4(_a1: &u8, _a2: &u8, _a3: &u8, a4: &u8, a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s4(*_a1, *_a2, *_a3, *a4, *a5, *_a6, *_a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a4 <= *a5 }
                fn c5(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, a5: &u8, a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s5(*_a1, *_a2, *_a3, *_a4, *a5, *a6, *_a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a5 <= *a6 }
                fn c6(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, a6: &u8, a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s6(*_a1, *_a2, *_a3, *_a4, *_a5, *a6, *a7, *_a8, *_a9, *_a10, *_a11, *_a12) { *a6 <= *a7 }
                fn c7(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, a7: &u8, a8: &u8, _a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s7(*_a1, *_a2, *_a3, *_a4, *_a5, *_a6, *a7, *a8, *_a9, *_a10, *_a11, *_a12) { *a7 <= *a8 }
                fn c8(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, a8: &u8, a9: &u8, _a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s8(*_a1, *_a2, *_a3, *_a4, *_a5, *_a6, *_a7, *a8, *a9, *_a10, *_a11, *_a12) { *a8 <= *a9 }
                fn c9(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, a9: &u8, a10: &u8, _a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s9(*_a1, *_a2, *_a3, *_a4, *_a5, *_a6, *_a7, *_a8, *a9, *a10, *_a11, *_a12) { *a9 <= *a10 }
                fn c10(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, a10: &u8, a11: &u8, _a12: &u8) -> (out: bool) ensures out == Self::s10(*_a1, *_a2, *_a3, *_a4, *_a5, *_a6, *_a7, *_a8, *_a9, *a10, *a11, *_a12) { *a10 <= *a11 }
                fn c11(_a1: &u8, _a2: &u8, _a3: &u8, _a4: &u8, _a5: &u8, _a6: &u8, _a7: &u8, _a8: &u8, _a9: &u8, _a10: &u8, a11: &u8, a12: &u8) -> (out: bool) ensures out == Self::s11(*_a1, *_a2, *_a3, *_a4, *_a5, *_a6, *_a7, *_a8, *_a9, *_a10, *a11, *a12) { *a11 <= *a12 }
            }
        }

        /// 12-field model with 12 inline field bounds verifying linear field-check proofs.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct InlineFields12 {
            #[verin(1..=10)]
            f1: u8,
            #[verin(1..=10)]
            f2: u8,
            #[verin(1..=10)]
            f3: u8,
            #[verin(1..=10)]
            f4: u8,
            #[verin(1..=10)]
            f5: u8,
            #[verin(1..=10)]
            f6: u8,
            #[verin(1..=10)]
            f7: u8,
            #[verin(1..=10)]
            f8: u8,
            #[verin(1..=10)]
            f9: u8,
            #[verin(1..=10)]
            f10: u8,
            #[verin(1..=10)]
            f11: u8,
            #[verin(1..=10)]
            f12: u8,
        }
    }

    /// Regression (BH-9): 32-member spelling-sensitive closed set (`vx::m2`) and
    /// 64-member shared-prefix closed set (`vx2::pref64`) verifying in linear rlimit.
    pub mod linear_closed_set_proofs {
        /// 32-member closed set ending in `check_core_ensures_snapshot`.
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CheckSuite32 {
            /// Variant 1.
            #[verin(wire = "check_fmt")]
            V1,
            /// Variant 2.
            #[verin(wire = "check_clippy")]
            V2,
            /// Variant 3.
            #[verin(wire = "check_doc")]
            V3,
            /// Variant 4.
            #[verin(wire = "check_tests")]
            V4,
            /// Variant 5.
            #[verin(wire = "check_coverage")]
            V5,
            /// Variant 6.
            #[verin(wire = "check_mutants")]
            V6,
            /// Variant 7.
            #[verin(wire = "check_deny")]
            V7,
            /// Variant 8.
            #[verin(wire = "check_audit")]
            V8,
            /// Variant 9.
            #[verin(wire = "check_machete")]
            V9,
            /// Variant 10.
            #[verin(wire = "check_msrv")]
            V10,
            /// Variant 11.
            #[verin(wire = "check_examples")]
            V11,
            /// Variant 12.
            #[verin(wire = "check_readme")]
            V12,
            /// Variant 13.
            #[verin(wire = "check_spelling")]
            V13,
            /// Variant 14.
            #[verin(wire = "check_links")]
            V14,
            /// Variant 15.
            #[verin(wire = "check_schema")]
            V15,
            /// Variant 16.
            #[verin(wire = "check_golden")]
            V16,
            /// Variant 17.
            #[verin(wire = "check_snapshot")]
            V17,
            /// Variant 18.
            #[verin(wire = "check_verus_core")]
            V18,
            /// Variant 19.
            #[verin(wire = "check_verus_consumer")]
            V19,
            /// Variant 20.
            #[verin(wire = "check_no_std")]
            V20,
            /// Variant 21.
            #[verin(wire = "check_features")]
            V21,
            /// Variant 22.
            #[verin(wire = "check_hack")]
            V22,
            /// Variant 23.
            #[verin(wire = "check_udeps")]
            V23,
            /// Variant 24.
            #[verin(wire = "check_semver")]
            V24,
            /// Variant 25.
            #[verin(wire = "check_license")]
            V25,
            /// Variant 26.
            #[verin(wire = "check_typos")]
            V26,
            /// Variant 27.
            #[verin(wire = "check_taplo")]
            V27,
            /// Variant 28.
            #[verin(wire = "check_yaml")]
            V28,
            /// Variant 29.
            #[verin(wire = "check_actionlint")]
            V29,
            /// Variant 30.
            #[verin(wire = "check_shellcheck")]
            V30,
            /// Variant 31.
            #[verin(wire = "check_markdown")]
            V31,
            /// Variant 32.
            #[verin(wire = "check_core_ensures_snapshot")]
            V32,
        }

        /// 64-member closed set sharing a 25-byte wire prefix.
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[allow(missing_docs)]
        pub enum SharedPrefix64 {
            #[verin(wire = "check_long_shared_prefix_01")]
            V1,
            #[verin(wire = "check_long_shared_prefix_02")]
            V2,
            #[verin(wire = "check_long_shared_prefix_03")]
            V3,
            #[verin(wire = "check_long_shared_prefix_04")]
            V4,
            #[verin(wire = "check_long_shared_prefix_05")]
            V5,
            #[verin(wire = "check_long_shared_prefix_06")]
            V6,
            #[verin(wire = "check_long_shared_prefix_07")]
            V7,
            #[verin(wire = "check_long_shared_prefix_08")]
            V8,
            #[verin(wire = "check_long_shared_prefix_09")]
            V9,
            #[verin(wire = "check_long_shared_prefix_10")]
            V10,
            #[verin(wire = "check_long_shared_prefix_11")]
            V11,
            #[verin(wire = "check_long_shared_prefix_12")]
            V12,
            #[verin(wire = "check_long_shared_prefix_13")]
            V13,
            #[verin(wire = "check_long_shared_prefix_14")]
            V14,
            #[verin(wire = "check_long_shared_prefix_15")]
            V15,
            #[verin(wire = "check_long_shared_prefix_16")]
            V16,
            #[verin(wire = "check_long_shared_prefix_17")]
            V17,
            #[verin(wire = "check_long_shared_prefix_18")]
            V18,
            #[verin(wire = "check_long_shared_prefix_19")]
            V19,
            #[verin(wire = "check_long_shared_prefix_20")]
            V20,
            #[verin(wire = "check_long_shared_prefix_21")]
            V21,
            #[verin(wire = "check_long_shared_prefix_22")]
            V22,
            #[verin(wire = "check_long_shared_prefix_23")]
            V23,
            #[verin(wire = "check_long_shared_prefix_24")]
            V24,
            #[verin(wire = "check_long_shared_prefix_25")]
            V25,
            #[verin(wire = "check_long_shared_prefix_26")]
            V26,
            #[verin(wire = "check_long_shared_prefix_27")]
            V27,
            #[verin(wire = "check_long_shared_prefix_28")]
            V28,
            #[verin(wire = "check_long_shared_prefix_29")]
            V29,
            #[verin(wire = "check_long_shared_prefix_30")]
            V30,
            #[verin(wire = "check_long_shared_prefix_31")]
            V31,
            #[verin(wire = "check_long_shared_prefix_32")]
            V32,
            #[verin(wire = "check_long_shared_prefix_33")]
            V33,
            #[verin(wire = "check_long_shared_prefix_34")]
            V34,
            #[verin(wire = "check_long_shared_prefix_35")]
            V35,
            #[verin(wire = "check_long_shared_prefix_36")]
            V36,
            #[verin(wire = "check_long_shared_prefix_37")]
            V37,
            #[verin(wire = "check_long_shared_prefix_38")]
            V38,
            #[verin(wire = "check_long_shared_prefix_39")]
            V39,
            #[verin(wire = "check_long_shared_prefix_40")]
            V40,
            #[verin(wire = "check_long_shared_prefix_41")]
            V41,
            #[verin(wire = "check_long_shared_prefix_42")]
            V42,
            #[verin(wire = "check_long_shared_prefix_43")]
            V43,
            #[verin(wire = "check_long_shared_prefix_44")]
            V44,
            #[verin(wire = "check_long_shared_prefix_45")]
            V45,
            #[verin(wire = "check_long_shared_prefix_46")]
            V46,
            #[verin(wire = "check_long_shared_prefix_47")]
            V47,
            #[verin(wire = "check_long_shared_prefix_48")]
            V48,
            #[verin(wire = "check_long_shared_prefix_49")]
            V49,
            #[verin(wire = "check_long_shared_prefix_50")]
            V50,
            #[verin(wire = "check_long_shared_prefix_51")]
            V51,
            #[verin(wire = "check_long_shared_prefix_52")]
            V52,
            #[verin(wire = "check_long_shared_prefix_53")]
            V53,
            #[verin(wire = "check_long_shared_prefix_54")]
            V54,
            #[verin(wire = "check_long_shared_prefix_55")]
            V55,
            #[verin(wire = "check_long_shared_prefix_56")]
            V56,
            #[verin(wire = "check_long_shared_prefix_57")]
            V57,
            #[verin(wire = "check_long_shared_prefix_58")]
            V58,
            #[verin(wire = "check_long_shared_prefix_59")]
            V59,
            #[verin(wire = "check_long_shared_prefix_60")]
            V60,
            #[verin(wire = "check_long_shared_prefix_61")]
            V61,
            #[verin(wire = "check_long_shared_prefix_62")]
            V62,
            #[verin(wire = "check_long_shared_prefix_63")]
            V63,
            #[verin(wire = "check_long_shared_prefix_64")]
            V64,
        }
    }

    /// `BH-11` tuple-field Verus `Clone` regressions (`b/vx4/run4.sh` plus
    /// checked, non-`Copy`, nested, and unit tuple fields).
    pub mod tuple_field_clone {
        use alloc::string::String;

        /// Composite `Copy` model with a `(u8, u8)` tuple field.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CopyTupleModel {
            d: (u8, u8),
        }

        /// Checked `Copy` model with a tuple field and cross-field Verus check.
        #[verin::model]
        #[verin::check(Ordered, "d.0 <= d.1", exec = Self::ordered, spec = Self::spec_ordered)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CheckedCopyTupleModel {
            d: (u8, u8),
        }

        /// Composite non-`Copy` model with nested and empty tuple fields.
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct NestedTupleModel {
            pair: (u8, String),
            nested: ((u8, bool), (u16, i8)),
            unit: (),
        }

        verin::verus! {
            impl CheckedCopyTupleModel {
                /// Specification predicate for `d.0 <= d.1`.
                pub open spec fn spec_ordered(d: (u8, u8)) -> bool {
                    d.0 <= d.1
                }

                /// Executable check for `d.0 <= d.1`.
                pub fn ordered(d: &(u8, u8)) -> (ok: bool)
                    ensures
                        ok == Self::spec_ordered(*d),
                {
                    d.0 <= d.1
                }
            }

            /// Proves `CopyTupleModel::clone` preserves both tuple components.
            pub fn prove_copy_tuple_clone(m: CopyTupleModel) -> (out: (u8, u8))
                ensures
                    out == m.spec_d(),
            {
                let c = m.clone();
                *c.d()
            }

            /// Proves `CheckedCopyTupleModel::clone` preserves its invariant and fields.
            pub fn prove_checked_copy_tuple_clone(m: CheckedCopyTupleModel) -> (out: (u8, u8))
                ensures
                    out == m.spec_d(),
                    out.0 <= out.1,
            {
                let c = m.clone();
                *c.d()
            }

            /// Proves `NestedTupleModel::clone` preserves nested tuple values.
            pub fn prove_nested_tuple_clone(
                m: &NestedTupleModel,
            ) -> (out: ((u8, bool), (u16, i8)))
                ensures
                    out == m.spec_nested(),
            {
                let c = m.clone();
                *c.nested()
            }
        }
    }

    /// `BH-11` opaque Verus bridges for plain-Rust fallback domains and models
    /// used inside enclosing `#[verin::model]` structs (`b/vx4/run.sh`).
    pub mod opaque_domain_model_fields {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::time::Duration;

        /// Verus-eligible element domain for `Vec<Domain>` fallback test.
        #[verin::domain(0..=9)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct Digit(u8);

        /// Plain-Rust fallback `Vec<Domain>` domain.
        #[verin::domain(len(1..=10))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct DigitList(Vec<Digit>);

        /// Plain-Rust fallback `Duration` domain.
        #[verin::domain(1ms..=5s)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct RetryDelay(Duration);

        /// Plain-Rust fallback `f64` domain.
        #[verin::domain(0.0..=1.0)]
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Ratio(f64);

        /// Plain-Rust fallback Unicode `trim` string domain.
        #[verin::domain(normalize(trim), chars(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct TrimmedLabel(String);

        /// Plain-Rust fallback non-ASCII `each_char` string domain with borrowed view.
        #[verin::domain(each_char('α' | 'β'), borrowed = GreekTagRef)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct GreekTag(String);

        /// Plain-Rust fallback generic distinct `Vec` domain.
        #[verin::domain(len(1..=4), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct UniqueList<T: Ord>(Vec<T>);

        /// Plain-Rust fallback non-int-key `BTreeMap` domain.
        #[verin::domain(len_entries(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct LabelCounts(BTreeMap<String, u8>);

        /// Plain-Rust fallback generic non-int-key `BTreeMap` domain.
        #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct GenericFallbackMap<K: Ord, V>(BTreeMap<K, V>);

        /// L72 self-shadowing generic fallback `BTreeMap` domain (`Lookup<Lookup, V>`).
        #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
        pub struct Lookup<Lookup: Ord, V>(BTreeMap<Lookup, V>);

        /// L73 type alias colliding with the default opaque bridge name.
        pub type __VerinExOpaque = u8;

        /// L73 generic fallback `Vec` domain referencing `__VerinExOpaque` in its default/bound.
        #[verin::domain(len(1..=4), distinct, no_serde, no_schemars, no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct HygieneUnique<T: Ord = __VerinExOpaque>(Vec<T>);

        /// Plain-Rust fallback `&self`-checked model.
        #[verin::model]
        #[verin::check(Ordered, "a <= b", Self::ordered)]
        #[derive(Debug, PartialEq, Eq)]
        pub struct SelfRefPair {
            a: u8,
            b: u8,
        }

        impl SelfRefPair {
            fn ordered(&self) -> bool {
                self.a <= self.b
            }
        }

        /// Composite model holding `Vec<Domain>` fallback.
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ModelWithDigitList {
            a: u8,
            list: DigitList,
        }

        /// Composite `Copy` model holding `Duration` and `f64` domains.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct ModelWithDurationAndRatio {
            delay: RetryDelay,
            ratio: Ratio,
        }

        /// Composite model holding Unicode `trim`, non-ASCII, `Option`, `Vec`,
        /// generic distinct `Vec`, and string-keyed `BTreeMap` fallback domains.
        #[verin::model(no_proptest)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ModelWithOpaqueContainers {
            label: TrimmedLabel,
            greek: GreekTag,
            opt_delay: Option<RetryDelay>,
            delays: Vec<RetryDelay>,
            unique: UniqueList<u8>,
            counts: LabelCounts,
        }

        /// Composite model nesting a `&self`-checked fallback model.
        #[verin::model]
        #[derive(Debug, PartialEq, Eq)]
        pub struct OuterWithSelfRef {
            inner: SelfRefPair,
            c: u8,
        }

        /// Composite model nesting another model that wraps fallback domains,
        /// plus a generic fallback map, L73 bound fallback, and opaque tuple.
        #[verin::model(no_serde, no_schemars, no_proptest)]
        #[derive(Debug, Clone, PartialEq)]
        pub struct OuterNested {
            timing: ModelWithDurationAndRatio,
            digits: ModelWithDigitList,
            lookup: GenericFallbackMap<String, u8>,
            hygiene: HygieneUnique<u8>,
            opaque_pair: (u8, DigitList),
        }

        /// Composite model nesting an L72 self-shadowing generic fallback map.
        #[verin::model(no_serde, no_schemars, no_proptest)]
        pub struct OuterSelfShadowMap {
            lookup: Lookup<String, u8>,
            c: u8,
        }

        verin::verus! {
            /// Proves borrowed view of a non-Verus string domain passes through Verus.
            pub fn pass_greek_ref<'a>(r: GreekTagRef<'a>) -> (out: GreekTagRef<'a>)
                ensures
                    out == r,
            {
                r
            }

            /// Proves a composite model over opaque domains verifies `new`, getters, and `clone`.
            pub fn prove_opaque_model_roundtrip(
                a: u8,
                list: DigitList,
            ) -> (out: u8)
                ensures
                    out == a,
            {
                let m = ModelWithDigitList::new(a, list);
                let _cloned = m.clone();
                *m.a()
            }

            /// Proves nested opaque fallback models preserve sibling field specs.
            pub fn prove_outer_selfref(inner: SelfRefPair, c: u8) -> (out: u8)
                ensures
                    out == c,
            {
                let outer = OuterWithSelfRef::new(inner, c);
                *outer.c()
            }
        }
    }

    /// Child module shadowing `CAP` with `4` while referencing `super::CAP` (`6`).
    pub mod child {
        use super::Vec;
        #[cfg(verus_keep_ghost)]
        use vstd::prelude::old;

        verin::verus! {
            /// Local shadowed capacity (`4 != super::CAP`).
            pub const CAP: usize = 4;
        }

        /// Bounded vector referencing `super::CAP` (`6`), verifying `try_push` lifts `super::`.
        #[verin::domain(len(0..=super::CAP))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SuperCapItems<T>(Vec<T>);

        /// Bounded distinct vector referencing `super::CAP` (`6`), verifying `try_push` lifts `super::`.
        #[verin::domain(len(0..=super::CAP), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SuperCapUnique(Vec<u16>);

        verin::verus! {
            /// Public enum referencing `super::CAP` (must verify length == 6, not 4).
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum SuperSizedEnum {
                /// Six-byte payload from `super::CAP`.
                Buf([u8; super::CAP]),
            }

            /// Proves `SuperSizedEnum::Buf` has length 6 (`super::CAP`), agreeing with plain Rust.
            pub fn prove_super_enum_len(e: &SuperSizedEnum) -> (out: usize)
                ensures
                    out == 6,
            {
                match e {
                    SuperSizedEnum::Buf(arr) => arr.len(),
                }
            }

            /// Proves `SuperCapItems::try_push` resolves `super::CAP` to 6.
            pub fn prove_super_cap_push(items: &mut SuperCapItems<u8>, x: u8)
                requires
                    old(items)@.len() < 6,
                ensures
                    final(items)@.len() == old(items)@.len() + 1,
            {
                let _res = items.try_push(x);
                proof {
                    assert(_res.is_ok());
                }
            }

            /// Proves `SuperCapUnique::try_push` resolves `super::CAP` to 6.
            pub fn prove_super_cap_unique_push(items: &mut SuperCapUnique, x: u16) -> (out: bool)
                ensures
                    out ==> final(items)@.len() == old(items)@.len() + 1,
            {
                items.try_push(x).is_ok()
            }
        }
    }

    /// Raw `#[r#derive(r#Clone)]` and raw/parenthesized collection & string spellings under Verus.
    #[allow(unused_parens)]
    pub mod raw_spellings {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        /// Non-`Copy` numeric domain with `#[r#derive(r#Clone)]`.
        #[rustfmt::skip]
        #[verin::domain(1..=10)]
        #[r#derive(Debug, r#Clone, PartialEq, Eq)]
        pub struct RawCloneNum(u8);

        /// Composite model with `#[r#derive(r#Clone)]` and `try_new` field name.
        #[rustfmt::skip]
        #[verin::model]
        #[r#derive(Debug, r#Clone, PartialEq, Eq)]
        pub struct RawCloneComposite {
            /// Field named `try_new` (allowed on composite models).
            try_new: RawCloneNum,
        }

        /// Checked model with raw/parenthesized `String`, `Vec`, and `BTreeMap` spellings.
        #[rustfmt::skip]
        #[verin::model]
        #[r#derive(Debug, r#Clone, PartialEq, Eq)]
        pub struct RawSpellingModel {
            /// Parenthesized `String` field.
            #[verin(bytes(1..=8))]
            label: (String),
            /// Raw `r#Vec` field.
            #[verin(len(0..=4))]
            items: r#Vec<u8>,
            /// Parenthesized `BTreeMap` field.
            #[verin(len_entries(0..=4))]
            table: (BTreeMap<u8, u8>),
        }

        /// Generic collection with default type parameter under Verus.
        #[rustfmt::skip]
        #[verin::domain(len(0..=4))]
        #[r#derive(Debug, r#Clone, PartialEq, Eq)]
        pub struct DefaultVerusVec<T = u8,>(Vec<T>);

        /// Generic map with default type parameters under Verus.
        #[rustfmt::skip]
        #[verin::domain(len_entries(0..=4))]
        #[r#derive(Debug, r#Clone, PartialEq, Eq)]
        pub struct DefaultVerusMap<K = u8, V = K,>(BTreeMap<K, V>);

        verin::verus! {
            /// Proves `RawCloneNum::clone` preserves its carried invariant.
            pub fn prove_raw_clone_num(x: &RawCloneNum) -> (out: u8)
                ensures
                    1 <= out && out <= 10,
            {
                let c = x.clone();
                *c.as_inner()
            }

            /// Proves `RawSpellingModel` stays Verus-verified across raw/parenthesized types.
            pub fn prove_raw_spelling_model(m: &RawSpellingModel) -> (out: usize)
                ensures
                    out <= 4,
            {
                m.items().len()
            }
        }
    }

    /// Regression coverage for S15-1 (`verin::verus!` `impl` associated types,
    /// inner attributes, and `impl`-body macros matching `symbiote-context`).
    pub mod s15_1_impl_items {
        use alloc::vec::Vec;
        #[cfg(verus_keep_ghost)]
        use vstd::prelude::{Seq, View};

        verin::verus! {
            /// Generic container whose `View` impl lives inside `verin::verus!`.
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ContextBox<Item> {
                items: Vec<Item>,
            }
        }

        #[cfg(verus_keep_ghost)]
        verin::verus! {
            impl<Item> View for ContextBox<Item> {
                #![allow(dead_code)]
                type V = Seq<Item>;

                closed spec fn view(&self) -> Seq<Item> {
                    self.items@
                }
            }
        }

        verin::verus! {
            impl<Item> ContextBox<Item> {
                #![allow(dead_code)]

                /// Constructs an empty [`ContextBox`] with proven zero length.
                pub fn empty() -> (out: Self)
                    ensures
                        out@.len() == 0,
                {
                    Self { items: Vec::new() }
                }
            }
        }
    }

    /// Regression coverage for S16-A (`ValidationCollector::into_report` non-redundant
    /// postcondition, `TotalMap::map` value-scoped callback precondition, and `const fn`
    /// parity on `refined_index` / `get_mut_from`).
    pub mod s16_a_report_total_map_const_parity {
        use crate::{CabinClass, LedgerBucket};

        /// Compile-time `const` call to `#[verin::closed_set]` `refined_index`.
        pub const ECONOMY_INDEX: verin::Refined<usize, verin::IndexBelow<3>> =
            CabinClass::Economy.refined_index();

        /// `const fn` mutating an array slot via `Refined::<usize, IndexBelow<4>>::get_mut_from`.
        pub const fn bump_refined_slot(
            idx: &verin::Refined<usize, verin::IndexBelow<4>>,
            arr: &mut [u32; 4],
        ) -> u32 {
            let slot = idx.get_mut_from(arr);
            *slot = slot.wrapping_add(1);
            *slot
        }

        /// `const fn` mutating an array slot via `#[verin::domain(index_below(4))]` `get_mut_from`.
        pub const fn bump_bucket_slot(idx: &LedgerBucket, arr: &mut [u32; 4]) -> u32 {
            let slot = idx.get_mut_from(arr);
            *slot = slot.wrapping_add(1);
            *slot
        }

        verin::verus! {
            /// Proves `ValidationCollector::into_report` implies non-empty report length
            /// without repeating `r@.len() >= 1` in its postcondition.
            pub fn prove_into_report_nonempty(err: u8) -> (out: usize)
                ensures
                    out == 1,
            {
                let cap = verin::Refined::<usize, verin::AtLeast<1>>::const_try_new(4).unwrap();
                let mut collector = verin::ValidationCollector::<u8>::with_refined_limit(cap);
                collector.push(err);
                match collector.into_report() {
                    Some(report) => {
                        proof {
                            assert(report@.len() >= 1);
                            assert(report@.len() <= 4);
                        }
                        report.errors().len()
                    }
                    None => 0,
                }
            }

            /// Helper mapping each [`CabinClass`] to a value in `1..=3`.
            fn cabin_seed(cabin: CabinClass) -> (v: u8)
                ensures
                    v == match cabin {
                        CabinClass::Economy => 1u8,
                        CabinClass::Business => 2u8,
                        CabinClass::First => 3u8,
                    },
            {
                match cabin {
                    CabinClass::Economy => 1u8,
                    CabinClass::Business => 2u8,
                    CabinClass::First => 3u8,
                }
            }

            /// Callback requiring only `v < 255` (proper subset of `u8`).
            fn increment_lt_255(v: u8) -> (next: u8)
                requires
                    v < 255,
                ensures
                    next == v + 1,
            {
                v + 1
            }

            /// Proves `TotalMap::map` accepts a callback whose `requires` only holds for
            /// values actually stored in the map (`v < 255`), not for all `u8` values.
            pub fn prove_total_map_scoped_callback() -> (out: verin::TotalMap<CabinClass, u8>)
                ensures
                    out@.len() == 3,
                    out@[0] == 2,
                    out@[1] == 3,
                    out@[2] == 4,
            {
                let base = verin::TotalMap::<CabinClass, u8>::from_fn(cabin_seed);
                base.map(increment_lt_255)
            }
        }
    }

    /// Regression coverage for S16-B1 (`spec const` with `spec_fn` & `union()`,
    /// `open(crate)`, `const exec fn`, conditional `verifier::*` attrs, and
    /// forwarded `$body:block`).
    pub mod s16_b1_verus_attr_forms {
        #[cfg(verus_keep_ghost)]
        use vstd::prelude::int;

        macro_rules! wrap_count {
            ($i:ident, $body:block) => {
                verin::verus! {
                    /// Counts `0..n` using a forwarded `$body:block` loop body.
                    pub fn count_with_block(n: u8) -> (out: u8)
                        ensures
                            out == n,
                    {
                        let mut $i: u8 = 0;
                        while $i < n
                            invariant
                                $i <= n,
                            decreases
                                n - $i,
                        $body
                        $i
                    }
                }
            };
        }

        wrap_count!(i, {
            i = i + 1;
        });

        verin::verus! {
            /// Spec function named `union` with a conditional `verifier::inline` attribute.
            #[cfg_attr(all(), verifier::inline)]
            pub open spec fn union() -> int {
                1
            }

            /// Crate-scoped `open(crate)` spec function.
            pub open(crate) spec fn open_crate_one() -> int {
                1
            }

            /// Spec function returning a `spec_fn(int) -> int` closure.
            pub open spec fn identity_fn() -> spec_fn(int) -> int {
                |v: int| v
            }

            /// Verified `const exec fn` proving `open(crate)` and `spec_fn` coexist with exec items.
            pub const exec fn const_exec_add_one(x: u8) -> (out: u8)
                requires
                    x < 255,
                ensures
                    out == x + 1,
            {
                x + 1
            }
        }
    }

    /// Regression coverage for S16-C1 (inert tool attributes, permutation-invariant
    /// proof getters, restored `spec_wire_bytes`/`spec_err_tag`/`spec_expected_err_tags`
    /// shims, and shared `spec_invariant` predicates).
    pub mod s16_c1_attrs_getters_and_shims {
        #[cfg(verus_keep_ghost)]
        use vstd::prelude::{Seq, int};

        use crate::CabinClass;
        use crate::proof_consumer_hygiene_regressions::{
            SpecGetterPermutationA, SpecGetterPermutationB,
        };

        /// Numeric domain carrying an inert `clippy::derive(Default)` tool attribute.
        #[verin::domain(1..=5)]
        #[clippy::derive(Default)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct InertDefaultDomain(u8);

        /// Model carrying an inert `clippy::r#derive(r#Deserialize)` and `clippy::r#cfg`
        /// plus a genuine qualified `core::prelude::v1::derive(Debug, Clone)` alongside an
        /// inert `clippy::derive(Copy)`.
        #[verin::model]
        #[clippy::r#derive(r#Deserialize)]
        #[clippy::derive(Copy)]
        #[core::prelude::v1::derive(Debug, Clone, PartialEq, Eq)]
        pub struct InertAttrVerifiedClone {
            #[clippy::r#cfg(any())]
            #[verin(1..=10)]
            a: u8,
        }

        /// Model carrying only an inert `clippy::derive(Clone)` (does not invent `Clone`).
        #[verin::model]
        #[clippy::derive(Clone)]
        #[derive(Debug, PartialEq, Eq)]
        pub struct InertCloneOnlyModel {
            #[verin(1..=10)]
            a: u8,
        }

        /// Closed set carrying inert `clippy::cfg_attr` attributes on item and variant.
        #[verin::closed_set]
        #[clippy::cfg_attr(all(), derive(Deserialize))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum InertAttrClosedSet {
            /// First variant.
            #[clippy::cfg_attr(all(), cfg(any()))]
            Yes,
            /// Second variant.
            No,
        }

        verin::verus! {
            /// Free specification callback whose name matches `spec_<field>`.
            pub open spec fn spec_nz(v: u8) -> bool {
                v != 0
            }

            /// Free executable callback matching [`spec_nz`].
            pub fn check_nz(v: &u8) -> (out: bool)
                ensures
                    out == spec_nz(*v),
            {
                *v != 0
            }
        }

        /// Model whose field `nz` uses free callback `spec_nz` without renaming `spec_nz()`.
        #[verin::model]
        #[verin::check(Zero, "must be non-zero", exec = check_nz, spec = spec_nz)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct FreeCallbackModel {
            #[verin(0..=10)]
            nz: u8,
        }

        /// Type alias whose name matches `spec_<field>` on a composite model.
        #[allow(non_camel_case_types)]
        pub type spec_value = u16;

        /// Composite model whose field type alias is named `spec_value`.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct AliasTypedComposite {
            value: spec_value,
        }

        verin::verus! {
            /// Proves `FreeCallbackModel` retains `spec_nz()` and exposes `spec_err_tag` /
            /// `spec_expected_err_tags` shims plus shared `spec_invariant()`.
            pub fn prove_free_callback_and_error_shims(raw: u8) -> (out: Option<u8>)
                ensures
                    raw == 0 ==> out.is_none(),
                    1 <= raw && raw <= 10 ==> out == Some(raw),
            {
                match FreeCallbackModel::try_new(raw) {
                    Ok(m) => {
                        let v = *m.nz();
                        proof {
                            assert(m.spec_invariant());
                            assert(m.spec_nz() == raw);
                            assert(v == raw);
                            assert(1 <= raw && raw <= 10);
                        }
                        Some(v)
                    }
                    Err(_e) => {
                        proof {
                            let expected: Seq<int> = FreeCallbackModelError::spec_expected_err_tags(raw);
                            assert(expected.len() > 0);
                            assert(FreeCallbackModelError::spec_err_tag(_e) == expected[0]);
                        }
                        None
                    }
                }
            }

            /// Proves `AliasTypedComposite` retains `spec_value()` even when its field type
            /// is aliased to `spec_value`.
            pub fn prove_alias_composite_getter(v: spec_value) -> (out: spec_value)
                ensures
                    out == v,
            {
                let m = AliasTypedComposite::new(v);
                proof {
                    assert(m.spec_value() == v);
                }
                *m.value()
            }

            /// Proves `SpecGetterPermutationA` and `SpecGetterPermutationB` allocate
            /// identical spec getter names for each field regardless of field order.
            #[allow(dead_code)]
            pub(crate) fn prove_permutation_invariant_getters(
                a: SpecGetterPermutationA,
                b: SpecGetterPermutationB,
            ) -> (out: (u8, u8))
                ensures
                    1 <= out.0 && out.0 <= 9,
                    1 <= out.1 && out.1 <= 9,
                    out.0 == a.spec_x__(),
                    out.1 == b.spec_x__(),
            {
                let ax = *a.x();
                let _ax_ = *a.x_();
                let _aspec_x = *a.spec_x();
                let bx = *b.x();
                let _bx_ = *b.x_();
                let _bspec_x = *b.spec_x();
                proof {
                    assert(a.spec_x_() == _ax_);
                    assert(a.spec_spec_x() == _aspec_x);
                    assert(b.spec_x_() == _bx_);
                    assert(b.spec_spec_x() == _bspec_x);
                }
                (ax, bx)
            }

            /// Proves `CabinClass::spec_wire_bytes` inherent forwarding method matches
            /// `verus_as_bytes`.
            pub fn prove_closed_set_spec_wire_bytes(c: CabinClass) -> (out: &'static [u8])
                ensures
                    out@ =~= c.spec_wire_bytes(),
            {
                c.verus_as_bytes()
            }

            /// Proves verified `Clone` is emitted when `core::prelude::v1::derive(Clone)`
            /// appears alongside an inert `clippy::derive(Copy)`.
            pub fn prove_inert_copy_verified_clone(m: &InertAttrVerifiedClone) -> (out: InertAttrVerifiedClone)
                ensures
                    out.spec_a() == m.spec_a(),
            {
                m.clone()
            }
        }
    }

    /// S16-C2 regressions: caller-scope proof emission without child modules or prelude globs.
    #[allow(non_camel_case_types, non_upper_case_globals)]
    pub mod s16_c2_caller_scope_regressions {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        verin::verus! {
            /// Outer constant shadowed inside [`child_scope`].
            pub const CAP: usize = 3;
            /// Constant literally named `arbitrary` (must not collide with `vstd::prelude::arbitrary`).
            pub const arbitrary: usize = 4;
        }
        /// Outer marker trait shadowed inside [`child_scope`].
        pub use verin::Value as Bound;
        /// Outer payload type referenced via `super::Payload`.
        pub type Payload = u16;

        /// Numeric domain using `arbitrary` as its upper bound.
        #[verin::domain(1..=arbitrary)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ArbitraryBoundNum(usize);

        /// Vec domain using `arbitrary` as its length bound.
        #[verin::domain(len(0..=arbitrary))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ArbitraryBoundVec(Vec<u8>);

        /// Map domain using `arbitrary` as its entry-count bound.
        #[verin::domain(len_entries(0..=arbitrary))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ArbitraryBoundMap(BTreeMap<u32, u64>);

        /// String domain using `arbitrary` as its byte bound.
        #[verin::domain(bytes(1..=arbitrary))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ArbitraryBoundStr(String);

        /// Child scope testing S16-2, S16-9, S16-16, and S16-20.
        pub mod child_scope {
            use alloc::collections::BTreeMap;
            use alloc::string::String;
            use alloc::vec::Vec;
            /// Competing local constant (must NOT be selected by `super::CAP`).
            pub const CAP: usize = 9;
            /// Local constant selected by `self::LEN` inside `choose!`.
            pub const LEN: usize = 1;
            /// Competing local trait (must NOT be selected by `super::Bound`).
            pub trait Bound {}

            macro_rules! choose {
                (self::LEN) => {
                    1usize
                };
                (super::LEN) => {
                    2usize
                };
            }

            macro_rules! pick {
                ($ty:ty) => {
                    $ty
                };
            }

            /// Numeric domain using `super::Payload` alias.
            #[verin::domain(1..=10)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct SuperAliasNum(super::Payload);

            /// Composite model using an opaque macro payload referencing `super::Payload`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct OpaqueMacroModel {
                x: pick!(super::Payload),
            }

            /// Generic Vec with inline `super::Bound` and named `super::CAP`.
            #[verin::domain(len(0..=super::CAP))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct InlineBoundVec<T: super::Bound>(Vec<T>);

            /// Generic Map with inline `super::Bound` and named `super::CAP`.
            #[verin::domain(len_entries(0..=super::CAP))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct InlineBoundMap<T: super::Bound>(BTreeMap<u32, T>);

            /// Generic Vec with colliding generic parameter names (`View`, `Seq`, `Map`, `int`, `nat`, `usize`, `bool`).
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamViewVec<View>(Vec<View>);

            /// Generic Vec with parameter named `Seq`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamSeqVec<Seq>(Vec<Seq>);

            /// Generic Map with parameter named `Map`.
            #[verin::domain(len_entries(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamMapMap<Map>(BTreeMap<u32, Map>);

            /// Generic Vec with parameter named `int`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamIntVec<int>(Vec<int>);

            /// Generic Vec with parameter named `nat`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamNatVec<nat>(Vec<nat>);

            /// Generic Vec with parameter named `usize`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamUsizeVec<usize>(Vec<usize>);

            /// Generic Vec with parameter named `bool`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct ParamBoolVec<bool>(Vec<bool>);

            /// S16-16: sibling declarations sharing legacy module prefixes.
            pub struct __verin_verus_enum_ColEnum(pub u8);
            /// Domain sharing `enum_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct enum_Action(u8);
            /// Domain sharing `model_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct model_Entry(u8);
            /// Model paired with `model_Entry`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Entry {
                #[verin(1..=5)]
                x: u8,
            }
            /// Domain sharing `closed_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct closed_Flag(u8);
            /// Closed set paired with `closed_Flag`.
            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Flag {
                /// On state.
                On,
                /// Off state.
                Off,
            }
            /// Domain sharing `str_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct str_Label(u8);
            /// String domain paired with `str_Label`.
            #[verin::domain(bytes(1..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Label(String);
            /// Domain sharing `vec_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct vec_Bag(u8);
            /// Vec domain paired with `vec_Bag`.
            #[verin::domain(len(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Bag(Vec<u8>);
            /// Domain sharing `map_` prefix.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct map_Dict(u8);
            /// Map domain paired with `map_Dict`.
            #[verin::domain(len_entries(0..=4))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Dict(BTreeMap<u32, u64>);

            verin::verus! {
                /// S16-2: `choose!(self::LEN)` must remain `self::LEN` (1), not `super::LEN` (2).
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub enum Count {
                    /// Fixed-width array sized by `choose!(self::LEN)`.
                    A([u8; choose!(self::LEN)]),
                }

                /// S16-2 / S16-20: `super::CAP` must remain `super::CAP` (3), not local `CAP` (9).
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub enum Packet {
                    /// Fixed-width array sized by `super::CAP`.
                    Buf([u8; super::CAP]),
                    /// Payload referencing `super::Payload`.
                    Val(super::Payload),
                }

                /// S16-9: conditionally disabled `pub enum` via `cfg_attr`.
                #[cfg_attr(all(), cfg(any()))]
                pub enum DisabledCondEnum {
                    /// Never enabled.
                    Never,
                }

                /// S16-9: nested `cfg_attr` disabling a `pub enum`.
                #[cfg_attr(all(), cfg_attr(all(), cfg(any())))]
                pub enum NestedDisabledCondEnum {
                    /// Never enabled.
                    Never,
                }

                /// S16-9: active branch of mutually exclusive `cfg_attr` enum pair.
                #[cfg_attr(all(), cfg(all()))]
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub enum CondAltEnum {
                    /// Active branch.
                    Active,
                }

                /// S16-9: inactive branch of mutually exclusive `cfg_attr` enum pair.
                #[cfg_attr(all(), cfg(any()))]
                pub enum CondAltEnum {
                    /// Inactive branch.
                    Inactive,
                }

                /// S16-16: `pub enum` paired with `struct __verin_verus_enum_ColEnum`.
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub enum ColEnum {
                    /// Variant A.
                    A,
                }

                /// S16-16: `pub enum Action` paired with domain `enum_Action`.
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub enum Action {
                    /// Go variant.
                    Go,
                }

                /// Proves `choose!(self::LEN)` evaluates to 1 (matching plain Rust).
                pub fn prove_count_width() -> (out: usize)
                    ensures
                        out == 1,
                {
                    let c = Count::A([0u8; choose!(self::LEN)]);
                    match c {
                        Count::A(buf) => buf.len(),
                    }
                }

                /// Proves `super::CAP` evaluates to 3 (not local `CAP == 9`).
                pub fn prove_packet_size() -> (out: usize)
                    ensures
                        out == 3,
                {
                    let p = Packet::Buf([0u8; super::CAP]);
                    match p {
                        Packet::Buf(buf) => buf.len(),
                        Packet::Val(_) => 0,
                    }
                }

                /// Proves `InlineBoundVec::try_push` uses `super::CAP` (3) and `super::Bound`.
                pub fn prove_inline_bound_vec_push() -> (out: bool)
                    ensures
                        out,
                {
                    let v0: Result<InlineBoundVec<u8>, _> = InlineBoundVec::try_new(Vec::new());
                    match v0 {
                        Ok(mut v) => {
                            let r = v.try_push(1u8);
                            r.is_ok() && v.as_inner().len() == 1
                        }
                        Err(_) => false,
                    }
                }

                /// Proves `OpaqueMacroModel` verifies with `pick!(super::Payload)`.
                pub fn prove_opaque_macro_model() -> (out: bool)
                    ensures
                        out,
                {
                    let m = OpaqueMacroModel::new(5u16);
                    *m.x() == 5u16
                }
            }
        }

        /// S16-21: user types literally named `Map`, `Seq`, `Set`, and `View` across families.
        pub mod prelude_name_domains {
            /// Numeric domain named `Map`.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Map(u8);
            /// Numeric domain named `Seq`.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Seq(u8);
            /// Numeric domain named `Set`.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Set(u8);
            /// Numeric domain named `View`.
            #[verin::domain(1..=5)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct View(u8);
        }

        /// S16-21: checked models named `Map`, `Seq`, `Set`, and `View`.
        pub mod prelude_name_models {
            /// Checked model named `Map`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Map {
                #[verin(1..=5)]
                x: u8,
            }
            /// Checked model named `Seq`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Seq {
                #[verin(1..=5)]
                x: u8,
            }
            /// Checked model named `Set`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Set {
                #[verin(1..=5)]
                x: u8,
            }
            /// Checked model named `View`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct View {
                #[verin(1..=5)]
                x: u8,
            }
        }

        /// S16-21: composite models named `Map`, `Seq`, `Set`, and `View`.
        pub mod prelude_name_composites {
            /// Composite model named `Map`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Map {
                x: u8,
            }
            /// Composite model named `Seq`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Seq {
                x: u8,
            }
            /// Composite model named `Set`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Set {
                x: u8,
            }
            /// Composite model named `View`.
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct View {
                x: u8,
            }
        }

        /// S16-21: closed sets named `Map`, `Seq`, `Set`, and `View`.
        pub mod prelude_name_closed_sets {
            /// Closed set named `Map`.
            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Map {
                /// Variant A.
                A,
                /// Variant B.
                B,
            }
            /// Closed set named `Seq`.
            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Seq {
                /// Variant A.
                A,
                /// Variant B.
                B,
            }
            /// Closed set named `Set`.
            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum Set {
                /// Variant A.
                A,
                /// Variant B.
                B,
            }
            /// Closed set named `View`.
            #[verin::closed_set]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum View {
                /// Variant A.
                A,
                /// Variant B.
                B,
            }
        }
    }

    /// S16-D1 regressions: Verus-verified loop bounds, trailing commas, and proof erasure.
    #[allow(unused_assignments, unused_variables)]
    pub mod s16_d1_verus_regressions {
        verin::verus! {
            /// Bounds struct with `upper` field.
            pub struct Bounds {
                /// Exclusive upper bound.
                pub upper: usize,
            }

            /// Helper function literally named `invariant`.
            pub fn invariant(x: usize) -> (out: usize)
                ensures
                    out == x,
            {
                x
            }

            /// L65: `0..invariant.upper` must not lose its upper bound.
            pub fn prove_bounded_field(invariant: Bounds) -> (escaped: bool)
                ensures
                    !escaped,
            {
                for i in 0usize..invariant.upper {
                    if i >= invariant.upper {
                        return true;
                    }
                }
                false
            }

            /// L65: `0..invariant(2)` must not lose its upper bound.
            pub fn prove_bounded_call() -> (escaped: bool)
                ensures
                    !escaped,
            {
                for i in 0usize..invariant(2) {
                    if i >= 2 {
                        return true;
                    }
                }
                false
            }

            /// L33: adjacent block after `for i in 0..invariant { ... }` must run once.
            pub fn prove_adjacent_block(invariant: usize) -> (repeated: bool)
                ensures
                    !repeated,
            {
                let mut seen = false;
                for i in 0usize..invariant {
                    if i >= invariant {
                        return true;
                    }
                }
                {
                    if seen {
                        return true;
                    }
                    seen = true;
                }
                false
            }

            /// L29: trailing invariant comma followed by statement executes body only twice.
            pub fn prove_trailing_comma_stmt() -> (out: usize)
                ensures
                    out == 12,
            {
                let mut n = 0usize;
                for i in 0usize..2
                    invariant
                        n == i,
                {
                    n += 1;
                }
                n += 10;
                n
            }

            /// L59: bare `matches` operand in loop invariant preserves loop body boundary.
            pub fn prove_bare_matches_operand(matches: bool) -> (out: usize)
                requires
                    matches,
                ensures
                    out == 12,
            {
                let mut n = 0usize;
                for i in 0usize..2
                    invariant
                        matches,
                        n == i,
                {
                    n += 1;
                }
                if true {
                    n += 10;
                }
                n
            }

            /// L31 & L57: explicit unit proofs and no-else `if` with `;` verify cleanly.
            pub fn prove_unit_and_no_else_if(b: bool) -> (out: u8)
                ensures
                    out == 7,
            {
                let () = { proof {} };
                if b { proof {} };
                match b {
                    true => match b {
                        true => { proof {} },
                        false => {},
                    },
                    false => {},
                }
                7
            }

            /// L63: nonempty proof block inside tuple array length verifies in Verus.
            pub struct ProofLenTuple(pub [u8; { proof { assert(true); } 7 }]);
        }
    }

    /// S16-D2 regressions: forwarded/macro spec types, path keywords, and modifier names.
    #[allow(non_upper_case_globals, unused_macros)]
    pub mod s16_d2_verus_regressions {
        /// Parent alias referenced via `super::Alias` in spec return types.
        pub type Alias = u8;

        macro_rules! byte {
            () => {
                u8
            };
        }

        macro_rules! wrap_spec_ty {
            ($ty:ty) => {
                verin::verus! {
                    /// Forwarded spec identity function.
                    pub open spec fn project(x: $ty) -> $ty {
                        x
                    }

                    /// Preserved constant after forwarded spec function.
                    pub const KEEP: u8 = 7;
                }
            };
        }

        /// Module exercising forwarded tuple type in `verin::verus!`.
        pub mod fwd_pair {
            wrap_spec_ty!((u8, u8));
        }

        /// Child module exercising `Self`/`self`/`super`/`crate`/macro spec types and modifier names.
        pub mod child {
            /// Local alias referenced via `self::LocalAlias`.
            pub type LocalAlias = u8;

            verin::verus! {
                /// Struct for `Self` spec return type test.
                pub struct S {
                    /// Stored byte.
                    pub v: u8,
                }

                impl S {
                    /// Spec method returning `Self`.
                    pub open spec fn ret_self() -> Self {
                        S { v: 1u8 }
                    }

                    /// Spec method returning `&Self`.
                    pub open spec fn ret_ref(x: &Self) -> &Self {
                        x
                    }

                    /// Spec method returning `self::LocalAlias`.
                    pub open spec fn ret_self_mod() -> self::LocalAlias {
                        1u8
                    }

                    /// Spec method returning `super::Alias`.
                    pub open spec fn ret_super_mod() -> super::Alias {
                        1u8
                    }
                }

                /// Spec function returning a macro-expanded type `byte!()`.
                pub open spec fn macro_byte() -> byte!() {
                    7u8
                }

                /// Constant literally named `open`.
                pub const open: u8 = 4;

                /// Proves `macro_byte() == 7` and `S::ret_self().v == 1`.
                pub fn prove_s16_d2() -> (out: u8)
                    ensures
                        out == 4,
                        macro_byte() == 7u8,
                        S::ret_self().v == 1u8,
                {
                    open
                }
            }

            /// Submodule exercising modifier-named spec call inside `spec const`.
            pub mod call_scope {
                #[cfg(verus_keep_ghost)]
                use vstd::prelude::int;

                verin::verus! {
                    /// Spec function literally named `open`.
                    pub open spec fn open() -> int {
                        1
                    }

                    /// Spec function calling `open()`.
                    pub open spec fn one() -> int {
                        open()
                    }

                    /// Proves `one() == 1`.
                    pub proof fn prove_open_call()
                        ensures
                            one() == 1,
                    {
                    }
                }
            }

            /// Submodule without `const open` so `open` can be a parameter name.
            pub mod param_scope {
                verin::verus! {
                    /// Exec function with bare postcondition parameter named `open`.
                    pub fn check_open(open: bool) -> (out: bool)
                        ensures
                            out == open,
                    {
                        open
                    }
                }
            }
        }

        /// S16-D3 regressions: raw helper attrs, restricted closed-set wire proofs,
        /// qualified/aliased/re-exported model callbacks, error-tag callback collisions,
        /// and string fallback domains under Verus.
        #[allow(non_camel_case_types, non_snake_case)]
        pub mod s16_d3_proof_visibility_and_hygiene {
            use alloc::string::String;

            /// Raw `#[r#verin(r#wire = ...)]` on a `pub(crate)` closed set.
            pub mod restricted_sets {
                /// Crate-visible closed set with raw `r#verin` / `r#wire` helper attributes.
                #[verin::closed_set(spec_wire_bytes)]
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub(crate) enum CrateCabin {
                    /// First variant.
                    #[r#verin(r#wire = "ax")]
                    V0,
                    /// Second variant.
                    #[verin(wire = "bx")]
                    V1,
                }

                /// Parent-visible closed set (`pub(super)`).
                #[verin::closed_set(spec_wire_bytes)]
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub(super) enum SuperCabin {
                    /// First variant.
                    #[verin(wire = "s0")]
                    S0,
                    /// Second variant.
                    #[verin(wire = "s1")]
                    S1,
                }

                /// Explicit `pub(in ...)` closed set.
                #[verin::closed_set(spec_wire_bytes)]
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                pub(in crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene)
                enum ScopedCabin {
                    /// First variant.
                    #[verin(wire = "p0")]
                    P0,
                    /// Second variant.
                    #[verin(wire = "p1")]
                    P1,
                }

                /// Private closed set proved within its defining module.
                #[verin::closed_set(spec_wire_bytes)]
                #[allow(dead_code)]
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                enum PrivCabin {
                    #[verin(wire = "q0")]
                    Q0,
                    #[verin(wire = "q1")]
                    Q1,
                }

                verin::verus! {
                    /// Proves private closed-set inherent `spec_wire_bytes` matches `verus_as_bytes`
                    /// and `verus_parse_bytes` inside its defining module.
                    #[allow(dead_code)]
                    pub(crate) fn prove_priv_wire_eq(raw: &[u8]) -> (out: Option<&'static [u8]>)
                        ensures
                            out matches Some(bs) ==> bs@ =~= raw@,
                    {
                        match PrivCabin::verus_parse_bytes(raw) {
                            Some(c) => {
                                let bs = c.verus_as_bytes();
                                proof {
                                    assert(bs@ =~= c.spec_wire_bytes());
                                    assert(
                                        <PrivCabin as verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(c)
                                            =~= c.spec_wire_bytes()
                                    );
                                }
                                Some(bs)
                            }
                            None => None,
                        }
                    }
                }
            }

            use restricted_sets::{CrateCabin, ScopedCabin, SuperCabin};

            verin::verus! {
                /// Proves `pub(crate)`, `pub(super)`, and `pub(in ...)` closed sets expose
                /// `spec_wire_bytes` equality to visible callers outside their defining module.
                #[allow(dead_code)]
                fn prove_restricted_closed_set_wire_eq(
                    c: CrateCabin,
                    s: SuperCabin,
                    p: ScopedCabin,
                    raw: &[u8],
                ) -> (out: (&'static [u8], &'static [u8], &'static [u8]))
                    ensures
                        out.0@ =~= c.spec_wire_bytes(),
                        out.1@ =~= s.spec_wire_bytes(),
                        out.2@ =~= p.spec_wire_bytes(),
                {
                    let bc = c.verus_as_bytes();
                    let bs = s.verus_as_bytes();
                    let bp = p.verus_as_bytes();
                    let _parsed = CrateCabin::verus_parse_bytes(raw);
                    proof {
                        assert(
                            <CrateCabin as verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(c)
                                =~= c.spec_wire_bytes()
                        );
                        if let Some(v) = _parsed {
                            assert(raw@ =~= v.spec_wire_bytes());
                        }
                    }
                    (bc, bs, bp)
                }
            }

            /// Outer module containing a submodule literally named `SameNameModel` to verify
            /// multi-segment paths do not rename `spec_nz()` or `spec_invariant()`.
            pub mod outer_helpers {
                /// Submodule sharing the exact identifier of [`super::SameNameModel`].
                pub mod SameNameModel {
                    verin::verus! {
                        /// Free spec predicate named `spec_nz`.
                        pub open spec fn spec_nz(v: u8) -> bool {
                            v > 0
                        }

                        /// Free spec predicate named `spec_invariant`.
                        pub open spec fn spec_invariant(v: u8) -> bool {
                            v % 2 == 0
                        }

                        /// Exec predicate for `spec_nz`.
                        pub fn check_nz(v: &u8) -> (out: bool)
                            ensures
                                out == spec_nz(*v),
                        {
                            *v > 0
                        }

                        /// Exec predicate for `spec_invariant`.
                        pub fn check_inv(v: &u8) -> (out: bool)
                            ensures
                                out == spec_invariant(*v),
                        {
                            *v % 2 == 0
                        }
                    }
                }
            }

            /// Model using raw `#[r#verin(...)]`, `#[r#verin::r#check(...)]`, and module-qualified
            /// free callbacks whose module matches the struct name.
            #[verin::model]
            #[r#verin::r#check(
                Zero,
                "must be positive",
                exec = crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene::outer_helpers::SameNameModel::check_nz,
                spec = crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene::outer_helpers::SameNameModel::spec_nz
            )]
            #[verin::check(
                Odd,
                "must be even",
                exec = crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene::outer_helpers::SameNameModel::check_inv,
                spec = crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene::outer_helpers::SameNameModel::spec_invariant
            )]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct SameNameModel {
                #[r#verin(0..=20)]
                nz: u8,
            }

            /// Local alias for [`AngleAliasModel`].
            pub type AngleAlias = AngleAliasModel;

            /// Model whose associated callbacks collide with `spec_check`, `spec_invariant`,
            /// `verin_type_invariant`, and `AngleAliasModelError::spec_err_tag` / `spec_expected_err_tags`.
            #[verin::model]
            #[verin::check(NotEven, "must be even", exec = <Self>::check_even, spec = <Self>::spec_check)]
            #[verin::check(NotPos, "must be positive", exec = <AngleAlias>::check_pos, spec = <AngleAlias>::spec_invariant)]
            #[verin::check(TooBig, "must be <= 10", exec = <AngleAliasModel>::check_le10, spec = <AngleAlias>::verin_type_invariant)]
            #[verin::check(BadTag, "must not be 4", exec = AngleAliasModelError::check_ne4, spec = AngleAliasModelError::spec_err_tag)]
            #[verin::check(BadExp, "must not be 6", exec = AngleAliasModelError::check_ne6, spec = AngleAliasModelError::spec_expected_err_tags)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct AngleAliasModel {
                check: u8,
            }

            verin::verus! {
                impl AngleAliasModel {
                    /// User inherent `spec_check` colliding with field `check`.
                    pub open spec fn spec_check(v: u8) -> bool {
                        v % 2 == 0
                    }

                    /// User inherent `spec_invariant` colliding with model invariant helper.
                    pub open spec fn spec_invariant(v: u8) -> bool {
                        v > 0
                    }

                    /// User inherent `verin_type_invariant` colliding with private type invariant.
                    pub open spec fn verin_type_invariant(v: u8) -> bool {
                        v <= 10
                    }

                    /// Exec check for `spec_check`.
                    pub fn check_even(v: &u8) -> (out: bool)
                        ensures
                            out == Self::spec_check(*v),
                    {
                        *v % 2 == 0
                    }

                    /// Exec check for `spec_invariant`.
                    pub fn check_pos(v: &u8) -> (out: bool)
                        ensures
                            out == Self::spec_invariant(*v),
                    {
                        *v > 0
                    }

                    /// Exec check for `verin_type_invariant`.
                    pub fn check_le10(v: &u8) -> (out: bool)
                        ensures
                            out == Self::verin_type_invariant(*v),
                    {
                        *v <= 10
                    }
                }

                impl AngleAliasModelError {
                    /// User inherent `spec_err_tag` colliding with error tag shim.
                    pub open spec fn spec_err_tag(v: u8) -> bool {
                        v != 4
                    }

                    /// User inherent `spec_expected_err_tags` colliding with expected tags shim.
                    pub open spec fn spec_expected_err_tags(v: u8) -> bool {
                        v != 6
                    }

                    /// Exec check for `spec_err_tag`.
                    pub fn check_ne4(v: &u8) -> (out: bool)
                        ensures
                            out == Self::spec_err_tag(*v),
                    {
                        *v != 4
                    }

                    /// Exec check for `spec_expected_err_tags`.
                    pub fn check_ne6(v: &u8) -> (out: bool)
                        ensures
                            out == Self::spec_expected_err_tags(*v),
                    {
                        *v != 6
                    }
                }
            }

            /// Re-export bridge testing `verin_type_invariant_` repeated collision.
            pub mod reexport_bridge {
                pub use super::ReexportedTypeInvModel as ReExport;
            }

            /// Model with field `verin_type_invariant` and re-exported callback `verin_type_invariant_`.
            #[verin::model]
            #[verin::check(
                Zero,
                "must be nonzero",
                exec = ReexportedTypeInvModel::accept,
                spec = crate::s14_scope::s16_d2_verus_regressions::s16_d3_proof_visibility_and_hygiene::reexport_bridge::ReExport::verin_type_invariant_
            )]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct ReexportedTypeInvModel {
                verin_type_invariant: u8,
            }

            verin::verus! {
                impl ReexportedTypeInvModel {
                    /// User inherent `verin_type_invariant_` colliding with first underscore fallback.
                    pub open spec fn verin_type_invariant_(v: u8) -> bool {
                        v > 0
                    }

                    /// Exec check for `verin_type_invariant_`.
                    pub fn accept(v: &u8) -> (out: bool)
                        ensures
                            out == Self::verin_type_invariant_(*v),
                    {
                        *v > 0
                    }
                }

                /// Proves `SameNameModel` keeps `spec_nz()` and `spec_invariant()`, while
                /// `AngleAliasModel` and `ReexportedTypeInvModel` verify without E0592.
                pub fn prove_s16_d3_models(
                    m: &SameNameModel,
                    a: &AngleAliasModel,
                    r: &ReexportedTypeInvModel,
                ) -> (out: (u8, u8, u8))
                    ensures
                        out.0 == m.spec_nz(),
                        m.spec_invariant(),
                        out.0 > 0 && out.0 % 2 == 0,
                        out.1 == a.spec_check_(),
                        out.1 == 2 || out.1 == 8 || out.1 == 10,
                        out.2 == r.spec_verin_type_invariant(),
                        out.2 > 0,
                {
                    (*m.nz(), *a.check(), *r.verin_type_invariant())
                }
            }

            /// Unicode-trimmed fallback string domain compiling cleanly under Verus.
            #[verin::domain(normalize(trim), bytes(1..=16))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct UnicodeTrimmedStr(String);

            /// Unicode-trimmed + uppercased fallback string domain with borrowed view.
            #[verin::domain(normalize(trim, ascii_uppercase), bytes(1..=16), borrowed = UnicodeLabelRef)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct UnicodeLabel(String);

            /// Unnormalized non-ASCII character fallback string domain (`try_from_str` path).
            #[verin::domain(bytes(1..=8), each_char('é' | 'a'))]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct NonAsciiCharStr(String);
        }

        /// S16-D4 regressions: generic collection verified `Clone` bound parity and
        /// non-canonical derive alias safety (`fake::Clone` aliasing `Debug`).
        pub mod s16_d4_clone_parity {
            use crate::s14_scope::s16_c1_attrs_getters_and_shims::InertCloneOnlyModel;
            use alloc::collections::BTreeMap;
            use alloc::vec::Vec;

            /// Module aliasing `Debug` as `Clone` to prove Verus does not invent `Clone`.
            pub mod fake_derive {
                pub use core::fmt::Debug as Clone;
            }

            /// Model deriving `fake_derive::Clone` (actually `Debug`): must keep `Debug`
            /// and must NOT gain a Verus-only `Clone` implementation.
            #[verin::model]
            #[derive(fake_derive::Clone, PartialEq, Eq)]
            pub struct FakeCloneIsDebug {
                #[verin(1..=10)]
                v: u8,
            }

            /// Model with raw `core::primitive::r#u128` unconstrained field (no `const_try_new`).
            #[verin::model]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct RawU128Model {
                count: core::primitive::r#u128,
            }

            /// Helper requiring `Debug` on [`FakeCloneIsDebug`] in both plain and Verus builds.
            pub fn assert_fake_clone_is_debug<T: core::fmt::Debug>(_v: &T) {}

            /// Smoke function verifying `FakeCloneIsDebug: Debug`.
            pub fn check_fake_clone_debug(v: &FakeCloneIsDebug) {
                assert_fake_clone_is_debug(v);
            }

            /// Genuine `Clone` model control for negative `Clone` dispatch probing.
            #[verin::model]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct GenuineCloneControl {
                #[verin(1..=10)]
                v: u8,
            }

            verin::verus! {
                /// Non-`Clone` value tag stored behind `&'static Tag`.
                #[derive(verin::Value)]
                pub struct NoCloneTag {
                    /// Tag identifier.
                    pub id: u8,
                }

                /// `Clone` value tag stored behind `&'static CloneTag`.
                #[derive(Clone, verin::Value)]
                pub struct CloneTag {
                    /// Tag identifier.
                    pub id: u8,
                }
            }

            /// Generic vector domain storing `&'static T`.
            #[verin::domain(len(0..=2), no_serde, no_schemars, no_proptest)]
            #[derive(Clone)]
            pub struct RefBatchVec<T: verin::Value + 'static>(Vec<&'static T>);

            /// Generic map domain storing `&'static T`.
            #[verin::domain(len_entries(0..=2), no_serde, no_schemars, no_proptest)]
            #[derive(Clone)]
            pub struct RefBatchMap<T: verin::Value + 'static>(BTreeMap<u8, &'static T>);

            /// Shared snapshot trait used to observe `Clone` receiver dispatch parity.
            pub trait Snapshot: Sized {
                /// Clone `self` when `Self: Clone`.
                fn snapshot(&self) -> Self;
            }

            verin::verus! {
                impl<X: Clone> Snapshot for X {
                    fn snapshot(&self) -> Self {
                        self.clone()
                    }
                }

                /// Dispatch witness distinguishing owned vs borrowed snapshot result.
                pub struct Receipt<T>(pub T);

                impl Receipt<RefBatchVec<NoCloneTag>> {
                    #[allow(dead_code)]
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                impl<'a> Receipt<&'a RefBatchVec<NoCloneTag>> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            !yes,
                    {
                        false
                    }
                }

                impl Receipt<RefBatchVec<CloneTag>> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                impl Receipt<RefBatchMap<NoCloneTag>> {
                    #[allow(dead_code)]
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                impl<'a> Receipt<&'a RefBatchMap<NoCloneTag>> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            !yes,
                    {
                        false
                    }
                }

                impl Receipt<RefBatchMap<CloneTag>> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                /// An inert tool attribute must leave the snapshot borrowed.
                pub fn inert_snapshot(m: &InertCloneOnlyModel) -> &InertCloneOnlyModel {
                    m.snapshot()
                }

                impl Receipt<FakeCloneIsDebug> {
                    #[allow(dead_code)]
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                impl<'a> Receipt<&'a FakeCloneIsDebug> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            !yes,
                    {
                        false
                    }
                }

                impl Receipt<GenuineCloneControl> {
                    fn owned(self) -> (yes: bool)
                        ensures
                            yes,
                    {
                        true
                    }
                }

                /// Proves `FakeCloneIsDebug` lacks `Clone` in both plain Rust and Verus
                /// (adding even a Verus-only `Clone` switches `f.snapshot()` to owned
                /// `FakeCloneIsDebug` and fails `ensures !out.0`), while `GenuineCloneControl`
                /// takes the owned `Clone` branch (`out.1 == true`).
                pub fn prove_fake_clone_lacks_clone(
                    f: &FakeCloneIsDebug,
                    g: &GenuineCloneControl,
                ) -> (out: (bool, bool))
                    ensures
                        !out.0,
                        out.1,
                {
                    let rf = f.snapshot();
                    let rg = g.snapshot();
                    (Receipt(rf).owned(), Receipt(rg).owned())
                }

                /// Proves non-`Clone` `NoCloneTag` selects the borrowed branch (`false`) in
                /// Verus, matching plain Rust `#[derive(Clone)]` dispatch for `Vec` and `BTreeMap`.
                pub fn prove_non_clone_tag_dispatch(
                    v: &RefBatchVec<NoCloneTag>,
                    m: &RefBatchMap<NoCloneTag>,
                ) -> (out: (bool, bool))
                    ensures
                        !out.0,
                        !out.1,
                {
                    let rv = v.snapshot();
                    let rm = m.snapshot();
                    (Receipt(rv).owned(), Receipt(rm).owned())
                }

                /// Proves `Clone` `CloneTag` selects the owned branch (`true`) in both modes.
                pub fn prove_clone_tag_dispatch(
                    v: &RefBatchVec<CloneTag>,
                    m: &RefBatchMap<CloneTag>,
                ) -> (out: (bool, bool))
                    ensures
                        out.0,
                        out.1,
                {
                    let rv = v.snapshot();
                    let rm = m.snapshot();
                    (Receipt(rv).owned(), Receipt(rm).owned())
                }
            }
        }
    }
}

/// S16-E1 Verus proof-consumer regressions: isolated `external_type_specification`,
/// `pub(self)`/`pub(in ...)` payload error enums, primitive-looking `NonZeroU8`
/// type aliases, and caller-constant hygiene across all proof emitters.
pub mod s16_e1 {
    /// L29: `ExMapDomainErr` / `__VerinExErr` trait alias in inline and `where` bounds.
    pub mod trait_bound_shadowing {
        use alloc::collections::BTreeMap;
        use core::clone::Clone as ExMapDomainErr;
        use core::clone::Clone as __VerinExErr;

        /// Inline bound named `ExMapDomainErr`.
        #[verin::domain(len_entries(0..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct InlineExMap<V: ExMapDomainErr>(BTreeMap<u32, V>);

        /// Where-clause bound named `ExMapDomainErr` and `__VerinExErr`.
        #[verin::domain(len_entries(0..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct WhereExMap<V>(BTreeMap<u32, V>)
        where
            V: ExMapDomainErr + __VerinExErr;

        verin::verus! {
            /// Proves both generic maps verify cleanly under shadowed helper names.
            pub fn prove_shadowed_map_bounds<V: verin::Value + Clone>(
                a: &InlineExMap<V>,
                b: &WhereExMap<V>,
            ) -> (out: (usize, usize))
                ensures
                    out.0 <= 4,
                    out.1 <= 4,
            {
                (a.len(), b.len())
            }
        }
    }

    /// L31: constants named `ExDomainErr`, `ExStrDomainErr`, `ExMapDomainErr`, `__VerinExErr`
    /// used directly as domain bounds.
    pub mod const_bound_shadowing {
        use alloc::collections::BTreeMap;
        use alloc::string::String;

        verin::verus! {
            /// Numeric upper bound literally named `ExDomainErr`.
            #[allow(non_upper_case_globals)]
            pub const ExDomainErr: u8 = 10;

            /// Numeric upper bound literally named `__VerinExErr`.
            #[allow(non_upper_case_globals)]
            pub const __VerinExErr: u8 = 12;

            /// String bound literally named `ExStrDomainErr`.
            #[allow(non_upper_case_globals)]
            pub const ExStrDomainErr: usize = 8;

            /// Map bound literally named `ExMapDomainErr`.
            #[allow(non_upper_case_globals)]
            pub const ExMapDomainErr: usize = 4;
        }

        /// Index bound literally named `ExDomainErr` in nested mod.
        pub mod idx {
            verin::verus! {
                /// Index bound literally named `ExDomainErr`.
                #[allow(non_upper_case_globals)]
                pub const ExDomainErr: usize = 4;
            }

            /// Index domain bounded by `ExDomainErr`.
            #[verin::domain(index_below(ExDomainErr))]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct IdxByEx(usize);

            verin::verus! {
                /// Proves index bound named `ExDomainErr` verifies.
                pub fn prove_idx(i: IdxByEx, arr: &[u8; ExDomainErr]) -> (out: u8)
                    ensures
                        out == arr[i@],
                {
                    *i.get_from(arr)
                }
            }
        }

        /// Numeric domain bounded by `ExDomainErr`.
        #[verin::domain(1..=ExDomainErr)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct NumByEx(u8);

        /// Numeric domain bounded by `__VerinExErr`.
        #[verin::domain(1..=__VerinExErr)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct NumByGenEx(u8);

        /// String domain bounded by `ExStrDomainErr`.
        #[verin::domain(chars(1..=ExStrDomainErr))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct StrByEx(String);

        /// Map domain bounded by `ExMapDomainErr`.
        #[verin::domain(len_entries(0..=ExMapDomainErr))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct MapByEx(BTreeMap<u32, u8>);

        verin::verus! {
            /// Proves all const-bound domains verify under helper-named constants.
            pub fn prove_const_bounds(
                n1: NumByEx,
                n2: NumByGenEx,
                s: &StrByEx,
                m: &MapByEx,
            ) -> (out: (u8, u8, usize))
                ensures
                    1 <= out.0 && out.0 <= 10,
                    1 <= out.1 && out.1 <= 12,
                    out.2 <= 4,
            {
                let _ = s.as_str();
                (*n1.as_inner(), *n2.as_inner(), m.len())
            }
        }
    }

    /// L33: widening targets aliased as `ExDomainErr` and `__VerinExErr`.
    pub mod widen_target_shadowing {
        mod inner {
            /// Wider target domain.
            #[verin::domain(0..=100)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct Wide(u8);
        }

        pub use inner::Wide as ExDomainErr;
        pub use inner::Wide as __VerinExErr;

        /// Narrow domain widening to `ExDomainErr`.
        #[verin::domain(1..=50, widens_to(ExDomainErr))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct NarrowToEx(u8);

        /// Narrow domain widening to `__VerinExErr`.
        #[verin::domain(1..=50, widens_to(__VerinExErr))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct NarrowToGenEx(u8);

        verin::verus! {
            /// Proves widening to `ExDomainErr` and `__VerinExErr` verifies.
            pub fn prove_widen_shadowed(a: NarrowToEx, b: NarrowToGenEx) -> (out: (u8, u8))
                ensures
                    out.0 == a@,
                    out.1 == b@,
            {
                (*a.widen().as_inner(), *b.widen().as_inner())
            }
        }
    }

    /// L35, L37, L49: `pub(self)`, `pub(in self)`, and `pub(in crate::s16_e1::local_vis)`
    /// visibility on normalized borrowed strings, vectors, and checked models.
    pub mod local_vis {
        use alloc::string::String;
        use alloc::vec::Vec;

        #[verin::domain(normalize(trim_ascii), chars(1..=8), borrowed = LocalStrSelfRef)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(self) struct LocalStrSelf(String);

        #[rustfmt::skip]
        #[verin::domain(normalize(trim_ascii), chars(1..=8), borrowed = LocalStrInSelfRef)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(in self) struct LocalStrInSelf(String);

        #[verin::domain(normalize(trim_ascii), chars(1..=8), borrowed = LocalStrPathRef)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(in crate::s16_e1::local_vis) struct LocalStrPath(String);

        #[verin::domain(len(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(self) struct LocalVecSelf(Vec<u8>);

        #[rustfmt::skip]
        #[verin::domain(len(1..=4), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(in self) struct LocalDistinctVecInSelf(Vec<u8>);

        #[verin::domain(distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(in crate::s16_e1::local_vis) struct LocalDistinctVecPath(Vec<u8>);

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(self) struct LocalModelSelf {
            #[verin(1..=10)]
            x: u8,
        }

        #[rustfmt::skip]
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(in self) struct LocalModelInSelf {
            #[verin(1..=10)]
            x: u8,
        }

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(in crate::s16_e1::local_vis) struct LocalModelPath {
            #[verin(1..=10)]
            x: u8,
        }

        verin::verus! {
            /// Proves all `pub(self)` / `pub(in self)` / `pub(in crate::...)` types verify.
            pub fn prove_local_vis_items() -> (out: u8)
                ensures
                    out == 15,
            {
                let a = LocalModelSelf::try_new(5);
                let b = LocalModelInSelf::try_new(5);
                let c = LocalModelPath::try_new(5);
                let _ = LocalStrSelfRef::try_new("ok");
                let _ = LocalStrInSelfRef::try_new("ok");
                let _ = LocalStrPathRef::try_new("ok");
                let _ = LocalVecSelf::try_new(alloc::vec![1u8]);
                let _ = LocalDistinctVecInSelf::try_new(alloc::vec![1u8]);
                let _ = LocalDistinctVecPath::try_new(alloc::vec![1u8]);
                match (a, b, c) {
                    (Ok(x), Ok(y), Ok(z)) => *x.x() + *y.x() + *z.x(),
                    _ => 0,
                }
            }
        }
    }

    /// L39: domain and borrowed types literally named `ExDomainErr`, `ExMapDomainErr`,
    /// `ExStrDomainErr`, and `__VerinExErr`.
    pub mod domain_name_shadowing {
        use alloc::collections::BTreeMap;
        use alloc::string::String;

        /// Numeric domain literally named `ExDomainErr`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ExDomainErr(u8);

        /// Numeric domain literally named `__VerinExErr`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct __VerinExErr(u8);

        /// Map domain literally named `ExMapDomainErr`.
        #[verin::domain(len_entries(0..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ExMapDomainErr(BTreeMap<u32, u8>);

        /// String domain literally named `ExStrDomainErr`.
        #[verin::domain(chars(1..=8))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ExStrDomainErr(String);

        /// Separate submodule testing borrowed view named `ExStrDomainErr`.
        pub mod borrowed_ex {
            use alloc::string::String;

            /// String domain whose borrowed view is literally named `ExStrDomainErr`.
            #[verin::domain(chars(1..=8), borrowed = ExStrDomainErr)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct OwnedWithExRef(String);

            verin::verus! {
                /// Proves borrowed view named `ExStrDomainErr` verifies.
                pub fn prove_borrowed_ex(v: &OwnedWithExRef) -> (out: usize)
                    ensures
                        out == v@.len(),
                {
                    let view: ExStrDomainErr<'_> = v.as_domain_ref();
                    view.as_str().as_bytes().len()
                }
            }
        }

        verin::verus! {
            /// Proves helper-named domain structs carry their own invariants.
            pub fn prove_helper_named_domains(
                n1: ExDomainErr,
                n2: __VerinExErr,
                m: &ExMapDomainErr,
                s: &ExStrDomainErr,
            ) -> (out: (u8, u8, usize))
                ensures
                    1 <= out.0 && out.0 <= 10,
                    1 <= out.1 && out.1 <= 10,
                    out.2 <= 4,
            {
                let _ = s.as_str();
                (*n1.as_inner(), *n2.as_inner(), m.len())
            }
        }
    }

    /// L41, L43, L45: primitive-looking type alias `type u64 = core::num::NonZeroU8;`
    /// across distinct `Vec`, length-only `Vec`, `#[verin::model]` `BTreeMap`, and
    /// `#[verin::model]` numeric (`Within`, `AtLeast`, `AtMost`) fields.
    pub mod nonzero_primitive_alias {
        use alloc::collections::BTreeMap;
        use alloc::vec::Vec;

        #[allow(non_camel_case_types)]
        type u64 = core::num::NonZeroU8;

        /// Distinct vector over aliased `u64 = NonZeroU8` (L41).
        #[verin::domain(distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct DistinctAliasedVec(Vec<u64>);

        /// Bounded distinct vector over aliased `u64 = NonZeroU8` (L41).
        #[verin::domain(len(1..=4), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct BoundedDistinctAliasedVec(Vec<u64>);

        /// Length-only vector over aliased `u64 = NonZeroU8` (L41 control).
        #[verin::domain(len(1..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct LenAliasedVec(Vec<u64>);

        /// Model with `BTreeMap<u64, u8>` where `type u64 = NonZeroU8` (L43).
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct AliasedMapModel {
            #[verin(len_entries(1..=4))]
            entries: BTreeMap<u64, u8>,
        }

        /// Model with `Within`, `AtLeast`, and `AtMost` over `type u64 = NonZeroU8` (L45).
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct AliasedNumericModel {
            #[verin(1..=100)]
            within_f: u64,
            #[verin(2..)]
            at_least_f: r#u64,
            #[verin(..=200)]
            at_most_f: u64,
        }

        /// Genuine `core::primitive::u64` distinct vector control (zero caller premises).
        #[verin::domain(len(1..=4), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct GenuineU64DistinctVec(Vec<core::primitive::u64>);

        /// Genuine `core::primitive::u64` map model control (zero caller premises).
        #[verin::model]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct GenuineU64MapModel {
            #[verin(len_entries(1..=4))]
            entries: BTreeMap<core::primitive::u64, u8>,
        }

        verin::verus! {
            /// Local proof of `obeys_concrete_eq` for `core::num::NonZeroU8` (`u64` alias).
            proof fn lemma_nonzero_u8_obeys_concrete_eq()
                ensures
                    vstd::laws_eq::obeys_concrete_eq::<u64>(),
            {
                reveal(vstd::laws_eq::obeys_concrete_eq);
                assert forall|x: u64, y: u64|
                    vstd::std_specs::cmp::PartialEqSpec::eq_spec(&x, &y) <==> x == y by {
                    vstd::std_specs::nonzero::axiom_view_nonzero_from_primitive_eq(x);
                    vstd::std_specs::nonzero::axiom_view_nonzero_from_primitive_eq(y);
                };
            }

            /// Proves `AliasedNumericModel` carries exact `NonZeroU8` numeric bounds into Z3.
            pub fn prove_aliased_numeric_model(m: AliasedNumericModel) -> (out: (u8, u8, u8))
                ensures
                    1 <= out.0 && out.0 <= 100,
                    2 <= out.1,
                    out.2 <= 200,
            {
                (m.within_f().get(), m.at_least_f().get(), m.at_most_f().get())
            }

            /// Proves `DistinctAliasedVec::try_new` and `try_push` with local `obeys_concrete_eq`.
            pub fn prove_distinct_aliased_vec(
                items: Vec<u64>,
                extra: u64,
            ) -> (out: Result<usize, DistinctAliasedVecError>)
                ensures
                    match out {
                        Ok(n) => n == items@.len() + 1,
                        Err(_) => true,
                    },
            {
                proof {
                    lemma_nonzero_u8_obeys_concrete_eq();
                }
                let mut v = DistinctAliasedVec::try_new(items)?;
                v.try_push(extra)?;
                Ok(v.as_inner().len())
            }

            /// Proves `BoundedDistinctAliasedVec::try_new` and `try_push` with local eq law.
            pub fn prove_bounded_distinct_aliased_vec(
                items: Vec<u64>,
                extra: u64,
            ) -> (out: Result<usize, BoundedDistinctAliasedVecError>)
                ensures
                    match out {
                        Ok(n) => 1 <= n && n <= 4 && n == items@.len() + 1,
                        Err(_) => true,
                    },
            {
                proof {
                    lemma_nonzero_u8_obeys_concrete_eq();
                }
                let mut v = BoundedDistinctAliasedVec::try_new(items)?;
                v.try_push(extra)?;
                Ok(v.as_inner().len())
            }

            /// Proves `LenAliasedVec::try_new` and `try_push` need zero extra premises.
            pub fn prove_len_aliased_vec(
                items: Vec<u64>,
                extra: u64,
            ) -> (out: Result<usize, LenAliasedVecError>)
                ensures
                    match out {
                        Ok(n) => 1 <= n && n <= 4 && n == items@.len() + 1,
                        Err(_) => true,
                    },
            {
                let mut v = LenAliasedVec::try_new(items)?;
                v.try_push(extra)?;
                Ok(v.as_inner().len())
            }

            /// Proves `AliasedMapModel::try_new`, `try_new_all`, and `try_new_all_capped`
            /// under explicit `key_obeys_cmp_spec::<u64>()` (`NonZeroU8` lacks a built-in cmp law).
            pub fn prove_aliased_map_model(
                a: BTreeMap<u64, u8>,
                b: BTreeMap<u64, u8>,
                c: BTreeMap<u64, u8>,
            ) -> (out: (bool, bool, bool))
                requires
                    vstd::std_specs::btree::key_obeys_cmp_spec::<u64>(),
                ensures
                    out.0 == (1 <= a@.len() && a@.len() <= 4),
                    out.1 == (1 <= b@.len() && b@.len() <= 4),
                    out.2 == (1 <= c@.len() && c@.len() <= 4),
            {
                let r1 = AliasedMapModel::try_new(a).is_ok();
                let r2 = AliasedMapModel::try_new_all(b).is_ok();
                let r3 = AliasedMapModel::try_new_all_capped(2, c).is_ok();
                (r1, r2, r3)
            }

            /// Genuine `core::primitive::u64` controls require zero extra caller premises.
            pub fn prove_genuine_u64_controls(
                items: Vec<core::primitive::u64>,
                extra: core::primitive::u64,
                a: BTreeMap<core::primitive::u64, u8>,
                b: BTreeMap<core::primitive::u64, u8>,
                c: BTreeMap<core::primitive::u64, u8>,
            ) -> (out: (bool, bool, bool, bool))
                ensures
                    out.1 == (1 <= a@.len() && a@.len() <= 4),
                    out.2 == (1 <= b@.len() && b@.len() <= 4),
                    out.3 == (1 <= c@.len() && c@.len() <= 4),
            {
                let vec_ok = match GenuineU64DistinctVec::try_new(items) {
                    Ok(mut v) => v.try_push(extra).is_ok(),
                    Err(_) => false,
                };
                let m1 = GenuineU64MapModel::try_new(a).is_ok();
                let m2 = GenuineU64MapModel::try_new_all(b).is_ok();
                let m3 = GenuineU64MapModel::try_new_all_capped(2, c).is_ok();
                (vec_ok, m1, m2, m3)
            }
        }
    }

    /// L68: caller constants colliding with generated Verus parameter, local, and
    /// quantifier names across closed set, numeric, index, string, vec, map, and model.
    pub mod caller_const_capture {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        #[allow(non_upper_case_globals, dead_code)]
        const idx: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const m: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const seq: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const raw: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const out: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const res: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const collector: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const limit: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_arg_0: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_out: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_collector: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_max_errors: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_raw: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_idx: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_seq: usize = 0;
        #[allow(non_upper_case_globals, dead_code)]
        const __verin_m: usize = 0;

        verin::verus! {
            /// Named like the parameter of `==` in the proofs, and used as a bound.
            #[allow(non_upper_case_globals)]
            pub const __verin_other: usize = 4;
        }

        /// Closed set beside `const idx` and `const __verin_idx`.
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum ConstSafeSet {
            /// First variant.
            #[verin(wire = "aa")]
            First,
            /// Second variant.
            #[verin(wire = "ab")]
            Second,
        }

        /// Numeric domain beside `const raw` and `const __verin_raw`.
        #[verin::domain(1..=10)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ConstSafeNum(u8);

        /// Index domain beside `const idx`, `const raw`, and `const __verin_raw`.
        #[verin::domain(index_below(__verin_other))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ConstSafeIdx(usize);

        /// String domain beside `const raw` and `const __verin_raw`.
        #[verin::domain(chars(1..=8), borrowed = ConstSafeStrRef)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ConstSafeStr(String);

        /// Vector domain beside `const seq` and `const __verin_seq`.
        #[verin::domain(len(1..=4), distinct)]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ConstSafeVec(Vec<u8>);

        /// Map domain beside `const m` and `const __verin_m`.
        #[verin::domain(len_entries(0..=4))]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ConstSafeMap(BTreeMap<u32, u8>);

        /// Checked model beside `const collector`, `const limit`, `__verin_arg_0`,
        /// `__verin_out`, `__verin_collector`, and `__verin_max_errors`.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ConstSafeModel {
            #[verin(1..=10)]
            a: u8,
            #[verin(1..=20)]
            b: u8,
        }

        /// Composite model beside `const __verin_arg_0` and `const __verin_out`.
        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ConstSafeComposite {
            val: ConstSafeNum,
        }

        verin::verus! {
            /// Proves all domains, closed sets, and models verify beside colliding constants.
            pub fn prove_const_safe(
                n: ConstSafeNum,
                i: ConstSafeIdx,
                arr: &[u8; 4],
                s: &ConstSafeStr,
                v: &ConstSafeVec,
                mp: &ConstSafeMap,
                cm: ConstSafeModel,
                comp: ConstSafeComposite,
            ) -> (res_out: u8)
                ensures
                    1 <= res_out && res_out <= 10,
            {
                let _ = ConstSafeSet::First.verus_as_bytes();
                let _ = arr[*i.as_inner()];
                let _ = s.as_str();
                let _ = v.first();
                let _ = mp.len();
                let _ = cm.a();
                let _ = comp.val();
                *n.as_inner()
            }
        }
    }
}

/// S16-E2 regressions: `verin::verus!` parser, loop-tail, union, turbofish, and proof erasure.
#[allow(
    missing_docs,
    non_camel_case_types,
    non_upper_case_globals,
    unused_braces,
    unused_must_use,
    unused_parens,
    unused_variables
)]
pub mod s16_e2 {
    macro_rules! wrap_turbo {
        ($m:ty) => {
            verin::verus! {
                spec fn v(x: $m) -> $m { x }
                pub const KEEP: u8 = 7;
            }
        };
    }

    pub mod fwd_turbo {
        wrap_turbo!(Option::<u8>);
    }

    pub mod union_const {
        verin::verus! {
            spec const union: Option<u8> = Some(7u8);
            spec const TEST_UNION_IS: bool = union is Some;

            proof fn prove_union_const() {
                assert(TEST_UNION_IS);
            }
        }
    }

    verin::verus! {
        pub struct HasUnion {
            pub union: bool,
        }

        pub fn exec_union_bare(union: bool) -> (v: bool)
            requires union
            ensures v
        {
            union
        }

        pub fn member_union(x: HasUnion) -> (v: bool)
            requires x.union
            ensures v
        {
            x.union
        }

        proof fn proof_union_bare(union: bool)
            requires union
            ensures union
        {}

        spec fn spec_union_bare(union: bool) -> bool
            recommends union
            decreases 1int
        {
            union
        }

        spec const TURBO_DIRECT: Option::<u8> = None;

        pub fn tail_paren_bare() -> (out: usize)
            ensures out == 7
        {
            proof {} (7)
        }

        pub fn tail_index_bare() -> (out: usize)
            ensures out == 7
        {
            proof {} [7usize][0]
        }

        /// An array follows `proof {}` even when a struct named `proof` is in scope.
        pub fn tail_len_beside_a_struct() -> (out: usize)
            ensures out == 1
        {
            #[allow(non_camel_case_types, dead_code)]
            struct proof {}
            proof {} [7usize].len()
        }

        pub fn bare_unit_loop_check() -> (hit: bool)
            ensures !hit
        {
            let invariant = 1usize;
            for _ in 0usize..invariant { () }
            && for _ in 0usize..0 { return true; };
            false
        }

        pub fn if_inner_assert_bare(b: bool) -> (out: u8)
            ensures out == 7
        {
            if ({ proof { assert(true); } b }) { proof {} };
            7
        }

        pub fn explicit_unit_positions(b: bool) -> (out: u8)
            ensures out == 7
        {
            let () = if b { proof {} } else {};
            let () = if b {} else { proof {} };
            let _: () = if b { proof {} } else {};
            let () = match b {
                true => if b { proof {} } else {},
                false => {},
            };
            let () = ({ proof {} });
            let f = || -> (()) { proof {} };
            f();
            7
        }
    }
}

/// S16-E3 regressions: derive-alias hygiene, closed-set `VerusClosedSet` route,
/// error/getter namespace isolation, and capitalization-free callback matching.
#[allow(missing_docs, non_snake_case, unused_imports)]
pub mod s16_e3 {
    use alloc::collections::BTreeMap;
    use alloc::string::String;
    use alloc::vec::Vec;

    /// L27: shadowed `std::prelude::v1::Copy` (aliasing `Debug`) must not suppress
    /// verified `Clone` across checked models, numbers, strings, vecs, and maps.
    pub mod copy_prelude_alias {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;

        pub mod std {
            pub mod prelude {
                pub mod v1 {
                    pub use ::core::fmt::Debug as Copy;
                }
            }
        }

        #[verin::model(no_serde, no_schemars, no_proptest)]
        #[derive(::core::clone::Clone, std::prelude::v1::Copy)]
        pub struct Entry {
            #[verin(1..=2)]
            n: u8,
        }

        #[verin::domain(1..=10, no_serde, no_schemars, no_proptest)]
        #[derive(::core::clone::Clone, std::prelude::v1::Copy)]
        pub struct CopyAliasedNum(u8);

        #[verin::domain(chars(1..=4), no_serde, no_schemars, no_proptest)]
        #[derive(::core::clone::Clone, std::prelude::v1::Copy)]
        pub struct CopyAliasedStr(String);

        #[verin::domain(len(1..=4), no_serde, no_schemars, no_proptest)]
        #[derive(::core::clone::Clone, std::prelude::v1::Copy)]
        pub struct CopyAliasedVec(Vec<u8>);

        #[verin::domain(len_entries(0..=4), no_serde, no_schemars, no_proptest)]
        #[derive(::core::clone::Clone, std::prelude::v1::Copy)]
        pub struct CopyAliasedMap(BTreeMap<u32, u8>);

        verin::verus! {
            pub fn prove_cloned_entry(e: &Entry) -> (out: u8)
                ensures 1 <= out && out <= 2,
            {
                let c = e.clone();
                *c.n()
            }

            pub fn prove_cloned_domains(
                n: &CopyAliasedNum,
                s: &CopyAliasedStr,
                v: &CopyAliasedVec,
                m: &CopyAliasedMap,
            ) -> (out: u8)
                ensures 1 <= out && out <= 10,
            {
                let _s = s.clone();
                let _v = v.clone();
                let _m = m.clone();
                *n.clone().as_inner()
            }
        }
    }

    /// L27: bare `PartialOrd as Copy` alongside callback-only model invariant.
    pub mod copy_bare_alias {
        use ::core::cmp::PartialOrd as Copy;

        #[verin::model(no_serde, no_schemars, no_proptest)]
        #[verin::check(Odd, "must be even", exec = Self::is_even, spec = Self::spec_is_even)]
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub struct EvenEntry {
            n: u8,
        }

        verin::verus! {
            impl EvenEntry {
                pub open spec fn spec_is_even(v: u8) -> bool {
                    v % 2 == 0
                }

                pub fn is_even(v: &u8) -> (ok: bool)
                    ensures ok == Self::spec_is_even(*v),
                {
                    *v % 2 == 0
                }
            }

            pub fn prove_even_clone(e: &EvenEntry) -> (out: u8)
                ensures out % 2 == 0,
            {
                let c = e.clone();
                *c.n()
            }
        }
    }

    /// L57: model fields named `spec_err_tag` / `spec_expected_err_tags` must not hide
    /// `RowError::spec_err_tag` or `RowError::spec_expected_err_tags`.
    pub mod err_method_field_names {
        #[cfg(verus_keep_ghost)]
        use vstd::prelude::*;

        #[verin::model]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct ErrFieldRow {
            #[verin(1..=9)]
            spec_err_tag: u8,
            #[verin(1..=9)]
            r#spec_expected_err_tags: u8,
        }

        verin::verus! {
            pub open spec fn read_tag(e: ErrFieldRowError) -> int {
                ErrFieldRowError::spec_err_tag(e)
            }

            pub open spec fn read_expected(a: u8, b: u8) -> Seq<int> {
                ErrFieldRowError::spec_expected_err_tags(a, b)
            }

            pub fn prove_err_shims(r: &ErrFieldRow) -> (out: u8)
                ensures 1 <= out && out <= 9,
            {
                proof {
                    assert(read_expected(1, 1).len() == 0);
                }
                *r.spec_err_tag()
            }
        }
    }

    /// L70: plain `#[verin::closed_set]` omits inherent `spec_wire_bytes` so user callbacks
    /// and local traits never collide, while
    /// `<T as verin::verus_spec::VerusClosedSet>::spec_wire_bytes` works, as in the proof below.
    pub mod closed_set_wire_route {
        #[verin::closed_set]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum PlainCabin {
            #[verin(wire = "ax")]
            V0,
            #[verin(wire = "bx")]
            V1,
        }

        #[verin::model]
        #[verin::check(Bad, "bad", exec = PlainCabin::check, spec = PlainCabin::spec_wire_bytes)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CabinCheckedModel {
            nz: u8,
        }

        verin::verus! {
            impl PlainCabin {
                pub open spec fn spec_wire_bytes(n: u8) -> bool {
                    n % 2 == 0
                }

                pub fn check(n: &u8) -> (ok: bool)
                    ensures ok == Self::spec_wire_bytes(*n),
                {
                    *n % 2 == 0
                }
            }

            pub fn prove_trait_wire_route(c: PlainCabin, m: &CabinCheckedModel) -> (out: (&'static [u8], u8))
                ensures
                    out.0@ =~= <PlainCabin as verin::verus_spec::VerusClosedSet>::spec_wire_bytes(c),
                    out.1 == m.spec_nz(),
                    out.1 % 2 == 0,
            {
                (c.verus_as_bytes(), *m.nz())
            }
        }
    }

    /// L74 + L82 + L84: `self::Owner::`, `<Älias>::`, and `<bridge::ReExport>::` collide-avoid
    /// cleanly, while uppercase free modules (`Helpers::`) keep `spec_nz()` and `spec_invariant()`.
    pub mod callback_scopes {
        pub mod Helpers {
            verin::verus! {
                pub open spec fn spec_nz(v: u8) -> bool {
                    v % 2 == 0
                }

                pub open spec fn spec_invariant(v: u8) -> bool {
                    v > 0
                }

                pub fn check_nz(v: &u8) -> (out: bool)
                    ensures out == spec_nz(*v),
                {
                    *v % 2 == 0
                }

                pub fn check_inv(v: &u8) -> (out: bool)
                    ensures out == spec_invariant(*v),
                {
                    *v > 0
                }
            }
        }

        pub mod models {
            use super::Helpers;

            #[verin::model]
            #[verin::check(NotEven, "even", exec = Helpers::check_nz, spec = Helpers::spec_nz)]
            #[verin::check(NotPos, "pos", exec = Helpers::check_inv, spec = Helpers::spec_invariant)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct UpperModModel {
                nz: u8,
            }

            #[verin::model]
            #[verin::check(Zero, "nonzero", exec = Self::accept, spec = self::SelfQualCount::spec_n)]
            #[verin::check(Odd, "even", exec = Self::accept_even, spec = self::SelfQualCount::spec_invariant)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct SelfQualCount {
                n: u8,
            }

            pub type Älias = UnicodeAliasCount;

            #[verin::model]
            #[verin::check(Zero, "nonzero", exec = <Älias>::accept, spec = <Älias>::spec_n)]
            #[verin::check(Odd, "even", exec = <Älias>::accept_even, spec = <Älias>::spec_invariant)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct UnicodeAliasCount {
                n: u8,
            }

            verin::verus! {
                impl SelfQualCount {
                    pub open spec fn spec_n(v: u8) -> bool { v > 0 }
                    pub open spec fn spec_invariant(v: u8) -> bool { v % 2 == 0 }
                    pub fn accept(v: &u8) -> (ok: bool) ensures ok == Self::spec_n(*v), { *v > 0 }
                    pub fn accept_even(v: &u8) -> (ok: bool) ensures ok == Self::spec_invariant(*v), { *v % 2 == 0 }
                }

                impl UnicodeAliasCount {
                    pub open spec fn spec_n(v: u8) -> bool { v > 0 }
                    pub open spec fn spec_invariant(v: u8) -> bool { v % 2 == 0 }
                    pub fn accept(v: &u8) -> (ok: bool) ensures ok == Self::spec_n(*v), { *v > 0 }
                    pub fn accept_even(v: &u8) -> (ok: bool) ensures ok == Self::spec_invariant(*v), { *v % 2 == 0 }
                }

                pub fn prove_upper_mod_keeps_names(m: &UpperModModel) -> (out: u8)
                    ensures
                        out == m.spec_nz(),
                        m.spec_invariant(),
                {
                    *m.nz()
                }

                pub fn prove_self_and_unicode_aliases(
                    a: &SelfQualCount,
                    b: &UnicodeAliasCount,
                ) -> (out: (u8, u8))
                    ensures
                        out.0 == a.spec_n_(),
                        out.0 > 0,
                        out.0 % 2 == 0,
                        out.1 == b.spec_n_(),
                        out.1 > 0,
                        out.1 % 2 == 0,
                {
                    (*a.n(), *b.n())
                }
            }
        }
    }

    /// L104 + L106: shadowed `Clone`/`Copy` imports do not break generated error derives,
    /// and aliased `Default`/`Deserialize` derives compile and verify cleanly.
    pub mod error_and_aliased_derives {
        use ::core::fmt::Debug as Clone;

        pub mod tags {
            pub use ::core::fmt::Debug as Default;
            pub use ::core::hash::Hash as Deserialize;
        }

        #[verin::model(no_serde, no_schemars, no_proptest)]
        pub struct NoUserDeriveModel {
            #[verin(1..=9)]
            n: u8,
        }

        #[verin::model(no_serde, no_schemars, no_proptest)]
        #[derive(self::tags::Default, self::tags::Deserialize, ::core::clone::Clone)]
        pub struct AliasedDeriveModel {
            #[verin(1..=9)]
            n: u8,
        }

        verin::verus! {
            pub fn prove_error_and_aliased_models(
                a: &NoUserDeriveModel,
                b: &AliasedDeriveModel,
            ) -> (out: (u8, u8))
                ensures
                    1 <= out.0 && out.0 <= 9,
                    1 <= out.1 && out.1 <= 9,
            {
                let b2 = b.clone();
                (*a.n(), *b2.n())
            }
        }
    }

    /// A caller can export the standard `derive` and `Clone` again from a local
    /// module, and Verus still proves the clone.
    pub mod reexported_clone {
        mod core {
            pub(super) use ::core::{clone, derive};
        }

        #[verin::domain(1..=9, no_serde, no_schemars, no_proptest)]
        #[core::derive(core::clone::Clone)]
        pub struct Level(u8);

        /// Built-in attributes, tool attributes and other derives may stand before the derive.
        #[verin::domain(1..=9, no_serde, no_schemars, no_proptest)]
        #[must_use]
        #[rustfmt::skip]
        #[derive(Debug)]
        #[derive(core::clone::Clone)]
        pub struct Reading(u8);

        verin::verus! {
            pub fn prove_reexported_clone(level: &Level) -> (out: Level)
                ensures
                    out@ == level@,
            {
                level.clone()
            }

            pub fn prove_clone_after_attributes(reading: &Reading) -> (out: Reading)
                ensures
                    out@ == reading@,
            {
                reading.clone()
            }
        }
    }

    /// Regression proof (`L112`): Verus-verified normalized string domain whose
    /// alphabet implies normalization omits `NotNormalized` on its borrowed error enum.
    pub mod s17_b_implied_post {
        use alloc::string::String;

        #[verin::domain(
            normalize(trim_ascii, ascii_uppercase),
            chars(2..=3),
            each_char(ascii_uppercase | ascii_digit),
            borrowed = ImpliedCodeRef,
        )]
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct ImpliedCode(String);

        verin::verus! {
            pub fn parse_implied_code<'a>(raw: &'a str) -> (out: Option<ImpliedCodeRef<'a>>)
                ensures
                    out matches Some(code) ==> (
                        2 <= code.spec_chars().len() && code.spec_chars().len() <= 3
                    ),
            {
                match ImpliedCodeRef::try_new(raw) {
                    Ok(code) => Some(code),
                    Err(ImpliedCodeRefError::Domain(_)) => None,
                }
            }
        }
    }
}

#[cfg(test)]
mod s16_e4_runtime_and_spelling_checks {
    use alloc::collections::BTreeMap;
    use alloc::vec;
    use core::num::NonZeroU8;

    use crate::s14_scope::s16_c1_attrs_getters_and_shims::InertCloneOnlyModel;
    use crate::s14_scope::s16_d2_verus_regressions::s16_d4_clone_parity::{
        FakeCloneIsDebug, GenuineCloneControl, check_fake_clone_debug, inert_snapshot,
        prove_fake_clone_lacks_clone,
    };
    use crate::s16_e1::nonzero_primitive_alias::{
        prove_aliased_map_model, prove_bounded_distinct_aliased_vec, prove_distinct_aliased_vec,
        prove_genuine_u64_controls, prove_len_aliased_vec,
    };

    #[test]
    fn fake_clone_dispatch_and_nonzero_alias_runtime_controls() {
        let inert = InertCloneOnlyModel::try_new(5).unwrap();
        assert_eq!(inert_snapshot(&inert), &inert);
        let fake = FakeCloneIsDebug::try_new(5).unwrap();
        let real = GenuineCloneControl::try_new(5).unwrap();
        check_fake_clone_debug(&fake);
        assert_eq!(prove_fake_clone_lacks_clone(&fake, &real), (false, true));

        let nz1 = NonZeroU8::new(1).unwrap();
        let nz2 = NonZeroU8::new(2).unwrap();
        assert_eq!(prove_distinct_aliased_vec(vec![nz1], nz2).unwrap(), 2);
        assert!(prove_distinct_aliased_vec(vec![nz1], nz1).is_err());
        assert_eq!(prove_bounded_distinct_aliased_vec(vec![nz1], nz2).unwrap(), 2);
        assert!(prove_bounded_distinct_aliased_vec(vec![nz1], nz1).is_err());
        assert_eq!(prove_len_aliased_vec(vec![nz1], nz1).unwrap(), 2);

        let mut ok_map = BTreeMap::new();
        ok_map.insert(nz1, 10);
        assert_eq!(
            prove_aliased_map_model(ok_map.clone(), ok_map, BTreeMap::new()),
            (true, true, false)
        );

        let mut ok_u64 = BTreeMap::new();
        ok_u64.insert(1u64, 10);
        assert_eq!(
            prove_genuine_u64_controls(vec![1], 2, ok_u64.clone(), ok_u64, BTreeMap::new()),
            (true, true, true, false)
        );
    }

    #[test]
    fn formatter_preserves_raw_and_local_visibility_fixture_spellings() {
        let source = include_str!("lib.rs");
        for (decl, expected) in [
            ("#[r#derive(Debug, r#Clone, PartialEq, Eq)]", 5),
            ("pub struct DefaultVerusVec<T = u8,>(Vec<T>);", 1),
            ("pub struct DefaultVerusMap<K = u8, V = K,>(BTreeMap<K, V>);", 1),
            ("pub(self) struct LocalStrSelf(String);", 1),
            ("pub(in self) struct LocalStrInSelf(String);", 1),
            ("pub(self) struct LocalVecSelf(Vec<u8>);", 1),
            ("pub(in self) struct LocalDistinctVecInSelf(Vec<u8>);", 1),
            ("pub(self) struct LocalModelSelf {", 1),
            ("pub(in self) struct LocalModelInSelf {", 1),
        ] {
            let count = source.lines().filter(|line| line.trim() == decl).count();
            assert_eq!(count, expected, "unexpected fixture spelling count for `{decl}`");
        }
    }
}

/// Proof expansion must respect consumer-level forbidden lint policies.
#[forbid(missing_docs, unreachable_pub, unused_imports)]
pub mod strict_proof {
    /// A string bounded by character count.
    #[verin::domain(chars(2..=8))]
    #[derive(Debug, Clone)]
    pub struct Label(alloc::string::String);

    /// A bounded byte.
    #[verin::domain(1..=3)]
    #[derive(Debug, Clone, Copy)]
    pub struct Byte(u8);

    /// A fixed set of choices.
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Choice {
        /// The first choice.
        First,
        /// The second choice.
        Second,
    }

    /// A model whose field is checked.
    #[verin::model]
    #[derive(Debug, Clone, Copy)]
    pub struct Checked {
        #[verin(1..=3)]
        value: u8,
    }

    /// A model of checked parts.
    #[verin::model]
    #[derive(Debug, Clone, Copy)]
    pub struct Composite {
        byte: Byte,
        choice: Choice,
    }

    verin::verus! {
        /// A function with no specification operators.
        pub fn one() -> u8 { 1 }
    }
}

/// Carrier aliases must not change the values accepted by verified constructors.
pub mod carrier_aliases {
    type NonZeroU8 = u8;
    type NonZeroI8 = i8;
    type Byte = core::num::NonZeroI8;
    type Slot = usize;
    type Count = u8;

    /// An unsigned primitive aliased to a NonZero name.
    #[verin::domain(..=100)]
    #[derive(Debug)]
    pub struct Percent(NonZeroU8);

    /// A signed primitive aliased to a NonZero name.
    #[verin::domain(..=0)]
    #[derive(Debug)]
    pub struct Offset(NonZeroI8);

    /// A nonzero carrier even though the range includes zero.
    #[verin::domain(-5..=5)]
    #[derive(Debug)]
    pub struct Delta(Byte);

    /// An aliased index.
    #[verin::domain(index_below(4))]
    #[derive(Debug)]
    pub struct Bucket(Slot);

    /// An aliased primitive.
    #[verin::domain(2..=100)]
    #[derive(Debug)]
    pub struct Rate(Count);

    verin::verus! {
        /// Check both directions of conversion, including zero and a negative value.
        pub fn constants() -> (out: (u8, i8, i8, usize, u8))
            ensures out == (0u8, 0i8, -3i8, 3usize, 50u8),
        {
            (
                Percent::const_new::<0>().into_inner(),
                Offset::const_new::<0>().into_inner(),
                Delta::const_new::<-3>().into_inner().get(),
                Bucket::const_new::<3>().into_inner(),
                Rate::const_new::<50>().into_inner(),
            )
        }

        /// The carrier excludes zero even when the bounds do not.
        pub fn nonzero(delta: Delta) -> (out: i8)
            ensures out != 0i8,
        {
            delta.as_inner().get()
        }
    }

    /// A primitive spelling can also alias a nonzero carrier.
    pub mod reverse {
        #[allow(non_camel_case_types)]
        type u8 = core::num::NonZeroU8;

        /// The constant parameter still takes a primitive.
        #[verin::domain(2..=100)]
        #[derive(Debug)]
        pub struct Rate(u8);

        verin::verus! {
            /// Check the result against the primitive constant.
            pub fn half() -> (out: core::primitive::u8)
                ensures out == 50,
            {
                Rate::const_new::<50>().into_inner().get()
            }
        }
    }

    #[test]
    fn matches_plain_rust() {
        assert_eq!(constants(), (0, 0, -3, 3, 50));
        assert_eq!(reverse::half(), 50);
    }
}

/// Verified `Clone` checks the resolved type via `VerusCloneEq`, even when aliased as `u64`.
pub mod clone_laws {
    /// Declare distinct vec, map, and model domains over whichever `u64` is in scope.
    macro_rules! declare {
        () => {
            use alloc::collections::BTreeMap;
            use alloc::vec::Vec;

            /// Distinct items.
            #[verin::domain(distinct, no_serde, no_schemars, no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Set(Vec<u64>);

            /// Bounded distinct items.
            #[verin::domain(len(1..=4), distinct, no_serde, no_schemars, no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Bounded(Vec<u64>);

            /// Bounded map.
            #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Table(BTreeMap<u64, u8>);

            /// Generic bounded map.
            #[verin::domain(len_entries(1..=4), no_serde, no_schemars, no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Generic<V>(BTreeMap<u64, V>);

            /// Model with a bounded map field.
            #[verin::model(no_serde, no_schemars, no_proptest)]
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct Record {
                #[verin(len_entries(1..=4))]
                entries: BTreeMap<u64, u8>,
            }

            verin::verus! {
                /// Every domain still carries its invariant under Verus.
                pub fn carried(set: &Set, table: &Table, record: &Record)
                    ensures
                        Set::spec_invariant(set@),
                        Table::spec_invariant(table@),
                        1 <= record.spec_entries()@.len() <= 4,
                {
                    let _ = (set.as_inner(), table.as_inner(), record.entries());
                }
            }
        };
    }

    /// Exercise verified `Clone` for types satisfying `VerusCloneEq`.
    macro_rules! clones {
        () => {
            verin::verus! {
                /// Clones preserve sequence items and map key domains.
                pub fn clones(
                    set: &Set,
                    bounded: &Bounded,
                    table: &Table,
                    generic: &Generic<u8>,
                    record: &Record,
                ) -> (out: (Set, Bounded, Table, Generic<u8>, Record))
                    ensures
                        out.0@ == set@,
                        out.1@ == bounded@,
                        out.2@.dom() == table@.dom(),
                        out.3@.dom() == generic@.dom(),
                        1 <= out.4.spec_entries()@.len() <= 4,
                {
                    let out = (
                        set.clone(),
                        bounded.clone(),
                        table.clone(),
                        generic.clone(),
                        record.clone(),
                    );
                    let _ = out.4.entries();
                    out
                }
            }
        };
    }

    /// Plain-Rust parity check for `VerusCloneEq`-satisfying types.
    macro_rules! matches_plain_rust {
        ($key:expr) => {
            #[test]
            fn matches_plain_rust() {
                let map = || BTreeMap::from([($key, 1)]);
                let values = (
                    Set::try_new(alloc::vec![$key]).unwrap(),
                    Bounded::try_new(alloc::vec![$key]).unwrap(),
                    Table::try_new(map()).unwrap(),
                    Generic::try_new(map()).unwrap(),
                    Record::try_new(map()).unwrap(),
                );
                carried(&values.0, &values.2, &values.4);
                let out = clones(&values.0, &values.1, &values.2, &values.3, &values.4);
                assert_eq!(out, values);
            }
        };
    }

    /// Real primitive `u64`.
    pub mod primitive {
        declare!();
        clones!();
        matches_plain_rust!(7);
    }

    /// Alias to `NonZeroU8`.
    pub mod nonzero {
        #[allow(non_camel_case_types)]
        type u64 = core::num::NonZeroU8;
        declare!();
        clones!();
        matches_plain_rust!(core::num::NonZeroU8::MIN);
    }

    /// Alias to `Option<u8>`.
    pub mod option {
        #[allow(non_camel_case_types)]
        type u64 = Option<core::primitive::u8>;
        declare!();
        clones!();
        matches_plain_rust!(Some(7));
    }

    /// Alias to `String`.
    pub mod string {
        #[allow(non_camel_case_types)]
        type u64 = alloc::string::String;
        declare!();
        clones!();
        matches_plain_rust!(alloc::string::String::from("seven"));
    }

    /// Alias to `Result<Box<u8>, bool>`.
    pub mod result {
        #[allow(non_camel_case_types)]
        type u64 = Result<alloc::boxed::Box<core::primitive::u8>, bool>;
        declare!();
        clones!();
        matches_plain_rust!(Ok(alloc::boxed::Box::new(7)));
    }

    /// Caller-defined key with an explicit `VerusCloneEq` proof.
    pub mod own {
        verin::verus! {
            /// Caller-defined key type.
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, verin::Value)]
            pub struct Key(pub core::primitive::u8);

            #[cfg(verus_keep_ghost)]
            impl verin::verus_spec::VerusCloneEq for Key {
                proof fn lemma_clone_eq() {}
            }
        }

        #[allow(non_camel_case_types)]
        type u64 = Key;
        declare!();
        clones!();
        matches_plain_rust!(Key(7));
    }

    /// Alias to a tuple: declarations verify without calling `clone()` under Verus.
    pub mod tuple {
        #[allow(non_camel_case_types)]
        type u64 = (core::primitive::u8, core::primitive::u8);
        declare!();
    }

    /// Alias to `Vec<u8>`: declarations verify under Verus and clone in plain Rust.
    pub mod vector {
        #[allow(non_camel_case_types)]
        type u64 = Vec<core::primitive::u8>;
        declare!();

        #[test]
        fn clones_in_plain_rust() {
            let map = || BTreeMap::from([(alloc::vec![7], 1)]);
            let set = Set::try_new(alloc::vec![alloc::vec![7]]).unwrap();
            assert_eq!(set.clone(), set);
            let table = Table::try_new(map()).unwrap();
            assert_eq!(table.clone(), table);
            let record = Record::try_new(map()).unwrap();
            assert_eq!(record.clone(), record);
            carried(&set, &table, &record);
        }
    }
}

/// Generated references to deprecated members verify when `deprecated` is denied.
#[deny(deprecated)]
pub mod deprecated_members {
    /// Checked model with a deprecated field.
    #[verin::model]
    #[derive(Debug, Clone, Copy)]
    pub struct Checked {
        #[cfg_attr(all(), deprecated(note = "old"))]
        #[verin(1..=3)]
        legacy: u8,
        live: u8,
    }

    /// Composite model with a deprecated field.
    #[verin::model]
    #[derive(Debug, Clone, Copy)]
    pub struct Composite {
        #[cfg_attr(all(), deprecated(note = "old"))]
        legacy: u8,
        live: u8,
    }

    /// Closed set with a deprecated variant.
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Choice {
        /// The current choice.
        Live,
        /// The old choice.
        #[cfg_attr(all(), deprecated(note = "old"))]
        Legacy,
    }
}

/// Bracketed callbacks reserve generated methods only on the owner they name.
pub mod bracketed_owners {
    #[cfg(verus_keep_ghost)]
    use vstd::prelude::int;

    verin::verus! {
        impl OnModel {
            /// Named like a generated method on the error type.
            pub open spec fn spec_err_tag(v: u8) -> bool { v % 2 == 0 }

            /// Runtime twin of `spec_err_tag`.
            pub fn check(v: &u8) -> (out: bool)
                ensures out == Self::spec_err_tag(*v),
            {
                *v % 2 == 0
            }
        }

        impl OnErrorError {
            /// Named like a generated getter on the model type.
            pub open spec fn spec_nz(v: u8) -> bool { v % 2 == 0 }

            /// Runtime twin of `spec_nz`.
            pub fn check(v: &u8) -> (out: bool)
                ensures out == Self::spec_nz(*v),
            {
                *v % 2 == 0
            }
        }

        impl OnAliasError {
            /// Named like a generated method on the error type itself.
            pub open spec fn spec_err_tag(v: u8) -> bool { v % 2 == 0 }

            /// Runtime twin of `spec_err_tag`.
            pub fn check(v: &u8) -> (out: bool)
                ensures out == Self::spec_err_tag(*v),
            {
                *v % 2 == 0
            }
        }

        impl OnInverse {
            /// Named like a generated getter on the model type itself.
            pub open spec fn spec_nz(v: u8) -> bool { v % 2 == 0 }

            /// Runtime twin of `spec_nz`.
            pub fn check(v: &u8) -> (out: bool)
                ensures out == Self::spec_nz(*v),
            {
                *v % 2 == 0
            }
        }

        /// The error type retains `spec_err_tag`.
        pub open spec fn tag(e: OnModelError) -> int { OnModelError::spec_err_tag(e) }

        /// The model retains `spec_nz`.
        pub fn read(m: &OnError) -> (out: u8)
            ensures out == m.spec_nz(),
        {
            *m.nz()
        }
    }

    /// Model whose callback belongs to the model itself.
    #[verin::model]
    #[verin::check(Odd, "must be even", exec = OnModel::check, spec = <OnModel>::spec_err_tag)]
    #[derive(Debug, Clone, Copy)]
    pub struct OnModel {
        nz: u8,
    }

    /// Model whose callback belongs to the error type.
    #[verin::model]
    #[verin::check(Odd, "must be even", exec = OnErrorError::check, spec = <OnErrorError>::spec_nz)]
    #[derive(Debug, Clone, Copy)]
    pub struct OnError {
        nz: u8,
    }

    /// Cross-named type aliases pointing to the opposite type.
    pub mod bridge {
        /// Alias for the error type.
        pub type OnAlias = super::OnAliasError;
        /// Alias for the model type.
        pub type OnInverseError = super::OnInverse;
    }

    /// Callback belongs to the error type via a path-qualified alias ending in the model's name.
    #[verin::model]
    #[verin::check(Odd, "must be even", exec = OnAliasError::check, spec = <bridge::OnAlias>::spec_err_tag)]
    #[derive(Debug, Clone, Copy)]
    pub struct OnAlias {
        nz: u8,
    }

    /// Callback belongs to the model via a path-qualified alias ending in the error's name.
    #[verin::model]
    #[verin::check(Odd, "must be even", exec = OnInverse::check, spec = <bridge::OnInverseError>::spec_nz)]
    #[derive(Debug, Clone, Copy)]
    pub struct OnInverse {
        nz: u8,
    }
}

/// Root module sharing a name with a nested model.
#[allow(non_snake_case)]
pub mod Sample {
    verin::verus! {
        /// Free spec predicate in a same-name root module.
        pub open spec fn spec_n(n: u8) -> bool { n > 0 }

        /// Runtime check matching `spec_n`.
        pub fn positive(n: &u8) -> (ok: bool)
            ensures ok == spec_n(*n),
        { *n > 0 }
    }
}

/// Recommended spellings for same-name root modules (`use ... as`) and `Self::`.
pub mod callback_paths {
    use crate::Sample as rules;

    /// Free callbacks imported under an alias leave generated model getters intact.
    #[verin::model]
    #[verin::check(Zero, "positive", exec = rules::positive, spec = rules::spec_n)]
    #[derive(Debug, Clone, Copy)]
    pub struct Sample {
        n: u8,
    }

    /// Associated `Self::` callbacks reserve both generated names cleanly.
    #[verin::model]
    #[verin::check(Zero, "positive", exec = Self::positive, spec = Self::spec_n)]
    #[verin::check(Large, "below ten", exec = Self::small, spec = Self::spec_invariant)]
    #[derive(Debug, Clone, Copy)]
    pub struct Count {
        n: u8,
    }

    verin::verus! {
        impl Count {
            /// Lower-bound predicate.
            pub open spec fn spec_n(n: u8) -> bool { n > 0 }

            /// Upper-bound predicate.
            pub open spec fn spec_invariant(n: u8) -> bool { n < 10 }

            /// Runtime check for `spec_n`.
            pub fn positive(n: &u8) -> (ok: bool)
                ensures ok == Self::spec_n(*n),
            { *n > 0 }

            /// Runtime check for `spec_invariant`.
            pub fn small(n: &u8) -> (ok: bool)
                ensures ok == Self::spec_invariant(*n),
            { *n < 10 }
        }

        /// Both models expose their expected spec getters and invariants.
        pub fn read(a: &Sample, b: &Count) -> (pair: (u8, u8))
            ensures
                pair.0 == a.spec_n(), a.spec_invariant(),
                pair.1 == b.spec_n_(), b.spec_invariant_(),
        { (*a.n(), *b.n()) }
    }
}

/// Verified `Clone` on generated error enums preserves the original value.
pub mod error_clones {
    use alloc::collections::BTreeMap;
    use alloc::string::String;
    use alloc::vec::Vec;

    /// Bounded range domain.
    #[verin::domain(1..=4)]
    #[derive(Debug)]
    pub struct Range(u8);

    /// Lower-bounded domain.
    #[verin::domain(1..)]
    #[derive(Debug)]
    pub struct Lower(u8);

    /// Upper-bounded domain.
    #[verin::domain(..=4)]
    #[derive(Debug)]
    pub struct Upper(i8);

    /// Index-below domain.
    #[verin::domain(index_below(4))]
    #[derive(Debug)]
    pub struct Slot(usize);

    /// NonZero range domain.
    #[verin::domain(1..=4)]
    #[derive(Debug)]
    pub struct Odds(core::num::NonZeroU8);

    /// Bounded distinct vector domain.
    #[verin::domain(len(1..=4), distinct)]
    #[derive(Debug)]
    pub struct Items(Vec<u8>);

    /// Bounded map domain.
    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug)]
    pub struct Table(BTreeMap<u8, u8>);

    /// Normalized string domain with borrowed view error.
    #[verin::domain(chars(1..=4), normalize(trim_ascii), borrowed = LabelRef)]
    #[derive(Debug)]
    pub struct Label(String);

    /// Validated model with numeric and string fields.
    #[verin::model]
    #[derive(Debug)]
    pub struct Record {
        #[verin(1..=4)]
        id: u8,
        #[verin(chars(1..=4))]
        label: String,
    }

    /// Private error beside a constant colliding with `__verin_out`.
    pub mod local {
        verin::verus! {
            /// Upper bound constant colliding with the generated return binder.
            #[allow(non_upper_case_globals)]
            pub const __verin_out: u8 = 4;
        }

        /// Module-private bounded domain.
        #[verin::domain(1..=__verin_out)]
        #[derive(Debug)]
        pub(self) struct Hidden(u8);

        verin::verus! {
            /// Recover the rejected value from a cloned private error.
            pub fn rejected(raw: u8) -> (out: u8)
                ensures out == raw,
            {
                match (HiddenError::AboveMax { value: raw }).clone() {
                    HiddenError::BelowMin { value } => value,
                    HiddenError::AboveMax { value } => value,
                }
            }
        }
    }

    macro_rules! verify_error_clone {
        ($($name:ident: $error:ty,)*) => {
            verin::verus! {
                $(
                    /// Prove `clone()` returns a value equal to `*error`.
                    pub fn $name(error: &$error) -> (out: $error)
                        ensures out == *error,
                    {
                        error.clone()
                    }
                )*
            }
        };
    }

    verify_error_clone! {
        range: RangeError,
        lower: LowerError,
        upper: UpperError,
        slot: SlotError,
        odds: OddsError,
        items: ItemsError,
        table: TableError,
        label: LabelError,
        label_ref: LabelRefError,
        record: RecordError,
    }

    verin::verus! {
        /// Cloning distinct errors preserves their inequality.
        pub fn distinct_clones(a: u8, b: u8) -> (out: (RangeError, RangeError))
            requires a != b,
            ensures out.0 != out.1,
        {
            let (first, second) =
                (RangeError::AboveMax { value: a }, RangeError::AboveMax { value: b });
            (first.clone(), second.clone())
        }
    }

    #[test]
    fn matches_plain_rust() {
        let error = Range::try_new(9).unwrap_err();
        assert_eq!(range(&error), RangeError::AboveMax { value: 9 });
        assert_eq!(label_ref(&LabelRefError::NotNormalized), LabelRefError::NotNormalized);
        assert_eq!(distinct_clones(5, 6).1, RangeError::AboveMax { value: 6 });
        assert_eq!(local::rejected(9), 9);
        assert_eq!(local::rejected(7), 7);
    }
}

/// Percentage with a wider constructor input than its storage.
#[verin::domain(1..=100, const_param(u16))]
#[derive(Debug)]
pub struct TypedPercent(u8);

/// The constructor accepts a typed constant without an implicit narrowing cast.
pub const HALF: TypedPercent = TypedPercent::const_new::<50u16>();

/// Length-only domains whose written arguments differ from their payloads.
pub mod aliases {
    type Vec<T> = alloc::vec::Vec<Option<T>>;
    type BTreeMap<K, V> = alloc::collections::BTreeMap<K, Option<V>>;

    /// Pushes and views use optional elements.
    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone)]
    pub struct Optional<T>(Vec<T>);

    /// Views use optional values.
    #[verin::domain(len_entries(1..=4))]
    #[derive(Debug, Clone)]
    pub struct Entries<T>(BTreeMap<u32, T>);
}

/// `==` of verin types in proofs.
pub mod equality {
    use alloc::string::String;
    use alloc::vec::Vec;

    /// Compared by its number.
    #[verin::domain(1024..=65535)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Port(u16);

    /// Compared by its variant.
    #[verin::closed_set]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Color {
        /// The first variant.
        Red,
        /// The second variant.
        Blue,
    }

    /// Model with a rule.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Id {
        #[verin(1..=65535)]
        producer: u16,
        #[verin(1..=1000)]
        seq: u64,
    }

    /// Model without rules.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Seen {
        last: Option<u64>,
        log: Vec<u64>,
        note: String,
    }

    verin::verus! {
        /// Own type, which states nothing about `==`.
        #[derive(Debug, Clone, PartialEq, Eq, verin::Value)]
        pub struct Plain(pub String);
    }

    /// Collection that keeps compiling with elements of such a type.
    #[verin::domain(len(1..=4))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PlainList(Vec<Plain>);

    /// Model that keeps compiling with a field of such a type.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WithPlain {
        plain: Plain,
    }

    /// Model with fields of verin types, whose specification is written below.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Nested {
        id: Id,
        port: Port,
        color: Color,
    }

    /// Crate-private model, whose specification has the same visibility.
    #[verin::model]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Inner {
        size: u8,
    }

    verin::verus! {
        /// Proves that `==` compares the number.
        pub fn same_port(a: &Port, b: &Port) -> (out: bool)
            ensures
                out == (a@ == b@),
        {
            *a == *b
        }

        /// Proves that `!=` compares the variant.
        pub fn other_color(a: &Color, b: &Color) -> (out: bool)
            ensures
                out == (*a != *b),
        {
            *a != *b
        }

        /// Proves that `==` compares every field of a model with a rule.
        pub fn same_id(a: &Id, b: &Id) -> (out: bool)
            ensures
                out == (a.spec_producer() == b.spec_producer() && a.spec_seq() == b.spec_seq()),
        {
            *a == *b
        }

        /// Proves that `==` compares every field of a model without rules.
        pub fn same_seen(a: &Seen, b: &Seen) -> (out: bool)
            ensures
                out == (a.spec_last() == b.spec_last()
                    && a.spec_log()@ =~= b.spec_log()@
                    && a.spec_note()@ == b.spec_note()@),
        {
            *a == *b
        }

        #[cfg(verus_keep_ghost)]
        impl vstd::std_specs::cmp::PartialEqSpecImpl for Nested {
            open spec fn obeys_eq_spec() -> bool {
                true
            }

            open spec fn eq_spec(&self, other: &Self) -> bool {
                vstd::std_specs::cmp::PartialEqSpec::eq_spec(&self.spec_id(), &other.spec_id())
                    && self.spec_port()@ == other.spec_port()@
                    && self.spec_color() == other.spec_color()
            }
        }

        /// Proves `==` of a model with a specification written by hand.
        pub fn same_nested(a: &Nested, b: &Nested) -> (out: bool)
            ensures
                out ==> a.spec_id().spec_seq() == b.spec_id().spec_seq(),
                out ==> a.spec_port()@ == b.spec_port()@,
                out ==> a.spec_color() == b.spec_color(),
        {
            *a == *b
        }

        /// Proves `==` of a model that is not public.
        #[allow(dead_code)]
        pub(crate) fn same_inner(a: &Inner, b: &Inner) -> (out: bool)
            ensures
                out == (a.spec_size() == b.spec_size()),
        {
            *a == *b
        }
    }
}

/// Single-field model alternative to a `predicate(..)` domain for Verus proofs.
pub mod custom_rule {
    use alloc::string::String;

    use vstd::string::StrSliceExecFns;

    verin::verus! {
        /// Specification of the custom domain rule.
        pub open spec fn starts_with_a(text: String) -> bool {
            text@.len() > 0 && text@[0] == 'a'
        }

        /// Executable check matching [`starts_with_a`].
        pub fn check_starts_with_a(text: &String) -> (out: bool)
            ensures
                out == starts_with_a(*text),
        {
            let text = text.as_str();
            text.unicode_len() > 0 && text.get_char(0) == 'a'
        }
    }

    /// Text bounded in length with a custom Verus-visible rule.
    #[verin::model]
    #[verin::check(NotA, "must start with a", exec = check_starts_with_a, spec = starts_with_a)]
    #[derive(Debug, PartialEq, Eq)]
    pub struct AlphaName {
        #[verin(bytes(1..=8))]
        text: String,
    }

    verin::verus! {
        /// Proves the leading character directly from the custom model rule.
        pub fn first_char(name: &AlphaName) -> (out: char)
            ensures
                out == 'a',
        {
            name.text().as_str().get_char(0)
        }
    }
}

/// Regression proofs and runtime parity tests for `verin::verus!`.
pub mod review4_verus_macro {
    use vstd::prelude::{Ghost, Tracked, int};

    macro_rules! compound_expr_case {
        ($n:expr, $e:expr, $m:meta) => {
            verin::verus! {
                /// Proves `$n * 2` keeps compound grouping `(1 + 2) * 2 == 6` in both Verus and plain Cargo.
                #[$m]
                pub fn dbl() -> (r: u8)
                    ensures
                        r == 6,
                {
                    $n * 2
                }

                /// Proves compound `$n:expr` grouping in a `const` item.
                pub const SCALED: u8 = $n * 2;

                /// Proves `!$e` keeps compound grouping `!(false || true) == false`.
                pub fn negated() -> (r: u8)
                    ensures
                        r == 9,
                {
                    if !$e { 7 } else { 9 }
                }

                /// Proves `SCALED == 6` matches runtime value.
                pub fn scaled_const() -> (r: u8)
                    ensures
                        r == 6,
                {
                    SCALED
                }
            }
        };
    }

    compound_expr_case!(1 + 2, false || true, allow(dead_code));

    macro_rules! neg_range_literal_case {
        ($lo:literal) => {
            verin::verus! {
                /// Proves negative `$lo:literal` stays a valid range pattern bound on both sides.
                pub fn neg_range_match(x: i8) -> (r: u8)
                    ensures
                        r == 7,
                {
                    match x {
                        $lo..=5 => 7,
                        _ => 7,
                    }
                }
            }
        };
    }

    neg_range_literal_case!(-1);

    macro_rules! assert_by_block_case {
        ($b:block) => {
            verin::verus! {
                /// Triggered spec predicate for quantifier block tests.
                pub open spec fn triv(_k: int) -> bool {
                    true
                }

                /// Sets `*a` to `7`.
                pub fn set_seven(a: &mut u8)
                    ensures
                        *final(a) == 7,
                {
                    *a = 7;
                }

                /// Proves `$b:block` in `assert(..) by (..) requires .. $b` does not drop the next statement.
                pub fn assert_by_requires_keeps_call() -> (r: u8)
                    ensures
                        r == 7,
                {
                    let mut a = 1u8;
                    let _x = 7u8;
                    assert(_x * 1 == _x) by (nonlinear_arith) requires _x == 7 $b
                    set_seven(&mut a);
                    assert(true) by $b
                    assert forall|k: int| #[trigger] triv(k) by $b
                    a
                }
            }
        };
    }

    assert_by_block_case!({});

    macro_rules! ensures {
        (9) => {
            /// Associated constant expanded after a `no_unwind` method.
            pub const LAST: u8 = 9;
        };
    }

    verin::verus! {
        /// Marker type testing an associated `ensures!` macro after a `no_unwind` method.
        pub struct UnwindMacro;

        impl UnwindMacro {
            /// Proves the method returns `7` and is not replaced by the following `ensures! { 9 }`.
            pub fn contracted() -> (r: u8)
                ensures
                    r == 7,
                no_unwind
            {
                7
            }

            ensures! { 9 }
        }

        /// Proves a ghost assertion directly in a match arm is erased in plain Cargo.
        pub fn match_arm_assert(x: bool) -> (r: u8)
            requires
                x,
            ensures
                r == 7,
        {
            match x {
                true => assert(x),
                false => (),
            }
            7
        }

        /// Consumes `Ghost<u8>` and `Tracked<()>` parameters with wrapper patterns.
        pub fn consume_wrappers(
            Ghost(gv): vstd::prelude::Ghost<u8>,
            Tracked(_tv): vstd::prelude::Tracked<()>,
        ) -> (r: u8)
            requires
                gv == 7,
            ensures
                r == 7,
        {
            7
        }

        /// Proves `Ghost(..)` and `Tracked(..)` call and `let` pattern erasure.
        pub fn wrapper_roundtrip(t: vstd::prelude::Tracked<()>) -> (r: u8)
            ensures
                r == 7,
        {
            let Tracked(_u) = t;
            consume_wrappers(Ghost(7u8), Tracked(()))
        }
    }

    /// Defaults module whose glob import introduces a same-named type.
    pub mod model_self_defaults {
        /// Shadowing type with the same name as `SelfCheckedModel`.
        pub struct SelfCheckedModel;

        impl SelfCheckedModel {
            /// Permissive check that must not be selected via glob import.
            #[allow(dead_code)]
            pub fn ok(_n: &u8) -> bool {
                true
            }
        }

        verin::verus! {
            /// Lower limit brought into scope by glob import.
            pub const MIN: u8 = 1;
        }
    }

    macro_rules! self_exec_policy {
        ($ty:ty) => {
            <$ty>::check_in_range
        };
    }

    #[allow(unused_macros)]
    macro_rules! self_spec_policy {
        ($ty:ty) => {
            <$ty>::spec_in_range
        };
    }

    /// Model whose verified `exec`/`spec` check uses `Self` inside a macro and glob import.
    #[verin::model]
    #[verin::check(
        OutOfRange,
        "must be in 1..10",
        exec = self_exec_policy!(Self),
        spec = self_spec_policy!(Self)
    )]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct SelfCheckedModel {
        n: u8,
    }

    verin::verus! {
        impl SelfCheckedModel {
            /// Specification range check on `Self`.
            pub open spec fn spec_in_range(n: u8) -> bool {
                n >= model_self_defaults::MIN && n < 10
            }

            /// Executable check matching [`Self::spec_in_range`] alongside a glob import.
            pub fn check_in_range(n: &u8) -> (out: bool)
                ensures
                    out == Self::spec_in_range(*n),
            {
                #[allow(unused_imports)]
                use model_self_defaults::*;
                *n >= MIN && *n < 10
            }
        }

        /// Type alias for a Verus specification predicate.
        pub type IntPred = spec_fn(int) -> bool;

        /// Generic type alias for a Verus specification predicate.
        pub type GenericPred<T> = spec_fn(T) -> bool;

        /// Nested `spec_fn` type alias.
        pub type NestedSpecFn = spec_fn(int) -> spec_fn(int) -> int;

        /// Type alias wrapping `spec_fn` in `Ghost`.
        pub type GhostSpecFn = Ghost<spec_fn(int) -> int>;

        /// Type alias wrapping `spec_fn` in `Option`.
        pub type OptionSpecFn = core::option::Option<spec_fn(int) -> bool>;

        /// Spec predicate evaluator using a `spec_fn` type alias.
        pub open spec fn pred_holds(p: IntPred, x: int) -> bool {
            p(x)
        }

        /// Generic wrapper storing a ghost value.
        pub struct SpecFnWrap<T>(pub Ghost<T>);

        impl SpecFnWrap<spec_fn(int) -> int> {
            /// Returns a fixed tag.
            pub fn tag(&self) -> (r: u64)
                ensures
                    r == 1,
            {
                1
            }
        }

        /// Enum carrying a ghost `spec_fn` payload.
        pub enum SpecFnChoice {
            /// Carries a ghost closure.
            WithFn(Ghost<spec_fn(int) -> int>),
            /// Empty variant.
            Empty,
        }

        /// Exec struct storing a ghost `spec_fn` closure.
        pub struct SpecFnHolder {
            /// Executable value.
            pub a: u64,
            /// Ghost specification closure.
            pub g: Ghost<spec_fn(int) -> int>,
            /// Parenthesized ghost specification closure.
            #[allow(unused_parens)]
            pub p: Ghost<(spec_fn(int) -> int)>,
            /// Generic wrapper carrying a `spec_fn` type argument.
            pub w: SpecFnWrap<spec_fn(int) -> int>,
        }

        /// Accepts a ghost `spec_fn` parameter and returns the exec value.
        pub fn pass_spec_fn(
            a: u64,
            _g: Ghost<spec_fn(int) -> int>,
        ) -> (r: u64)
            ensures
                r == a,
        {
            a
        }

        /// Returns a ghost `spec_fn` closure.
        pub fn mk_spec_fn_ghost() -> (r: Ghost<spec_fn(int) -> int>)
            ensures
                (r@)(1) == 2,
        {
            Ghost(|x: int| x + 1)
        }

        /// Builds a [`SpecFnHolder`] whose ghost closure increments its argument.
        pub fn mk_spec_fn_holder(a: u64) -> (r: SpecFnHolder)
            ensures
                r.a == a,
                (r.g@)(1) == 2,
                pred_holds(|x: int| x > 0, (r.g@)(1)),
        {
            let g: Ghost<spec_fn(int) -> int> = mk_spec_fn_ghost();
            let _choice = SpecFnChoice::WithFn(g);
            let checked = pass_spec_fn(a, g);
            SpecFnHolder {
                a: checked,
                g,
                p: Ghost(|x: int| x + 1),
                w: SpecFnWrap(Ghost(|x: int| x + 1)),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn compound_expr_matches_verus_proof() {
            assert_eq!(dbl(), 6);
            assert_eq!(scaled_const(), 6);
            assert_eq!(negated(), 9);
            assert_eq!(neg_range_match(3), 7);
            assert_eq!(assert_by_requires_keeps_call(), 7);
            assert_eq!((UnwindMacro::contracted(), UnwindMacro::LAST), (7, 9));
            assert_eq!(match_arm_assert(true), 7);
            assert_eq!(wrapper_roundtrip(vstd::prelude::Tracked::assume_new()), 7);
            assert!(SelfCheckedModel::try_new(3).is_ok());
            assert!(SelfCheckedModel::try_new(20).is_err());
            assert_eq!(mk_spec_fn_holder(42).a, 42);
        }
    }
}
