//! Internal Verus formal proofs for `verin-core` Layers 0–2.
//!
//! Compiled and checked strictly when `cfg(all(feature = "verus", verus_keep_ghost))`
//! is active (`cargo verus verify -p verin-core --no-default-features --features verus`).
//! Zero runtime cost and zero `vstd` dependency under plain `cargo`.

use alloc::vec::Vec;
use vstd::prelude::*;
use vstd::string::{StrSliceExecFns, StringSliceAdditionalSpecFns};
use vstd::utf8::encode_utf8;

use crate::boundary::date::{spec_ce_days, spec_ce_days_to_ymd, spec_valid_ymd};
use crate::composition::{And, Either};
use crate::kernel::sealed::{Sealed, SealedImplies};
use crate::kernel::{Gate, Implies, Refined, Value, ValueSeal, force_gate};
use crate::primitive::normalize::spec_is_ascii_ws_char;
use crate::primitive::path::{
    check_normal_relative_path_bytes, spec_normal_relative_path, spec_path_err,
};
use crate::primitive::{
    AboveMax, AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiByteGate, AsciiDigit,
    AsciiHexDigit, AsciiHexLower, AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast,
    AtLeastGate, AtMost, AtMostGate, BelowMin, ByteLenError, CharLenError, CharOr, Distinct,
    DuplicateError, EachChar, EmptyError, IndexBelow, IndexGate, IndexOutOfRange, InvalidCharError,
    IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, LenBytes, LenBytesEither, LenChars,
    LenEitherGate, LenEntries, LenError, LenGate, LenItems, NonEmpty, NonEmptyGate,
    NormalRelativePath, NotNormalizedError, Numeric, PathError, PrintableLineChar, RangeError,
    StrImpliesHere, StrImpliesLeft, StrImpliesPair, StrImpliesRight, StrRule, TotalMapError,
    Within, WithinGate,
};

verus! {

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExSealed {
    type ExternalTraitSpecificationFor: Sealed;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExSealedImplies<T: Value, W> {
    type ExternalTraitSpecificationFor: SealedImplies<T, W>;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExValue: ValueSeal {
    type ExternalTraitSpecificationFor: Value;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExGate: Sealed {
    type ExternalTraitSpecificationFor: Gate;
}

#[verifier::external_trait_specification]
#[allow(missing_docs)]
pub trait ExImplies<T: Value, W>: SealedImplies<T, W> {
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
pub struct ExLenChars<const MIN: usize, const MAX: usize>(LenChars<MIN, MAX>);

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
pub struct ExAsciiByte<const B: u8>(AsciiByte<B>);

#[verifier::external_type_specification]
#[allow(missing_docs)]
pub struct ExAsciiByteGate<const B: u8>(AsciiByteGate<B>);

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
pub struct ExCharLenError(CharLenError);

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
pub struct ExLenEntries<const MIN: usize, const MAX: usize>(LenEntries<MIN, MAX>);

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

/// Verified sealed ASCII byte-level character predicate for Verus string domains.
pub trait VerusAsciiCharPred: Sealed {
    /// Mathematical byte-level admissibility predicate.
    spec fn spec_byte_ok(b: u8) -> bool;

    /// Verified executable check agreeing with [`Self::spec_byte_ok`] and
    /// certifying ASCII-only (`b < 128`) admission.
    fn verus_check_byte(b: u8) -> (ok: bool)
        ensures
            ok == Self::spec_byte_ok(b),
            ok ==> b < 128;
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

impl<const B: u8> VerusAsciiCharPred for AsciiByte<B> {
    open spec fn spec_byte_ok(b: u8) -> bool {
        B < 128 && b == B
    }

    fn verus_check_byte(b: u8) -> (ok: bool) {
        force_gate::<AsciiByteGate<B>>();
        B < 128 && b == B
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

/// Verified sealed string predicate enabling zero-TCB `#[verin::domain]`
/// `String` and borrowed `&str` invariants under Verus (both UTF-8 byte-level
/// and Unicode scalar-level constraints).
pub trait VerusStrPred: Sealed {
    /// Structured error returned on rejection.
    type VerusErr;

    /// Mathematical specification over Unicode scalar values `chars: Seq<char>`
    /// (byte-level predicates evaluate `encode_utf8(chars)`).
    spec fn spec_str_holds(chars: Seq<char>) -> bool;

    /// Mathematical characterization of the exact rejected error payload for `chars`.
    spec fn spec_str_err(chars: Seq<char>, err: Self::VerusErr) -> bool;

    /// Verified executable string validator agreeing with [`Self::spec_str_holds`]
    /// and [`Self::spec_str_err`].
    fn verus_check_str(s: &str) -> (out: Result<(), Self::VerusErr>)
        ensures
            out.is_ok() <==> Self::spec_str_holds(s@),
            out matches Err(err) ==> Self::spec_str_err(s@, err);
}

impl VerusStrPred for NonEmpty {
    type VerusErr = EmptyError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        encode_utf8(chars).len() > 0
    }

    open spec fn spec_str_err(chars: Seq<char>, _err: EmptyError) -> bool {
        encode_utf8(chars).len() == 0
    }

    fn verus_check_str(s: &str) -> (out: Result<(), EmptyError>) {
        if s.as_bytes().len() == 0 {
            Err(EmptyError)
        } else {
            Ok(())
        }
    }
}

impl<const MIN: usize, const MAX: usize> VerusStrPred for LenBytes<MIN, MAX> {
    type VerusErr = ByteLenError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        let bytes = encode_utf8(chars);
        (MIN as int) <= bytes.len() && bytes.len() <= (MAX as int)
    }

    open spec fn spec_str_err(chars: Seq<char>, err: ByteLenError) -> bool {
        (err.actual as int) == encode_utf8(chars).len()
    }

    fn verus_check_str(s: &str) -> (out: Result<(), ByteLenError>) {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = s.as_bytes().len();
        if actual < MIN || actual > MAX {
            Err(ByteLenError { actual })
        } else {
            Ok(())
        }
    }
}

impl<const A: usize, const B: usize> VerusStrPred for LenBytesEither<A, B> {
    type VerusErr = ByteLenError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        let bytes = encode_utf8(chars);
        bytes.len() == (A as int) || bytes.len() == (B as int)
    }

    open spec fn spec_str_err(chars: Seq<char>, err: ByteLenError) -> bool {
        (err.actual as int) == encode_utf8(chars).len()
    }

    fn verus_check_str(s: &str) -> (out: Result<(), ByteLenError>) {
        force_gate::<LenEitherGate<A, B>>();
        let actual = s.as_bytes().len();
        if actual == A || actual == B {
            Ok(())
        } else {
            Err(ByteLenError { actual })
        }
    }
}

impl<const MIN: usize, const MAX: usize> VerusStrPred for LenChars<MIN, MAX> {
    type VerusErr = CharLenError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        (MIN as int) <= chars.len() && chars.len() <= (MAX as int)
    }

    open spec fn spec_str_err(chars: Seq<char>, err: CharLenError) -> bool {
        (err.actual as int) == chars.len()
    }

    fn verus_check_str(s: &str) -> (out: Result<(), CharLenError>) {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = s.unicode_len();
        if actual < MIN || actual > MAX {
            Err(CharLenError { actual })
        } else {
            Ok(())
        }
    }
}

impl VerusStrPred for NormalRelativePath {
    type VerusErr = PathError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        spec_normal_relative_path(encode_utf8(chars))
    }

    open spec fn spec_str_err(chars: Seq<char>, err: PathError) -> bool {
        spec_path_err(encode_utf8(chars), err)
    }

    fn verus_check_str(s: &str) -> (out: Result<(), PathError>) {
        check_normal_relative_path_bytes(s.as_bytes())
    }
}

proof fn lemma_encode_utf8_ascii_prefix(chars: Seq<char>, i: int)
    requires
        0 <= i && i < encode_utf8(chars).len(),
        forall|j: int| 0 <= j && j < i ==> (#[trigger] encode_utf8(chars)[j]) < 128u8,
    ensures
        i < chars.len(),
        encode_utf8(chars)[i] < 128u8 ==> (chars[i] as u32) == (encode_utf8(chars)[i] as u32),
    decreases i,
{
    assert(chars.len() > 0);
    let head = vstd::utf8::encode_scalar(chars[0] as u32);
    assert(encode_utf8(chars) == head + encode_utf8(chars.drop_first()));
    let sc: u32 = chars[0] as u32;
    if i == 0 {
        if encode_utf8(chars)[0] < 128u8 {
            assert(head[0] == encode_utf8(chars)[0]);
            assert((0xC0u8 | ((sc >> 6u32) & 0x1Fu32) as u8) >= 128u8) by (bit_vector);
            assert((0xE0u8 | ((sc >> 12u32) & 0x0Fu32) as u8) >= 128u8) by (bit_vector);
            assert((0xF0u8 | ((sc >> 18u32) & 0x07u32) as u8) >= 128u8) by (bit_vector);
            assert(sc < 0x80u32);
            assert(sc < 0x80u32 ==> ((sc & 0x7Fu32) as u8) as u32 == sc) by (bit_vector);
            assert(head[0] == (sc & 0x7Fu32) as u8);
            assert((chars[0] as u32) == (encode_utf8(chars)[0] as u32));
        }
    } else {
        assert(encode_utf8(chars)[0] < 128u8);
        assert(head[0] == encode_utf8(chars)[0]);
        assert((0xC0u8 | ((sc >> 6u32) & 0x1Fu32) as u8) >= 128u8) by (bit_vector);
        assert((0xE0u8 | ((sc >> 12u32) & 0x0Fu32) as u8) >= 128u8) by (bit_vector);
        assert((0xF0u8 | ((sc >> 18u32) & 0x07u32) as u8) >= 128u8) by (bit_vector);
        assert(head.len() == 1);
        let tail = chars.drop_first();
        assert forall|j: int| 0 <= j && j < i - 1 implies (#[trigger] encode_utf8(tail)[j]) < 128u8 by {
            assert(encode_utf8(tail)[j] == encode_utf8(chars)[j + 1]);
        };
        assert(encode_utf8(tail)[i - 1] == encode_utf8(chars)[i]);
        lemma_encode_utf8_ascii_prefix(tail, i - 1);
        assert(tail[i - 1] == chars[i]);
    }
}

impl<C: VerusAsciiCharPred> VerusStrPred for EachChar<C> {
    type VerusErr = InvalidCharError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        let bytes = encode_utf8(chars);
        forall|i: int| 0 <= i && i < bytes.len() ==> C::spec_byte_ok(#[trigger] bytes[i])
    }

    open spec fn spec_str_err(chars: Seq<char>, err: InvalidCharError) -> bool {
        let bytes = encode_utf8(chars);
        0 <= (err.byte_offset as int)
            && (err.byte_offset as int) < bytes.len()
            && (err.byte_offset as int) < chars.len()
            && err.ch == chars[err.byte_offset as int]
            && !C::spec_byte_ok(bytes[err.byte_offset as int])
            && (forall|j: int| 0 <= j && j < (err.byte_offset as int)
                ==> C::spec_byte_ok(#[trigger] bytes[j]))
    }

    fn verus_check_str(s: &str) -> (out: Result<(), InvalidCharError>) {
        let bytes = s.as_bytes();
        let len = bytes.len();
        let mut i: usize = 0;
        while i < len
            invariant
                0 <= i <= len,
                len == bytes@.len(),
                bytes@ == encode_utf8(s@),
                forall|j: int| 0 <= j && j < i ==> C::spec_byte_ok(#[trigger] bytes@[j]),
                forall|j: int| 0 <= j && j < i ==> (#[trigger] bytes@[j]) < 128u8,
            decreases len - i,
        {
            let b = bytes[i];
            if !C::verus_check_byte(b) {
                proof {
                    assert(!C::spec_byte_ok(bytes@[i as int]));
                    lemma_encode_utf8_ascii_prefix(s@, i as int);
                }
                let ch = if b < 128 { b as char } else { s.get_char(i) };
                return Err(InvalidCharError { byte_offset: i, ch });
            }
            i += 1;
        }
        Ok(())
    }
}

impl VerusStrPred for IsAsciiTrimmed {
    type VerusErr = NotNormalizedError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        chars.len() == 0
            || (!spec_is_ascii_ws_char(chars[0]) && !spec_is_ascii_ws_char(chars.last()))
    }

    open spec fn spec_str_err(chars: Seq<char>, _err: NotNormalizedError) -> bool {
        !Self::spec_str_holds(chars)
    }

    fn verus_check_str(s: &str) -> (out: Result<(), NotNormalizedError>) {
        let mut it = s.chars();
        let mut first: Option<char> = None;
        let mut last: Option<char> = None;
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= s@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == s@.subrange(idx, s@.len() as int),
                idx == 0 ==> (first.is_none() && last.is_none()),
                idx > 0 ==> (first == Some(s@[0]) && last == Some(s@[idx - 1])),
            ensures
                idx == s@.len(),
            decreases s@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int)[0] == s@[idx]);
                        assert(
                            s@.subrange(idx, s@.len() as int).skip(1)
                                =~= s@.subrange(idx + 1, s@.len() as int)
                        );
                    }
                    if first.is_none() {
                        first = Some(c);
                    }
                    last = Some(c);
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        match (first, last) {
            (Some(f), Some(l)) => {
                let f_ws = f == ' ' || f == '\t' || f == '\n' || f == '\x0C' || f == '\r';
                let l_ws = l == ' ' || l == '\t' || l == '\n' || l == '\x0C' || l == '\r';
                if f_ws || l_ws { Err(NotNormalizedError) } else { Ok(()) }
            }
            _ => Ok(()),
        }
    }
}

impl VerusStrPred for IsAsciiUppercase {
    type VerusErr = NotNormalizedError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        forall|i: int| 0 <= i && i < chars.len() ==> !('a' <= #[trigger] chars[i] && chars[i] <= 'z')
    }

    open spec fn spec_str_err(chars: Seq<char>, _err: NotNormalizedError) -> bool {
        !Self::spec_str_holds(chars)
    }

    fn verus_check_str(s: &str) -> (out: Result<(), NotNormalizedError>) {
        let mut it = s.chars();
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= s@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == s@.subrange(idx, s@.len() as int),
                forall|j: int| 0 <= j && j < idx ==> !('a' <= #[trigger] s@[j] && s@[j] <= 'z'),
            ensures
                idx == s@.len(),
            decreases s@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int)[0] == s@[idx]);
                        assert(
                            s@.subrange(idx, s@.len() as int).skip(1)
                                =~= s@.subrange(idx + 1, s@.len() as int)
                        );
                    }
                    if 'a' <= c && c <= 'z' {
                        return Err(NotNormalizedError);
                    }
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        Ok(())
    }
}

impl VerusStrPred for IsAsciiLowercase {
    type VerusErr = NotNormalizedError;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        forall|i: int| 0 <= i && i < chars.len() ==> !('A' <= #[trigger] chars[i] && chars[i] <= 'Z')
    }

    open spec fn spec_str_err(chars: Seq<char>, _err: NotNormalizedError) -> bool {
        !Self::spec_str_holds(chars)
    }

    fn verus_check_str(s: &str) -> (out: Result<(), NotNormalizedError>) {
        let mut it = s.chars();
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= s@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == s@.subrange(idx, s@.len() as int),
                forall|j: int| 0 <= j && j < idx ==> !('A' <= #[trigger] s@[j] && s@[j] <= 'Z'),
            ensures
                idx == s@.len(),
            decreases s@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int)[0] == s@[idx]);
                        assert(
                            s@.subrange(idx, s@.len() as int).skip(1)
                                =~= s@.subrange(idx + 1, s@.len() as int)
                        );
                    }
                    if 'A' <= c && c <= 'Z' {
                        return Err(NotNormalizedError);
                    }
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(s@.subrange(idx, s@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        Ok(())
    }
}

impl<A: VerusStrPred, B: VerusStrPred> VerusStrPred for And<A, B> {
    type VerusErr = Either<A::VerusErr, B::VerusErr>;

    open spec fn spec_str_holds(chars: Seq<char>) -> bool {
        A::spec_str_holds(chars) && B::spec_str_holds(chars)
    }

    open spec fn spec_str_err(chars: Seq<char>, err: Either<A::VerusErr, B::VerusErr>) -> bool {
        match err {
            Either::Left(e) => !A::spec_str_holds(chars) && A::spec_str_err(chars, e),
            Either::Right(e) => {
                A::spec_str_holds(chars) && !B::spec_str_holds(chars) && B::spec_str_err(chars, e)
            }
        }
    }

    fn verus_check_str(s: &str) -> (out: Result<(), Either<A::VerusErr, B::VerusErr>>) {
        match A::verus_check_str(s) {
            Ok(()) => {}
            Err(e) => return Err(Either::Left(e)),
        }
        match B::verus_check_str(s) {
            Ok(()) => Ok(()),
            Err(e) => Err(Either::Right(e)),
        }
    }
}

proof fn lemma_ascii_bytes_match_chars(chars: Seq<char>)
    requires
        forall|i: int| 0 <= i && i < encode_utf8(chars).len() ==> (#[trigger] encode_utf8(chars)[i]) < 128u8,
    ensures
        encode_utf8(chars).len() == chars.len(),
        forall|i: int| 0 <= i && i < chars.len() ==> ((#[trigger] chars[i]) as u32) == (encode_utf8(chars)[i] as u32),
    decreases chars.len(),
{
    if chars.len() == 0 {
        assert(encode_utf8(chars) =~= Seq::<u8>::empty());
    } else {
        let head = vstd::utf8::encode_scalar(chars[0] as u32);
        let tail = chars.drop_first();
        assert(encode_utf8(chars) == head + encode_utf8(tail));
        let sc: u32 = chars[0] as u32;
        assert(encode_utf8(chars)[0] < 128u8);
        assert(head[0] == encode_utf8(chars)[0]);
        assert((0xC0u8 | ((sc >> 6u32) & 0x1Fu32) as u8) >= 128u8) by (bit_vector);
        assert((0xE0u8 | ((sc >> 12u32) & 0x0Fu32) as u8) >= 128u8) by (bit_vector);
        assert((0xF0u8 | ((sc >> 18u32) & 0x07u32) as u8) >= 128u8) by (bit_vector);
        assert(sc < 0x80u32);
        assert(sc < 0x80u32 ==> ((sc & 0x7Fu32) as u8) as u32 == sc) by (bit_vector);
        assert(head.len() == 1);
        assert(head[0] == (sc & 0x7Fu32) as u8);
        assert forall|j: int| 0 <= j && j < encode_utf8(tail).len()
            implies (#[trigger] encode_utf8(tail)[j]) < 128u8 by {
            assert(encode_utf8(tail)[j] == encode_utf8(chars)[j + 1]);
        };
        lemma_ascii_bytes_match_chars(tail);
        assert forall|i: int| 0 <= i && i < chars.len()
            implies ((#[trigger] chars[i]) as u32) == (encode_utf8(chars)[i] as u32) by {
            if i == 0 {
                assert((chars[0] as u32) == (encode_utf8(chars)[0] as u32));
            } else {
                assert(chars[i] == tail[i - 1]);
                assert(encode_utf8(chars)[i] == encode_utf8(tail)[i - 1]);
            }
        };
    }
}

/// Marker trait for types whose `Clone` implementation is proved to return an
/// equal value (`vstd::pervasive::obeys_clone_eq::<Self>()`).
///
/// Verified `Clone` on distinct `Vec` domains, bounded `BTreeMap` domains, and
/// models containing bounded `BTreeMap` fields requires this proof for element
/// or key types. Downstream crates can implement it with an empty proof body
/// for their own types when Verus can prove `clone` returns an equal value.
#[diagnostic::on_unimplemented(
    message = "Verus has no proof that cloning `{Self}` returns an equal value",
    note = "a distinct `Vec` or bounded `BTreeMap` with this element or key cannot be cloned under Verus",
    note = "for your own type, implement `verin::verus_spec::VerusCloneEq`"
)]
pub trait VerusCloneEq: Clone {
    /// Proves that cloning any value of `Self` yields an equal value.
    proof fn lemma_clone_eq()
        ensures
            vstd::pervasive::obeys_clone_eq::<Self>(),
    ;
}

macro_rules! impl_verus_clone_eq {
    ($($ty:ty),* $(,)?) => {
        $(
            verus! {
                impl VerusCloneEq for $ty {
                    proof fn lemma_clone_eq() {}
                }
            }
        )*
    };
}

impl_verus_clone_eq!(
    bool,
    char,
    f32,
    f64,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    core::num::NonZeroI8,
    core::num::NonZeroI16,
    core::num::NonZeroI32,
    core::num::NonZeroI64,
    core::num::NonZeroI128,
    core::num::NonZeroIsize,
    core::num::NonZeroU8,
    core::num::NonZeroU16,
    core::num::NonZeroU32,
    core::num::NonZeroU64,
    core::num::NonZeroU128,
    core::num::NonZeroUsize,
    alloc::string::String,
);

impl<T: ?Sized> VerusCloneEq for &T {
    proof fn lemma_clone_eq() {}
}

impl<T: VerusCloneEq> VerusCloneEq for Option<T> {
    proof fn lemma_clone_eq() {
        T::lemma_clone_eq();
    }
}

impl<T: VerusCloneEq, E: VerusCloneEq> VerusCloneEq for Result<T, E> {
    proof fn lemma_clone_eq() {
        T::lemma_clone_eq();
        E::lemma_clone_eq();
    }
}

impl<T: VerusCloneEq> VerusCloneEq for alloc::boxed::Box<T> {
    proof fn lemma_clone_eq() {
        T::lemma_clone_eq();
    }
}

mod distinct_eq_sealed {
    pub trait Sealed {}
}

/// Sealed marker for built-in scalar types whose plain-Rust `Ord` (`BTreeSet`)
/// deduplication agrees identically with Verus structural equality (`==`).
///
/// Bounding `try_new` and `try_push` on `for<'a> T: VerusDistinctEq` rejects
/// shadowed scalar aliases (such as `type u8 = Custom;`) whose `Ord` disagrees
/// with `Eq`, while allowing unaffected declarations and `Clone` checks to
/// verify.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a built-in scalar type whose `Ord` matches Verus `==`",
    note = "distinct `Vec` `try_new` and `try_push` verify only for built-in scalar elements (`bool`, `char`, primitive integers, and `NonZero*`)"
)]
pub trait VerusDistinctEq: distinct_eq_sealed::Sealed {}

macro_rules! impl_verus_distinct_eq {
    ($($ty:ty),* $(,)?) => {
        $(
            verus! {
                impl distinct_eq_sealed::Sealed for $ty {}
                impl VerusDistinctEq for $ty {}
            }
        )*
    };
}

impl_verus_distinct_eq!(
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    core::num::NonZeroI8,
    core::num::NonZeroI16,
    core::num::NonZeroI32,
    core::num::NonZeroI64,
    core::num::NonZeroI128,
    core::num::NonZeroIsize,
    core::num::NonZeroU8,
    core::num::NonZeroU16,
    core::num::NonZeroU32,
    core::num::NonZeroU64,
    core::num::NonZeroU128,
    core::num::NonZeroUsize,
);

/// Verus byte-level postcondition bridge for normalization predicates implied by
/// ASCII `EachChar` predicates (zero TCB).
pub trait VerusBytePost: VerusStrPred {
    spec fn spec_byte_post(b: u8) -> bool;

    proof fn lemma_all_bytes_imply_str(chars: Seq<char>)
        requires
            forall|i: int| 0 <= i && i < encode_utf8(chars).len()
                ==> (#[trigger] encode_utf8(chars)[i]) < 128u8
                    && Self::spec_byte_post(encode_utf8(chars)[i]),
        ensures
            Self::spec_str_holds(chars);
}

impl VerusBytePost for IsAsciiTrimmed {
    open spec fn spec_byte_post(b: u8) -> bool {
        b != 0x20u8 && b != 0x09u8 && b != 0x0Au8 && b != 0x0Cu8 && b != 0x0Du8
    }

    proof fn lemma_all_bytes_imply_str(chars: Seq<char>) {
        lemma_ascii_bytes_match_chars(chars);
        if chars.len() > 0 {
            let b0 = encode_utf8(chars)[0];
            let bl = encode_utf8(chars)[chars.len() - 1];
            assert(Self::spec_byte_post(b0));
            assert(Self::spec_byte_post(bl));
        }
    }
}

impl VerusBytePost for IsAsciiUppercase {
    open spec fn spec_byte_post(b: u8) -> bool {
        !(b'a' <= b && b <= b'z')
    }

    proof fn lemma_all_bytes_imply_str(chars: Seq<char>) {
        lemma_ascii_bytes_match_chars(chars);
        assert forall|i: int| 0 <= i && i < chars.len()
            implies !('a' <= #[trigger] chars[i] && chars[i] <= 'z') by {
            let b = encode_utf8(chars)[i];
            assert(Self::spec_byte_post(b));
        };
    }
}

impl VerusBytePost for IsAsciiLowercase {
    open spec fn spec_byte_post(b: u8) -> bool {
        !(b'A' <= b && b <= b'Z')
    }

    proof fn lemma_all_bytes_imply_str(chars: Seq<char>) {
        lemma_ascii_bytes_match_chars(chars);
        assert forall|i: int| 0 <= i && i < chars.len()
            implies !('A' <= #[trigger] chars[i] && chars[i] <= 'Z') by {
            let b = encode_utf8(chars)[i];
            assert(Self::spec_byte_post(b));
        };
    }
}

/// Verus proof trait witnessing that every byte accepted by `Self` satisfies
/// normalization postcondition `Post` (zero TCB).
pub trait VerusCharImplies<Post: VerusBytePost>: VerusAsciiCharPred {
    open spec fn spec_gate() -> bool {
        true
    }

    proof fn lemma_byte_implies(b: u8)
        requires
            Self::spec_gate(),
            Self::spec_byte_ok(b),
        ensures
            b < 128u8 && Post::spec_byte_post(b);
}

impl VerusCharImplies<IsAsciiTrimmed> for AsciiUppercase {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiLowercase {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiDigit {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiAlphabetic {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiAlphanumeric {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiHexDigit {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiHexLower {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiTrimmed> for AsciiHexUpper {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiUppercase> for AsciiUppercase {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiUppercase> for AsciiDigit {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiUppercase> for AsciiHexUpper {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiLowercase> for AsciiLowercase {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiLowercase> for AsciiDigit {
    proof fn lemma_byte_implies(b: u8) {}
}
impl VerusCharImplies<IsAsciiLowercase> for AsciiHexLower {
    proof fn lemma_byte_implies(b: u8) {}
}

impl<const B: u8, Post: VerusBytePost> VerusCharImplies<Post> for AsciiByte<B> {
    open spec fn spec_gate() -> bool {
        B < 128u8 && Post::spec_byte_post(B)
    }

    proof fn lemma_byte_implies(b: u8) {}
}

impl<A: VerusCharImplies<Post>, B: VerusCharImplies<Post>, Post: VerusBytePost>
    VerusCharImplies<Post> for CharOr<A, B>
{
    open spec fn spec_gate() -> bool {
        A::spec_gate() && B::spec_gate()
    }

    proof fn lemma_byte_implies(b: u8) {
        if A::spec_byte_ok(b) {
            A::lemma_byte_implies(b);
        } else {
            B::lemma_byte_implies(b);
        }
    }
}

/// Verus proof trait witnessing that string predicate `Self` implies
/// normalization postcondition `Post` along witness path `W` (zero TCB).
pub trait VerusStrImpliesPost<Post: VerusStrPred, W>: VerusStrPred {
    spec fn spec_gate() -> bool;

    proof fn lemma_implies(chars: Seq<char>)
        requires
            Self::spec_gate(),
            Self::spec_str_holds(chars),
        ensures
            Post::spec_str_holds(chars);
}

impl<const MIN: usize, Post: VerusBytePost>
    VerusStrImpliesPost<Post, StrImpliesHere> for LenChars<MIN, 0>
{
    open spec fn spec_gate() -> bool { true }

    proof fn lemma_implies(chars: Seq<char>) {
        assert(encode_utf8(chars) =~= Seq::<u8>::empty());
        Post::lemma_all_bytes_imply_str(chars);
    }
}

impl<const MIN: usize, Post: VerusBytePost>
    VerusStrImpliesPost<Post, StrImpliesHere> for LenBytes<MIN, 0>
{
    open spec fn spec_gate() -> bool { true }

    proof fn lemma_implies(chars: Seq<char>) {
        Post::lemma_all_bytes_imply_str(chars);
    }
}

impl<C: VerusCharImplies<Post>, Post: VerusBytePost>
    VerusStrImpliesPost<Post, StrImpliesHere> for EachChar<C>
{
    open spec fn spec_gate() -> bool {
        C::spec_gate()
    }

    proof fn lemma_implies(chars: Seq<char>) {
        let bytes = encode_utf8(chars);
        assert forall|i: int| 0 <= i && i < bytes.len()
            implies (#[trigger] bytes[i]) < 128u8 && Post::spec_byte_post(bytes[i]) by {
            assert(C::spec_byte_ok(bytes[i]));
            C::lemma_byte_implies(bytes[i]);
        };
        Post::lemma_all_bytes_imply_str(chars);
    }
}

impl<L: VerusStrImpliesPost<Post, W>, R: VerusStrPred, Post: VerusStrPred, W>
    VerusStrImpliesPost<Post, StrImpliesLeft<W>> for And<L, R>
{
    open spec fn spec_gate() -> bool {
        L::spec_gate()
    }

    proof fn lemma_implies(chars: Seq<char>) {
        L::lemma_implies(chars);
    }
}

impl<L: VerusStrPred, R: VerusStrImpliesPost<Post, W>, Post: VerusStrPred, W>
    VerusStrImpliesPost<Post, StrImpliesRight<W>> for And<L, R>
{
    open spec fn spec_gate() -> bool {
        R::spec_gate()
    }

    proof fn lemma_implies(chars: Seq<char>) {
        R::lemma_implies(chars);
    }
}

impl<
    U: VerusStrImpliesPost<PL, WL> + VerusStrImpliesPost<PR, WR>,
    PL: VerusStrPred,
    PR: VerusStrPred,
    WL,
    WR,
> VerusStrImpliesPost<And<PL, PR>, StrImpliesPair<WL, WR>> for U
{
    open spec fn spec_gate() -> bool {
        <U as VerusStrImpliesPost<PL, WL>>::spec_gate()
            && <U as VerusStrImpliesPost<PR, WR>>::spec_gate()
    }

    proof fn lemma_implies(chars: Seq<char>) {
        <U as VerusStrImpliesPost<PL, WL>>::lemma_implies(chars);
        <U as VerusStrImpliesPost<PR, WR>>::lemma_implies(chars);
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

/// Soundness of `IndexBelow<N> => AtLeast<MIN>` widening edge (`MIN <= 0`).
pub proof fn lemma_implies_index_at_least(n: int, min: int, x: int)
    requires
        min <= 0,
        spec_index_below(n, x),
    ensures
        spec_at_least(min, x),
{
}

/// Soundness of `IndexBelow<N> => Within<MIN, MAX>` widening edge (`MIN <= 0`, `N - 1 <= MAX`).
pub proof fn lemma_implies_index_within(n: int, min: int, max: int, x: int)
    requires
        min <= 0,
        n - 1 <= max,
        spec_index_below(n, x),
    ensures
        spec_within(min, max, x),
{
}

/// Soundness of `Within<A, B> => IndexBelow<M>` widening edge on `usize` (`0 <= A`, `B < M`).
pub proof fn lemma_implies_within_index(a: int, b: int, m: int, x: int)
    requires
        0 <= a,
        b < m,
        spec_within(a, b, x),
    ensures
        0 < m,
        spec_index_below(m, x),
{
}

/// Soundness of `AtMost<B> => AtLeast<C>` widening edge (`C <= T::MIN <= x`).
pub proof fn lemma_implies_at_most_at_least(t_min: int, b: int, c: int, x: int)
    requires
        t_min <= x,
        c <= t_min,
        spec_at_most(b, x),
    ensures
        spec_at_least(c, x),
{
}

/// Soundness of `AtMost<B> => Within<C, D>` widening edge (`C <= T::MIN <= x`, `B <= D`).
pub proof fn lemma_implies_at_most_within(t_min: int, b: int, c: int, d: int, x: int)
    requires
        t_min <= x,
        c <= t_min,
        b <= d,
        spec_at_most(b, x),
    ensures
        spec_within(c, d, x),
{
}

/// Soundness of `AtMost<B> => IndexBelow<M>` widening edge on `usize` (`0 <= x`, `B < M`).
pub proof fn lemma_implies_at_most_index(b: int, m: int, x: int)
    requires
        0 <= x,
        b < m,
        spec_at_most(b, x),
    ensures
        0 < m,
        spec_index_below(m, x),
{
}

/// Soundness of `AtLeast<A> => Within<C, D>` widening edge (`x <= T::MAX <= D`, `C <= A`).
pub proof fn lemma_implies_at_least_within(t_max: int, a: int, c: int, d: int, x: int)
    requires
        x <= t_max,
        c <= a,
        t_max <= d,
        spec_at_least(a, x),
    ensures
        spec_within(c, d, x),
{
}

/// Soundness of `AtLeast<A> => AtMost<D>` widening edge (`x <= T::MAX <= D`).
pub proof fn lemma_implies_at_least_at_most(t_max: int, a: int, d: int, x: int)
    requires
        x <= t_max,
        t_max <= d,
        spec_at_least(a, x),
    ensures
        spec_at_most(d, x),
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

/// Bitvector soundness of the real [`crate::CharSet`] `union` and `intersect` ops.
pub fn proof_charset_ops_sound(a: crate::CharSet, b: crate::CharSet, ch: char) -> (out: (bool, bool))
    ensures
        out.0 <==> (crate::algebra::schema::spec_charset_contains(a, ch)
            || crate::algebra::schema::spec_charset_contains(b, ch)),
        out.1 <==> (crate::algebra::schema::spec_charset_contains(a, ch)
            && crate::algebra::schema::spec_charset_contains(b, ch)),
{
    let u = a.union(b);
    let i = a.intersect(b);
    (u.contains(ch), i.contains(ch))
}

/// Real [`crate::ValidationCollector`] + [`crate::ValidationReport`] end-to-end
/// verification: clamping `0` to `1`, capping at `limit`, setting `truncated`,
/// and proving the emitted `ValidationReport` is non-empty.
pub fn proof_validation_collector_real(limit: usize, e1: u8, e2: u8) -> (out: crate::ValidationReport<u8>)
    ensures
        out@.len() >= 1,
        out@.len() <= if limit >= 1 { limit as int } else { 1int },
        limit <= 1 ==> (out@.len() == 1 && out.spec_is_truncated() && out@[0] == e1),
        limit >= 2 ==> (out@.len() == 2 && !out.spec_is_truncated() && out@[0] == e1 && out@[1] == e2),
{
    let mut c = crate::ValidationCollector::<u8>::with_limit(limit);
    c.push(e1);
    c.push(e2);
    match c.into_report() {
        Some(rep) => rep,
        None => {
            proof {
                assert(false);
            }
            vstd::pervasive::unreached()
        }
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
    assert(spec_ce_days(1, 1, 1) == 1) by (compute_only);
    assert(spec_ce_days(1970, 1, 1) == 719_163) by (compute_only);
    assert(spec_ce_days(2000, 2, 29) == 730_179) by (compute_only);
    assert(spec_ce_days_to_ymd(1) == (1int, 1int, 1int)) by (compute_only);
    assert(spec_ce_days_to_ymd(719_163) == (1970int, 1int, 1int)) by (compute_only);
    assert(spec_ce_days_to_ymd(730_179) == (2000int, 2int, 29int)) by (compute_only);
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

proof fn lemma_doe_to_yoe_doy(doe: int)
    requires
        0 <= doe && doe < 146_097,
    ensures
        ({
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            0 <= yoe && yoe < 400
                && 0 <= doy && doy <= 365
                && (doy == 365 ==> (((yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0) || ((yoe + 1) % 400 == 0)))
        }),
{
    let d1460 = doe / 1460;
    let d36524 = doe / 36_524;
    let d146096 = doe / 146_096;
    assert(d146096 == if doe == 146_096 { 1int } else { 0int });
    if doe < 36_524 {
        assert(d36524 == 0);
    } else if doe < 73_048 {
        assert(d36524 == 1);
    } else if doe < 109_572 {
        assert(d36524 == 2);
    } else if doe < 146_096 {
        assert(d36524 == 3);
    } else {
        assert(doe == 146_096 && d36524 == 4);
    }
    let yoe = (doe - d1460 + d36524 - d146096) / 365;
    assert(0 <= yoe && yoe < 400);
    let base = 365 * yoe + yoe / 4 - yoe / 100;
    assert(base <= doe);
    let doy = doe - base;
    assert(0 <= doy);
    if yoe == 399 {
        assert(base == 145_731);
        assert(doy <= 365);
        assert((yoe + 1) % 400 == 0);
    } else {
        let next_base = 365 * (yoe + 1) + (yoe + 1) / 4 - (yoe + 1) / 100;
        assert(doe < next_base);
        assert(next_base - base == if (yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0 {
            366int
        } else {
            365int
        });
    }
}

proof fn lemma_doy_to_mp_day(doy: int, is_leap_next: bool)
    requires
        0 <= doy && doy <= 365,
        doy == 365 ==> is_leap_next,
    ensures
        ({
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            0 <= mp && mp < 12
                && (153 * mp + 2) / 5 + d - 1 == doy
                && 1 <= d
                && d <= if mp == 11 {
                    if is_leap_next { 29int } else { 28int }
                } else if mp == 1 || mp == 3 || mp == 6 || mp == 8 {
                    30int
                } else {
                    31int
                }
        }),
{
}

/// Verified reverse round-trip bijection: every mathematical CE day maps via
/// `spec_ce_days_to_ymd` to a valid proleptic Gregorian date whose
/// `spec_ce_days` equals the original day.
pub proof fn lemma_ce_days_to_ymd_roundtrip(ce: int)
    ensures
        ({
            let (y, m, d) = spec_ce_days_to_ymd(ce);
            spec_valid_ymd(y, m, d) && spec_ce_days(y, m, d) == ce
        }),
{
    let z = ce + 305;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    assert(0 <= doe && doe < 146_097) by (nonlinear_arith)
        requires
            era == z / 146_097,
            doe == z - era * 146_097,
    ;
    lemma_doe_to_yoe_doy(doe);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let is_leap_next = ((yoe + 1) % 4 == 0 && (yoe + 1) % 100 != 0) || ((yoe + 1) % 400 == 0);
    lemma_doy_to_mp_day(doy, is_leap_next);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1int } else { 0int };
    if mp == 11 {
        assert(m == 2);
        assert(year == era * 400 + (yoe + 1));
        assert(
            year % 4 == (yoe + 1) % 4
                && year % 100 == (yoe + 1) % 100
                && year % 400 == (yoe + 1) % 400
        ) by (nonlinear_arith)
            requires
                year == era * 400 + (yoe + 1),
        ;
        assert(crate::boundary::date::spec_is_leap(year) == is_leap_next);
    }
    assert(crate::boundary::date::spec_valid_ymd(year, m, d));
    assert(y / 400 == era && y - era * 400 == yoe) by (nonlinear_arith)
        requires
            0 <= yoe && yoe < 400,
            y == yoe + era * 400,
    ;
    assert(crate::boundary::date::spec_ce_days(year, m, d) == ce);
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
        assert(
            y == era * 400 + (yoe + 1)
                && y % 4 == (yoe + 1) % 4
                && y % 100 == (yoe + 1) % 100
                && y % 400 == (yoe + 1) % 400
        ) by (nonlinear_arith)
            requires
                yy == y - 1,
                era == yy / 400,
                yoe == yy - era * 400,
        ;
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
            && 1024 <= (raw as int)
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

/// Proves that [`proof_kernel_within_weaken`] accepts `raw` iff `raw >= 1024`.
pub fn proof_kernel_within_weaken_is_exact(raw: u16) -> (out: bool)
    ensures
        out == (raw >= 1024),
{
    proof_kernel_within_weaken(raw).is_some()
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
        out matches None ==> ((a as int) > 100 || (b as int) < 1),
{
    let r1 = Refined::<u8, AtMost<100>>::const_try_new(a);
    let r2 = Refined::<i32, AtLeast<1>>::const_try_new(b);
    match (r1, r2) {
        (Ok(x), Ok(y)) => Some((x.into_inner(), y.into_inner())),
        _ => None,
    }
}

// ─── Real Normalizer & Path Safety Proofs ───────────────────────────────────

/// Executable idempotence proof on the real [`crate::primitive::normalize::verus_ascii_uppercase_bytes`]
/// and [`crate::primitive::normalize::verus_ascii_lowercase_bytes`] implementations.
pub fn proof_real_normalizers_idempotent(bytes: &[u8])
    ensures
        crate::primitive::normalize::spec_ascii_upper_seq(
            crate::primitive::normalize::spec_ascii_upper_seq(bytes@),
        ) =~= crate::primitive::normalize::spec_ascii_upper_seq(bytes@),
        crate::primitive::normalize::spec_ascii_lower_seq(
            crate::primitive::normalize::spec_ascii_lower_seq(bytes@),
        ) =~= crate::primitive::normalize::spec_ascii_lower_seq(bytes@),
{
    let u1 = crate::primitive::normalize::verus_ascii_uppercase_bytes(bytes);
    let u2 = crate::primitive::normalize::verus_ascii_uppercase_bytes(u1.as_slice());
    let l1 = crate::primitive::normalize::verus_ascii_lowercase_bytes(bytes);
    let l2 = crate::primitive::normalize::verus_ascii_lowercase_bytes(l1.as_slice());
    proof {
        crate::primitive::normalize::lemma_ascii_upper_idempotent(bytes@);
        crate::primitive::normalize::lemma_ascii_lower_idempotent(bytes@);
        assert(u2@ =~= u1@);
        assert(l2@ =~= l1@);
    }
}

/// Proves that [`crate::primitive::normalize::verus_trim_ascii_bounds`] returns
/// `(bytes.len(), bytes.len())` when every byte is ASCII whitespace.
pub fn proof_real_trim_bounds_of_whitespace(bytes: &[u8]) -> (out: (usize, usize))
    requires
        forall|i: int| 0 <= i < bytes@.len() ==>
            crate::primitive::normalize::spec_is_ascii_ws(#[trigger] bytes@[i]),
    ensures
        out.0 == bytes@.len(),
        out.1 == bytes@.len(),
{
    crate::primitive::normalize::verus_trim_ascii_bounds(bytes)
}

/// Proves any path accepted by the real `NormalRelativePath` specification is
/// non-empty, non-rooted, drive-free, and contains no backslash or NUL/control bytes.
pub proof fn lemma_relative_path_forbids_roots_and_controls(bytes: Seq<u8>, idx: int)
    requires
        crate::primitive::path::spec_normal_relative_path(bytes),
        0 <= idx < bytes.len(),
    ensures
        bytes[0] != b'/',
        bytes[idx] != 0u8,
        bytes[idx] != b'\\',
        bytes[idx] != b'\n',
        bytes[idx] != b'\r',
{
    assert(crate::primitive::path::spec_path_byte_ok(bytes[idx]));
}

/// End-to-end proof over the real [`crate::algebra::schema::intersect_int_interval`]
/// function, proving it agrees with `spec_schema_intersect`.
pub fn proof_real_schema_interval_meet(a1: i128, b1: i128, a2: i128, b2: i128) -> (out: Option<(i128, i128)>)
    ensures
        out matches Some((lo, hi)) ==> (
            lo <= hi
            && spec_schema_intersect(
                SpecIntSchema::Interval { min: a1 as int, max: b1 as int },
                SpecIntSchema::Interval { min: a2 as int, max: b2 as int },
            ) == (SpecIntSchema::Interval { min: lo as int, max: hi as int })
        ),
        out.is_none() ==> (
            spec_schema_intersect(
                SpecIntSchema::Interval { min: a1 as int, max: b1 as int },
                SpecIntSchema::Interval { min: a2 as int, max: b2 as int },
            ) == SpecIntSchema::Empty
        ),
{
    let res = crate::algebra::schema::intersect_int_interval(a1, b1, a2, b2);
    proof {
        let s1 = SpecIntSchema::Interval { min: a1 as int, max: b1 as int };
        let s2 = SpecIntSchema::Interval { min: a2 as int, max: b2 as int };
        let lo = if a1 >= a2 { a1 as int } else { a2 as int };
        let hi = if b1 <= b2 { b1 as int } else { b2 as int };
        match res {
            Some((rlo, rhi)) => {
                assert(crate::algebra::schema::spec_in_interval(rlo as int, rlo as int, rhi as int));
                assert(crate::algebra::schema::spec_in_interval(rhi as int, rlo as int, rhi as int));
                assert(rlo as int >= lo && rhi as int <= hi);
                assert(crate::algebra::schema::spec_in_interval(lo, a1 as int, b1 as int));
                assert(crate::algebra::schema::spec_in_interval(lo, a2 as int, b2 as int));
                assert(crate::algebra::schema::spec_in_interval(hi, a1 as int, b1 as int));
                assert(crate::algebra::schema::spec_in_interval(hi, a2 as int, b2 as int));
                assert(crate::algebra::schema::spec_in_interval(lo, rlo as int, rhi as int));
                assert(crate::algebra::schema::spec_in_interval(hi, rlo as int, rhi as int));
                assert(spec_schema_intersect(s1, s2) == SpecIntSchema::Interval { min: rlo as int, max: rhi as int });
            }
            None => {
                if lo <= hi {
                    assert(crate::algebra::schema::spec_in_interval(lo, a1 as int, b1 as int));
                    assert(crate::algebra::schema::spec_in_interval(lo, a2 as int, b2 as int));
                    assert(false);
                }
            }
        }
    }
    res
}

/// Conditional tag-append step used by verified `#[verin::model]` error-tag
/// specifications so `try_new` and `try_new_all_capped` verify linearly in the
/// number of checks.
pub open spec fn spec_push_if(s: Seq<int>, failed: bool, tag: int) -> Seq<int> {
    if failed { s.push(tag) } else { s }
}

/// Linear step properties of [`spec_push_if`] when hidden inside generated
/// model constructors.
pub broadcast proof fn lemma_spec_push_if(s: Seq<int>, failed: bool, tag: int)
    ensures
        #![trigger spec_push_if(s, failed, tag)]
        (spec_push_if(s, failed, tag).len() == 0)
            == (s.len() == 0 && !failed),
        s.len() > 0 ==> (
            spec_push_if(s, failed, tag).len() > 0
                && spec_push_if(s, failed, tag)[0] == s[0]
        ),
        (s.len() == 0 && failed) ==> (
            spec_push_if(s, failed, tag).len() > 0
                && spec_push_if(s, failed, tag)[0] == tag
        ),
{
}

} // verus!

impl<const N: usize> Refined<usize, IndexBelow<N>> {
    /// Panic-free mutable indexing into `[T; N]` (dual-mode parity with plain Rust).
    #[inline]
    #[must_use]
    pub const fn get_mut_from<'a, T>(&self, array: &'a mut [T; N]) -> &'a mut T {
        &mut array[*self.as_inner()]
    }
}

impl<K: crate::VerusClosedSet, V> crate::TotalMap<K, V> {
    /// Construct a total map from an exact set of `(K, V)` pairs.
    ///
    /// # Errors
    ///
    /// Returns [`crate::TotalMapError::DuplicateKey`] or [`crate::TotalMapError::MissingKey`].
    #[inline]
    pub fn try_new<I>(entries: I) -> Result<Self, crate::TotalMapError<K>>
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self::verus_try_from_pairs(entries.into_iter().collect())
    }
}

impl<K: crate::VerusClosedSet, V> core::ops::Index<K> for crate::TotalMap<K, V> {
    type Output = V;

    #[inline]
    fn index(&self, key: K) -> &Self::Output {
        self.get(key)
    }
}

impl<K: crate::VerusClosedSet, V: core::fmt::Debug> core::fmt::Debug for crate::TotalMap<K, V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TotalMap").field("values", &self.values).finish()
    }
}

impl<K: crate::VerusClosedSet, V: PartialEq> PartialEq for crate::TotalMap<K, V> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl<K: crate::VerusClosedSet, V: Eq> Eq for crate::TotalMap<K, V> {}

impl<K: crate::VerusClosedSet, V: core::hash::Hash> core::hash::Hash for crate::TotalMap<K, V> {
    #[inline]
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.values.hash(state);
    }
}

#[cfg(feature = "proptest")]
impl<K, V> proptest::arbitrary::Arbitrary for crate::TotalMap<K, V>
where
    K: crate::VerusClosedSet + crate::ClosedSet + core::fmt::Debug + 'static,
    V: proptest::arbitrary::Arbitrary + core::fmt::Debug + 'static,
{
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy;
        proptest::collection::vec(proptest::arbitrary::any::<V>(), K::COUNT..=K::COUNT)
            .prop_filter_map("admissible total map", |vals| {
                Self::try_new(K::members().iter().copied().zip(vals)).ok()
            })
            .boxed()
    }
}
