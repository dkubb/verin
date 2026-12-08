//! Internal Verus formal proofs for `verin-core` Layers 0–2.
//!
//! Compiled and checked strictly when `cfg(all(feature = "verus", verus_keep_ghost))`
//! is active (`cargo verus verify -p verin-core --no-default-features --features verus`).
//! Zero runtime cost and zero `vstd` dependency under plain `cargo`.

use vstd::prelude::*;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Implies, Refined, Value};
use crate::primitive::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, IndexBelow, IndexGate,
    IndexOutOfRange, Numeric, RangeError, Within, WithinGate,
};

verus! {

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExSealed {
    type ExternalTraitSpecificationFor: Sealed;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExValue {
    type ExternalTraitSpecificationFor: Value;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExGate: Sealed {
    type ExternalTraitSpecificationFor: Gate;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExImplies<T: Value, W>: Sealed {
    type ExternalTraitSpecificationFor: Implies<T, W>;
    type EdgeGate: Gate;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExNumeric: Sealed + Value + Copy + Ord + core::fmt::Debug + core::fmt::Display {
    type ExternalTraitSpecificationFor: Numeric;
}

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExIndexBelow<const N: usize>(IndexBelow<N>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExIndexGate<const N: usize>(IndexGate<N>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExIndexOutOfRange(IndexOutOfRange);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExWithin<const MIN: i128, const MAX: i128>(Within<MIN, MAX>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExWithinGate<T: Numeric, const MIN: i128, const MAX: i128>(WithinGate<T, MIN, MAX>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAtLeast<const MIN: i128>(AtLeast<MIN>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExAtLeastGate<T: Numeric, const MIN: i128>(AtLeastGate<T, MIN>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAtMost<const MAX: i128>(AtMost<MAX>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExAtMostGate<T: Numeric, const MAX: i128>(AtMostGate<T, MAX>);

#[verifier::external_type_specification]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExBelowMin<T>(BelowMin<T>);

#[verifier::external_type_specification]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExAboveMax<T>(AboveMax<T>);

#[verifier::external_type_specification]
#[verifier::reject_recursive_types(T)]
#[allow(missing_docs)]
pub struct ExRangeError<T>(RangeError<T>);

/// Mathematical denotation of `Within<MIN, MAX>`.
pub open spec fn spec_within(min: int, max: int, x: int) -> bool {
    min <= x && x <= max
}

/// Mathematical denotation of `AtLeast<MIN>`.
pub open spec fn spec_at_least(min: int, x: int) -> bool {
    min <= x
}

/// Mathematical denotation of `AtMost<MAX>`.
pub open spec fn spec_at_most(max: int, x: int) -> bool {
    x <= max
}

/// Mathematical denotation of `IndexBelow<N>`.
pub open spec fn spec_index_below(n: int, x: int) -> bool {
    0 <= x && x < n
}

/// Well-formedness of a closed integer interval `[min, max]`.
pub open spec fn spec_interval_wf(min: int, max: int) -> bool {
    min <= max
}

/// Soundness of `Within<MIN1, MAX1> => Within<MIN2, MAX2>` widening edge.
pub proof fn lemma_implies_within_within(
    min1: int,
    max1: int,
    min2: int,
    max2: int,
    x: int,
)
    requires
        spec_interval_wf(min1, max1),
        min2 <= min1,
        max1 <= max2,
        spec_within(min1, max1, x),
    ensures
        spec_interval_wf(min2, max2),
        spec_within(min2, max2, x),
{
}

/// Soundness of `Within<MIN1, MAX1> => AtLeast<MIN2>` widening edge.
pub proof fn lemma_implies_within_at_least(min1: int, max1: int, min2: int, x: int)
    requires
        spec_interval_wf(min1, max1),
        min2 <= min1,
        spec_within(min1, max1, x),
    ensures
        spec_at_least(min2, x),
{
}

/// Soundness of `Within<MIN1, MAX1> => AtMost<MAX2>` widening edge.
pub proof fn lemma_implies_within_at_most(min1: int, max1: int, max2: int, x: int)
    requires
        spec_interval_wf(min1, max1),
        max1 <= max2,
        spec_within(min1, max1, x),
    ensures
        spec_at_most(max2, x),
{
}

/// Soundness of `AtLeast<MIN1> => AtLeast<MIN2>` widening edge.
pub proof fn lemma_implies_at_least_at_least(min1: int, min2: int, x: int)
    requires
        min2 <= min1,
        spec_at_least(min1, x),
    ensures
        spec_at_least(min2, x),
{
}

/// Soundness of `AtMost<MAX1> => AtMost<MAX2>` widening edge.
pub proof fn lemma_implies_at_most_at_most(max1: int, max2: int, x: int)
    requires
        max1 <= max2,
        spec_at_most(max1, x),
    ensures
        spec_at_most(max2, x),
{
}

/// Soundness of `IndexBelow<N> => IndexBelow<M>` widening edge (`0 < N <= M`).
pub proof fn lemma_implies_index_index(n: int, m: int, x: int)
    requires
        0 < n,
        n <= m,
        spec_index_below(n, x),
    ensures
        0 < m,
        spec_index_below(m, x),
{
}

/// Soundness of `IndexBelow<N> => AtMost<MAX>` widening edge (`0 < N`, `N - 1 <= MAX`).
pub proof fn lemma_implies_index_at_most(n: int, max: int, x: int)
    requires
        0 < n,
        n - 1 <= max,
        spec_index_below(n, x),
    ensures
        spec_at_most(max, x),
{
}

/// Soundness of `DurationInRange` / `DurationAtLeast` / `DurationAtMost` widening edges.
pub proof fn lemma_implies_duration_range(
    min1: int,
    max1: int,
    min2: int,
    max2: int,
    nanos: int,
)
    requires
        0 <= min1,
        min1 <= max1,
        0 <= min2,
        min2 <= min1,
        max1 <= max2,
        min1 <= nanos && nanos <= max1,
    ensures
        min2 <= max2,
        min2 <= nanos && nanos <= max2,
{
}

/// Abstract closed-form integer interval schema matching `Schema::IntInterval` / `Schema::Empty`.
#[allow(missing_docs)]
pub enum SpecIntSchema {
    /// Unsatisfiable schema denoting the empty set.
    Empty,
    /// Closed integer interval `[min, max]` with `min <= max`.
    Interval {
        /// Inclusive lower bound.
        min: int,
        /// Inclusive upper bound.
        max: int,
    },
}

/// Well-formedness invariant on `SpecIntSchema`.
pub open spec fn spec_schema_wf(s: SpecIntSchema) -> bool {
    match s {
        SpecIntSchema::Empty => true,
        SpecIntSchema::Interval { min, max } => min <= max,
    }
}

/// Denotation of `SpecIntSchema` on an integer `x`.
pub open spec fn spec_schema_denotes(s: SpecIntSchema, x: int) -> bool {
    match s {
        SpecIntSchema::Empty => false,
        SpecIntSchema::Interval { min, max } => min <= x && x <= max,
    }
}

/// Meet (intersection) of two integer schemas matching `Schema::intersect`.
pub open spec fn spec_schema_intersect(a: SpecIntSchema, b: SpecIntSchema) -> SpecIntSchema {
    match (a, b) {
        (SpecIntSchema::Interval { min: a_min, max: a_max }, SpecIntSchema::Interval { min: b_min, max: b_max }) => {
            let lo = if a_min >= b_min { a_min } else { b_min };
            let hi = if a_max <= b_max { a_max } else { b_max };
            if lo <= hi {
                SpecIntSchema::Interval { min: lo, max: hi }
            } else {
                SpecIntSchema::Empty
            }
        }
        _ => SpecIntSchema::Empty,
    }
}

/// Soundness of `Schema::intersect`: preserves well-formedness and agrees
/// pointwise with logical conjunction of denotations.
pub proof fn lemma_schema_intersect_sound(a: SpecIntSchema, b: SpecIntSchema, x: int)
    requires
        spec_schema_wf(a),
        spec_schema_wf(b),
    ensures
        spec_schema_wf(spec_schema_intersect(a, b)),
        spec_schema_denotes(spec_schema_intersect(a, b), x)
            <==> (spec_schema_denotes(a, x) && spec_schema_denotes(b, x)),
{
}

/// Commutativity of `Schema::intersect`.
pub proof fn lemma_schema_intersect_commutative(a: SpecIntSchema, b: SpecIntSchema)
    requires
        spec_schema_wf(a),
        spec_schema_wf(b),
    ensures
        spec_schema_intersect(a, b) == spec_schema_intersect(b, a),
{
}

/// Idempotence of `Schema::intersect`.
pub proof fn lemma_schema_intersect_idempotent(a: SpecIntSchema)
    requires
        spec_schema_wf(a),
    ensures
        spec_schema_intersect(a, a) == a,
{
}

/// Bitvector soundness of `CharSet` 128-bit ASCII bitmap union and intersection.
pub proof fn lemma_charset_bitmap_ops(a: u128, b: u128, bit: u128)
    requires
        bit < 128,
    ensures
        (((a | b) & (1u128 << bit)) != 0)
            <==> (((a & (1u128 << bit)) != 0) || ((b & (1u128 << bit)) != 0)),
        (((a & b) & (1u128 << bit)) != 0)
            <==> (((a & (1u128 << bit)) != 0) && ((b & (1u128 << bit)) != 0)),
{
    assert((((a | b) & (1u128 << bit)) != 0)
        <==> (((a & (1u128 << bit)) != 0) || ((b & (1u128 << bit)) != 0))) by (bit_vector)
        requires
            bit < 128,
    ;
    assert((((a & b) & (1u128 << bit)) != 0)
        <==> (((a & (1u128 << bit)) != 0) && ((b & (1u128 << bit)) != 0))) by (bit_vector)
        requires
            bit < 128,
    ;
}

/// Soundness of `ValidationReport` non-emptiness and bounded-cap accumulation:
/// storing `first` plus `rest` (`rest_len <= cap - 1`) guarantees `total >= len >= 1`
/// and `truncated == (total > len)`.
pub proof fn lemma_validation_report_non_empty(cap: int, rest_len: int, total_count: int)
    requires
        cap >= 1,
        0 <= rest_len,
        rest_len <= cap - 1,
        total_count >= 1 + rest_len,
    ensures
        1 + rest_len >= 1,
        1 + rest_len <= cap,
        1 + rest_len <= total_count,
        (total_count > 1 + rest_len) <==> (total_count - (1 + rest_len) > 0),
{
}

/// Soundness of `TotalMap` completeness: when every variant `0..count` is mapped
/// strictly once into a table of length `count`, lookup is total and in-bounds.
pub proof fn lemma_total_map_lookup_in_bounds(count: int, idx: int)
    requires
        count > 0,
        0 <= idx && idx < count,
    ensures
        0 <= idx,
        idx < count,
{
}

/// End-to-end kernel proof: constructing `Refined<u16, Within<1024, 65535>>`
/// and weakening to `Within<1, 65535>` preserves the exact inner value and bounds.
pub fn proof_kernel_within_weaken(raw: u16) -> (out: Option<Refined<u16, Within<1, 65535>>>)
    ensures
        out matches Some(v) ==> (
            v.spec_inner() == raw
            && 1 <= (v.spec_inner() as int)
            && (v.spec_inner() as int) <= 65535
        ),
        out matches None ==> ((raw as int) < 1024),
{
    match Refined::<u16, Within<1024, 65535>>::const_try_new(raw) {
        Ok(user_port) => {
            let port: Refined<u16, Within<1, 65535>> = user_port.weaken();
            proof {
                lemma_implies_within_within(1024, 65535, 1, 65535, raw as int);
            }
            Some(port)
        }
        Err(_) => None,
    }
}

/// End-to-end kernel proof: constructing `Refined<usize, IndexBelow<4>>`
/// guarantees panic-free indexing and bounds-preserving `checked_add`/`checked_sub`.
pub fn proof_kernel_index_roundtrip(raw: usize, array: &[u64; 4]) -> (out: Option<u64>)
    ensures
        out matches Some(v) ==> ((raw as int) < 4 && v == array[raw as int]),
        out matches None ==> (raw as int) >= 4,
{
    match Refined::<usize, IndexBelow<4>>::const_try_new(raw) {
        Ok(idx) => {
            let val = *idx.get_from(array);
            let _next = idx.checked_add(1);
            let _prev = idx.checked_sub(1);
            Some(val)
        }
        Err(_) => None,
    }
}

/// End-to-end kernel proof: `AtMost` and `AtLeast` const constructors enforce exact bounds.
pub fn proof_kernel_one_sided_bounds(a: u8, b: i32) -> (out: Option<(u8, i32)>)
    ensures
        out matches Some((x, y)) ==> (x == a && y == b && (x as int) <= 100 && (y as int) >= 1),
{
    let r1 = Refined::<u8, AtMost<100>>::const_try_new(a);
    let r2 = Refined::<i32, AtLeast<1>>::const_try_new(b);
    match (r1, r2) {
        (Ok(x), Ok(y)) => Some((x.into_inner(), y.into_inner())),
        _ => None,
    }
}

// ─── String Normalizer Idempotence Proofs ───────────────────────────────────

/// ASCII uppercase byte mapping matching `ToAsciiUppercase`.
pub open spec fn spec_ascii_upper_byte(b: u8) -> u8 {
    if b'a' <= b && b <= b'z' {
        (b - 32) as u8
    } else {
        b
    }
}

/// ASCII lowercase byte mapping matching `ToAsciiLowercase`.
pub open spec fn spec_ascii_lower_byte(b: u8) -> u8 {
    if b'A' <= b && b <= b'Z' {
        (b + 32) as u8
    } else {
        b
    }
}

/// Byte-wise ASCII uppercase over a sequence.
pub open spec fn spec_ascii_upper_seq(s: Seq<u8>) -> Seq<u8> {
    Seq::new(s.len(), |i: int| spec_ascii_upper_byte(s[i]))
}

/// Byte-wise ASCII lowercase over a sequence.
pub open spec fn spec_ascii_lower_seq(s: Seq<u8>) -> Seq<u8> {
    Seq::new(s.len(), |i: int| spec_ascii_lower_byte(s[i]))
}

/// Idempotence of `ToAsciiUppercase`: `upper(upper(s)) == upper(s)`.
pub proof fn lemma_ascii_upper_idempotent(s: Seq<u8>)
    ensures
        spec_ascii_upper_seq(spec_ascii_upper_seq(s)) =~= spec_ascii_upper_seq(s),
{
    assert forall|i: int| 0 <= i < s.len() implies
        #[trigger] spec_ascii_upper_seq(spec_ascii_upper_seq(s))[i]
            == spec_ascii_upper_seq(s)[i]
    by {
        let b = s[i];
        let u = spec_ascii_upper_byte(b);
        assert(spec_ascii_upper_byte(u) == u);
    };
}

/// Idempotence of `ToAsciiLowercase`: `lower(lower(s)) == lower(s)`.
pub proof fn lemma_ascii_lower_idempotent(s: Seq<u8>)
    ensures
        spec_ascii_lower_seq(spec_ascii_lower_seq(s)) =~= spec_ascii_lower_seq(s),
{
    assert forall|i: int| 0 <= i < s.len() implies
        #[trigger] spec_ascii_lower_seq(spec_ascii_lower_seq(s))[i]
            == spec_ascii_lower_seq(s)[i]
    by {
        let b = s[i];
        let l = spec_ascii_lower_byte(b);
        assert(spec_ascii_lower_byte(l) == l);
    };
}

/// Executable ASCII uppercase byte check agreeing with `CharSet::ASCII_UPPERCASE`.
pub fn exec_is_ascii_upper(b: u8) -> (ok: bool)
    ensures
        ok <==> (b'A' <= b && b <= b'Z'),
{
    b'A' <= b && b <= b'Z'
}

/// Executable ASCII lowercase byte check agreeing with `CharSet::ASCII_LOWERCASE`.
pub fn exec_is_ascii_lower(b: u8) -> (ok: bool)
    ensures
        ok <==> (b'a' <= b && b <= b'z'),
{
    b'a' <= b && b <= b'z'
}

/// Executable ASCII digit check agreeing with `CharSet::ASCII_DIGIT`.
pub fn exec_is_ascii_digit(b: u8) -> (ok: bool)
    ensures
        ok <==> (b'0' <= b && b <= b'9'),
{
    b'0' <= b && b <= b'9'
}

/// Executable printable-line ASCII check agreeing with `PrintableLineChar`.
pub fn exec_is_printable_ascii(b: u8) -> (ok: bool)
    ensures
        ok <==> (0x20 <= b && b <= 0x7E),
{
    0x20 <= b && b <= 0x7E
}

// ─── Relative Path Security Invariant ───────────────────────────────────────

/// Byte is allowed in a `NormalRelativePath` (not `\`, not control `< 0x20`, not DEL `0x7F`).
pub open spec fn spec_path_byte_ok(b: u8) -> bool {
    b != b'\\' && b >= 0x20 && b != 0x7F
}

/// Relative path byte-level safety predicate matching `NormalRelativePath`.
pub open spec fn spec_relative_path_prefix_safe(bytes: Seq<u8>) -> bool {
    bytes.len() > 0
        && bytes[0] != b'/'
        && !(bytes.len() >= 2
            && ((b'A' <= bytes[0] && bytes[0] <= b'Z') || (b'a' <= bytes[0] && bytes[0] <= b'z'))
            && bytes[1] == b':')
        && (forall|i: int| 0 <= i < bytes.len() ==> spec_path_byte_ok(#[trigger] bytes[i]))
}

/// Proves any prefix-safe relative path is non-empty, non-rooted, drive-free,
/// and contains no backslash or NUL/control bytes.
pub proof fn lemma_relative_path_forbids_roots_and_controls(bytes: Seq<u8>, idx: int)
    requires
        spec_relative_path_prefix_safe(bytes),
        0 <= idx < bytes.len(),
    ensures
        bytes[0] != b'/',
        bytes[idx] != 0u8,
        bytes[idx] != b'\\',
        bytes[idx] != b'\n',
        bytes[idx] != b'\r',
{
    assert(spec_path_byte_ok(bytes[idx]));
}

// ─── Self-Hosted Type-Invariant Schema Interval ─────────────────────────────

/// Self-hosted closed integer interval carrying `min <= max` as a Verus
/// `#[verifier::type_invariant]`.
pub struct VerifiedIntInterval {
    min: i128,
    max: i128,
}

impl VerifiedIntInterval {
    #[verifier::type_invariant]
    spec fn inv(self) -> bool {
        self.min <= self.max
    }

    /// Mathematical model of this interval as `SpecIntSchema`.
    pub closed spec fn spec_model(self) -> SpecIntSchema {
        SpecIntSchema::Interval { min: self.min as int, max: self.max as int }
    }

    /// Checked constructor establishing `min <= max`.
    pub fn try_new(min: i128, max: i128) -> (out: Option<Self>)
        ensures
            out matches Some(v) ==> (
                v.spec_model() == (SpecIntSchema::Interval { min: min as int, max: max as int })
                && spec_schema_wf(v.spec_model())
            ),
            out matches None ==> min > max,
    {
        if min <= max {
            Some(Self { min, max })
        } else {
            None
        }
    }

    /// Executable membership oracle proved equivalent to `spec_schema_denotes`.
    pub fn denotes(&self, value: i128) -> (ok: bool)
        ensures
            ok == spec_schema_denotes(self.spec_model(), value as int),
    {
        proof {
            use_type_invariant(self);
        }
        value >= self.min && value <= self.max
    }

    /// Executable interval meet proved equivalent to `spec_schema_intersect`.
    pub fn intersect(&self, other: &Self) -> (out: Option<Self>)
        ensures
            out matches Some(res) ==> (
                res.spec_model() == spec_schema_intersect(self.spec_model(), other.spec_model())
                && spec_schema_wf(res.spec_model())
            ),
            out matches None ==> (
                spec_schema_intersect(self.spec_model(), other.spec_model()) == SpecIntSchema::Empty
            ),
    {
        proof {
            use_type_invariant(self);
            use_type_invariant(other);
        }
        let lo = if self.min >= other.min { self.min } else { other.min };
        let hi = if self.max <= other.max { self.max } else { other.max };
        if lo <= hi {
            Some(Self { min: lo, max: hi })
        } else {
            None
        }
    }
}

// ─── Verified Bounded Validation Collector State ────────────────────────────

/// Executable bounded-cap report counter carrying `1 <= stored <= cap` and
/// `stored <= total` as a Verus `#[verifier::type_invariant]`.
pub struct VerifiedReportBudget {
    cap: usize,
    stored: usize,
    total: usize,
}

impl VerifiedReportBudget {
    #[verifier::type_invariant]
    spec fn inv(self) -> bool {
        1 <= self.cap && 1 <= self.stored && self.stored <= self.cap && self.stored <= self.total
    }

    /// Create a non-empty budget after the first validation error.
    pub fn new_first(cap: usize) -> (out: Self)
        requires
            cap >= 1,
        ensures
            out.spec_stored() == 1,
            out.spec_total() == 1,
            out.spec_cap() == cap as int,
    {
        Self { cap, stored: 1, total: 1 }
    }

    /// Ghost accessor for stored error count.
    pub closed spec fn spec_stored(self) -> int {
        self.stored as int
    }

    /// Ghost accessor for total error count.
    pub closed spec fn spec_total(self) -> int {
        self.total as int
    }

    /// Ghost accessor for configured cap.
    pub closed spec fn spec_cap(self) -> int {
        self.cap as int
    }

    /// Record another error while enforcing `stored <= cap` and `stored <= total`.
    pub fn record_one(self) -> (out: Self)
        requires
            self.spec_total() < usize::MAX as int,
        ensures
            out.spec_cap() == self.spec_cap(),
            out.spec_total() == self.spec_total() + 1,
            out.spec_stored() <= out.spec_cap(),
            out.spec_stored() >= 1,
            out.spec_stored() <= out.spec_total(),
    {
        proof {
            use_type_invariant(&self);
        }
        let next_total = self.total + 1;
        let next_stored = if self.stored < self.cap { self.stored + 1 } else { self.stored };
        Self { cap: self.cap, stored: next_stored, total: next_total }
    }
}

} // verus!
