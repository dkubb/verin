//! Internal Verus formal proofs for `verin-core` Layers 0–2.
//!
//! Compiled and checked strictly when `cfg(all(feature = "verus", verus_keep_ghost))`
//! is active (`cargo verus verify -p verin-core --no-default-features --features verus`).
//! Zero runtime cost and zero `vstd` dependency under plain `cargo`.

use alloc::vec::Vec;
use vstd::prelude::*;

use crate::boundary::date::{spec_ce_days, spec_ce_days_to_ymd, spec_valid_ymd};
use crate::composition::{And, Either};
use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Implies, Refined, Value};
use crate::primitive::path::{check_normal_relative_path_bytes, spec_normal_relative_path};
use crate::primitive::{
    AboveMax, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiHexDigit, AsciiHexLower,
    AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast, AtLeastGate, AtMost, AtMostGate,
    BelowMin, ByteLenError, CharLiteral, CharOr, Distinct, DuplicateError, EachChar, EmptyError,
    IndexBelow, IndexGate, IndexOutOfRange, InvalidCharError, LenBytes, LenBytesEither,
    LenEitherGate, LenError, LenGate, LenItems, NonEmpty, NonEmptyGate, NormalRelativePath,
    Numeric, PathError, PrintableLineChar, RangeError, StrRule, TotalMapError, Within, WithinGate,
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

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExPathError(PathError);

#[verifier::external_type_specification]
#[verifier::reject_recursive_types(L)]
#[verifier::reject_recursive_types(R)]
#[allow(missing_docs)]
pub struct ExEither<L, R>(Either<L, R>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(A)]
#[verifier::reject_recursive_types(B)]
#[allow(missing_docs)]
pub struct ExAnd<A, B>(And<A, B>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(P)]
#[allow(missing_docs)]
pub struct ExStrRule<P>(StrRule<P>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenGate<const MIN: usize, const MAX: usize>(LenGate<MIN, MAX>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenEitherGate<const A: usize, const B: usize>(LenEitherGate<A, B>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExNonEmptyGate<const MIN: usize>(NonEmptyGate<MIN>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenBytes<const MIN: usize, const MAX: usize>(LenBytes<MIN, MAX>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenBytesEither<const A: usize, const B: usize>(LenBytesEither<A, B>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExNonEmpty(NonEmpty);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExNormalRelativePath(NormalRelativePath);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(C)]
#[allow(missing_docs)]
pub struct ExEachChar<C>(EachChar<C>);

#[verifier::external_type_specification]
#[verifier::external_body]
#[verifier::reject_recursive_types(A)]
#[verifier::reject_recursive_types(B)]
#[allow(missing_docs)]
pub struct ExCharOr<A, B>(CharOr<A, B>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExCharLiteral<const C: char>(CharLiteral<C>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiUppercase(AsciiUppercase);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiLowercase(AsciiLowercase);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiDigit(AsciiDigit);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiAlphabetic(AsciiAlphabetic);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiAlphanumeric(AsciiAlphanumeric);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiHexDigit(AsciiHexDigit);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiHexLower(AsciiHexLower);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiHexUpper(AsciiHexUpper);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExPrintableLineChar(PrintableLineChar);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExByteLenError(ByteLenError);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExEmptyError(EmptyError);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExInvalidCharError(InvalidCharError);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenItems<const MIN: usize, const MAX: usize>(LenItems<MIN, MAX>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExDistinct(Distinct);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExLenError(LenError);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExDuplicateError(DuplicateError);

#[verifier::external_type_specification]
#[verifier::reject_recursive_types(K)]
#[allow(missing_docs)]
pub struct ExTotalMapError<K>(TotalMapError<K>);

/// Sequence pairwise distinctness predicate with explicit triggers.
pub open spec fn spec_distinct<T>(s: Seq<T>) -> bool {
    forall|i: int, j: int|
        0 <= i && i < j && j < s.len() ==> #[trigger] s[i] != #[trigger] s[j]
}

/// Verified ASCII byte-level character predicate for Verus string domains.
pub trait VerusAsciiCharPred {
    /// Mathematical byte-level admissibility predicate.
    spec fn spec_byte_ok(b: u8) -> bool;

    /// Verified executable check agreeing with [`Self::spec_byte_ok`].
    fn verus_check_byte(b: u8) -> (ok: bool)
        ensures
            ok == Self::spec_byte_ok(b);
}

impl VerusAsciiCharPred for AsciiUppercase {
    open spec fn spec_byte_ok(b: u8) -> bool {
        b'A' <= b && b <= b'Z'
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        b'A' <= b && b <= b'Z'
    }
}

impl VerusAsciiCharPred for AsciiLowercase {
    open spec fn spec_byte_ok(b: u8) -> bool {
        b'a' <= b && b <= b'z'
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        b'a' <= b && b <= b'z'
    }
}

impl VerusAsciiCharPred for AsciiDigit {
    open spec fn spec_byte_ok(b: u8) -> bool {
        b'0' <= b && b <= b'9'
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        b'0' <= b && b <= b'9'
    }
}

impl VerusAsciiCharPred for AsciiAlphabetic {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (b'A' <= b && b <= b'Z') || (b'a' <= b && b <= b'z')
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (b'A' <= b && b <= b'Z') || (b'a' <= b && b <= b'z')
    }
}

impl VerusAsciiCharPred for AsciiAlphanumeric {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (b'A' <= b && b <= b'Z') || (b'a' <= b && b <= b'z') || (b'0' <= b && b <= b'9')
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (b'A' <= b && b <= b'Z') || (b'a' <= b && b <= b'z') || (b'0' <= b && b <= b'9')
    }
}

impl VerusAsciiCharPred for AsciiHexDigit {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (b'0' <= b && b <= b'9') || (b'a' <= b && b <= b'f') || (b'A' <= b && b <= b'F')
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (b'0' <= b && b <= b'9') || (b'a' <= b && b <= b'f') || (b'A' <= b && b <= b'F')
    }
}

impl VerusAsciiCharPred for AsciiHexLower {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (b'0' <= b && b <= b'9') || (b'a' <= b && b <= b'f')
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (b'0' <= b && b <= b'9') || (b'a' <= b && b <= b'f')
    }
}

impl VerusAsciiCharPred for AsciiHexUpper {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (b'0' <= b && b <= b'9') || (b'A' <= b && b <= b'F')
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (b'0' <= b && b <= b'9') || (b'A' <= b && b <= b'F')
    }
}

impl VerusAsciiCharPred for PrintableLineChar {
    open spec fn spec_byte_ok(b: u8) -> bool {
        0x20 <= b && b <= 0x7E
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        0x20 <= b && b <= 0x7E
    }
}

impl<const C: char> VerusAsciiCharPred for CharLiteral<C> {
    open spec fn spec_byte_ok(b: u8) -> bool {
        (C as u32) < 128 && (b as u32) == (C as u32)
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        (C as u32) < 128 && (b as u32) == (C as u32)
    }
}

impl<A: VerusAsciiCharPred, B: VerusAsciiCharPred> VerusAsciiCharPred for CharOr<A, B> {
    open spec fn spec_byte_ok(b: u8) -> bool {
        A::spec_byte_ok(b) || B::spec_byte_ok(b)
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        A::verus_check_byte(b) || B::verus_check_byte(b)
    }
}

/// Verified byte-sequence string predicate enabling zero-TCB `#[verin::domain]`
/// `String` invariants under Verus.
pub trait VerusStrPred {
    /// Structured error returned on rejection.
    type VerusErr;

    /// Mathematical specification over UTF-8 byte sequence.
    spec fn spec_str_holds(bytes: Seq<u8>) -> bool;

    /// Verified executable byte-slice validator agreeing with [`Self::spec_str_holds`].
    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), Self::VerusErr>)
        ensures
            out.is_ok() <==> Self::spec_str_holds(bytes@);
}

impl VerusStrPred for NonEmpty {
    type VerusErr = EmptyError;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        bytes.len() > 0
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), EmptyError>) {
        if bytes.len() == 0 {
            Err(EmptyError)
        } else {
            Ok(())
        }
    }
}

impl<const MIN: usize, const MAX: usize> VerusStrPred for LenBytes<MIN, MAX> {
    type VerusErr = ByteLenError;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        (MIN as int) <= bytes.len() && bytes.len() <= (MAX as int)
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), ByteLenError>) {
        let actual = bytes.len();
        if actual < MIN || actual > MAX {
            Err(ByteLenError { actual })
        } else {
            Ok(())
        }
    }
}

impl<const A: usize, const B: usize> VerusStrPred for LenBytesEither<A, B> {
    type VerusErr = ByteLenError;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        bytes.len() == (A as int) || bytes.len() == (B as int)
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), ByteLenError>) {
        let actual = bytes.len();
        if actual == A || actual == B {
            Ok(())
        } else {
            Err(ByteLenError { actual })
        }
    }
}

impl VerusStrPred for NormalRelativePath {
    type VerusErr = PathError;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        spec_normal_relative_path(bytes)
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), PathError>) {
        check_normal_relative_path_bytes(bytes)
    }
}

impl<C: VerusAsciiCharPred> VerusStrPred for EachChar<C> {
    type VerusErr = InvalidCharError;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        forall|i: int| 0 <= i && i < bytes.len() ==> C::spec_byte_ok(#[trigger] bytes[i])
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), InvalidCharError>) {
        let len = bytes.len();
        let mut i: usize = 0;
        while i < len
            invariant
                0 <= i <= len,
                len == bytes@.len(),
                forall|j: int| 0 <= j && j < i ==> C::spec_byte_ok(#[trigger] bytes@[j]),
            decreases len - i,
        {
            let b = bytes[i];
            if !C::verus_check_byte(b) {
                proof {
                    assert(!C::spec_byte_ok(bytes@[i as int]));
                }
                return Err(InvalidCharError { byte_offset: i, ch: b as char });
            }
            i += 1;
        }
        Ok(())
    }
}

impl<A: VerusStrPred, B: VerusStrPred> VerusStrPred for And<A, B> {
    type VerusErr = Either<A::VerusErr, B::VerusErr>;

    open spec fn spec_str_holds(bytes: Seq<u8>) -> bool {
        A::spec_str_holds(bytes) && B::spec_str_holds(bytes)
    }

    fn verus_check_bytes(bytes: &[u8]) -> (out: Result<(), Either<A::VerusErr, B::VerusErr>>) {
        match A::verus_check_bytes(bytes) {
            Ok(()) => {}
            Err(e) => return Err(Either::Left(e)),
        }
        match B::verus_check_bytes(bytes) {
            Ok(()) => Ok(()),
            Err(e) => Err(Either::Right(e)),
        }
    }
}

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
        min2 <= min1,
        spec_within(min1, max1, x),
    ensures
        spec_at_least(min2, x),
{
}

/// Soundness of `Within<MIN1, MAX1> => AtMost<MAX2>` widening edge.
pub proof fn lemma_implies_within_at_most(min1: int, max1: int, max2: int, x: int)
    requires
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
    ensures
        spec_schema_wf(spec_schema_intersect(a, b)),
        spec_schema_denotes(spec_schema_intersect(a, b), x)
            <==> (spec_schema_denotes(a, x) && spec_schema_denotes(b, x)),
{
}

/// Commutativity of `Schema::intersect`.
pub proof fn lemma_schema_intersect_commutative(a: SpecIntSchema, b: SpecIntSchema)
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

/// Count how many `Some(_)` entries exist in `slots`.
spec fn spec_count_some<V>(slots: Seq<Option<V>>) -> int
    decreases slots.len(),
{
    if slots.len() == 0 {
        0
    } else {
        spec_count_some(slots.drop_last()) + if slots.last().is_some() { 1int } else { 0int }
    }
}

proof fn lemma_count_some_all_none<V>(slots: Seq<Option<V>>)
    requires
        forall|i: int| 0 <= i && i < slots.len() ==> (#[trigger] slots[i]).is_none(),
    ensures
        spec_count_some(slots) == 0,
    decreases slots.len(),
{
    if slots.len() > 0 {
        lemma_count_some_all_none(slots.drop_last());
    }
}

proof fn lemma_count_some_all_some<V>(slots: Seq<Option<V>>)
    requires
        forall|i: int| 0 <= i && i < slots.len() ==> (#[trigger] slots[i]).is_some(),
    ensures
        spec_count_some(slots) == slots.len(),
    decreases slots.len(),
{
    if slots.len() > 0 {
        lemma_count_some_all_some(slots.drop_last());
    }
}

proof fn lemma_count_some_set<V>(slots: Seq<Option<V>>, idx: int, val: V)
    requires
        0 <= idx && idx < slots.len(),
        slots[idx].is_none(),
    ensures
        spec_count_some(slots.update(idx, Some(val))) == spec_count_some(slots) + 1,
    decreases slots.len(),
{
    let next = slots.update(idx, Some(val));
    if idx == slots.len() - 1 {
        assert(next.drop_last() =~= slots.drop_last());
    } else {
        assert(next.drop_last() =~= slots.drop_last().update(idx, Some(val)));
        assert(next.last() == slots.last());
        lemma_count_some_set(slots.drop_last(), idx, val);
    }
}

/// Executable verified total table mirroring `TotalMap::try_new` and `TotalMap::get`:
/// proves duplicate rejection, missing-slot rejection, exact cardinality `len == count`,
/// and panic-free O(1) lookup returning the exact stored value.
pub struct VerifiedTotalTable<V> {
    count: usize,
    values: Vec<V>,
}

impl<V> VerifiedTotalTable<V> {
    #[verifier::type_invariant]
    spec fn inv(self) -> bool {
        self.count > 0 && self.values@.len() == self.count as int
    }

    /// Ghost sequence view of the table's values indexed by `0..count`.
    pub closed spec fn spec_values(self) -> Seq<V> {
        self.values@
    }

    /// Ghost table cardinality.
    pub closed spec fn spec_count(self) -> int {
        self.count as int
    }

    /// Construct a verified total table from `(key_index, value)` pairs,
    /// rejecting duplicate keys and missing keys.
    pub fn try_from_pairs(count: usize, pairs: Vec<(usize, V)>) -> (out: Result<Self, TotalMapError<usize>>)
        requires
            count > 0,
            forall|i: int| 0 <= i && i < pairs@.len() ==> (#[trigger] pairs@[i]).0 < count,
        ensures
            out matches Ok(tbl) ==> (
                tbl.spec_count() == count as int
                && tbl.spec_values().len() == count as int
                && pairs@.len() == count as int
                && (forall|k: int| 0 <= k && k < pairs@.len() ==>
                    tbl.spec_values()[(#[trigger] pairs@[k]).0 as int] == pairs@[k].1)
            ),
    {
        let mut slots: Vec<Option<V>> = Vec::new();
        let mut i: usize = 0;
        while i < count
            invariant
                0 <= i <= count,
                slots@.len() == i as int,
                forall|j: int| 0 <= j && j < i ==> (#[trigger] slots@[j]).is_none(),
            decreases count - i,
        {
            slots.push(None);
            i += 1;
        }
        proof {
            lemma_count_some_all_none(slots@);
        }

        let mut filled: usize = 0;
        let plen = pairs.len();
        let mut p: usize = 0;
        let mut pairs_mut = pairs;
        let mut boxed_pairs: Vec<Option<(usize, V)>> = Vec::new();
        while p < plen
            invariant
                0 <= p <= plen,
                plen == pairs@.len(),
                boxed_pairs@.len() == p as int,
                pairs_mut@.len() == (plen - p) as int,
                forall|j: int| 0 <= j && j < p ==>
                    #[trigger] boxed_pairs@[j] == Some(pairs@[plen - 1 - j]),
                forall|j: int| 0 <= j && j < pairs_mut@.len() ==>
                    #[trigger] pairs_mut@[j] == pairs@[j],
            decreases plen - p,
        {
            let pair = pairs_mut.pop().unwrap();
            boxed_pairs.push(Some(pair));
            p += 1;
        }

        let mut idx_p: usize = 0;
        while idx_p < plen
            invariant
                0 <= idx_p <= plen,
                plen == pairs@.len(),
                slots@.len() == count as int,
                boxed_pairs@.len() == plen as int,
                filled <= count,
                filled == idx_p,
                spec_count_some(slots@) == filled as int,
                forall|k: int| 0 <= k && k < plen ==> (#[trigger] pairs@[k]).0 < count,
                forall|j: int| idx_p <= j && j < plen ==>
                    #[trigger] boxed_pairs@[j] == Some(pairs@[plen - 1 - j]),
                forall|j: int| 0 <= j && j < idx_p ==> {
                    let orig = #[trigger] pairs@[plen - 1 - j];
                    slots@[orig.0 as int] == Some(orig.1)
                },
            decreases plen - idx_p,
        {
            let ghost prev_slots = slots@;
            let mut tmp_pair: Option<(usize, V)> = None;
            boxed_pairs.set_and_swap(idx_p, &mut tmp_pair);
            let (key, val) = tmp_pair.unwrap();
            proof {
                let rev_idx = plen - 1 - idx_p as int;
                assert(0 <= rev_idx && rev_idx < plen);
                assert(pairs@[rev_idx].0 < count);
                assert(key == pairs@[rev_idx].0);
            }
            if slots[key].is_some() {
                return Err(TotalMapError::DuplicateKey(key));
            }
            if filled == count {
                return Err(TotalMapError::DuplicateKey(key));
            }
            slots.set(key, Some(val));
            filled += 1;
            proof {
                lemma_count_some_set(prev_slots, key as int, val);
                assert(slots@ =~= prev_slots.update(key as int, Some(val)));
                assert forall|j: int| 0 <= j && j < idx_p + 1 implies ({
                    let orig = #[trigger] pairs@[plen - 1 - j];
                    slots@[orig.0 as int] == Some(orig.1)
                }) by {
                    let rev_j = plen - 1 - j;
                    assert(0 <= rev_j && rev_j < plen);
                    assert(pairs@[rev_j].0 < count);
                    if j < idx_p {
                        let orig = pairs@[rev_j];
                        if orig.0 == key {
                            assert(prev_slots[key as int] == Some(orig.1));
                            assert(false);
                        }
                    }
                };
            }
            idx_p += 1;
        }

        let ghost final_slots = slots@;
        let mut values: Vec<V> = Vec::new();
        let mut k: usize = 0;
        while k < count
            invariant
                0 <= k <= count,
                slots@.len() == count as int,
                final_slots.len() == count as int,
                values@.len() == k as int,
                forall|j: int| 0 <= j && j < k ==> Some(#[trigger] values@[j]) == final_slots[j],
                forall|j: int| 0 <= j && j < k ==> (#[trigger] final_slots[j]).is_some(),
                forall|j: int| k <= j && j < count ==> #[trigger] slots@[j] == final_slots[j],
            decreases count - k,
        {
            let mut tmp_slot: Option<V> = None;
            slots.set_and_swap(k, &mut tmp_slot);
            match tmp_slot {
                Some(v) => values.push(v),
                None => return Err(TotalMapError::MissingKey(k)),
            }
            k += 1;
        }
        proof {
            lemma_count_some_all_some(final_slots);
            assert(spec_count_some(final_slots) == count as int);
            assert(plen as int == count as int);
            assert forall|p_idx: int| 0 <= p_idx && p_idx < pairs@.len() implies
                values@[(#[trigger] pairs@[p_idx]).0 as int] == pairs@[p_idx].1
            by {
                let j = plen - 1 - p_idx;
                assert(0 <= j && j < plen);
                assert(pairs@[plen - 1 - j] == pairs@[p_idx]);
                let orig = pairs@[p_idx];
                assert(final_slots[orig.0 as int] == Some(orig.1));
                assert(Some(values@[orig.0 as int]) == final_slots[orig.0 as int]);
            };
        }
        Ok(Self { count, values })
    }

    /// Verified O(1) panic-free lookup for any `0 <= key < count`.
    pub fn get(&self, key: usize) -> (out: &V)
        requires
            (key as int) < self.spec_count(),
        ensures
            *out == self.spec_values()[key as int],
    {
        proof {
            use_type_invariant(self);
        }
        &self.values[key]
    }
}

/// Verified Gregorian calendar epoch anchors for `ymd_to_ce_days`.
pub proof fn lemma_ce_days_epoch_anchors()
    ensures
        spec_ce_days(1, 1, 1) == 1,
        spec_ce_days(1970, 1, 1) == 719_163,
        spec_ce_days(2000, 2, 29) == 730_179,
        spec_ce_days_to_ymd(1) == (1int, 1int, 1int),
        spec_ce_days_to_ymd(719_163) == (1970int, 1int, 1int),
        spec_ce_days_to_ymd(730_179) == (2000int, 2int, 29int),
{
}

proof fn lemma_yoe_doe_bounds(yoe: int, doy: int)
    requires
        0 <= yoe && yoe < 400,
        0 <= doy && doy <= 365,
        doy == 365 ==> (((yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0) || ((yoe + 1) % 400 == 0)),
    ensures
        ({
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            0 <= doe && doe < 146_097
                && (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365 == yoe
        }),
{
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let c = yoe / 100;
    assert(0 <= c && c <= 3);
    assert(0 <= doe && doe < 146_097);
    let d1460 = doe / 1460;
    let d36524 = doe / 36_524;
    let d146096 = doe / 146_096;
    assert(d146096 == if doe == 146_096 { 1int } else { 0int });
    // Narrow `d36524` using the 4 century buckets `0..4`.
    if doe < 36_524 {
        assert(d36524 == 0);
    } else if doe < 73_048 {
        assert(d36524 == 1);
    } else if doe < 109_572 {
        assert(d36524 == 2);
    } else if doe < 146_096 {
        assert(d36524 == 3);
    } else {
        assert(doe == 146_096 && yoe == 399 && d36524 == 4);
    }
    assert(doe - d1460 + d36524 - d146096 >= yoe * 365);
    assert(doe - d1460 + d36524 - d146096 < (yoe + 1) * 365);
}

proof fn lemma_doy_to_mp(mp: int, day: int)
    requires
        0 <= mp && mp < 12,
        1 <= day && day <= if mp == 11 {
            29int
        } else if mp == 1 || mp == 3 || mp == 6 || mp == 8 {
            30int
        } else {
            31int
        },
    ensures
        ({
            let doy = (153 * mp + 2) / 5 + day - 1;
            0 <= doy && doy <= 365
                && (5 * doy + 2) / 153 == mp
                && doy - (153 * mp + 2) / 5 + 1 == day
        }),
{
}

/// Verified round-trip bijection between `spec_ce_days` and `spec_ce_days_to_ymd`
/// for every valid proleptic Gregorian date `(year, month, day)`.
pub proof fn lemma_ce_days_roundtrip(year: int, month: int, day: int)
    requires
        spec_valid_ymd(year, month, day),
    ensures
        spec_ce_days_to_ymd(spec_ce_days(year, month, day)) == (year, month, day),
{
    lemma_ce_days_decompose(year, month, day);
    let y = year - if month <= 2 { 1int } else { 0int };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let ce = era * 146_097 + doe - 305;
    lemma_doy_to_mp(mp, day);
    lemma_yoe_doe_bounds(yoe, doy);
    assert((ce + 305) / 146_097 == era);
    assert((ce + 305) - era * 146_097 == doe);
}

proof fn lemma_yoe_days_monotone(yoe1: int, doy1: int, yoe2: int, doy2: int)
    requires
        0 <= yoe1 && yoe1 < yoe2 && yoe2 < 400,
        0 <= doy1 && doy1 <= 365,
        0 <= doy2 && doy2 <= 365,
        doy1 == 365 ==> (((yoe1 + 1) % 4 == 0 && (yoe1 + 1) % 100 != 0) || ((yoe1 + 1) % 400 == 0)),
    ensures
        (yoe1 * 365 + yoe1 / 4 - yoe1 / 100 + doy1) < (yoe2 * 365 + yoe2 / 4 - yoe2 / 100 + doy2),
{
    let base1 = yoe1 * 365 + yoe1 / 4 - yoe1 / 100;
    let base2 = yoe2 * 365 + yoe2 / 4 - yoe2 / 100;
    let next1 = (yoe1 + 1) * 365 + (yoe1 + 1) / 4 - (yoe1 + 1) / 100;
    assert(next1 <= base2);
    if doy1 == 365 {
        assert(next1 - base1 == 366);
    } else {
        assert(next1 - base1 >= 365);
    }
}

proof fn lemma_mp_doy_monotone(mp1: int, d1: int, mp2: int, d2: int)
    requires
        0 <= mp1 && mp1 < mp2 && mp2 < 12,
        1 <= d1 && d1 <= if mp1 == 1 || mp1 == 3 || mp1 == 6 || mp1 == 8 { 30int } else { 31int },
        1 <= d2,
    ensures
        ((153 * mp1 + 2) / 5 + d1 - 1) < ((153 * mp2 + 2) / 5 + d2 - 1),
{
    assert((153 * (mp1 + 1) + 2) / 5 - (153 * mp1 + 2) / 5
        == if mp1 == 1 || mp1 == 3 || mp1 == 6 || mp1 == 8 { 30int } else { 31int });
    assert((153 * (mp1 + 1) + 2) / 5 <= (153 * mp2 + 2) / 5);
}

proof fn lemma_ce_days_decompose(y: int, m: int, d: int)
    requires
        spec_valid_ymd(y, m, d),
    ensures
        ({
            let yy = y - if m <= 2 { 1int } else { 0int };
            let era = yy / 400;
            let yoe = yy - era * 400;
            let mp = if m > 2 { m - 3 } else { m + 9 };
            let doy = (153 * mp + 2) / 5 + d - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            0 <= yoe && yoe < 400
                && 0 <= mp && mp < 12
                && 0 <= doy && doy <= 365
                && (doy == 365 ==> (((yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0) || ((yoe + 1) % 400 == 0)))
                && 0 <= doe && doe < 146_097
                && (1 <= d && d <= if mp == 1 || mp == 3 || mp == 6 || mp == 8 { 30int } else { 31int })
                && spec_ce_days(y, m, d) == era * 146_097 + doe - 305
        }),
{
    let yy = y - if m <= 2 { 1int } else { 0int };
    let era = yy / 400;
    let yoe = yy - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    lemma_doy_to_mp(mp, d);
    if m == 2 && d == 29 {
        assert(y == era * 400 + (yoe + 1));
        assert(y % 4 == (yoe + 1) % 4);
        assert(y % 100 == (yoe + 1) % 100);
        assert(y % 400 == (yoe + 1) % 400);
        assert(((yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0) || ((yoe + 1) % 400 == 0));
    } else {
        assert(doy < 365);
    }
    lemma_yoe_doe_bounds(yoe, doy);
}

/// Verified strict monotonicity of `spec_ce_days`: lexicographically earlier valid
/// Gregorian dates map to strictly smaller CE day numbers.
pub proof fn lemma_ce_days_monotone(y1: int, m1: int, d1: int, y2: int, m2: int, d2: int)
    requires
        spec_valid_ymd(y1, m1, d1),
        spec_valid_ymd(y2, m2, d2),
        (y1 < y2) || (y1 == y2 && m1 < m2) || (y1 == y2 && m1 == m2 && d1 < d2),
    ensures
        spec_ce_days(y1, m1, d1) < spec_ce_days(y2, m2, d2),
{
    lemma_ce_days_decompose(y1, m1, d1);
    lemma_ce_days_decompose(y2, m2, d2);
    let yy1 = y1 - if m1 <= 2 { 1int } else { 0int };
    let era1 = yy1 / 400;
    let yoe1 = yy1 - era1 * 400;
    let mp1 = if m1 > 2 { m1 - 3 } else { m1 + 9 };
    let doy1 = (153 * mp1 + 2) / 5 + d1 - 1;

    let yy2 = y2 - if m2 <= 2 { 1int } else { 0int };
    let era2 = yy2 / 400;
    let yoe2 = yy2 - era2 * 400;
    let mp2 = if m2 > 2 { m2 - 3 } else { m2 + 9 };
    let doy2 = (153 * mp2 + 2) / 5 + d2 - 1;

    if yy1 < yy2 {
        if era1 == era2 {
            assert(yoe1 < yoe2);
            lemma_yoe_days_monotone(yoe1, doy1, yoe2, doy2);
        } else {
            assert(era1 < era2);
        }
    } else {
        assert(yy1 == yy2 && era1 == era2 && yoe1 == yoe2);
        if mp1 < mp2 {
            lemma_mp_doy_monotone(mp1, d1, mp2, d2);
        } else {
            assert(mp1 == mp2 && d1 < d2);
        }
    }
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
