//! Built-in ingress string normalizers (`Trim`, `TrimAscii`, `ToAsciiUppercase`,
//! `ToAsciiLowercase`).
//!
//! Normalizers implement [`Normalize`] and intentionally do **not** implement
//! [`crate::Predicate`], keeping ingress canonicalization strictly separated
//! from pure carried invariants.

use alloc::string::String;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use alloc::vec::Vec;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::composition::{And, Chain, IdempotentChain};
use crate::kernel::sealed::SealedNormalizedPostcondition;
use crate::kernel::{Normalize, Predicate};
use crate::primitive::string::{IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed};

/// Strip leading and trailing Unicode whitespace (`str::trim`).
pub struct Trim;

impl Normalize<String> for Trim {
    #[inline]
    fn normalize(raw: String) -> String {
        let trimmed = raw.trim();
        if trimmed.len() == raw.len() { raw } else { String::from(trimmed) }
    }
}

/// Strip leading and trailing ASCII whitespace (`str::trim_ascii`: `' '`,
/// `'\t'`, `'\n'`, `'\x0C'`, `'\r'`).
///
/// Matches the Verus-verified `verus_trim_ascii_string` normalizer
/// byte-for-byte on all UTF-8 inputs (preserving non-ASCII Unicode whitespace
/// such as `\u{00A0}`).
pub struct TrimAscii;

impl Normalize<String> for TrimAscii {
    #[inline]
    fn normalize(raw: String) -> String {
        let trimmed = raw.trim_ascii();
        if trimmed.len() == raw.len() { raw } else { String::from(trimmed) }
    }
}

/// Convert ASCII letters to uppercase (`str::make_ascii_uppercase`).
pub struct ToAsciiUppercase;

impl Normalize<String> for ToAsciiUppercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_uppercase();
        raw
    }
}

/// Convert ASCII letters to lowercase (`str::make_ascii_lowercase`).
pub struct ToAsciiLowercase;

impl Normalize<String> for ToAsciiLowercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_lowercase();
        raw
    }
}

macro_rules! impl_idempotent_string_chains {
    ($($a:ty => [$($b:ty),* $(,)?]),* $(,)?) => {
        $(
            $(
                impl IdempotentChain<String, $b> for $a {}
            )*
        )*
    };
}

// Trimming and ASCII case-folding preserve each other's fixed points on all
// valid UTF-8 strings (ASCII letters are never whitespace, and case-folding
// leaves whitespace scalars untouched).
impl_idempotent_string_chains!(
    Trim => [Trim, TrimAscii, ToAsciiUppercase, ToAsciiLowercase],
    TrimAscii => [Trim, TrimAscii, ToAsciiUppercase, ToAsciiLowercase],
    ToAsciiUppercase => [Trim, TrimAscii, ToAsciiUppercase, ToAsciiLowercase],
    ToAsciiLowercase => [Trim, TrimAscii, ToAsciiUppercase, ToAsciiLowercase],
);

/// Sealed marker certifying that pure string predicate `Self` is guaranteed to
/// hold on the output of ingress normalizer `N`.
///
/// Downstream crates cannot certify foreign normalizers against built-in
/// postconditions:
///
/// ```compile_fail
/// use verin_core::kernel::Normalize;
/// use verin_core::primitive::{IsTrimmed, NormalizedPostcondition};
///
/// struct ForeignAsciiTrim;
/// impl Normalize<String> for ForeignAsciiTrim {
///     fn normalize(raw: String) -> String {
///         raw.trim_ascii().to_owned()
///     }
/// }
///
/// impl NormalizedPostcondition<ForeignAsciiTrim> for IsTrimmed {}
/// ```
pub trait NormalizedPostcondition<N: Normalize<String>>:
    SealedNormalizedPostcondition<N> + Predicate<str>
{
}

impl SealedNormalizedPostcondition<Trim> for IsTrimmed {}
impl NormalizedPostcondition<Trim> for IsTrimmed {}

impl SealedNormalizedPostcondition<TrimAscii> for IsAsciiTrimmed {}
impl NormalizedPostcondition<TrimAscii> for IsAsciiTrimmed {}

impl SealedNormalizedPostcondition<ToAsciiUppercase> for IsAsciiUppercase {}
impl NormalizedPostcondition<ToAsciiUppercase> for IsAsciiUppercase {}

impl SealedNormalizedPostcondition<ToAsciiLowercase> for IsAsciiLowercase {}
impl NormalizedPostcondition<ToAsciiLowercase> for IsAsciiLowercase {}

impl SealedNormalizedPostcondition<Chain<Trim, ToAsciiUppercase>>
    for And<IsTrimmed, IsAsciiUppercase>
{
}
impl NormalizedPostcondition<Chain<Trim, ToAsciiUppercase>> for And<IsTrimmed, IsAsciiUppercase> {}

impl SealedNormalizedPostcondition<Chain<Trim, ToAsciiLowercase>>
    for And<IsTrimmed, IsAsciiLowercase>
{
}
impl NormalizedPostcondition<Chain<Trim, ToAsciiLowercase>> for And<IsTrimmed, IsAsciiLowercase> {}

impl SealedNormalizedPostcondition<Chain<TrimAscii, ToAsciiUppercase>>
    for And<IsAsciiTrimmed, IsAsciiUppercase>
{
}
impl NormalizedPostcondition<Chain<TrimAscii, ToAsciiUppercase>>
    for And<IsAsciiTrimmed, IsAsciiUppercase>
{
}

impl SealedNormalizedPostcondition<Chain<TrimAscii, ToAsciiLowercase>>
    for And<IsAsciiTrimmed, IsAsciiLowercase>
{
}
impl NormalizedPostcondition<Chain<TrimAscii, ToAsciiLowercase>>
    for And<IsAsciiTrimmed, IsAsciiLowercase>
{
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// ASCII uppercase byte mapping matching [`ToAsciiUppercase`].
    pub open spec fn spec_ascii_upper_byte(b: u8) -> u8 {
        if b'a' <= b && b <= b'z' {
            (b - 32) as u8
        } else {
            b
        }
    }

    /// ASCII lowercase byte mapping matching [`ToAsciiLowercase`].
    pub open spec fn spec_ascii_lower_byte(b: u8) -> u8 {
        if b'A' <= b && b <= b'Z' {
            (b + 32) as u8
        } else {
            b
        }
    }

    /// ASCII uppercase char mapping matching [`ToAsciiUppercase`].
    pub open spec fn spec_ascii_upper_char(c: char) -> char {
        if 'a' <= c && c <= 'z' {
            (((c as u32) - 32u32) as u8) as char
        } else {
            c
        }
    }

    /// ASCII lowercase char mapping matching [`ToAsciiLowercase`].
    pub open spec fn spec_ascii_lower_char(c: char) -> char {
        if 'A' <= c && c <= 'Z' {
            (((c as u32) + 32u32) as u8) as char
        } else {
            c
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

    /// Char-wise ASCII uppercase over a `Seq<char>`.
    pub open spec fn spec_ascii_upper_chars(s: Seq<char>) -> Seq<char> {
        Seq::new(s.len(), |i: int| spec_ascii_upper_char(s[i]))
    }

    /// Char-wise ASCII lowercase over a `Seq<char>`.
    pub open spec fn spec_ascii_lower_chars(s: Seq<char>) -> Seq<char> {
        Seq::new(s.len(), |i: int| spec_ascii_lower_char(s[i]))
    }

    /// ASCII whitespace predicate (`' '`, `\t`, `\n`, `\x0C`, `\r`).
    pub open spec fn spec_is_ascii_ws(b: u8) -> bool {
        b == b' ' || b == b'\t' || b == b'\n' || b == 0x0Cu8 || b == b'\r'
    }

    /// ASCII whitespace predicate on Unicode scalar values.
    pub open spec fn spec_is_ascii_ws_char(c: char) -> bool {
        c == ' ' || c == '\t' || c == '\n' || c == '\x0C' || c == '\r'
    }

    /// Drop leading ASCII whitespace characters from `s`.
    pub open spec fn spec_trim_ascii_start_chars(s: Seq<char>) -> Seq<char>
        decreases s.len(),
    {
        if s.len() > 0 && spec_is_ascii_ws_char(s[0]) {
            spec_trim_ascii_start_chars(s.skip(1))
        } else {
            s
        }
    }

    /// Drop trailing ASCII whitespace characters from `s`.
    pub open spec fn spec_trim_ascii_end_chars(s: Seq<char>) -> Seq<char>
        decreases s.len(),
    {
        if s.len() > 0 && spec_is_ascii_ws_char(s.last()) {
            spec_trim_ascii_end_chars(s.drop_last())
        } else {
            s
        }
    }

    /// Deterministic specification of [`verus_trim_ascii_string`] over Unicode scalars.
    pub open spec fn spec_trim_ascii_chars(s: Seq<char>) -> Seq<char> {
        spec_trim_ascii_end_chars(spec_trim_ascii_start_chars(s))
    }

    proof fn lemma_trim_ascii_start_subrange(s: Seq<char>, start: int)
        requires
            0 <= start <= s.len(),
            forall|i: int| 0 <= i && i < start ==> spec_is_ascii_ws_char(#[trigger] s[i]),
            start < s.len() ==> !spec_is_ascii_ws_char(s[start]),
        ensures
            spec_trim_ascii_start_chars(s) =~= s.subrange(start, s.len() as int),
        decreases start,
    {
        if start == 0 {
            assert(s.subrange(0, s.len() as int) =~= s);
        } else {
            assert(spec_is_ascii_ws_char(s[0]));
            let tail = s.skip(1);
            assert forall|i: int| 0 <= i && i < start - 1 implies spec_is_ascii_ws_char(#[trigger] tail[i]) by {
                assert(tail[i] == s[i + 1]);
            };
            if start - 1 < tail.len() {
                assert(tail[start - 1] == s[start]);
            }
            lemma_trim_ascii_start_subrange(tail, start - 1);
            assert(tail.subrange(start - 1, tail.len() as int) =~= s.subrange(start, s.len() as int));
        }
    }

    proof fn lemma_trim_ascii_end_subrange(s: Seq<char>, end: int)
        requires
            0 <= end <= s.len(),
            forall|i: int| end <= i && i < s.len() ==> spec_is_ascii_ws_char(#[trigger] s[i]),
            end > 0 ==> !spec_is_ascii_ws_char(s[end - 1]),
        ensures
            spec_trim_ascii_end_chars(s) =~= s.subrange(0, end),
        decreases s.len() - end,
    {
        if end == s.len() {
            assert(s.subrange(0, s.len() as int) =~= s);
        } else {
            assert(spec_is_ascii_ws_char(s.last()));
            let init = s.drop_last();
            assert forall|i: int| end <= i && i < init.len() implies spec_is_ascii_ws_char(#[trigger] init[i]) by {
                assert(init[i] == s[i]);
            };
            if end > 0 {
                assert(init[end - 1] == s[end - 1]);
            }
            lemma_trim_ascii_end_subrange(init, end);
            assert(init.subrange(0, end) =~= s.subrange(0, end));
        }
    }

    /// Idempotence of [`ToAsciiUppercase`] on byte sequences.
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

    /// Idempotence of [`ToAsciiLowercase`] on byte sequences.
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

    /// Executable verified ASCII uppercase on byte slices.
    pub fn verus_ascii_uppercase_bytes(bytes: &[u8]) -> (out: Vec<u8>)
        ensures
            out@ =~= spec_ascii_upper_seq(bytes@),
            out@.len() == bytes@.len(),
            forall|i: int| 0 <= i && i < bytes@.len() && bytes@[i] >= 0x80u8
                ==> (#[trigger] out@[i]) == bytes@[i],
    {
        let mut out: Vec<u8> = Vec::new();
        let n = bytes.len();
        let mut i: usize = 0;
        while i < n
            invariant
                0 <= i <= n,
                n == bytes@.len(),
                out@.len() == i as int,
                forall|j: int| 0 <= j && j < i ==> (#[trigger] out@[j]) == spec_ascii_upper_byte(bytes@[j]),
            decreases n - i,
        {
            let b = bytes[i];
            let u = if b'a' <= b && b <= b'z' { b - 32 } else { b };
            out.push(u);
            i += 1;
        }
        out
    }

    /// Executable verified ASCII lowercase on byte slices.
    pub fn verus_ascii_lowercase_bytes(bytes: &[u8]) -> (out: Vec<u8>)
        ensures
            out@ =~= spec_ascii_lower_seq(bytes@),
            out@.len() == bytes@.len(),
            forall|i: int| 0 <= i && i < bytes@.len() && bytes@[i] >= 0x80u8
                ==> (#[trigger] out@[i]) == bytes@[i],
    {
        let mut out: Vec<u8> = Vec::new();
        let n = bytes.len();
        let mut i: usize = 0;
        while i < n
            invariant
                0 <= i <= n,
                n == bytes@.len(),
                out@.len() == i as int,
                forall|j: int| 0 <= j && j < i ==> (#[trigger] out@[j]) == spec_ascii_lower_byte(bytes@[j]),
            decreases n - i,
        {
            let b = bytes[i];
            let l = if b'A' <= b && b <= b'Z' { b + 32 } else { b };
            out.push(l);
            i += 1;
        }
        out
    }

    /// Executable verified ASCII uppercase on full UTF-8 `String`s (zero TCB).
    pub fn verus_ascii_uppercase_string(raw: String) -> (out: String)
        ensures
            out@ =~= spec_ascii_upper_chars(raw@),
            out@.len() == raw@.len(),
    {
        let mut out = String::new();
        let mut it = raw.as_str().chars();
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= raw@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == raw@.subrange(idx, raw@.len() as int),
                out@.len() == idx,
                forall|j: int| 0 <= j && j < idx ==> (#[trigger] out@[j]) == spec_ascii_upper_char(raw@[j]),
            ensures
                idx == raw@.len(),
            decreases raw@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int)[0] == raw@[idx]);
                        assert(raw@.subrange(idx, raw@.len() as int).skip(1)
                            =~= raw@.subrange(idx + 1, raw@.len() as int));
                    }
                    let mapped = if 'a' <= c && c <= 'z' {
                        (((c as u32) - 32u32) as u8) as char
                    } else {
                        c
                    };
                    out.push(mapped);
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        out
    }

    /// Executable verified ASCII lowercase on full UTF-8 `String`s (zero TCB).
    pub fn verus_ascii_lowercase_string(raw: String) -> (out: String)
        ensures
            out@ =~= spec_ascii_lower_chars(raw@),
            out@.len() == raw@.len(),
    {
        let mut out = String::new();
        let mut it = raw.as_str().chars();
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= raw@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == raw@.subrange(idx, raw@.len() as int),
                out@.len() == idx,
                forall|j: int| 0 <= j && j < idx ==> (#[trigger] out@[j]) == spec_ascii_lower_char(raw@[j]),
            ensures
                idx == raw@.len(),
            decreases raw@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int)[0] == raw@[idx]);
                        assert(raw@.subrange(idx, raw@.len() as int).skip(1)
                            =~= raw@.subrange(idx + 1, raw@.len() as int));
                    }
                    let mapped = if 'A' <= c && c <= 'Z' {
                        (((c as u32) + 32u32) as u8) as char
                    } else {
                        c
                    };
                    out.push(mapped);
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        out
    }

    /// Executable verified ASCII whitespace trimmer returning `(start, end)` bounds.
    pub fn verus_trim_ascii_bounds(bytes: &[u8]) -> (out: (usize, usize))
        ensures
            out.0 <= out.1 && out.1 <= bytes@.len(),
            forall|i: int| 0 <= i && i < out.0 ==> spec_is_ascii_ws(#[trigger] bytes@[i]),
            forall|i: int| out.1 <= i && i < bytes@.len() ==> spec_is_ascii_ws(#[trigger] bytes@[i]),
            out.0 < bytes@.len() ==> !spec_is_ascii_ws(bytes@[out.0 as int]),
            out.0 < out.1 ==> (
                !spec_is_ascii_ws(bytes@[out.0 as int])
                && !spec_is_ascii_ws(bytes@[out.1 as int - 1])
            ),
    {
        let n = bytes.len();
        let mut start: usize = 0;
        while start < n
            invariant
                0 <= start <= n,
                n == bytes@.len(),
                forall|i: int| 0 <= i && i < start ==> spec_is_ascii_ws(#[trigger] bytes@[i]),
            ensures
                start < n ==> !spec_is_ascii_ws(bytes@[start as int]),
            decreases n - start,
        {
            let b = bytes[start];
            if b == b' ' || b == b'\t' || b == b'\n' || b == 0x0Cu8 || b == b'\r' {
                start += 1;
            } else {
                break;
            }
        }
        let mut end: usize = n;
        while end > start
            invariant
                start <= end <= n,
                n == bytes@.len(),
                forall|i: int| end <= i && i < n ==> spec_is_ascii_ws(#[trigger] bytes@[i]),
            ensures
                end > start ==> !spec_is_ascii_ws(bytes@[end as int - 1]),
            decreases end - start,
        {
            let b = bytes[end - 1];
            if b == b' ' || b == b'\t' || b == b'\n' || b == 0x0Cu8 || b == b'\r' {
                end -= 1;
            } else {
                break;
            }
        }
        (start, end)
    }

    /// Executable verified ASCII whitespace trimmer on `String`s (idempotent, zero TCB).
    pub fn verus_trim_ascii_string(raw: String) -> (out: String)
        ensures
            out@ =~= spec_trim_ascii_chars(raw@),
            out@.len() <= raw@.len(),
            out@.len() > 0 ==> (
                !spec_is_ascii_ws_char(out@[0])
                && !spec_is_ascii_ws_char(out@[out@.len() - 1])
            ),
            exists|start: int, end: int|
                0 <= start <= end <= raw@.len()
                && out@ == #[trigger] raw@.subrange(start, end)
                && (forall|i: int| 0 <= i && i < start ==> spec_is_ascii_ws_char(#[trigger] raw@[i]))
                && (forall|i: int| end <= i && i < raw@.len() ==> spec_is_ascii_ws_char(#[trigger] raw@[i])),
    {
        let mut chars_vec: Vec<char> = Vec::new();
        let mut it = raw.as_str().chars();
        let ghost mut idx: int = 0;
        loop
            invariant
                0 <= idx <= raw@.len(),
                vstd::std_specs::iter::IteratorSpec::remaining(&it) == raw@.subrange(idx, raw@.len() as int),
                chars_vec@.len() == idx,
                forall|j: int| 0 <= j && j < idx ==> (#[trigger] chars_vec@[j]) == raw@[j],
            ensures
                idx == raw@.len(),
            decreases raw@.len() - idx,
        {
            match it.next() {
                Some(c) => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int)[0] == raw@[idx]);
                        assert(raw@.subrange(idx, raw@.len() as int).skip(1)
                            =~= raw@.subrange(idx + 1, raw@.len() as int));
                    }
                    chars_vec.push(c);
                    proof {
                        idx = idx + 1;
                    }
                }
                None => {
                    proof {
                        assert(raw@.subrange(idx, raw@.len() as int).len() == 0);
                    }
                    break;
                }
            }
        }
        proof {
            assert(chars_vec@ =~= raw@);
        }
        let n = chars_vec.len();
        let mut start: usize = 0;
        while start < n
            invariant
                0 <= start <= n,
                n == chars_vec@.len(),
                chars_vec@ == raw@,
                forall|j: int| 0 <= j && j < start ==> spec_is_ascii_ws_char(#[trigger] chars_vec@[j]),
            ensures
                start < n ==> !spec_is_ascii_ws_char(chars_vec@[start as int]),
            decreases n - start,
        {
            let c = chars_vec[start];
            if c == ' ' || c == '\t' || c == '\n' || c == '\x0C' || c == '\r' {
                start += 1;
            } else {
                break;
            }
        }
        let mut end: usize = n;
        while end > start
            invariant
                start <= end <= n,
                n == chars_vec@.len(),
                chars_vec@ == raw@,
                forall|j: int| 0 <= j && j < start ==> spec_is_ascii_ws_char(#[trigger] chars_vec@[j]),
                forall|j: int| end <= j && j < n ==> spec_is_ascii_ws_char(#[trigger] chars_vec@[j]),
            ensures
                end > start ==> !spec_is_ascii_ws_char(chars_vec@[end as int - 1]),
            decreases end - start,
        {
            let c = chars_vec[end - 1];
            if c == ' ' || c == '\t' || c == '\n' || c == '\x0C' || c == '\r' {
                end -= 1;
            } else {
                break;
            }
        }
        let mut out = String::new();
        let mut i: usize = start;
        while i < end
            invariant
                start <= i <= end <= n,
                n == chars_vec@.len(),
                chars_vec@ == raw@,
                out@.len() == (i - start) as int,
                forall|k: int| 0 <= k && k < (i - start) as int
                    ==> (#[trigger] out@[k]) == chars_vec@[start as int + k],
            decreases end - i,
        {
            out.push(chars_vec[i]);
            i += 1;
        }
        proof {
            let s: int = start as int;
            let e: int = end as int;
            assert(out@ =~= raw@.subrange(s, e));
            assert(0 <= s <= e <= raw@.len());
            assert(forall|j: int| 0 <= j && j < s ==> spec_is_ascii_ws_char(#[trigger] raw@[j]));
            assert(forall|j: int| e <= j && j < raw@.len() ==> spec_is_ascii_ws_char(#[trigger] raw@[j]));
            lemma_trim_ascii_start_subrange(raw@, s);
            let trimmed_start = raw@.subrange(s, raw@.len() as int);
            assert forall|j: int| (e - s) <= j && j < trimmed_start.len()
                implies spec_is_ascii_ws_char(#[trigger] trimmed_start[j])
            by {
                assert(trimmed_start[j] == raw@[s + j]);
            };
            if e - s > 0 {
                assert(trimmed_start[e - s - 1] == raw@[e - 1]);
            }
            lemma_trim_ascii_end_subrange(trimmed_start, e - s);
            assert(trimmed_start.subrange(0, e - s) =~= raw@.subrange(s, e));
        }
        out
    }

    /// Proof that [`verus_trim_ascii_string`]'s postcondition uniquely pins any
    /// already-trimmed string to itself (and thus proves trimming idempotency).
    #[allow(dead_code)]
    fn verus_trim_ascii_string_preserves_trimmed(raw: String) -> (out: String)
        requires
            raw@.len() > 0 ==> (
                !spec_is_ascii_ws_char(raw@[0])
                && !spec_is_ascii_ws_char(raw@[raw@.len() - 1])
            ),
        ensures
            out@ == raw@,
    {
        let out = verus_trim_ascii_string(raw);
        proof {
            let (s, e): (int, int) = choose|s: int, e: int|
                0 <= s <= e <= raw@.len()
                && out@ == #[trigger] raw@.subrange(s, e)
                && (forall|i: int| 0 <= i && i < s ==> spec_is_ascii_ws_char(#[trigger] raw@[i]))
                && (forall|i: int| e <= i && i < raw@.len() ==> spec_is_ascii_ws_char(#[trigger] raw@[i]));
            if raw@.len() == 0 {
                assert(s == 0 && e == 0);
            } else {
                if s > 0 {
                    assert(spec_is_ascii_ws_char(raw@[0]));
                    assert(false);
                }
                if e < raw@.len() {
                    assert(spec_is_ascii_ws_char(raw@[raw@.len() - 1]));
                    assert(false);
                }
            }
            assert(out@ =~= raw@);
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::string::String;

    use super::*;

    mod to_ascii_lowercase {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, ToAsciiLowercase};

                #[test]
                fn lowercases_ascii_and_preserves_other_chars() {
                    assert_eq!(ToAsciiLowercase::normalize(String::new()), "");
                    assert_eq!(ToAsciiLowercase::normalize(String::from("AbC-123_É")), "abc-123_É");
                }
            }
        }
    }

    mod to_ascii_uppercase {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, ToAsciiUppercase};

                #[test]
                fn uppercases_ascii_and_preserves_other_chars() {
                    assert_eq!(ToAsciiUppercase::normalize(String::new()), "");
                    assert_eq!(ToAsciiUppercase::normalize(String::from("aBc-123_é")), "ABC-123_é");
                }
            }
        }
    }

    mod trim {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, Trim};

                #[test]
                fn handles_already_trimmed_and_padded_strings() {
                    assert_eq!(Trim::normalize(String::new()), "");
                    assert_eq!(Trim::normalize(String::from("clean")), "clean");
                    assert_eq!(Trim::normalize(String::from("  \t hello \n ")), "hello");
                    assert_eq!(Trim::normalize(String::from("\u{00A0}hi\u{2003}")), "hi");
                    assert_eq!(Trim::normalize(String::from("   ")), "");
                }
            }
        }
    }

    mod trim_ascii {
        mod normalize {
            mod string {
                use super::super::super::{Normalize, String, TrimAscii};

                #[test]
                fn strips_ascii_whitespace_and_preserves_unicode_whitespace() {
                    assert_eq!(TrimAscii::normalize(String::new()), "");
                    assert_eq!(TrimAscii::normalize(String::from("clean")), "clean");
                    assert_eq!(
                        TrimAscii::normalize(String::from(" \t\n\x0C\r hello \r\n\t ")),
                        "hello"
                    );
                    // Non-ASCII Unicode whitespace (NBSP, em space) must be preserved
                    // to match Verus `verus_trim_ascii_string` exactly.
                    assert_eq!(
                        TrimAscii::normalize(String::from("\u{00A0}hi\u{2003}")),
                        "\u{00A0}hi\u{2003}"
                    );
                    assert_eq!(TrimAscii::normalize(String::from("   ")), "");
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;
    use alloc::string::String;

    use super::*;

    mod to_ascii_lowercase {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, ToAsciiLowercase};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_to_ascii_lowercase_and_is_idempotent(
                        raw in proptest::string::string_regex(".*").expect("valid string pattern"),
                    ) {
                        let expected = raw.to_ascii_lowercase();
                        let once = ToAsciiLowercase::normalize(raw);
                        prop_assert_eq!(&once, &expected);
                        prop_assert_eq!(ToAsciiLowercase::normalize(once.clone()), once);
                    }
                }
            }
        }
    }

    mod to_ascii_uppercase {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, ToAsciiUppercase};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_to_ascii_uppercase_and_is_idempotent(
                        raw in proptest::string::string_regex(".*").expect("valid string pattern"),
                    ) {
                        let expected = raw.to_ascii_uppercase();
                        let once = ToAsciiUppercase::normalize(raw);
                        prop_assert_eq!(&once, &expected);
                        prop_assert_eq!(ToAsciiUppercase::normalize(once.clone()), once);
                    }
                }
            }
        }
    }

    mod trim {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, String, Trim, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_trim_on_both_fast_and_trimming_paths(
                        raw in proptest::string::string_regex(".*").expect("valid string pattern"),
                    ) {
                        let expected = String::from(raw.trim());
                        let trimmed = Trim::normalize(raw);
                        prop_assert_eq!(&trimmed, &expected);
                        // Fast path (already trimmed -> trimmed.len() == raw.len()):
                        prop_assert_eq!(Trim::normalize(trimmed.clone()), trimmed.clone());
                        // Slow path (padded with whitespace -> trimmed.len() != raw.len()):
                        let padded = format!(" \t{trimmed}\n ");
                        prop_assert_eq!(Trim::normalize(padded), trimmed);
                    }
                }
            }
        }
    }

    mod trim_ascii {
        mod normalize {
            mod string {
                use proptest::prelude::*;

                use super::super::super::{Normalize, String, TrimAscii, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_str_trim_ascii_on_both_fast_and_trimming_paths(
                        raw in proptest::string::string_regex(".*").expect("valid string pattern"),
                    ) {
                        let expected = String::from(raw.trim_ascii());
                        let trimmed = TrimAscii::normalize(raw);
                        prop_assert_eq!(&trimmed, &expected);
                        // Fast path (already ASCII-trimmed -> trimmed.len() == raw.len()):
                        prop_assert_eq!(TrimAscii::normalize(trimmed.clone()), trimmed.clone());
                        // Slow path (padded with ASCII whitespace):
                        let padded = format!(" \t{trimmed}\r\n ");
                        prop_assert_eq!(TrimAscii::normalize(padded), trimmed);
                    }
                }
            }
        }
    }
}
