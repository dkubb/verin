//! Canonical [`Schema`] algebra, 128-bit ASCII [`CharSet`], exact
//! intersection (`Schema::intersect`), and denotation oracles.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
#[cfg(feature = "chrono")]
use chrono::NaiveDate;
use core::time::Duration;
#[cfg(feature = "decimal")]
use rust_decimal::Decimal;
#[cfg(feature = "url")]
use url::Url;
#[cfg(feature = "uuid")]
use uuid::Uuid;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

#[cfg(feature = "chrono")]
use crate::boundary::date::{DateAtLeast, DateAtMost, DateBoundGate, DateInRange, DateRangeGate};
#[cfg(feature = "decimal")]
use crate::boundary::decimal::{
    DecimalInRange, DecimalMaxScale, DecimalRangeGate, DecimalScaleGate,
};
use crate::boundary::float::{Finite, FloatCarrier, FloatCarrierRangeGate, FloatInRange};
#[cfg(feature = "regex")]
use crate::boundary::pattern::{MatchesRegex, RegexPattern};
#[cfg(feature = "unicode")]
use crate::boundary::unicode::IsNfc;
#[cfg(feature = "url")]
use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl};
#[cfg(feature = "uuid")]
use crate::boundary::uuid::{UUID_STR_LEN, UuidVersion, UuidVersionGate};
use crate::composition::And;
use crate::kernel::force_gate;
use crate::primitive::{
    AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiByteGate, AsciiDigit, AsciiHexDigit,
    AsciiHexLower, AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast, AtLeastGate, AtMost,
    AtMostGate, CharLiteral, CharOr, CharPredicate, ClosedSet, Distinct, DistinctBy,
    DistinctChecker, DurationAtLeast, DurationAtMost, DurationBoundGate, DurationInRange,
    DurationRangeGate, EachChar, IndexBelow, IndexGate, IsAsciiLowercase, IsAsciiTrimmed,
    IsAsciiUppercase, IsTrimmed, LenBytes, LenBytesEither, LenChars, LenEitherGate, LenEntries,
    LenGate, LenItems, NonEmpty, NormalRelativePath, Numeric, PrintableLineChar, StrRule, Within,
    WithinGate,
};

/// Compact character-class representation backed by a 128-bit ASCII bitmap.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharSet {
    /// Bit `b` (for `0 <= b < 128`) is `1` iff ASCII byte `b` is admissible.
    pub ascii_mask: u128,
    /// Whether non-ASCII Unicode scalar values (`>= U+0080`) are admissible.
    pub allow_non_ascii: bool,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub(crate) const fn mask_range(start: u8, end: u8) -> u128 {
    let end_clamped = if end > 127 { 127 } else { end };
    if start > end_clamped {
        return 0;
    }
    let width = (end_clamped - start) as u32 + 1;
    let ones = if width == 128 { u128::MAX } else { (1u128 << width) - 1 };
    ones << start
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Compact character-class representation backed by a 128-bit ASCII bitmap.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct CharSet {
        /// Bit `b` (for `0 <= b < 128`) is `1` iff ASCII byte `b` is admissible.
        pub ascii_mask: u128,
        /// Whether non-ASCII Unicode scalar values (`>= U+0080`) are admissible.
        pub allow_non_ascii: bool,
    }

    /// Spec bit-membership helper for 128-bit ASCII bitmaps.
    pub open spec fn spec_mask_has_bit(mask: u128, b: u8) -> bool {
        (mask & (1u128 << (b as u128))) != 0
    }

    /// Mathematical character-membership predicate for [`CharSet`].
    pub open spec fn spec_charset_contains(cs: CharSet, ch: char) -> bool {
        if (ch as u32) < 128 {
            spec_mask_has_bit(cs.ascii_mask, ch as u8)
        } else {
            cs.allow_non_ascii
        }
    }

    /// Mathematical emptiness predicate for [`CharSet`].
    pub open spec fn spec_charset_is_empty(cs: CharSet) -> bool {
        !cs.allow_non_ascii && forall|b: u8| b < 128 ==> !spec_mask_has_bit(cs.ascii_mask, b)
    }

    /// Verus-verified total closed-form ASCII range bitmask builder (`by(bit_vector)`).
    pub(crate) const fn mask_range(start: u8, end: u8) -> (out: u128)
        ensures
            forall|b: u8| b < 128 ==> (
                #[trigger] spec_mask_has_bit(out, b) <==> (start <= b && b <= end)
            ),
    {
        let end_clamped = if end > 127 { 127 } else { end };
        if start > end_clamped {
            proof {
                assert forall|b: u8| b < 128 implies
                    #[trigger] spec_mask_has_bit(0u128, b) <==> (start <= b && b <= end)
                by {
                    assert((0u128 & (1u128 << (b as u128))) == 0u128) by (bit_vector);
                };
            }
            return 0;
        }
        let width = (end_clamped - start) as u32 + 1;
        let ones = if width == 128 {
            u128::MAX
        } else {
            proof {
                assert((1u128 << width) >= 1u128) by (bit_vector)
                    requires
                        1u32 <= width && width < 128u32,
                ;
            }
            (1u128 << width) - 1
        };
        let out = ones << start;
        proof {
            assert forall|b: u8| b < 128 implies
                #[trigger] spec_mask_has_bit(out, b) <==> (start <= b && b <= end)
            by {
                assert(
                    (
                        ((if width == 128 {
                            u128::MAX
                        } else {
                            sub(1u128 << (width as u128), 1u128)
                        }) << (start as u128))
                        & (1u128 << (b as u128))
                    ) != 0u128
                    <==> (start <= b && b <= end_clamped)
                ) by (bit_vector)
                    requires
                        start <= end_clamped,
                        end_clamped < 128,
                        b < 128,
                        width == (sub(end_clamped, start) as u32) + 1u32,
                ;
                assert((start <= b && b <= end_clamped) <==> (start <= b && b <= end));
                assert(out == (ones << start));
            };
        }
        out
    }

    proof fn lemma_nonzero_u128_has_bit(m: u128, shift: u8) -> (b: u8)
        requires
            shift < 128u8,
            (m >> (shift as u128)) != 0u128,
        ensures
            shift <= b && b < 128u8,
            spec_mask_has_bit(m, b),
        decreases 128u8 - shift,
    {
        if (m & (1u128 << (shift as u128))) != 0u128 {
            shift
        } else {
            assert(shift < 127u8 && (m >> (add(shift, 1u8) as u128)) != 0u128) by (bit_vector)
                requires
                    shift < 128u8,
                    (m >> (shift as u128)) != 0u128,
                    (m & (1u128 << (shift as u128))) == 0u128,
            ;
            lemma_nonzero_u128_has_bit(m, (shift + 1) as u8)
        }
    }

    impl CharSet {
        /// Character set for a single character literal.
        ///
        /// Exact for ASCII characters; all non-ASCII characters share a single
        /// flag, so any non-ASCII literal matches every non-ASCII character. Use
        /// [`crate::primitive::CharLiteral`] for an exact non-ASCII check.
        #[must_use]
        pub const fn literal(ch: char) -> (out: Self)
            ensures
                (ch as u32) < 128 ==> (
                    !out.allow_non_ascii
                    && forall|b: u8| b < 128 ==> (
                        #[trigger] spec_mask_has_bit(out.ascii_mask, b) <==> (b as u32 == ch as u32)
                    )
                ),
                (ch as u32) >= 128 ==> (
                    out.allow_non_ascii
                    && out.ascii_mask == 0u128
                ),
                spec_charset_contains(out, ch),
        {
            let code = ch as u32;
            if code < 128 {
                let mask = 1u128 << code;
                let out = Self { ascii_mask: mask, allow_non_ascii: false };
                proof {
                    assert forall|b: u8| b < 128 implies
                        #[trigger] spec_mask_has_bit(mask, b) <==> (b as u32 == code)
                    by {
                        assert((((1u128 << (code as u128)) & (1u128 << (b as u128))) != 0u128)
                            <==> ((b as u32) == code)) by (bit_vector)
                            requires
                                code < 128u32,
                                b < 128u8,
                        ;
                    };
                }
                out
            } else {
                Self { ascii_mask: 0, allow_non_ascii: true }
            }
        }

        /// Set union (`self | other`).
        #[must_use]
        pub const fn union(self, other: Self) -> (out: Self)
            ensures
                out.ascii_mask == (self.ascii_mask | other.ascii_mask),
                out.allow_non_ascii == (self.allow_non_ascii || other.allow_non_ascii),
                forall|b: u8| b < 128 ==> (
                    #[trigger] spec_mask_has_bit(out.ascii_mask, b)
                        <==> (spec_mask_has_bit(self.ascii_mask, b)
                            || spec_mask_has_bit(other.ascii_mask, b))
                ),
        {
            let mask = self.ascii_mask | other.ascii_mask;
            proof {
                assert forall|b: u8| b < 128 implies
                    #[trigger] spec_mask_has_bit(mask, b)
                        <==> (spec_mask_has_bit(self.ascii_mask, b)
                            || spec_mask_has_bit(other.ascii_mask, b))
                by {
                    let a = self.ascii_mask;
                    let c = other.ascii_mask;
                    assert((((a | c) & (1u128 << (b as u128))) != 0u128)
                        <==> (((a & (1u128 << (b as u128))) != 0u128)
                            || ((c & (1u128 << (b as u128))) != 0u128))) by (bit_vector)
                        requires
                            b < 128u8,
                    ;
                };
            }
            Self { ascii_mask: mask, allow_non_ascii: self.allow_non_ascii || other.allow_non_ascii }
        }

        /// Set intersection (`self & other`).
        #[must_use]
        pub const fn intersect(self, other: Self) -> (out: Self)
            ensures
                out.ascii_mask == (self.ascii_mask & other.ascii_mask),
                out.allow_non_ascii == (self.allow_non_ascii && other.allow_non_ascii),
                forall|b: u8| b < 128 ==> (
                    #[trigger] spec_mask_has_bit(out.ascii_mask, b)
                        <==> (spec_mask_has_bit(self.ascii_mask, b)
                            && spec_mask_has_bit(other.ascii_mask, b))
                ),
        {
            let mask = self.ascii_mask & other.ascii_mask;
            proof {
                assert forall|b: u8| b < 128 implies
                    #[trigger] spec_mask_has_bit(mask, b)
                        <==> (spec_mask_has_bit(self.ascii_mask, b)
                            && spec_mask_has_bit(other.ascii_mask, b))
                by {
                    let a = self.ascii_mask;
                    let c = other.ascii_mask;
                    assert((((a & c) & (1u128 << (b as u128))) != 0u128)
                        <==> (((a & (1u128 << (b as u128))) != 0u128)
                            && ((c & (1u128 << (b as u128))) != 0u128))) by (bit_vector)
                        requires
                            b < 128u8,
                    ;
                };
            }
            Self { ascii_mask: mask, allow_non_ascii: self.allow_non_ascii && other.allow_non_ascii }
        }

        /// Returns `true` when no character is admissible.
        #[must_use]
        pub const fn is_empty(self) -> (out: bool)
            ensures
                out <==> spec_charset_is_empty(self),
        {
            let out = self.ascii_mask == 0 && !self.allow_non_ascii;
            proof {
                if self.ascii_mask == 0 {
                    assert forall|b: u8| b < 128 implies !spec_mask_has_bit(0u128, b) by {
                        assert((0u128 & (1u128 << (b as u128))) == 0u128) by (bit_vector);
                    };
                } else {
                    let m = self.ascii_mask;
                    assert((m >> 0u128) != 0u128) by (bit_vector)
                        requires
                            m != 0u128,
                    ;
                    let b = lemma_nonzero_u128_has_bit(m, 0);
                    assert(spec_mask_has_bit(m, b));
                }
            }
            out
        }

        /// Membership test for a Unicode scalar value. Exact for ASCII; all
        /// non-ASCII characters return the same result.
        #[must_use]
        pub const fn contains(self, ch: char) -> (out: bool)
            ensures
                out == spec_charset_contains(self, ch),
        {
            let code = ch as u32;
            if code < 128 {
                let b = code as u8;
                (self.ascii_mask & (1u128 << (b as u128))) != 0
            } else {
                self.allow_non_ascii
            }
        }

        /// Enumerate all admissible ASCII characters in ascending code-point order.
        #[must_use]
        pub fn ascii_chars(self) -> (out: Vec<char>)
            ensures
                out@.len() <= 128,
                forall|i: int| 0 <= i && i < out@.len() ==> (
                    ((#[trigger] out@[i]) as u32) < 128
                    && spec_mask_has_bit(self.ascii_mask, out@[i] as u8)
                ),
                forall|i: int, j: int| 0 <= i && i < j && j < out@.len()
                    ==> (out@[i] as u32) < (out@[j] as u32),
                forall|c: u8| c < 128 && #[trigger] spec_mask_has_bit(self.ascii_mask, c)
                    ==> out@.contains(c as char),
        {
            let mut out: Vec<char> = Vec::new();
            let mut b: u8 = 0;
            while b < 128
                invariant
                    0 <= b <= 128,
                    out@.len() <= b as int,
                    forall|i: int| 0 <= i && i < out@.len() ==> (
                        ((#[trigger] out@[i]) as u32) < (b as u32)
                        && spec_mask_has_bit(self.ascii_mask, out@[i] as u8)
                    ),
                    forall|i: int, j: int| 0 <= i && i < j && j < out@.len()
                        ==> (out@[i] as u32) < (out@[j] as u32),
                    forall|c: u8| c < b && #[trigger] spec_mask_has_bit(self.ascii_mask, c)
                        ==> out@.contains(c as char),
                decreases 128 - b,
            {
                let ghost prev = out@;
                if (self.ascii_mask & (1u128 << (b as u128))) != 0 {
                    out.push(b as char);
                    proof {
                        assert forall|c: u8|
                            c < b + 1 && #[trigger] spec_mask_has_bit(self.ascii_mask, c)
                            implies out@.contains(c as char)
                        by {
                            if c == b {
                                assert(out@[out@.len() - 1] == (b as char));
                            } else {
                                assert(prev.contains(c as char));
                                let idx = choose|k: int|
                                    0 <= k && k < prev.len() && (#[trigger] prev[k]) == (c as char);
                                assert(out@[idx] == (c as char));
                            }
                        };
                    }
                }
                b += 1;
            }
            out
        }
    }
}

impl CharSet {
    /// All Unicode scalar values.
    pub const ANY: Self = Self { ascii_mask: u128::MAX, allow_non_ascii: true };

    /// Empty character set (accepts no characters).
    pub const EMPTY: Self = Self { ascii_mask: 0, allow_non_ascii: false };

    /// ASCII uppercase letters `A..=Z`.
    pub const ASCII_UPPERCASE: Self =
        Self { ascii_mask: mask_range(b'A', b'Z'), allow_non_ascii: false };

    /// ASCII lowercase letters `a..=z`.
    pub const ASCII_LOWERCASE: Self =
        Self { ascii_mask: mask_range(b'a', b'z'), allow_non_ascii: false };

    /// ASCII digits `0..=9`.
    pub const ASCII_DIGIT: Self =
        Self { ascii_mask: mask_range(b'0', b'9'), allow_non_ascii: false };

    /// ASCII alphabetic letters `A..=Z` | `a..=z`.
    pub const ASCII_ALPHABETIC: Self = Self::ASCII_UPPERCASE.union(Self::ASCII_LOWERCASE);

    /// ASCII alphanumeric `A..=Z` | `a..=z` | `0..=9`.
    pub const ASCII_ALPHANUMERIC: Self = Self::ASCII_ALPHABETIC.union(Self::ASCII_DIGIT);

    /// Lowercase ASCII hexadecimal `0..=9` | `a..=f`.
    pub const ASCII_HEX_LOWER: Self = Self::ASCII_DIGIT
        .union(Self { ascii_mask: mask_range(b'a', b'f'), allow_non_ascii: false });

    /// Uppercase ASCII hexadecimal `0..=9` | `A..=F`.
    pub const ASCII_HEX_UPPER: Self = Self::ASCII_DIGIT
        .union(Self { ascii_mask: mask_range(b'A', b'F'), allow_non_ascii: false });

    /// ASCII hexadecimal `0..=9` | `a..=f` | `A..=F`.
    pub const ASCII_HEX_DIGIT: Self = Self::ASCII_HEX_LOWER.union(Self::ASCII_HEX_UPPER);

    /// Single-line printable ASCII `0x20..=0x7E`.
    pub const PRINTABLE_LINE: Self =
        Self { ascii_mask: mask_range(0x20, 0x7E), allow_non_ascii: false };

    /// Printable ASCII characters that can appear freely inside a
    /// [`crate::NormalRelativePath`] segment without creating path separators,
    /// dot segments, drive prefixes, or backslashes
    /// (`' '..='-' | '0'..='9' | ';'..='[' | ']'..='~'`).
    pub const PATH_SEGMENT_SAFE: Self = Self {
        ascii_mask: mask_range(b' ', b'-')
            | mask_range(b'0', b'9')
            | mask_range(b';', b'[')
            | mask_range(b']', b'~'),
        allow_non_ascii: false,
    };

    /// Character set for a single character literal.
    ///
    /// Exact for ASCII characters; all non-ASCII characters share a single
    /// flag, so any non-ASCII literal matches every non-ASCII character. Use
    /// [`crate::primitive::CharLiteral`] for an exact non-ASCII check.
    ///
    /// ```
    /// use verin_core::CharSet;
    /// use verin_core::primitive::{CharLiteral, CharPredicate};
    ///
    /// assert!(CharSet::literal('a').contains('a'));
    /// assert!(!CharSet::literal('a').contains('b'));
    /// assert!(CharSet::literal('é').contains('猫'));
    /// assert!(CharSet::literal('a').intersect(CharSet::literal('é')).is_empty());
    /// assert!(CharSet::literal('é').intersect(CharSet::literal('猫')).contains('é'));
    /// assert!(!CharLiteral::<'é'>::test('猫'));
    /// ```
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub const fn literal(ch: char) -> Self {
        let code = ch as u32;
        if code < 128 {
            Self { ascii_mask: 1u128 << code, allow_non_ascii: false }
        } else {
            Self { ascii_mask: 0, allow_non_ascii: true }
        }
    }

    /// Set union (`self | other`).
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self {
            ascii_mask: self.ascii_mask | other.ascii_mask,
            allow_non_ascii: self.allow_non_ascii || other.allow_non_ascii,
        }
    }

    /// Set intersection (`self & other`).
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self {
            ascii_mask: self.ascii_mask & other.ascii_mask,
            allow_non_ascii: self.allow_non_ascii && other.allow_non_ascii,
        }
    }

    /// Returns `true` when no character is admissible.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.ascii_mask == 0 && !self.allow_non_ascii
    }

    /// Membership test for a Unicode scalar value. Exact for ASCII; all
    /// non-ASCII characters return the same result.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub const fn contains(self, ch: char) -> bool {
        let code = ch as u32;
        if code < 128 { (self.ascii_mask & (1u128 << code)) != 0 } else { self.allow_non_ascii }
    }

    /// Enumerate all admissible ASCII characters in ascending code-point order.
    #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
    #[must_use]
    pub fn ascii_chars(self) -> Vec<char> {
        let mut out = Vec::new();
        for b in 0u8..128 {
            if (self.ascii_mask & (1u128 << b)) != 0 {
                out.push(char::from(b));
            }
        }
        out
    }

    /// Render a compact anchored ECMA-262 / JSON Schema regex (`^[...]*$` for
    /// proper ASCII subsets, or `^[^...]*$` when non-ASCII is permitted while
    /// excluding a non-empty subset of ASCII bytes).
    #[must_use]
    pub fn to_regex_pattern(self) -> Option<String> {
        let (mask, negated) = if self.allow_non_ascii {
            if self.ascii_mask == u128::MAX {
                return None;
            }
            (!self.ascii_mask, true)
        } else {
            if self.ascii_mask == 0 {
                return None;
            }
            (self.ascii_mask, false)
        };
        let mut out = String::from(if negated { "^[^" } else { "^[" });
        let mut b = 0u8;
        while b < 128 {
            if (mask & (1u128 << b)) == 0 {
                b += 1;
                continue;
            }
            let start = b;
            while b + 1 < 128 && (mask & (1u128 << (b + 1))) != 0 {
                b += 1;
            }
            push_regex_char(&mut out, start);
            if b > start + 1 {
                out.push('-');
                push_regex_char(&mut out, b);
            } else if b == start + 1 {
                push_regex_char(&mut out, b);
            }
            b += 1;
        }
        out.push_str("]*$");
        Some(out)
    }
}

fn push_regex_char(out: &mut String, byte: u8) {
    let ch = char::from(byte);
    if matches!(ch, '\\' | '-' | ']' | '^' | '[') {
        out.push('\\');
    }
    out.push(ch);
}

/// Canonical closed-form representation of a carried `verin` invariant.
///
/// Future releases may add variants and fields (such as `Float32Interval` and
/// `ClosedSet::opaque`). End `match` arms with `_` and struct-variant patterns
/// with `..` to stay forward-compatible:
///
/// ```
/// use verin_core::Schema;
///
/// fn variant_count(schema: &Schema) -> Option<usize> {
///     match schema {
///         Schema::ClosedSet { variants, .. } => Some(variants.len()),
///         _ => None,
///     }
/// }
///
/// let schema = Schema::ClosedSet { variants: vec!["a", "b"], opaque: false };
/// assert_eq!(variant_count(&schema), Some(2));
/// assert_eq!(variant_count(&Schema::Empty), None);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum Schema {
    /// Unsatisfiable / contradictory domain (empty set).
    Empty,
    /// Closed integer interval `[min, max]` (`min <= max`).
    IntInterval {
        /// Inclusive lower bound.
        min: i128,
        /// Inclusive upper bound.
        max: i128,
    },
    /// Punctured closed integer interval `[min, max] \ {0}` (`min < 0 && max > 0`),
    /// used by signed `NonZeroI*` carriers whose bounds span `0`.
    NonZeroIntInterval {
        /// Inclusive negative lower bound (`min < 0`).
        min: i128,
        /// Inclusive positive upper bound (`max > 0`).
        max: i128,
    },
    /// Closed finite `f64` floating-point interval `[min, max]` (`min <= max`).
    FloatInterval {
        /// Inclusive finite lower bound.
        min: f64,
        /// Inclusive finite upper bound.
        max: f64,
    },
    /// Closed finite `f32` floating-point interval `[min, max]` (`min <= max`),
    /// preserving single-precision endpoints through schema projection.
    Float32Interval {
        /// Inclusive finite `f32` lower bound.
        min: f32,
        /// Inclusive finite `f32` upper bound.
        max: f32,
    },
    /// String length and character-class constraints.
    Str {
        /// Inclusive minimum UTF-8 character count.
        min_chars: usize,
        /// Optional inclusive maximum UTF-8 character count.
        max_chars: Option<usize>,
        /// Inclusive minimum UTF-8 byte length.
        min_bytes: usize,
        /// Optional inclusive maximum UTF-8 byte length.
        max_bytes: Option<usize>,
        /// Admissible character class.
        charset: CharSet,
        /// `true` when an additional opaque predicate (e.g. custom checksum or
        /// path rules) further restricts membership beyond length + charset.
        opaque: bool,
    },
    /// Finite closed set of canonical wire strings.
    ClosedSet {
        /// Canonical wire strings in declaration order.
        variants: Vec<&'static str>,
        /// `true` when an additional opaque predicate further restricts
        /// membership beyond the listed finite candidates.
        opaque: bool,
    },
    /// Bounded sequence length and optional item uniqueness.
    Seq {
        /// Inclusive minimum item count.
        min_items: usize,
        /// Optional inclusive maximum item count.
        max_items: Option<usize>,
        /// `true` when items must be pairwise distinct (`uniqueItems: true`).
        unique_items: bool,
    },
    /// Bounded map entry count.
    Map {
        /// Inclusive minimum entry count.
        min_entries: usize,
        /// Optional inclusive maximum entry count.
        max_entries: Option<usize>,
    },
    /// Domain whose semantics are opaque to the closed-form algebra.
    Opaque,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub(crate) fn min_opt(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
fn intersect_int_interval(a1: i128, b1: i128, a2: i128, b2: i128) -> Option<(i128, i128)> {
    let min = a1.max(a2);
    let max = b1.min(b2);
    if min > max { None } else { Some((min, max)) }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
fn intersect_usize_bounds(
    a1: usize,
    b1: Option<usize>,
    a2: usize,
    b2: Option<usize>,
) -> Option<(usize, Option<usize>)> {
    let min = a1.max(a2);
    let max = min_opt(b1, b2);
    if max.is_some_and(|mx| min > mx) { None } else { Some((min, max)) }
}

type StrBounds = (usize, Option<usize>, usize, Option<usize>, CharSet);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[allow(clippy::too_many_arguments)]
fn intersect_str_bounds(
    cmin1: usize,
    cmax1: Option<usize>,
    bmin1: usize,
    bmax1: Option<usize>,
    cs1: CharSet,
    cmin2: usize,
    cmax2: Option<usize>,
    bmin2: usize,
    bmax2: Option<usize>,
    cs2: CharSet,
) -> Option<StrBounds> {
    let min_chars = cmin1.max(cmin2);
    let max_chars = min_opt(cmax1, cmax2);
    let min_bytes = bmin1.max(bmin2);
    let max_bytes = min_opt(bmax1, bmax2);
    let charset = cs1.intersect(cs2);
    let empty_chars = max_chars.is_some_and(|mx| min_chars > mx);
    let empty_bytes = max_bytes.is_some_and(|mx| min_bytes > mx);
    let empty_alphabet = charset.is_empty() && (min_chars > 0 || min_bytes > 0);
    let max_bytes_per_char: usize = if charset.allow_non_ascii { 4 } else { 1 };
    let min_bytes_per_char: usize =
        if charset.ascii_mask == 0 && charset.allow_non_ascii { 2 } else { 1 };
    let eff_min_chars = min_chars.max(min_bytes.div_ceil(max_bytes_per_char));
    let max_bytes_limit = max_bytes.unwrap_or(usize::MAX);
    let incompatible_utf8 = max_chars
        .is_some_and(|mx| min_bytes > mx.saturating_mul(max_bytes_per_char))
        || eff_min_chars > max_bytes_limit / min_bytes_per_char;
    if empty_chars || empty_bytes || empty_alphabet || incompatible_utf8 {
        None
    } else {
        let (max_chars, max_bytes) =
            if charset.is_empty() { (Some(0), Some(0)) } else { (max_chars, max_bytes) };
        Some((min_chars, max_chars, min_bytes, max_bytes, charset))
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Spec helper for optional inclusive upper bound membership (`x <= max`).
    pub open spec fn spec_le_opt(x: int, max: Option<usize>) -> bool {
        match max {
            Some(m) => x <= m as int,
            None => true,
        }
    }

    /// Spec helper for closed integer interval membership (`lo <= x <= hi`).
    pub open spec fn spec_in_interval(x: int, lo: int, hi: int) -> bool {
        lo <= x && x <= hi
    }

    /// Spec helper for optional upper-bounded `usize` interval membership.
    pub open spec fn spec_in_usize_bounds(x: int, lo: usize, hi: Option<usize>) -> bool {
        lo as int <= x && spec_le_opt(x, hi)
    }

    pub(crate) fn min_opt(a: Option<usize>, b: Option<usize>) -> (out: Option<usize>)
        ensures
            forall|x: int| #[trigger] spec_le_opt(x, out)
                <==> (spec_le_opt(x, a) && spec_le_opt(x, b)),
    {
        match (a, b) {
            (Some(x), Some(y)) => Some(if x <= y { x } else { y }),
            (Some(x), None) | (None, Some(x)) => Some(x),
            (None, None) => None,
        }
    }

    pub(crate) fn intersect_int_interval(a1: i128, b1: i128, a2: i128, b2: i128) -> (out: Option<(i128, i128)>)
        ensures
            out matches Some((lo, hi)) ==> (
                lo <= hi
                && forall|x: int| #[trigger] spec_in_interval(x, lo as int, hi as int)
                    <==> (spec_in_interval(x, a1 as int, b1 as int)
                        && spec_in_interval(x, a2 as int, b2 as int))
            ),
            out.is_none() ==> (
                forall|x: int| !(#[trigger] spec_in_interval(x, a1 as int, b1 as int)
                    && spec_in_interval(x, a2 as int, b2 as int))
            ),
    {
        let min = if a1 >= a2 { a1 } else { a2 };
        let max = if b1 <= b2 { b1 } else { b2 };
        if min > max { None } else { Some((min, max)) }
    }

    pub(crate) fn intersect_usize_bounds(
        a1: usize,
        b1: Option<usize>,
        a2: usize,
        b2: Option<usize>,
    ) -> (out: Option<(usize, Option<usize>)>)
        ensures
            out matches Some((lo, hi)) ==> (
                spec_le_opt(lo as int, hi)
                && forall|x: int| #[trigger] spec_in_usize_bounds(x, lo, hi)
                    <==> (spec_in_usize_bounds(x, a1, b1)
                        && spec_in_usize_bounds(x, a2, b2))
            ),
            out.is_none() ==> (
                forall|x: int| !(#[trigger] spec_in_usize_bounds(x, a1, b1)
                    && spec_in_usize_bounds(x, a2, b2))
            ),
    {
        let min = if a1 >= a2 { a1 } else { a2 };
        let max = min_opt(b1, b2);
        match max {
            Some(mx) if min > mx => {
                proof {
                    assert forall|x: int|
                        !(#[trigger] spec_in_usize_bounds(x, a1, b1)
                            && spec_in_usize_bounds(x, a2, b2))
                    by {
                        if spec_in_usize_bounds(x, a1, b1) && spec_in_usize_bounds(x, a2, b2) {
                            assert(spec_le_opt(x, max));
                        }
                    };
                }
                None
            }
            _ => Some((min, max)),
        }
    }

    /// Whether a string with `nc` Unicode scalars and `nb` UTF-8 bytes can be
    /// formed from characters in `cs`.
    pub open spec fn spec_utf8_realizable(cs: CharSet, nc: int, nb: int) -> bool {
        if spec_charset_is_empty(cs) {
            nc == 0 && nb == 0
        } else {
            let min_bpc: int = if cs.ascii_mask == 0 && cs.allow_non_ascii { 2 } else { 1 };
            let max_bpc: int = if cs.allow_non_ascii { 4 } else { 1 };
            nc >= 0 && nb >= 0 && nc * min_bpc <= nb && nb <= nc * max_bpc
        }
    }

    /// Whether a string with `(nc, nb)` satisfies a string schema's length and
    /// character-set bounds.
    pub open spec fn spec_in_str_bounds(
        nc: int,
        nb: int,
        min_chars: usize,
        max_chars: Option<usize>,
        min_bytes: usize,
        max_bytes: Option<usize>,
        cs: CharSet,
    ) -> bool {
        spec_in_usize_bounds(nc, min_chars, max_chars)
            && spec_in_usize_bounds(nb, min_bytes, max_bytes)
            && spec_utf8_realizable(cs, nc, nb)
    }

    /// Verus-verified exact string-schema intersection over UTF-8 `(char_len, byte_len, charset)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn intersect_str_bounds(
        cmin1: usize,
        cmax1: Option<usize>,
        bmin1: usize,
        bmax1: Option<usize>,
        cs1: CharSet,
        cmin2: usize,
        cmax2: Option<usize>,
        bmin2: usize,
        bmax2: Option<usize>,
        cs2: CharSet,
    ) -> (out: Option<StrBounds>)
        ensures
            out matches Some((cmin, cmax, bmin, bmax, cs)) ==> (
                cs.ascii_mask == (cs1.ascii_mask & cs2.ascii_mask)
                && cs.allow_non_ascii == (cs1.allow_non_ascii && cs2.allow_non_ascii)
                && (spec_charset_is_empty(cs) ==> (
                    cmin == 0 && bmin == 0 && cmax == Some(0usize) && bmax == Some(0usize)
                ))
            ),
            out matches Some((cmin, cmax, bmin, bmax, cs)) ==> (
                forall|nc: int, nb: int|
                    0 <= nc && nc <= (usize::MAX as int)
                    && 0 <= nb && nb <= (usize::MAX as int)
                    && spec_utf8_realizable(cs, nc, nb) ==> (
                        #[trigger] spec_in_str_bounds(nc, nb, cmin, cmax, bmin, bmax, cs)
                        <==> (spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                            && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2))
                    )
            ),
            out matches Some((cmin, cmax, bmin, bmax, cs)) ==> (
                exists|nc: int, nb: int|
                    0 <= nc && nc <= (usize::MAX as int)
                    && 0 <= nb && nb <= (usize::MAX as int)
                    && #[trigger] spec_in_str_bounds(nc, nb, cmin, cmax, bmin, bmax, cs)
            ),
            out.is_none() ==> (
                forall|nc: int, nb: int|
                    0 <= nc && nc <= (usize::MAX as int)
                    && 0 <= nb && nb <= (usize::MAX as int) ==> !(
                        #[trigger] spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                        && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2)
                        && spec_utf8_realizable(
                            CharSet {
                                ascii_mask: cs1.ascii_mask & cs2.ascii_mask,
                                allow_non_ascii: cs1.allow_non_ascii && cs2.allow_non_ascii,
                            },
                            nc,
                            nb,
                        )
                    )
            ),
    {
        let min_chars = if cmin1 >= cmin2 { cmin1 } else { cmin2 };
        let max_chars = min_opt(cmax1, cmax2);
        let min_bytes = if bmin1 >= bmin2 { bmin1 } else { bmin2 };
        let max_bytes = min_opt(bmax1, bmax2);
        let charset = cs1.intersect(cs2);
        let empty_chars = match max_chars {
            Some(mx) => min_chars > mx,
            None => false,
        };
        let empty_bytes = match max_bytes {
            Some(mx) => min_bytes > mx,
            None => false,
        };
        let is_empty_cs = charset.is_empty();
        let empty_alphabet = is_empty_cs && (min_chars > 0 || min_bytes > 0);
        let max_bytes_per_char: usize = if charset.allow_non_ascii { 4 } else { 1 };
        let min_bytes_per_char: usize =
            if charset.ascii_mask == 0 && charset.allow_non_ascii { 2 } else { 1 };
        let ceil_min_chars: usize = if max_bytes_per_char == 1 {
            min_bytes
        } else {
            (min_bytes / 4) + if min_bytes % 4 == 0 { 0 } else { 1 }
        };
        let eff_min_chars = if min_chars >= ceil_min_chars { min_chars } else { ceil_min_chars };
        let too_many_min_bytes = match max_chars {
            Some(mx) => min_bytes > mx.saturating_mul(max_bytes_per_char),
            None => false,
        };
        let max_bytes_limit: usize = match max_bytes {
            Some(mx) => mx,
            None => usize::MAX,
        };
        let too_few_max_bytes = eff_min_chars > max_bytes_limit / min_bytes_per_char;
        if empty_chars || empty_bytes || empty_alphabet || too_many_min_bytes || too_few_max_bytes {
            proof {
                assert forall|nc: int, nb: int|
                    0 <= nc && nc <= (usize::MAX as int)
                    && 0 <= nb && nb <= (usize::MAX as int)
                    implies !(
                        #[trigger] spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                        && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2)
                        && spec_utf8_realizable(charset, nc, nb)
                    )
                by {
                    if spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                        && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2)
                        && spec_utf8_realizable(charset, nc, nb)
                    {
                        assert(spec_le_opt(nc, max_chars));
                        assert(spec_le_opt(nb, max_bytes));
                        assert(nc >= min_chars as int);
                        assert(nb >= min_bytes as int);
                        if !is_empty_cs {
                            let min_bpc = min_bytes_per_char as int;
                            let max_bpc = max_bytes_per_char as int;
                            assert(nc * min_bpc <= nb && nb <= nc * max_bpc);
                            assert(nc >= ceil_min_chars as int);
                            assert(nc >= eff_min_chars as int);
                            if too_many_min_bytes {
                                match max_chars {
                                    Some(mx) => {
                                        assert(nc <= mx as int);
                                        assert(nb <= (mx as int) * max_bpc);
                                        assert(min_bytes as int <= nb);
                                        assert(false);
                                    }
                                    None => {
                                        assert(false);
                                    }
                                }
                            }
                            if too_few_max_bytes {
                                assert(nb <= max_bytes_limit as int);
                                assert((eff_min_chars as int) * min_bpc <= nb);
                                assert(false);
                            }
                        }
                    }
                };
            }
            None
        } else {
            let (out_max_chars, out_max_bytes) =
                if is_empty_cs { (Some(0usize), Some(0usize)) } else { (max_chars, max_bytes) };
            proof {
                assert forall|nc: int, nb: int|
                    0 <= nc && nc <= (usize::MAX as int)
                    && 0 <= nb && nb <= (usize::MAX as int)
                    && spec_utf8_realizable(charset, nc, nb)
                    implies (
                        #[trigger] spec_in_str_bounds(
                            nc, nb, min_chars, out_max_chars, min_bytes, out_max_bytes, charset
                        )
                        <==> (spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                            && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2))
                    )
                by {
                    assert(spec_le_opt(nc, max_chars) <==> (spec_le_opt(nc, cmax1) && spec_le_opt(nc, cmax2)));
                    assert(spec_le_opt(nb, max_bytes) <==> (spec_le_opt(nb, bmax1) && spec_le_opt(nb, bmax2)));
                    if is_empty_cs {
                        assert(nc == 0 && nb == 0);
                        assert(min_chars == 0 && min_bytes == 0);
                    } else {
                        assert(spec_utf8_realizable(cs1, nc, nb)) by {
                            assert(!spec_charset_is_empty(cs1));
                            if cs1.ascii_mask == 0 && cs1.allow_non_ascii {
                                let m2 = cs2.ascii_mask;
                                assert((0u128 & m2) == 0u128) by (bit_vector);
                                assert(charset.ascii_mask == 0);
                                assert forall|b: u8| b < 128 implies !spec_mask_has_bit(0u128, b) by {
                                    assert((0u128 & (1u128 << (b as u128))) == 0u128) by (bit_vector);
                                };
                                assert(charset.allow_non_ascii);
                            }
                            if !cs1.allow_non_ascii {
                                assert(!charset.allow_non_ascii);
                            }
                        };
                        assert(spec_utf8_realizable(cs2, nc, nb)) by {
                            assert(!spec_charset_is_empty(cs2));
                            if cs2.ascii_mask == 0 && cs2.allow_non_ascii {
                                let m1 = cs1.ascii_mask;
                                assert((m1 & 0u128) == 0u128) by (bit_vector);
                                assert(charset.ascii_mask == 0);
                                assert forall|b: u8| b < 128 implies !spec_mask_has_bit(0u128, b) by {
                                    assert((0u128 & (1u128 << (b as u128))) == 0u128) by (bit_vector);
                                };
                                assert(charset.allow_non_ascii);
                            }
                            if !cs2.allow_non_ascii {
                                assert(!charset.allow_non_ascii);
                            }
                        };
                    }
                };
                let witness: (int, int) = if is_empty_cs {
                    (0int, 0int)
                } else {
                    let w_nc: int = eff_min_chars as int;
                    let min_bpc: int = min_bytes_per_char as int;
                    let max_bpc: int = max_bytes_per_char as int;
                    if max_bytes_per_char == 1 {
                        assert((ceil_min_chars as int) * 1 >= min_bytes as int);
                        assert(w_nc * 1 >= min_bytes as int);
                    } else {
                        assert(max_bpc == 4);
                        assert((ceil_min_chars as int) * 4 >= min_bytes as int);
                        assert(w_nc * 4 >= min_bytes as int);
                    }
                    assert(min_bpc <= max_bpc);
                    let w_nb: int = if (min_bytes as int) >= w_nc * min_bpc {
                        min_bytes as int
                    } else {
                        w_nc * min_bpc
                    };
                    if min_bytes_per_char == 1 {
                        assert(w_nc * 1 <= w_nb);
                    } else {
                        assert(min_bpc == 2);
                        assert(w_nc * 2 <= w_nb);
                    }
                    assert(w_nc * min_bpc <= w_nb && w_nb <= w_nc * max_bpc);
                    assert(w_nb <= max_bytes_limit as int);
                    assert(0 <= w_nc && w_nc <= (usize::MAX as int));
                    assert(0 <= w_nb && w_nb <= (usize::MAX as int));
                    assert(spec_le_opt(w_nc, out_max_chars));
                    assert(spec_le_opt(w_nb, out_max_bytes));
                    (w_nc, w_nb)
                };
                assert(spec_in_str_bounds(
                    witness.0, witness.1, min_chars, out_max_chars, min_bytes, out_max_bytes, charset
                ));
            }
            let out = Some((min_chars, out_max_chars, min_bytes, out_max_bytes, charset));
            proof {
                match out {
                    Some((cmin, cmax, bmin, bmax, cs)) => {
                        assert(cmin == min_chars && cmax == out_max_chars && bmin == min_bytes
                            && bmax == out_max_bytes && cs == charset);
                    }
                    None => {}
                }
            }
            out
        }
    }

    /// Commutativity and idempotence of `usize` length-bound intersection semantics.
    pub proof fn lemma_usize_bounds_intersection_algebra(
        a1: usize,
        b1: Option<usize>,
        a2: usize,
        b2: Option<usize>,
        x: int,
    )
        ensures
            (spec_in_usize_bounds(x, a1, b1) && spec_in_usize_bounds(x, a2, b2))
                <==> (spec_in_usize_bounds(x, a2, b2) && spec_in_usize_bounds(x, a1, b1)),
            (spec_in_usize_bounds(x, a1, b1) && spec_in_usize_bounds(x, a1, b1))
                <==> spec_in_usize_bounds(x, a1, b1),
    {
    }

    /// Commutativity and idempotence of UTF-8 string-bound intersection semantics
    /// and underlying [`CharSet`] bitmask intersection.
    #[allow(clippy::too_many_arguments)]
    pub proof fn lemma_str_bounds_intersection_algebra(
        cmin1: usize,
        cmax1: Option<usize>,
        bmin1: usize,
        bmax1: Option<usize>,
        cs1: CharSet,
        cmin2: usize,
        cmax2: Option<usize>,
        bmin2: usize,
        bmax2: Option<usize>,
        cs2: CharSet,
        nc: int,
        nb: int,
    )
        ensures
            (cs1.ascii_mask & cs2.ascii_mask) == (cs2.ascii_mask & cs1.ascii_mask),
            (cs1.ascii_mask & cs1.ascii_mask) == cs1.ascii_mask,
            (spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                && spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2))
                <==> (spec_in_str_bounds(nc, nb, cmin2, cmax2, bmin2, bmax2, cs2)
                    && spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)),
            (spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1)
                && spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1))
                <==> spec_in_str_bounds(nc, nb, cmin1, cmax1, bmin1, bmax1, cs1),
    {
        let m1 = cs1.ascii_mask;
        let m2 = cs2.ascii_mask;
        assert((m1 & m2) == (m2 & m1)) by (bit_vector);
        assert((m1 & m1) == m1) by (bit_vector);
    }
}

fn intersect_str_closed_set(
    str_s: &Schema,
    str_opaque: bool,
    variants: &[&'static str],
    cs_opaque: bool,
) -> Schema {
    let common: Vec<&'static str> =
        variants.iter().copied().filter(|v| str_s.denotes_str(v)).collect();
    if common.is_empty() {
        Schema::Empty
    } else {
        Schema::ClosedSet { variants: common, opaque: str_opaque || cs_opaque }
    }
}

fn intersect_float64_bounds(a1: f64, b1: f64, a2: f64, b2: f64) -> Schema {
    if a1.is_nan() || b1.is_nan() || a2.is_nan() || b2.is_nan() {
        Schema::Empty
    } else {
        let min = a1.max(a2).max(f64::MIN);
        let max = b1.min(b2).min(f64::MAX);
        if min > max { Schema::Empty } else { Schema::FloatInterval { min, max } }
    }
}

fn intersect_float32_bounds(a1: f32, b1: f32, a2: f32, b2: f32) -> Schema {
    if a1.is_nan() || b1.is_nan() || a2.is_nan() || b2.is_nan() {
        Schema::Empty
    } else {
        let min = a1.max(a2).max(f32::MIN);
        let max = b1.min(b2).min(f32::MAX);
        if min > max { Schema::Empty } else { Schema::Float32Interval { min, max } }
    }
}

pub(crate) const fn int_schema_for(min: i128, max: i128, allows_zero: bool) -> Schema {
    if allows_zero {
        if min <= max { Schema::IntInterval { min, max } } else { Schema::Empty }
    } else {
        let lo = if min == 0 { 1 } else { min };
        let hi = if max == 0 { -1 } else { max };
        if lo > hi {
            Schema::Empty
        } else if lo < 0 && hi > 0 {
            Schema::NonZeroIntInterval { min: lo, max: hi }
        } else {
            Schema::IntInterval { min: lo, max: hi }
        }
    }
}

impl Schema {
    /// Exact intersection of two schemas (`self ∩ other`).
    ///
    /// Returns [`Schema::Empty`] whenever the two domains are provably disjoint.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn intersect(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Opaque, x) | (x, Self::Opaque) => x.clone(),
            (Self::IntInterval { min: a1, max: b1 }, Self::IntInterval { min: a2, max: b2 }) => {
                match intersect_int_interval(*a1, *b1, *a2, *b2) {
                    Some((min, max)) => Self::IntInterval { min, max },
                    None => Self::Empty,
                }
            }
            (
                Self::NonZeroIntInterval { min: a1, max: b1 },
                Self::NonZeroIntInterval { min: a2, max: b2 }
                | Self::IntInterval { min: a2, max: b2 },
            )
            | (
                Self::IntInterval { min: a1, max: b1 },
                Self::NonZeroIntInterval { min: a2, max: b2 },
            ) => int_schema_for((*a1).max(*a2), (*b1).min(*b2), false),
            (
                Self::FloatInterval { min: a1, max: b1 },
                Self::FloatInterval { min: a2, max: b2 },
            ) => intersect_float64_bounds(*a1, *b1, *a2, *b2),
            (
                Self::Float32Interval { min: a1, max: b1 },
                Self::Float32Interval { min: a2, max: b2 },
            ) => intersect_float32_bounds(*a1, *b1, *a2, *b2),
            (
                Self::Float32Interval { min: a1, max: b1 },
                Self::FloatInterval { min: a2, max: b2 },
            )
            | (
                Self::FloatInterval { min: a2, max: b2 },
                Self::Float32Interval { min: a1, max: b1 },
            ) => {
                if a2.is_nan() || b2.is_nan() {
                    Self::Empty
                } else {
                    let (a2_32, b2_32) = crate::boundary::float::f32_inward_bounds(*a2, *b2);
                    intersect_float32_bounds(*a1, *b1, a2_32, b2_32)
                }
            }
            (
                Self::Str {
                    min_chars: cmin1,
                    max_chars: cmax1,
                    min_bytes: bmin1,
                    max_bytes: bmax1,
                    charset: cs1,
                    opaque: op1,
                },
                Self::Str {
                    min_chars: cmin2,
                    max_chars: cmax2,
                    min_bytes: bmin2,
                    max_bytes: bmax2,
                    charset: cs2,
                    opaque: op2,
                },
            ) => match intersect_str_bounds(
                *cmin1, *cmax1, *bmin1, *bmax1, *cs1, *cmin2, *cmax2, *bmin2, *bmax2, *cs2,
            ) {
                Some((min_chars, max_chars, min_bytes, max_bytes, charset)) => Self::Str {
                    min_chars,
                    max_chars,
                    min_bytes,
                    max_bytes,
                    charset,
                    opaque: *op1 || *op2,
                },
                None => Self::Empty,
            },
            (
                Self::ClosedSet { variants: v1, opaque: op1 },
                Self::ClosedSet { variants: v2, opaque: op2 },
            ) => {
                let common: Vec<&'static str> =
                    v1.iter().copied().filter(|v| v2.contains(v)).collect();
                if common.is_empty() {
                    Self::Empty
                } else {
                    Self::ClosedSet { variants: common, opaque: *op1 || *op2 }
                }
            }
            (
                str_s @ Self::Str { opaque: str_op, .. },
                Self::ClosedSet { variants, opaque: cs_op },
            )
            | (
                Self::ClosedSet { variants, opaque: cs_op },
                str_s @ Self::Str { opaque: str_op, .. },
            ) => intersect_str_closed_set(str_s, *str_op, variants, *cs_op),
            (
                Self::Seq { min_items: a1, max_items: b1, unique_items: u1 },
                Self::Seq { min_items: a2, max_items: b2, unique_items: u2 },
            ) => match intersect_usize_bounds(*a1, *b1, *a2, *b2) {
                Some((min_items, max_items)) => {
                    Self::Seq { min_items, max_items, unique_items: *u1 || *u2 }
                }
                None => Self::Empty,
            },
            (
                Self::Map { min_entries: a1, max_entries: b1 },
                Self::Map { min_entries: a2, max_entries: b2 },
            ) => match intersect_usize_bounds(*a1, *b1, *a2, *b2) {
                Some((min_entries, max_entries)) => Self::Map { min_entries, max_entries },
                None => Self::Empty,
            },
            _ => Self::Empty,
        }
    }

    /// Denotation oracle for integer schemas.
    #[must_use]
    pub fn denotes_i128(&self, value: i128) -> bool {
        match *self {
            Self::IntInterval { min, max } => value >= min && value <= max,
            Self::NonZeroIntInterval { min, max } => value >= min && value <= max && value != 0,
            _ => false,
        }
    }

    /// Denotation oracle for finite float schemas.
    ///
    /// For `Float32Interval` this checks numeric bounds only. For example,
    /// `0.1_f64` lies in `[0, 1]`, but no `f32` equals it. Mixed intersections
    /// retain only representable values, so test their membership law with
    /// values widened from `f32`.
    #[must_use]
    pub fn denotes_f64(&self, value: f64) -> bool {
        value.is_finite()
            && match self {
                Self::FloatInterval { min, max } => value >= *min && value <= *max,
                Self::Float32Interval { min, max } => {
                    value >= f64::from(*min) && value <= f64::from(*max)
                }
                _ => false,
            }
    }

    /// Denotation oracle for string and closed-set schemas.
    #[must_use]
    pub fn denotes_str(&self, value: &str) -> bool {
        match self {
            Self::Str { min_chars, max_chars, min_bytes, max_bytes, charset, .. } => {
                let bytes = value.len();
                if bytes < *min_bytes || max_bytes.is_some_and(|mx| bytes > mx) {
                    return false;
                }
                let chars = value.chars().count();
                if chars < *min_chars || max_chars.is_some_and(|mx| chars > mx) {
                    return false;
                }
                value.chars().all(|ch| charset.contains(ch))
            }
            Self::ClosedSet { variants, .. } => variants.contains(&value),
            _ => false,
        }
    }

    /// Build a canonical [`Schema::ClosedSet`] from any [`ClosedSet`] enum.
    #[must_use]
    pub fn of_closed_set<C: ClosedSet>() -> Self {
        Self::ClosedSet {
            variants: C::members().iter().map(|m| m.as_str()).collect(),
            opaque: false,
        }
    }
}

/// Endpoint trimming policy carried in [`StrSampleHint`] so constructive
/// generators match `Trim` (Unicode whitespace) versus `TrimAscii` (ASCII
/// whitespace) exactly.
#[cfg(any(test, feature = "proptest"))]
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StrTrimMode {
    /// Endpoints may include whitespace.
    #[default]
    None,
    /// Endpoints must not be Unicode whitespace (`char::is_whitespace`).
    Unicode,
    /// Endpoints must not be ASCII whitespace (`char::is_ascii_whitespace`).
    Ascii,
}

/// Constructive sampling hints complementing [`Schema::Str`] for
/// [`crate::boundary::testing::RefinedSample`] so `NormalRelativePath`,
/// `LenBytesEither`, non-ASCII `CharLiteral`, and trim postcondition predicates
/// sample with zero rejections.
#[cfg(any(test, feature = "proptest"))]
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StrSampleHint {
    /// Whether the predicate requires [`NormalRelativePath`].
    pub is_normal_relative_path: bool,
    /// Allowed discrete UTF-8 byte lengths when constrained by [`LenBytesEither`].
    pub discrete_byte_lens: Option<Vec<usize>>,
    /// Exact non-ASCII literal characters allowed when constrained by [`CharLiteral`].
    pub non_ascii_literals: Option<Vec<char>>,
    /// Endpoint trimming requirement carried by [`IsTrimmed`] or [`IsAsciiTrimmed`].
    pub trim_mode: StrTrimMode,
    /// Whether the predicate requires Unicode NFC normalization ([`IsNfc`]).
    #[cfg(feature = "unicode")]
    pub require_nfc: bool,
}

#[cfg(any(test, feature = "proptest"))]
fn non_ascii_literal_opt(c: char) -> Option<Vec<char>> {
    (!c.is_ascii()).then(|| alloc::vec![c])
}

#[cfg(any(test, feature = "proptest"))]
fn union_char_opt(a: Option<Vec<char>>, b: Option<Vec<char>>) -> Option<Vec<char>> {
    match (a, b) {
        (Some(mut xs), Some(ys)) => {
            for c in ys {
                if !xs.contains(&c) {
                    xs.push(c);
                }
            }
            Some(xs)
        }
        (Some(xs), None) | (None, Some(xs)) => Some(xs),
        (None, None) => None,
    }
}

#[cfg(any(test, feature = "proptest"))]
fn union_non_ascii_literals(
    a_allow_non_ascii: bool,
    a_lits: Option<Vec<char>>,
    b_allow_non_ascii: bool,
    b_lits: Option<Vec<char>>,
) -> Option<Vec<char>> {
    if (a_allow_non_ascii && a_lits.is_none()) || (b_allow_non_ascii && b_lits.is_none()) {
        return None;
    }
    union_char_opt(a_lits, b_lits)
}

#[cfg(any(test, feature = "proptest"))]
fn intersect_usize_opt(a: Option<Vec<usize>>, b: Option<Vec<usize>>) -> Option<Vec<usize>> {
    match (a, b) {
        (Some(xs), Some(ys)) => Some(xs.into_iter().filter(|x| ys.contains(x)).collect()),
        (Some(xs), None) | (None, Some(xs)) => Some(xs),
        (None, None) => None,
    }
}

#[cfg(any(test, feature = "proptest"))]
fn intersect_char_opt(a: Option<Vec<char>>, b: Option<Vec<char>>) -> Option<Vec<char>> {
    match (a, b) {
        (Some(xs), Some(ys)) => Some(xs.into_iter().filter(|x| ys.contains(x)).collect()),
        (Some(xs), None) | (None, Some(xs)) => Some(xs),
        (None, None) => None,
    }
}

#[cfg(any(test, feature = "proptest"))]
const fn combine_trim_mode(a: StrTrimMode, b: StrTrimMode) -> StrTrimMode {
    match (a, b) {
        (StrTrimMode::Unicode, _) | (_, StrTrimMode::Unicode) => StrTrimMode::Unicode,
        (StrTrimMode::Ascii, _) | (_, StrTrimMode::Ascii) => StrTrimMode::Ascii,
        (StrTrimMode::None, StrTrimMode::None) => StrTrimMode::None,
    }
}

/// Intersect two constructive string sampling hints.
#[cfg(any(test, feature = "proptest"))]
#[doc(hidden)]
#[must_use]
pub fn intersect_str_sample_hints(a: StrSampleHint, b: StrSampleHint) -> StrSampleHint {
    StrSampleHint {
        is_normal_relative_path: a.is_normal_relative_path || b.is_normal_relative_path,
        discrete_byte_lens: intersect_usize_opt(a.discrete_byte_lens, b.discrete_byte_lens),
        non_ascii_literals: intersect_char_opt(a.non_ascii_literals, b.non_ascii_literals),
        trim_mode: combine_trim_mode(a.trim_mode, b.trim_mode),
        #[cfg(feature = "unicode")]
        require_nfc: a.require_nfc || b.require_nfc,
    }
}

/// Maps a built-in [`CharPredicate`] to its canonical [`CharSet`].
pub trait CharSetOf: CharPredicate {
    /// Admissible character set (exact when [`Self::IS_EXACT`] is `true`, sound
    /// over-approximation when `false`).
    const CHAR_SET: CharSet;

    /// `true` iff [`Self::CHAR_SET`] denotes the exact same character set as
    /// [`CharPredicate::test`]. Non-ASCII [`CharLiteral`] over-approximates to
    /// `allow_non_ascii = true`, so its `IS_EXACT` is `false`.
    const IS_EXACT: bool = true;

    /// Non-ASCII literal characters admitted by this predicate, if bounded to a
    /// finite literal set.
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    #[must_use]
    fn __non_ascii_literals() -> Option<Vec<char>> {
        None
    }
}

impl CharSetOf for AsciiUppercase {
    const CHAR_SET: CharSet = CharSet::ASCII_UPPERCASE;
}
impl CharSetOf for AsciiLowercase {
    const CHAR_SET: CharSet = CharSet::ASCII_LOWERCASE;
}
impl CharSetOf for AsciiDigit {
    const CHAR_SET: CharSet = CharSet::ASCII_DIGIT;
}
impl CharSetOf for AsciiAlphabetic {
    const CHAR_SET: CharSet = CharSet::ASCII_ALPHABETIC;
}
impl CharSetOf for AsciiAlphanumeric {
    const CHAR_SET: CharSet = CharSet::ASCII_ALPHANUMERIC;
}
impl CharSetOf for AsciiHexDigit {
    const CHAR_SET: CharSet = CharSet::ASCII_HEX_DIGIT;
}
impl CharSetOf for AsciiHexLower {
    const CHAR_SET: CharSet = CharSet::ASCII_HEX_LOWER;
}
impl CharSetOf for AsciiHexUpper {
    const CHAR_SET: CharSet = CharSet::ASCII_HEX_UPPER;
}
impl CharSetOf for PrintableLineChar {
    const CHAR_SET: CharSet = CharSet::PRINTABLE_LINE;
}
impl<const C: char> CharSetOf for CharLiteral<C> {
    const CHAR_SET: CharSet = CharSet::literal(C);
    const IS_EXACT: bool = C.is_ascii();

    #[cfg(any(test, feature = "proptest"))]
    fn __non_ascii_literals() -> Option<Vec<char>> {
        non_ascii_literal_opt(C)
    }
}
impl<const B: u8> CharSetOf for AsciiByte<B> {
    const CHAR_SET: CharSet = {
        let () = <AsciiByteGate<B> as crate::kernel::Gate>::VALID;
        CharSet { ascii_mask: 1u128 << B, allow_non_ascii: false }
    };
}
impl<A: CharSetOf, B: CharSetOf> CharSetOf for CharOr<A, B> {
    const CHAR_SET: CharSet = A::CHAR_SET.union(B::CHAR_SET);
    const IS_EXACT: bool = A::IS_EXACT && B::IS_EXACT;

    #[cfg(any(test, feature = "proptest"))]
    fn __non_ascii_literals() -> Option<Vec<char>> {
        union_non_ascii_literals(
            A::CHAR_SET.allow_non_ascii,
            A::__non_ascii_literals(),
            B::CHAR_SET.allow_non_ascii,
            B::__non_ascii_literals(),
        )
    }
}

/// Maps a pure `Predicate<str>` to its canonical [`Schema`].
pub trait StrSchemaOf {
    /// Compute the canonical [`Schema`] for this string predicate.
    fn str_schema() -> Schema;

    /// Constructive sampling hint for [`crate::boundary::testing::RefinedSample`].
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    #[must_use]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint::default()
    }
}

/// Selects the sampling hint of a predicate that may not implement
/// [`StrSchemaOf`]. The expansion knows the concrete type. The inherent method
/// comes before the one behind `Deref`. The name `__verin_sample_hint` is
/// reserved: a trait of the caller that gives every type a method with this
/// name that takes `self` by value would come first.
#[cfg(any(test, feature = "proptest"))]
#[doc(hidden)]
pub struct PredicateHint<P>(DefaultHint<P>);

#[cfg(any(test, feature = "proptest"))]
#[doc(hidden)]
pub struct DefaultHint<P>(core::marker::PhantomData<P>);

#[cfg(any(test, feature = "proptest"))]
impl<P> PredicateHint<P> {
    /// Select the hint of this predicate.
    pub const SELECT: Self = Self(DefaultHint(core::marker::PhantomData));
}

#[cfg(any(test, feature = "proptest"))]
impl<P: StrSchemaOf> PredicateHint<P> {
    /// The hint that the predicate declares.
    #[must_use]
    pub fn __verin_sample_hint(&self) -> StrSampleHint {
        P::__str_sample_hint()
    }
}

#[cfg(any(test, feature = "proptest"))]
impl<P> core::ops::Deref for PredicateHint<P> {
    type Target = DefaultHint<P>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(any(test, feature = "proptest"))]
impl<P> DefaultHint<P> {
    /// No hint, for a predicate that does not describe its strings.
    #[must_use]
    pub fn __verin_sample_hint(&self) -> StrSampleHint {
        StrSampleHint::default()
    }
}

impl<const MIN: usize, const MAX: usize> StrSchemaOf for LenChars<MIN, MAX> {
    fn str_schema() -> Schema {
        force_gate::<LenGate<MIN, MAX>>();
        Schema::Str {
            min_chars: MIN,
            max_chars: Some(MAX),
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: false,
        }
    }
}

impl<const MIN: usize, const MAX: usize> StrSchemaOf for LenBytes<MIN, MAX> {
    fn str_schema() -> Schema {
        force_gate::<LenGate<MIN, MAX>>();
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: MIN,
            max_bytes: Some(MAX),
            charset: CharSet::ANY,
            opaque: false,
        }
    }
}

impl<const A: usize, const B: usize> StrSchemaOf for LenBytesEither<A, B> {
    fn str_schema() -> Schema {
        force_gate::<LenEitherGate<A, B>>();
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: A.min(B),
            max_bytes: Some(A.max(B)),
            charset: CharSet::ANY,
            opaque: true,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        force_gate::<LenEitherGate<A, B>>();
        StrSampleHint { discrete_byte_lens: Some(alloc::vec![A, B]), ..StrSampleHint::default() }
    }
}

impl StrSchemaOf for NonEmpty {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 1,
            max_chars: None,
            min_bytes: 1,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: false,
        }
    }
}

impl<C: CharSetOf> StrSchemaOf for EachChar<C> {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: C::CHAR_SET,
            opaque: !C::IS_EXACT,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint { non_ascii_literals: C::__non_ascii_literals(), ..StrSampleHint::default() }
    }
}

impl StrSchemaOf for NormalRelativePath {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 1,
            max_chars: None,
            min_bytes: 1,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: true,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint { is_normal_relative_path: true, ..StrSampleHint::default() }
    }
}

impl StrSchemaOf for IsTrimmed {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: true,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint { trim_mode: StrTrimMode::Unicode, ..StrSampleHint::default() }
    }
}

impl StrSchemaOf for IsAsciiTrimmed {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: true,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint { trim_mode: StrTrimMode::Ascii, ..StrSampleHint::default() }
    }
}

impl StrSchemaOf for IsAsciiUppercase {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet {
                ascii_mask: CharSet::ANY.ascii_mask & !CharSet::ASCII_LOWERCASE.ascii_mask,
                allow_non_ascii: true,
            },
            opaque: false,
        }
    }
}

impl StrSchemaOf for IsAsciiLowercase {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet {
                ascii_mask: CharSet::ANY.ascii_mask & !CharSet::ASCII_UPPERCASE.ascii_mask,
                allow_non_ascii: true,
            },
            opaque: false,
        }
    }
}

impl<L: StrSchemaOf, R: StrSchemaOf> StrSchemaOf for And<L, R> {
    fn str_schema() -> Schema {
        L::str_schema().intersect(&R::str_schema())
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        intersect_str_sample_hints(L::__str_sample_hint(), R::__str_sample_hint())
    }
}

/// Maps a carried predicate `P` over raw carrier `T` to its canonical [`Schema`].
pub trait PredicateSchema<T: ?Sized> {
    /// Compute the canonical [`Schema`] for `Self` on `T`.
    fn schema() -> Schema;

    /// Constructive sampling hint for [`crate::boundary::testing::RefinedSample`].
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    #[must_use]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint::default()
    }

    /// Whether `RefinedSample` for `Vec<T>` must use the constructive distinct
    /// sampling strategy (`Distinct` or `DistinctBy`). Kept separate from
    /// `Schema::Seq::unique_items` because `DistinctBy` projects keys that may
    /// disagree with JSON value equality.
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    const __VEC_REQUIRES_DISTINCT: bool = false;

    /// Number of key projections. Ordinary distinctness adds no projection.
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    const __VEC_PROJECTIONS: u8 = 0;

    /// Incremental uniqueness check for [`crate::boundary::testing::RefinedSample`]
    /// on `Vec<T>` predicates: returns `true` when appending the last item to an
    /// already-distinct prefix preserves the predicate's uniqueness invariant.
    #[cfg(any(test, feature = "proptest"))]
    #[doc(hidden)]
    #[must_use]
    fn __vec_last_is_fresh(_items: &T) -> bool {
        true
    }
}

impl<T: Numeric, const MIN: i128, const MAX: i128> PredicateSchema<T> for Within<MIN, MAX> {
    fn schema() -> Schema {
        force_gate::<WithinGate<T, MIN, MAX>>();
        int_schema_for(MIN, MAX, T::ALLOWS_ZERO)
    }
}

impl<T: Numeric, const MIN: i128> PredicateSchema<T> for AtLeast<MIN> {
    fn schema() -> Schema {
        force_gate::<AtLeastGate<T, MIN>>();
        int_schema_for(MIN, T::MAX_I128, T::ALLOWS_ZERO)
    }
}

impl<T: Numeric, const MAX: i128> PredicateSchema<T> for AtMost<MAX> {
    fn schema() -> Schema {
        force_gate::<AtMostGate<T, MAX>>();
        int_schema_for(T::MIN_I128, MAX, T::ALLOWS_ZERO)
    }
}

impl<const N: usize> PredicateSchema<usize> for IndexBelow<N> {
    fn schema() -> Schema {
        force_gate::<IndexGate<N>>();
        Schema::IntInterval { min: 0, max: (N - 1) as i128 }
    }
}

fn float_finite_schema(is_f32: bool) -> Schema {
    if is_f32 {
        Schema::Float32Interval { min: f32::MIN, max: f32::MAX }
    } else {
        Schema::FloatInterval { min: f64::MIN, max: f64::MAX }
    }
}

fn float_range_schema(is_f32: bool, raw_min: f64, raw_max: f64) -> Schema {
    if is_f32 {
        let (min, max) = crate::boundary::float::f32_inward_bounds(raw_min, raw_max);
        Schema::Float32Interval { min, max }
    } else {
        Schema::FloatInterval { min: raw_min, max: raw_max }
    }
}

impl<T: FloatCarrier> PredicateSchema<T> for Finite {
    fn schema() -> Schema {
        float_finite_schema(T::IS_F32)
    }
}

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> PredicateSchema<T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    fn schema() -> Schema {
        force_gate::<FloatCarrierRangeGate<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>>();
        float_range_schema(
            T::IS_F32,
            crate::boundary::float::FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MIN_F64,
            crate::boundary::float::FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MAX_F64,
        )
    }
}

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> PredicateSchema<Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    fn schema() -> Schema {
        force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
        Schema::Opaque
    }
}

impl<const MIN_NANOS: u128> PredicateSchema<Duration> for DurationAtLeast<MIN_NANOS> {
    fn schema() -> Schema {
        force_gate::<DurationBoundGate<MIN_NANOS>>();
        Schema::Opaque
    }
}

impl<const MAX_NANOS: u128> PredicateSchema<Duration> for DurationAtMost<MAX_NANOS> {
    fn schema() -> Schema {
        force_gate::<DurationBoundGate<MAX_NANOS>>();
        Schema::Opaque
    }
}

impl<P: StrSchemaOf> PredicateSchema<String> for StrRule<P> {
    fn schema() -> Schema {
        P::str_schema()
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        P::__str_sample_hint()
    }
}

impl<T, const MIN: usize, const MAX: usize> PredicateSchema<Vec<T>> for LenItems<MIN, MAX> {
    fn schema() -> Schema {
        force_gate::<LenGate<MIN, MAX>>();
        Schema::Seq { min_items: MIN, max_items: Some(MAX), unique_items: false }
    }
}

impl<T: Ord> PredicateSchema<Vec<T>> for Distinct {
    fn schema() -> Schema {
        Schema::Seq { min_items: 0, max_items: None, unique_items: true }
    }

    #[cfg(any(test, feature = "proptest"))]
    const __VEC_REQUIRES_DISTINCT: bool = true;

    #[cfg(any(test, feature = "proptest"))]
    fn __vec_last_is_fresh(items: &Vec<T>) -> bool {
        items.split_last().is_none_or(|(last, rest)| !rest.contains(last))
    }
}

impl<T, C: DistinctChecker<T>> PredicateSchema<Vec<T>> for DistinctBy<C> {
    fn schema() -> Schema {
        Schema::Seq { min_items: 0, max_items: None, unique_items: false }
    }

    #[cfg(any(test, feature = "proptest"))]
    const __VEC_REQUIRES_DISTINCT: bool = true;
    #[cfg(any(test, feature = "proptest"))]
    const __VEC_PROJECTIONS: u8 = 1;

    #[cfg(any(test, feature = "proptest"))]
    fn __vec_last_is_fresh(items: &Vec<T>) -> bool {
        C::check_distinct_last(items.as_slice()).is_ok()
    }
}

#[cfg(feature = "decimal")]
impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    PredicateSchema<Decimal> for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    fn schema() -> Schema {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        Schema::Opaque
    }
}

#[cfg(feature = "decimal")]
impl<const MAX_SCALE: u32> PredicateSchema<Decimal> for DecimalMaxScale<MAX_SCALE> {
    fn schema() -> Schema {
        force_gate::<DecimalScaleGate<MAX_SCALE>>();
        Schema::Opaque
    }
}

#[cfg(feature = "url")]
impl PredicateSchema<Url> for HttpUrl {
    fn schema() -> Schema {
        Schema::Str {
            min_chars: 1,
            max_chars: Some(HTTP_URL_MAX_LEN),
            min_bytes: 1,
            max_bytes: Some(HTTP_URL_MAX_LEN),
            charset: CharSet::ANY,
            opaque: true,
        }
    }
}

#[cfg(feature = "uuid")]
impl<const V: u8> PredicateSchema<Uuid> for UuidVersion<V> {
    fn schema() -> Schema {
        force_gate::<UuidVersionGate<V>>();
        Schema::Str {
            min_chars: UUID_STR_LEN,
            max_chars: Some(UUID_STR_LEN),
            min_bytes: UUID_STR_LEN,
            max_bytes: Some(UUID_STR_LEN),
            charset: CharSet::ASCII_HEX_DIGIT.union(CharSet::literal('-')),
            opaque: true,
        }
    }
}

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32, const MAX_DAYS: i32> PredicateSchema<NaiveDate>
    for DateInRange<MIN_DAYS, MAX_DAYS>
{
    fn schema() -> Schema {
        force_gate::<DateRangeGate<MIN_DAYS, MAX_DAYS>>();
        Schema::Opaque
    }
}

#[cfg(feature = "chrono")]
impl<const MIN_DAYS: i32> PredicateSchema<NaiveDate> for DateAtLeast<MIN_DAYS> {
    fn schema() -> Schema {
        force_gate::<DateBoundGate<MIN_DAYS>>();
        Schema::Opaque
    }
}

#[cfg(feature = "chrono")]
impl<const MAX_DAYS: i32> PredicateSchema<NaiveDate> for DateAtMost<MAX_DAYS> {
    fn schema() -> Schema {
        force_gate::<DateBoundGate<MAX_DAYS>>();
        Schema::Opaque
    }
}

#[cfg(feature = "regex")]
impl<P: RegexPattern> StrSchemaOf for MatchesRegex<P> {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: true,
        }
    }
}

#[cfg(feature = "unicode")]
impl StrSchemaOf for IsNfc {
    fn str_schema() -> Schema {
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: 0,
            max_bytes: None,
            charset: CharSet::ANY,
            opaque: true,
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        StrSampleHint { require_nfc: true, ..StrSampleHint::default() }
    }
}

impl<K, V, const MIN: usize, const MAX: usize> PredicateSchema<BTreeMap<K, V>>
    for LenEntries<MIN, MAX>
{
    fn schema() -> Schema {
        force_gate::<LenGate<MIN, MAX>>();
        Schema::Map { min_entries: MIN, max_entries: Some(MAX) }
    }
}

impl<T: ?Sized, L: PredicateSchema<T>, R: PredicateSchema<T>> PredicateSchema<T> for And<L, R> {
    fn schema() -> Schema {
        L::schema().intersect(&R::schema())
    }

    #[cfg(any(test, feature = "proptest"))]
    fn __str_sample_hint() -> StrSampleHint {
        intersect_str_sample_hints(L::__str_sample_hint(), R::__str_sample_hint())
    }

    #[cfg(any(test, feature = "proptest"))]
    const __VEC_REQUIRES_DISTINCT: bool = L::__VEC_REQUIRES_DISTINCT || R::__VEC_REQUIRES_DISTINCT;
    #[cfg(any(test, feature = "proptest"))]
    const __VEC_PROJECTIONS: u8 = L::__VEC_PROJECTIONS.saturating_add(R::__VEC_PROJECTIONS);

    #[cfg(any(test, feature = "proptest"))]
    fn __vec_last_is_fresh(items: &T) -> bool {
        L::__vec_last_is_fresh(items) && R::__vec_last_is_fresh(items)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod check {
        use crate::{FloatInRange, Predicate, PredicateSchema, Schema};

        #[test]
        fn excludes_outward_neighbors_of_seven_and_eight_tenths() {
            type Range = FloatInRange<7, 10, 8, 10>;
            let min = 0.7_f32.next_up();
            let max = 0.8_f32.next_down();
            assert_eq!(
                <Range as PredicateSchema<f32>>::schema(),
                Schema::Float32Interval { min, max }
            );
            for (x, inside) in
                [(min.next_down(), false), (min, true), (max, true), (max.next_up(), false)]
            {
                assert_eq!(Range::check(&x).is_ok(), inside);
            }
        }
    }

    mod min_opt {
        use super::super::min_opt;

        #[test]
        fn returns_tighter_present_bound() {
            assert_eq!(min_opt(None, None), None);
            assert_eq!(min_opt(Some(5), None), Some(5));
            assert_eq!(min_opt(None, Some(7)), Some(7));
            assert_eq!(min_opt(Some(3), Some(9)), Some(3));
            assert_eq!(min_opt(Some(9), Some(3)), Some(3));
            assert_eq!(min_opt(Some(4), Some(4)), Some(4));
        }
    }

    mod mask_range {
        use super::super::mask_range;

        #[test]
        fn handles_empty_singleton_full_and_ascii_ranges() {
            assert_eq!(mask_range(5, 4), 0);
            assert_eq!(mask_range(0, 0), 1);
            assert_eq!(mask_range(127, 127), 1u128 << 127);
            assert_eq!(mask_range(0, 127), u128::MAX);
            assert_eq!(mask_range(0, 128), u128::MAX);
            assert_eq!(mask_range(0, 255), u128::MAX);
            assert_eq!(mask_range(127, 255), 1u128 << 127);
            assert_eq!(mask_range(128, 255), 0);

            let digits = mask_range(b'0', b'9');
            for b in 0u8..128 {
                let expected = b.is_ascii_digit();
                assert_eq!((digits & (1u128 << b)) != 0, expected);
            }
        }
    }

    mod char_set {
        mod literal {
            use super::super::super::CharSet;

            #[test]
            fn distinguishes_ascii_and_non_ascii_boundaries() {
                let nul = CharSet::literal('\0');
                assert_eq!(nul, CharSet { ascii_mask: 1, allow_non_ascii: false });

                let del = CharSet::literal('\x7f');
                assert_eq!(del, CharSet { ascii_mask: 1u128 << 127, allow_non_ascii: false });

                let non_ascii_first = CharSet::literal('\u{80}');
                assert_eq!(non_ascii_first, CharSet { ascii_mask: 0, allow_non_ascii: true });

                let accented = CharSet::literal('é');
                assert_eq!(accented, CharSet { ascii_mask: 0, allow_non_ascii: true });
            }
        }

        mod union {
            use super::super::super::CharSet;

            #[test]
            fn combines_ascii_masks_and_all_non_ascii_flag_pairs() {
                let d_or_u = CharSet::ASCII_DIGIT.union(CharSet::ASCII_UPPERCASE);
                assert_eq!(
                    d_or_u.ascii_mask,
                    CharSet::ASCII_DIGIT.ascii_mask | CharSet::ASCII_UPPERCASE.ascii_mask
                );
                assert!(!d_or_u.allow_non_ascii);

                let left_non_ascii = CharSet::ANY.union(CharSet::ASCII_DIGIT);
                assert!(left_non_ascii.allow_non_ascii);
                assert_eq!(left_non_ascii.ascii_mask, u128::MAX);

                let right_non_ascii = CharSet::ASCII_DIGIT.union(CharSet::literal('é'));
                assert!(right_non_ascii.allow_non_ascii);
                assert_eq!(right_non_ascii.ascii_mask, CharSet::ASCII_DIGIT.ascii_mask);

                let both_non_ascii = CharSet::literal('é').union(CharSet::ANY);
                assert!(both_non_ascii.allow_non_ascii);
            }
        }

        mod intersect {
            use super::super::super::CharSet;

            #[test]
            fn intersects_ascii_masks_and_all_non_ascii_flag_pairs() {
                let hex_digits = CharSet::ASCII_HEX_LOWER.intersect(CharSet::ASCII_HEX_UPPER);
                assert_eq!(hex_digits, CharSet::ASCII_DIGIT);

                let disjoint = CharSet::ASCII_DIGIT.intersect(CharSet::ASCII_UPPERCASE);
                assert_eq!(disjoint, CharSet::EMPTY);

                let left_false = CharSet::ASCII_DIGIT.intersect(CharSet::ANY);
                assert_eq!(left_false, CharSet::ASCII_DIGIT);

                let right_false = CharSet::ANY.intersect(CharSet::ASCII_DIGIT);
                assert_eq!(right_false, CharSet::ASCII_DIGIT);

                let both_true = CharSet::ANY.intersect(CharSet::literal('é'));
                assert_eq!(both_true, CharSet { ascii_mask: 0, allow_non_ascii: true });
            }
        }

        mod is_empty {
            use super::super::super::CharSet;

            #[test]
            fn true_only_when_mask_zero_and_non_ascii_disallowed() {
                assert!(CharSet::EMPTY.is_empty());
                assert!(!CharSet { ascii_mask: 0, allow_non_ascii: true }.is_empty());
                assert!(!CharSet::ASCII_DIGIT.is_empty());
                assert!(!CharSet::ANY.is_empty());
            }
        }

        mod contains {
            use super::super::super::CharSet;

            #[test]
            fn checks_ascii_bits_and_non_ascii_flag_at_boundaries() {
                assert!(CharSet::ASCII_DIGIT.contains('0'));
                assert!(CharSet::ASCII_DIGIT.contains('9'));
                assert!(!CharSet::ASCII_DIGIT.contains('a'));
                assert!(!CharSet::ASCII_DIGIT.contains('\x7f'));
                assert!(!CharSet::ASCII_DIGIT.contains('\u{80}'));
                assert!(!CharSet::ASCII_DIGIT.contains('é'));

                assert!(CharSet::ANY.contains('\0'));
                assert!(CharSet::ANY.contains('\x7f'));
                assert!(CharSet::ANY.contains('\u{80}'));
                assert!(CharSet::ANY.contains('é'));
            }
        }

        mod ascii_chars {
            use alloc::vec;

            use super::super::super::CharSet;

            #[test]
            fn enumerates_set_ascii_bits_in_ascending_order() {
                assert_eq!(CharSet::EMPTY.ascii_chars(), [] as [char; 0]);
                assert_eq!(
                    CharSet::literal('c').union(CharSet::literal('a')).ascii_chars(),
                    vec!['a', 'c']
                );
                let all = CharSet::ANY.ascii_chars();
                assert_eq!(all.len(), 128);
                assert_eq!(all[0], '\0');
                assert_eq!(all[127], '\x7f');
            }
        }

        mod to_regex_pattern {
            use super::super::super::CharSet;

            #[test]
            fn returns_none_for_empty_and_any_and_renders_positive_and_negated_classes() {
                let abc =
                    CharSet::literal('a').union(CharSet::literal('b')).union(CharSet::literal('c'));
                assert_eq!(abc.to_regex_pattern().as_deref(), Some("^[a-c]*$"));
                assert_eq!(CharSet::ANY.to_regex_pattern(), None);
                assert_eq!(CharSet::EMPTY.to_regex_pattern(), None);
                assert_eq!(
                    CharSet::literal('é').to_regex_pattern().as_deref(),
                    Some("^[^\0-\x7f]*$")
                );
                assert_eq!(
                    CharSet::literal('a')
                        .union(CharSet::literal('é'))
                        .to_regex_pattern()
                        .as_deref(),
                    Some("^[^\0-`b-\x7f]*$")
                );
                assert_eq!(
                    CharSet { ascii_mask: u128::MAX ^ (1u128 << b'z'), allow_non_ascii: true }
                        .to_regex_pattern()
                        .as_deref(),
                    Some("^[^z]*$")
                );

                assert_eq!(CharSet::literal('a').to_regex_pattern().as_deref(), Some("^[a]*$"));
                assert_eq!(
                    CharSet::literal('a')
                        .union(CharSet::literal('b'))
                        .to_regex_pattern()
                        .as_deref(),
                    Some("^[ab]*$")
                );
                assert_eq!(CharSet::ASCII_DIGIT.to_regex_pattern().as_deref(), Some("^[0-9]*$"));
                assert_eq!(
                    CharSet::literal('~')
                        .union(CharSet::literal('\x7f'))
                        .to_regex_pattern()
                        .as_deref(),
                    Some("^[~\x7f]*$")
                );
                assert_eq!(
                    CharSet::literal('\x7f').to_regex_pattern().as_deref(),
                    Some("^[\x7f]*$")
                );

                // Every regex metacharacter escaped by `push_regex_char`:
                assert_eq!(CharSet::literal('\\').to_regex_pattern().as_deref(), Some("^[\\\\]*$"));
                assert_eq!(CharSet::literal('-').to_regex_pattern().as_deref(), Some("^[\\-]*$"));
                assert_eq!(CharSet::literal(']').to_regex_pattern().as_deref(), Some("^[\\]]*$"));
                assert_eq!(CharSet::literal('^').to_regex_pattern().as_deref(), Some("^[\\^]*$"));
                assert_eq!(CharSet::literal('[').to_regex_pattern().as_deref(), Some("^[\\[]*$"));
            }
        }
    }

    mod schema {
        mod intersect {
            use alloc::vec;

            use super::super::super::{CharSet, Schema};

            #[test]
            fn mixed_intersection_retains_only_representable_points() {
                let unit = Schema::Float32Interval { min: 0.0, max: 1.0 };
                for x in [0.1, 0.7, 1e-46] {
                    let point = Schema::FloatInterval { min: x, max: x };
                    assert!(unit.denotes_f64(x));
                    assert!(point.denotes_f64(x));
                    assert_eq!(unit.intersect(&point), Schema::Empty);
                    assert_eq!(point.intersect(&unit), Schema::Empty);
                }
                for x in [0.5_f32, f32::from_bits(1)] {
                    let point = Schema::FloatInterval { min: x.into(), max: x.into() };
                    let expected = Schema::Float32Interval { min: x, max: x };
                    assert_eq!(unit.intersect(&point), expected);
                    assert_eq!(point.intersect(&unit), expected);
                }
                let raw = Schema::FloatInterval { min: 0.7, max: 0.8 };
                let expected =
                    Schema::Float32Interval { min: 0.7_f32.next_up(), max: 0.8_f32.next_down() };
                assert_eq!(unit.intersect(&raw), expected);
                assert_eq!(raw.intersect(&unit), expected);
            }

            #[test]
            fn clips_unbounded_intersections_to_finite_values() {
                let all = Schema::Float32Interval { min: f32::NEG_INFINITY, max: f32::INFINITY };
                assert_eq!(
                    all.intersect(&all),
                    Schema::Float32Interval { min: f32::MIN, max: f32::MAX }
                );
            }

            fn mk_str(
                min_chars: usize,
                max_chars: Option<usize>,
                min_bytes: usize,
                max_bytes: Option<usize>,
                charset: CharSet,
                opaque: bool,
            ) -> Schema {
                Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque }
            }

            #[test]
            fn rejects_non_finite_float_intervals_without_finite_witness() {
                assert_eq!(
                    Schema::FloatInterval { min: f64::INFINITY, max: f64::INFINITY }.intersect(
                        &Schema::FloatInterval { min: f64::INFINITY, max: f64::INFINITY }
                    ),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::FloatInterval { min: f64::NEG_INFINITY, max: f64::NEG_INFINITY }
                        .intersect(&Schema::FloatInterval {
                            min: f64::NEG_INFINITY,
                            max: f64::NEG_INFINITY,
                        }),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::FloatInterval { min: f64::NEG_INFINITY, max: f64::INFINITY }.intersect(
                        &Schema::FloatInterval { min: f64::NEG_INFINITY, max: f64::INFINITY }
                    ),
                    Schema::FloatInterval { min: f64::MIN, max: f64::MAX }
                );
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn opaque_intervals_closed_set_seq_map_and_mismatch_arms() {
                let int_a = Schema::IntInterval { min: 1, max: 10 };
                let int_b = Schema::IntInterval { min: 5, max: 20 };
                let int_touch = Schema::IntInterval { min: 10, max: 15 };
                let int_disjoint = Schema::IntInterval { min: 11, max: 20 };

                assert_eq!(Schema::Opaque.intersect(&int_a), int_a);
                assert_eq!(int_a.intersect(&Schema::Opaque), int_a);
                assert_eq!(Schema::Opaque.intersect(&Schema::Opaque), Schema::Opaque);
                assert_eq!(Schema::Empty.intersect(&Schema::Opaque), Schema::Empty);
                assert_eq!(Schema::Opaque.intersect(&Schema::Empty), Schema::Empty);

                assert_eq!(int_a.intersect(&int_b), Schema::IntInterval { min: 5, max: 10 });
                assert_eq!(int_a.intersect(&int_touch), Schema::IntInterval { min: 10, max: 10 });
                assert_eq!(int_a.intersect(&int_disjoint), Schema::Empty);

                let nz_span = Schema::NonZeroIntInterval { min: -5, max: 5 };
                let nz_wide = Schema::NonZeroIntInterval { min: -10, max: 2 };
                assert_eq!(
                    nz_span.intersect(&nz_wide),
                    Schema::NonZeroIntInterval { min: -5, max: 2 }
                );
                assert_eq!(
                    nz_span.intersect(&Schema::IntInterval { min: 0, max: 5 }),
                    Schema::IntInterval { min: 1, max: 5 }
                );
                assert_eq!(
                    Schema::IntInterval { min: -5, max: 0 }.intersect(&nz_span),
                    Schema::IntInterval { min: -5, max: -1 }
                );
                assert_eq!(
                    nz_span.intersect(&Schema::IntInterval { min: 0, max: 0 }),
                    Schema::Empty
                );
                assert!(nz_span.denotes_i128(-5));
                assert!(nz_span.denotes_i128(-1));
                assert!(nz_span.denotes_i128(1));
                assert!(nz_span.denotes_i128(5));
                assert!(!nz_span.denotes_i128(0));
                assert!(!nz_span.denotes_i128(-6));
                assert!(!nz_span.denotes_i128(6));
                assert_eq!(super::super::super::int_schema_for(5, 1, true), Schema::Empty);
                assert_eq!(
                    super::super::super::int_schema_for(1, 5, true),
                    Schema::IntInterval { min: 1, max: 5 }
                );
                assert_eq!(
                    super::super::super::int_schema_for(-5, -1, false),
                    Schema::IntInterval { min: -5, max: -1 }
                );

                let flt_a = Schema::FloatInterval { min: 0.0, max: 1.0 };
                let flt_b = Schema::FloatInterval { min: 0.5, max: 2.0 };
                let flt_touch = Schema::FloatInterval { min: 1.0, max: 2.0 };
                let flt_disjoint = Schema::FloatInterval { min: 1.5, max: 2.0 };
                assert_eq!(flt_a.intersect(&flt_b), Schema::FloatInterval { min: 0.5, max: 1.0 });
                assert_eq!(
                    flt_a.intersect(&flt_touch),
                    Schema::FloatInterval { min: 1.0, max: 1.0 }
                );
                assert_eq!(flt_a.intersect(&flt_disjoint), Schema::Empty);
                assert_eq!(
                    Schema::FloatInterval { min: f64::NAN, max: 1.0 }.intersect(&flt_a),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::FloatInterval { min: 0.0, max: f64::NAN }.intersect(&flt_a),
                    Schema::Empty
                );
                assert_eq!(
                    flt_a.intersect(&Schema::FloatInterval { min: f64::NAN, max: 1.0 }),
                    Schema::Empty
                );
                assert_eq!(
                    flt_a.intersect(&Schema::FloatInterval { min: 0.0, max: f64::NAN }),
                    Schema::Empty
                );

                let f32_a = Schema::Float32Interval { min: 0.0, max: 1.0 };
                let f32_b = Schema::Float32Interval { min: 0.5, max: 2.0 };
                let f32_disjoint = Schema::Float32Interval { min: 1.5, max: 2.0 };
                assert_eq!(f32_a.intersect(&f32_b), Schema::Float32Interval { min: 0.5, max: 1.0 });
                assert_eq!(f32_a.intersect(&f32_disjoint), Schema::Empty);
                assert_eq!(
                    Schema::Float32Interval { min: f32::NAN, max: 1.0 }.intersect(&f32_a),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::Float32Interval { min: 0.0, max: f32::NAN }.intersect(&f32_a),
                    Schema::Empty
                );
                assert_eq!(
                    f32_a.intersect(&Schema::Float32Interval { min: f32::NAN, max: 1.0 }),
                    Schema::Empty
                );
                assert_eq!(
                    f32_a.intersect(&Schema::Float32Interval { min: 0.0, max: f32::NAN }),
                    Schema::Empty
                );
                assert_eq!(f32_a.intersect(&flt_a), f32_a);
                assert_eq!(flt_a.intersect(&f32_a), f32_a);

                let cs1 = Schema::ClosedSet { variants: vec!["a", "b", "c"], opaque: false };
                let cs2 = Schema::ClosedSet { variants: vec!["c", "b", "d"], opaque: false };
                let cs3 = Schema::ClosedSet { variants: vec!["z"], opaque: false };
                assert_eq!(
                    cs1.intersect(&cs2),
                    Schema::ClosedSet { variants: vec!["b", "c"], opaque: false }
                );
                assert_eq!(cs1.intersect(&cs3), Schema::Empty);

                // Mixed Float32Interval ∩ FloatInterval (in either order) narrows f64 bounds inward to f32.
                let f32_all = Schema::Float32Interval { min: f32::MIN, max: f32::MAX };
                let f64_unit = Schema::FloatInterval { min: 0.0, max: 1.0 };
                let expected_unit = Schema::Float32Interval { min: 0.0_f32, max: 1.0_f32 };
                assert_eq!(f32_all.intersect(&f64_unit), expected_unit);
                assert_eq!(f64_unit.intersect(&f32_all), expected_unit);
                assert_eq!(
                    f32_all.intersect(&Schema::FloatInterval { min: 0.1, max: 0.1 }),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::FloatInterval { min: 0.1, max: 0.1 }.intersect(&f32_all),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::Float32Interval { min: f32::NAN, max: 1.0 }.intersect(&f64_unit),
                    Schema::Empty
                );
                assert_eq!(
                    Schema::Float32Interval { min: 0.0, max: f32::NAN }.intersect(&f64_unit),
                    Schema::Empty
                );
                assert_eq!(
                    f32_all.intersect(&Schema::FloatInterval { min: f64::NAN, max: 1.0 }),
                    Schema::Empty
                );
                assert_eq!(
                    f32_all.intersect(&Schema::FloatInterval { min: 0.0, max: f64::NAN }),
                    Schema::Empty
                );

                // Str ∩ ClosedSet and ClosedSet ∩ Str preserve declaration order and exact membership.
                let tiers =
                    Schema::ClosedSet { variants: vec!["free", "pro", "vip"], opaque: false };
                let three_lower = Schema::Str {
                    min_chars: 3,
                    max_chars: Some(3),
                    min_bytes: 3,
                    max_bytes: Some(3),
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                let one_lower = Schema::Str {
                    min_chars: 1,
                    max_chars: Some(1),
                    min_bytes: 1,
                    max_bytes: Some(1),
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                let expected = Schema::ClosedSet { variants: vec!["pro", "vip"], opaque: false };
                assert_eq!(three_lower.intersect(&tiers), expected);
                assert_eq!(tiers.intersect(&three_lower), expected);
                assert_eq!(one_lower.intersect(&tiers), Schema::Empty);
                assert_eq!(tiers.intersect(&one_lower), Schema::Empty);

                // Opaque Str ∩ ClosedSet preserves BOTH exact finite membership AND `opaque: true`,
                // keeping intersection associative: `(opaque ∩ {"aa", "bb"}) ∩ {"ab"} == Empty`.
                let opaque_str = mk_str(1, Some(3), 1, Some(4), CharSet::ANY, true);
                let mixed_cs =
                    Schema::ClosedSet { variants: vec!["aa", "bb", "too_long"], opaque: false };
                let ab_cs = Schema::ClosedSet { variants: vec!["ab"], opaque: false };
                let expected_opaque =
                    Schema::ClosedSet { variants: vec!["aa", "bb"], opaque: true };
                assert_eq!(opaque_str.intersect(&mixed_cs), expected_opaque);
                assert_eq!(mixed_cs.intersect(&opaque_str), expected_opaque);
                assert_eq!(expected_opaque.intersect(&ab_cs), Schema::Empty);
                assert_eq!(opaque_str.intersect(&mixed_cs.intersect(&ab_cs)), Schema::Empty);
                let cs_op_left = Schema::ClosedSet { variants: vec!["a", "b"], opaque: true };
                let cs_op_right = Schema::ClosedSet { variants: vec!["b", "c"], opaque: true };
                assert_eq!(
                    cs_op_left.intersect(&cs2),
                    Schema::ClosedSet { variants: vec!["b"], opaque: true }
                );
                assert_eq!(
                    cs1.intersect(&cs_op_right),
                    Schema::ClosedSet { variants: vec!["b", "c"], opaque: true }
                );
                assert_eq!(
                    mk_str(1, Some(3), 1, Some(4), CharSet::ANY, false).intersect(&cs_op_left),
                    Schema::ClosedSet { variants: vec!["a", "b"], opaque: true }
                );
                assert_eq!(
                    mk_str(5, Some(6), 5, Some(6), CharSet::ANY, true).intersect(&mixed_cs),
                    Schema::Empty
                );

                // Cover all 4 `min_opt` arms + `unique_items` OR logic across Seq and Map:
                let seq_some =
                    Schema::Seq { min_items: 1, max_items: Some(5), unique_items: false };
                let seq_some2 =
                    Schema::Seq { min_items: 2, max_items: Some(4), unique_items: true };
                let seq_none = Schema::Seq { min_items: 3, max_items: None, unique_items: false };
                let seq_hi = Schema::Seq { min_items: 6, max_items: Some(10), unique_items: false };
                assert_eq!(
                    seq_some.intersect(&seq_some2),
                    Schema::Seq { min_items: 2, max_items: Some(4), unique_items: true }
                );
                assert_eq!(
                    seq_some2.intersect(&seq_some),
                    Schema::Seq { min_items: 2, max_items: Some(4), unique_items: true }
                );
                assert_eq!(
                    seq_some.intersect(&seq_none),
                    Schema::Seq { min_items: 3, max_items: Some(5), unique_items: false }
                );
                assert_eq!(
                    seq_none.intersect(&seq_some),
                    Schema::Seq { min_items: 3, max_items: Some(5), unique_items: false }
                );
                assert_eq!(
                    seq_none.intersect(&seq_none),
                    Schema::Seq { min_items: 3, max_items: None, unique_items: false }
                );
                assert_eq!(seq_some.intersect(&seq_hi), Schema::Empty);

                let map1 = Schema::Map { min_entries: 1, max_entries: Some(5) };
                let map2 = Schema::Map { min_entries: 2, max_entries: Some(4) };
                let map_none = Schema::Map { min_entries: 0, max_entries: None };
                let map_hi = Schema::Map { min_entries: 6, max_entries: None };
                assert_eq!(
                    map1.intersect(&map2),
                    Schema::Map { min_entries: 2, max_entries: Some(4) }
                );
                assert_eq!(
                    map1.intersect(&map_none),
                    Schema::Map { min_entries: 1, max_entries: Some(5) }
                );
                assert_eq!(map_none.intersect(&map_none), map_none);
                assert_eq!(map1.intersect(&map_hi), Schema::Empty);

                // Cross-variant fallback arm (`_ => Self::Empty`):
                assert_eq!(seq_some.intersect(&map1), Schema::Empty);
                assert_eq!(int_a.intersect(&flt_a), Schema::Empty);
                assert_eq!(Schema::Empty.intersect(&int_a), Schema::Empty);
            }

            #[test]
            fn str_intersection_covers_bounds_empty_alphabet_utf8_and_opacity() {
                // Compatible merge + opacity combinations:
                let base = mk_str(1, Some(6), 1, Some(10), CharSet::ASCII_ALPHABETIC, false);
                let op_true = mk_str(2, None, 0, Some(8), CharSet::ASCII_UPPERCASE, true);
                assert_eq!(
                    base.intersect(&op_true),
                    mk_str(2, Some(6), 1, Some(8), CharSet::ASCII_UPPERCASE, true)
                );
                assert_eq!(
                    op_true.intersect(&base),
                    mk_str(2, Some(6), 1, Some(8), CharSet::ASCII_UPPERCASE, true)
                );
                assert_eq!(
                    base.intersect(&base),
                    mk_str(1, Some(6), 1, Some(10), CharSet::ASCII_ALPHABETIC, false)
                );

                // Exact min == max for chars and bytes must remain non-empty (kills `>` -> `>=`).
                let exact_str = mk_str(4, Some(4), 4, Some(4), CharSet::ASCII_DIGIT, false);
                assert_eq!(exact_str.intersect(&exact_str), exact_str);
                assert_eq!(
                    Schema::Seq { min_items: 3, max_items: Some(3), unique_items: false }
                        .intersect(&Schema::Seq {
                            min_items: 3,
                            max_items: Some(3),
                            unique_items: false,
                        }),
                    Schema::Seq { min_items: 3, max_items: Some(3), unique_items: false }
                );
                assert_eq!(
                    Schema::Map { min_entries: 3, max_entries: Some(3) }
                        .intersect(&Schema::Map { min_entries: 3, max_entries: Some(3) }),
                    Schema::Map { min_entries: 3, max_entries: Some(3) }
                );

                // empty_chars:
                assert_eq!(
                    mk_str(5, None, 0, None, CharSet::ANY, false).intersect(&mk_str(
                        0,
                        Some(3),
                        0,
                        None,
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
                // empty_bytes:
                assert_eq!(
                    mk_str(0, None, 5, None, CharSet::ANY, false).intersect(&mk_str(
                        0,
                        None,
                        0,
                        Some(3),
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
                // empty_alphabet: min_chars == 0 && min_bytes == 0 admits only "" and canonicalizes max bounds to 0
                assert_eq!(
                    mk_str(0, Some(2), 0, Some(2), CharSet::ASCII_DIGIT, false).intersect(&mk_str(
                        0,
                        Some(2),
                        0,
                        Some(2),
                        CharSet::ASCII_UPPERCASE,
                        false
                    )),
                    mk_str(0, Some(0), 0, Some(0), CharSet::EMPTY, false)
                );
                // empty_alphabet with min_chars > 0:
                assert_eq!(
                    mk_str(1, Some(2), 0, None, CharSet::ASCII_DIGIT, false).intersect(&mk_str(
                        0,
                        Some(2),
                        0,
                        None,
                        CharSet::ASCII_UPPERCASE,
                        false
                    )),
                    Schema::Empty
                );
                // empty_alphabet with min_chars == 0 && min_bytes > 0:
                assert_eq!(
                    mk_str(0, Some(2), 1, None, CharSet::ASCII_DIGIT, false).intersect(&mk_str(
                        0,
                        Some(2),
                        0,
                        None,
                        CharSet::ASCII_UPPERCASE,
                        false
                    )),
                    Schema::Empty
                );
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn str_intersection_rejects_incompatible_utf8_bounds() {
                // incompatible_utf8: min_bytes > max_chars * 4 (8 allowed, 9 empty)
                assert_ne!(
                    mk_str(0, Some(2), 8, None, CharSet::ANY, false).intersect(&mk_str(
                        0,
                        Some(2),
                        8,
                        None,
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
                assert_eq!(
                    mk_str(0, Some(2), 9, None, CharSet::ANY, false).intersect(&mk_str(
                        0,
                        Some(2),
                        9,
                        None,
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
                // ASCII-only: 1 byte per char -> min_bytes > max_chars is empty (4 ok, 5 empty).
                assert_ne!(
                    mk_str(1, Some(4), 4, Some(10), CharSet::ASCII_DIGIT, false)
                        .intersect(&mk_str(1, Some(4), 4, Some(10), CharSet::ASCII_DIGIT, false)),
                    Schema::Empty
                );
                assert_eq!(
                    mk_str(1, Some(4), 5, Some(10), CharSet::ASCII_DIGIT, false)
                        .intersect(&mk_str(1, Some(4), 5, Some(10), CharSet::ASCII_DIGIT, false)),
                    Schema::Empty
                );
                // Non-ASCII-only: >= 2 bytes per char -> min_chars * 2 > max_bytes is empty.
                let non_ascii = CharSet { ascii_mask: 0, allow_non_ascii: true };
                assert_ne!(
                    mk_str(3, Some(5), 0, Some(6), non_ascii, false).intersect(&mk_str(
                        3,
                        Some(5),
                        0,
                        Some(6),
                        non_ascii,
                        false
                    )),
                    Schema::Empty
                );
                // Implicit `usize::MAX` ceiling rejects non-ASCII-only min_chars > usize::MAX / 2.
                let half_max = usize::MAX / 2;
                assert_ne!(
                    mk_str(half_max, None, 0, None, non_ascii, false)
                        .intersect(&mk_str(half_max, None, 0, None, non_ascii, false)),
                    Schema::Empty
                );
                assert_eq!(
                    mk_str(half_max + 1, None, 0, None, non_ascii, false).intersect(&mk_str(
                        half_max + 1,
                        None,
                        0,
                        None,
                        non_ascii,
                        false
                    )),
                    Schema::Empty
                );
                assert_eq!(
                    mk_str(3, Some(5), 0, Some(5), non_ascii, false).intersect(&mk_str(
                        3,
                        Some(5),
                        0,
                        Some(5),
                        non_ascii,
                        false
                    )),
                    Schema::Empty
                );
                // Non-ASCII-only with min_bytes == 1 && max_bytes == Some(1) requires >= 1 char (>= 2 bytes).
                assert_eq!(
                    mk_str(0, None, 1, Some(1), non_ascii, false).intersect(&mk_str(
                        0,
                        None,
                        1,
                        Some(1),
                        non_ascii,
                        false
                    )),
                    Schema::Empty
                );
                assert_ne!(
                    mk_str(0, None, 1, Some(2), non_ascii, false).intersect(&mk_str(
                        0,
                        None,
                        1,
                        Some(2),
                        non_ascii,
                        false
                    )),
                    Schema::Empty
                );
                // incompatible_utf8: min_chars > max_bytes (3 allowed, 4 empty)
                assert_ne!(
                    mk_str(3, None, 0, Some(3), CharSet::ANY, false).intersect(&mk_str(
                        3,
                        None,
                        0,
                        Some(3),
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
                assert_eq!(
                    mk_str(4, None, 0, Some(3), CharSet::ANY, false).intersect(&mk_str(
                        4,
                        None,
                        0,
                        Some(3),
                        CharSet::ANY,
                        false
                    )),
                    Schema::Empty
                );
            }
        }

        mod denotes_i128 {
            use super::super::super::Schema;

            #[test]
            fn checks_int_interval_bounds_and_rejects_other_variants() {
                let s = Schema::IntInterval { min: 5, max: 10 };
                assert!(!s.denotes_i128(4));
                assert!(s.denotes_i128(5));
                assert!(s.denotes_i128(7));
                assert!(s.denotes_i128(10));
                assert!(!s.denotes_i128(11));

                let nz = Schema::NonZeroIntInterval { min: -5, max: 5 };
                assert!(!nz.denotes_i128(-6));
                assert!(nz.denotes_i128(-5));
                assert!(nz.denotes_i128(-1));
                assert!(!nz.denotes_i128(0));
                assert!(nz.denotes_i128(1));
                assert!(nz.denotes_i128(5));
                assert!(!nz.denotes_i128(6));

                assert!(!Schema::Empty.denotes_i128(5));
                assert!(!Schema::Opaque.denotes_i128(5));
                assert!(!Schema::FloatInterval { min: 0.0, max: 10.0 }.denotes_i128(5));
            }
        }

        mod denotes_f64 {
            use super::super::super::Schema;

            #[test]
            fn checks_finite_float_interval_and_rejects_non_finite_and_other_variants() {
                let s = Schema::FloatInterval { min: 0.25, max: 0.75 };
                assert!(!s.denotes_f64(0.24));
                assert!(s.denotes_f64(0.25));
                assert!(s.denotes_f64(0.5));
                assert!(s.denotes_f64(0.75));
                assert!(!s.denotes_f64(0.76));
                assert!(!s.denotes_f64(f64::NAN));
                assert!(!s.denotes_f64(f64::INFINITY));
                assert!(!s.denotes_f64(f64::NEG_INFINITY));

                let s32 = Schema::Float32Interval { min: 0.25, max: 0.75 };
                assert!(!s32.denotes_f64(0.24));
                assert!(s32.denotes_f64(0.25));
                assert!(s32.denotes_f64(0.75));
                assert!(!s32.denotes_f64(0.76));

                assert!(!Schema::Empty.denotes_f64(0.5));
                assert!(!Schema::Opaque.denotes_f64(0.5));
                assert!(!Schema::IntInterval { min: 0, max: 1 }.denotes_f64(0.5));
            }
        }

        mod denotes_str {
            use alloc::vec;

            use super::super::super::{CharSet, Schema};

            #[test]
            fn checks_str_bounds_charset_closed_set_and_other_variants() {
                let bounded = Schema::Str {
                    min_chars: 2,
                    max_chars: Some(3),
                    min_bytes: 2,
                    max_bytes: Some(4),
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                assert!(!bounded.denotes_str("a"));
                assert!(!bounded.denotes_str("abcde"));
                assert!(!bounded.denotes_str("é"));
                assert!(!bounded.denotes_str("abcd"));
                assert!(!bounded.denotes_str("ab1"));
                assert!(bounded.denotes_str("ab"));
                assert!(bounded.denotes_str("abc"));

                // Byte-only bounds (unbounded chars) independently kill `||` -> `&&` on bytes check:
                let bytes_only = Schema::Str {
                    min_chars: 0,
                    max_chars: None,
                    min_bytes: 2,
                    max_bytes: Some(4),
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                assert!(!bytes_only.denotes_str("a"));
                assert!(!bytes_only.denotes_str("abcde"));
                assert!(bytes_only.denotes_str("ab"));
                assert!(bytes_only.denotes_str("abcd"));

                // Char-only bounds (unbounded bytes) independently kill `||` -> `&&` on chars check:
                let chars_only = Schema::Str {
                    min_chars: 2,
                    max_chars: Some(3),
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                assert!(!chars_only.denotes_str("a"));
                assert!(!chars_only.denotes_str("abcd"));
                assert!(chars_only.denotes_str("ab"));
                assert!(chars_only.denotes_str("abc"));

                let unbounded = Schema::Str {
                    min_chars: 0,
                    max_chars: None,
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::ASCII_DIGIT,
                    opaque: false,
                };
                assert!(unbounded.denotes_str(""));
                assert!(unbounded.denotes_str("123456"));
                assert!(!unbounded.denotes_str("12a"));

                let cs = Schema::ClosedSet { variants: vec!["red", "blue"], opaque: false };
                assert!(cs.denotes_str("red"));
                assert!(cs.denotes_str("blue"));
                assert!(!cs.denotes_str("green"));

                assert!(!Schema::Opaque.denotes_str("red"));
                assert!(!Schema::Empty.denotes_str(""));
            }
        }

        mod of_closed_set {
            use alloc::vec;

            use super::super::super::{ClosedSet, Schema};
            use crate::kernel::Value;

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Color {
                Red,
                Blue,
            }
            impl Value for Color {}
            impl ClosedSet for Color {
                const COUNT: usize = 2;
                fn index(self) -> usize {
                    match self {
                        Self::Red => 0,
                        Self::Blue => 1,
                    }
                }
                fn as_str(self) -> &'static str {
                    match self {
                        Self::Red => "red",
                        Self::Blue => "blue",
                    }
                }
                fn members() -> &'static [Self] {
                    &[Self::Red, Self::Blue]
                }
            }

            #[test]
            fn collects_wire_variants_in_declaration_order() {
                assert_eq!(Color::Red.index(), 0);
                assert_eq!(Color::Blue.index(), 1);
                assert_eq!(
                    Schema::of_closed_set::<Color>(),
                    Schema::ClosedSet { variants: vec!["red", "blue"], opaque: false }
                );
            }
        }
    }

    mod len_chars {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, LenChars, Schema, StrSchemaOf};

                #[test]
                fn returns_char_bounded_any_charset_schema() {
                    assert_eq!(
                        LenChars::<2, 8>::str_schema(),
                        Schema::Str {
                            min_chars: 2,
                            max_chars: Some(8),
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: false,
                        }
                    );
                }
            }
        }
    }

    mod len_bytes {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, LenBytes, Schema, StrSchemaOf};

                #[test]
                fn returns_byte_bounded_any_charset_schema() {
                    assert_eq!(
                        LenBytes::<1, 6>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 1,
                            max_bytes: Some(6),
                            charset: CharSet::ANY,
                            opaque: false,
                        }
                    );
                }
            }
        }
    }

    mod len_bytes_either {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, LenBytesEither, Schema, StrSchemaOf};

                #[test]
                fn returns_opaque_byte_envelope_regardless_of_arg_order() {
                    let expected = Schema::Str {
                        min_chars: 0,
                        max_chars: None,
                        min_bytes: 40,
                        max_bytes: Some(64),
                        charset: CharSet::ANY,
                        opaque: true,
                    };
                    assert_eq!(LenBytesEither::<40, 64>::str_schema(), expected);
                    assert_eq!(LenBytesEither::<64, 40>::str_schema(), expected);
                }
            }
        }
    }

    mod non_empty {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, NonEmpty, Schema, StrSchemaOf};

                #[test]
                fn returns_min_one_char_and_byte_schema() {
                    assert_eq!(
                        NonEmpty::str_schema(),
                        Schema::Str {
                            min_chars: 1,
                            max_chars: None,
                            min_bytes: 1,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: false,
                        }
                    );
                }
            }
        }
    }

    mod each_char {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{
                    AsciiByte, AsciiDigit, AsciiUppercase, CharLiteral, CharOr, CharSet, EachChar,
                    Schema, StrSchemaOf,
                };

                #[test]
                fn lifts_charset_of_into_unbounded_str_schema() {
                    assert_eq!(
                        EachChar::<AsciiDigit>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ASCII_DIGIT,
                            opaque: false,
                        }
                    );
                    assert_eq!(
                        EachChar::<CharOr<AsciiUppercase, CharLiteral<'-'>>>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ASCII_UPPERCASE.union(CharSet::literal('-')),
                            opaque: false,
                        }
                    );
                    assert_eq!(
                        EachChar::<CharLiteral<'é'>>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::literal('é'),
                            opaque: true,
                        }
                    );
                    assert_eq!(
                        EachChar::<CharOr<AsciiUppercase, CharLiteral<'é'>>>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ASCII_UPPERCASE.union(CharSet::literal('é')),
                            opaque: true,
                        }
                    );
                    assert_eq!(
                        EachChar::<AsciiByte<b'-'>>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::literal('-'),
                            opaque: false,
                        }
                    );
                }
            }
        }
    }

    mod normal_relative_path {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{
                    CharSet, NormalRelativePath, Schema, StrSchemaOf,
                };

                #[test]
                fn returns_non_empty_opaque_str_schema() {
                    assert_eq!(
                        NormalRelativePath::str_schema(),
                        Schema::Str {
                            min_chars: 1,
                            max_chars: None,
                            min_bytes: 1,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                    );
                }
            }
        }
    }

    mod is_trimmed {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, IsTrimmed, Schema, StrSchemaOf};

                #[test]
                fn returns_opaque_any_str_schema() {
                    assert_eq!(
                        IsTrimmed::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                    );
                }
            }
        }
    }

    mod is_ascii_trimmed {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, IsAsciiTrimmed, Schema, StrSchemaOf};

                #[test]
                fn returns_opaque_any_str_schema() {
                    assert_eq!(
                        IsAsciiTrimmed::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                    );
                }
            }
        }
    }

    mod is_ascii_uppercase {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, IsAsciiUppercase, Schema, StrSchemaOf};

                #[test]
                fn excludes_ascii_lowercase_exactly() {
                    let s = IsAsciiUppercase::str_schema();
                    assert_eq!(
                        s,
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet {
                                ascii_mask: CharSet::ANY.ascii_mask
                                    & !CharSet::ASCII_LOWERCASE.ascii_mask,
                                allow_non_ascii: true,
                            },
                            opaque: false,
                        }
                    );
                    assert!(s.denotes_str("AB09é"));
                    assert!(!s.denotes_str("Ab"));
                }
            }
        }
    }

    mod is_ascii_lowercase {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, IsAsciiLowercase, Schema, StrSchemaOf};

                #[test]
                fn excludes_ascii_uppercase_exactly() {
                    let s = IsAsciiLowercase::str_schema();
                    assert_eq!(
                        s,
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet {
                                ascii_mask: CharSet::ANY.ascii_mask
                                    & !CharSet::ASCII_UPPERCASE.ascii_mask,
                                allow_non_ascii: true,
                            },
                            opaque: false,
                        }
                    );
                    assert!(s.denotes_str("ab09É"));
                    assert!(!s.denotes_str("aB"));
                }
            }
        }
    }

    mod and {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{
                    And, AsciiDigit, CharSet, EachChar, LenBytes, LenChars, Schema, StrSchemaOf,
                };

                #[test]
                fn intersects_left_and_right_str_schemas() {
                    assert_eq!(
                        And::<LenChars<2, 5>, EachChar<AsciiDigit>>::str_schema(),
                        Schema::Str {
                            min_chars: 2,
                            max_chars: Some(5),
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ASCII_DIGIT,
                            opaque: false,
                        }
                    );
                    assert_eq!(And::<LenChars<5, 10>, LenBytes<1, 3>>::str_schema(), Schema::Empty);
                }
            }
        }

        mod predicate_schema {
            mod schema {
                mod t {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{
                        And, Distinct, LenItems, PredicateSchema, Schema, Within,
                    };

                    #[test]
                    fn intersects_component_predicate_schemas() {
                        assert_eq!(
                            <And<Within<1, 10>, Within<5, 20>> as PredicateSchema<i32>>::schema(),
                            Schema::IntInterval { min: 5, max: 10 }
                        );
                        assert_eq!(
                            <And<Within<1, 4>, Within<5, 10>> as PredicateSchema<i32>>::schema(),
                            Schema::Empty
                        );
                        assert_eq!(
                            <And<LenItems<1, 3>, Distinct> as PredicateSchema<Vec<u8>>>::schema(),
                            Schema::Seq { min_items: 1, max_items: Some(3), unique_items: true }
                        );
                    }
                }
            }
        }
    }

    mod within {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{PredicateSchema, Schema, Within};

                    #[test]
                    fn returns_closed_int_interval() {
                        assert_eq!(
                            <Within<-5, 10> as PredicateSchema<i32>>::schema(),
                            Schema::IntInterval { min: -5, max: 10 }
                        );
                    }
                }
            }
        }
    }

    mod at_least {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{AtLeast, PredicateSchema, Schema};

                    #[test]
                    fn bounds_lower_by_min_and_upper_by_carrier_max() {
                        assert_eq!(
                            <AtLeast<10> as PredicateSchema<u8>>::schema(),
                            Schema::IntInterval { min: 10, max: 255 }
                        );
                    }
                }
            }
        }
    }

    mod at_most {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{AtMost, PredicateSchema, Schema};

                    #[test]
                    fn bounds_lower_by_carrier_min_and_upper_by_max() {
                        assert_eq!(
                            <AtMost<50> as PredicateSchema<i8>>::schema(),
                            Schema::IntInterval { min: -128, max: 50 }
                        );
                    }
                }
            }
        }
    }

    mod index_below {
        mod predicate_schema {
            mod schema {
                mod usize {
                    use super::super::super::super::super::{IndexBelow, PredicateSchema, Schema};

                    #[test]
                    fn returns_zero_to_n_minus_one_interval() {
                        assert_eq!(
                            <IndexBelow<4> as PredicateSchema<core::primitive::usize>>::schema(),
                            Schema::IntInterval { min: 0, max: 3 }
                        );
                        assert_eq!(
                            <IndexBelow<1> as PredicateSchema<core::primitive::usize>>::schema(),
                            Schema::IntInterval { min: 0, max: 0 }
                        );
                    }
                }
            }
        }
    }

    mod finite {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{Finite, PredicateSchema, Schema};

                    #[test]
                    fn returns_exact_finite_bounds_per_float_carrier() {
                        assert_eq!(
                            <Finite as PredicateSchema<f64>>::schema(),
                            Schema::FloatInterval { min: f64::MIN, max: f64::MAX }
                        );
                        let f32_schema = <Finite as PredicateSchema<f32>>::schema();
                        assert_eq!(
                            f32_schema,
                            Schema::Float32Interval { min: f32::MIN, max: f32::MAX }
                        );
                        assert!(f32_schema.denotes_f64(f64::from(f32::MAX)));
                        assert!(!f32_schema.denotes_f64(1.0e39));
                    }
                }
            }
        }
    }

    mod float_in_range {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{
                        FloatInRange, PredicateSchema, Schema,
                    };

                    #[test]
                    fn converts_rational_bounds_to_float_interval() {
                        assert_eq!(
                            <FloatInRange<1, 4, 3, 4> as PredicateSchema<f64>>::schema(),
                            Schema::FloatInterval { min: 0.25, max: 0.75 }
                        );
                        assert_eq!(
                            <FloatInRange<-1, 2, 1, 2> as PredicateSchema<f32>>::schema(),
                            Schema::Float32Interval { min: -0.5, max: 0.5 }
                        );
                    }
                }
            }
        }
    }

    mod duration_in_range {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationInRange, PredicateSchema, Schema,
                    };

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DurationInRange<1, 1_000> as PredicateSchema<Duration>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    mod duration_at_least {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationAtLeast, PredicateSchema, Schema,
                    };

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DurationAtLeast<1> as PredicateSchema<Duration>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    mod duration_at_most {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationAtMost, PredicateSchema, Schema,
                    };

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DurationAtMost<1_000> as PredicateSchema<Duration>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    mod str_rule {
        mod predicate_schema {
            mod schema {
                mod string {
                    use alloc::string::String;

                    use super::super::super::super::super::{
                        NonEmpty, PredicateSchema, StrRule, StrSchemaOf,
                    };

                    #[test]
                    fn delegates_to_inner_str_schema_of() {
                        assert_eq!(
                            <StrRule<NonEmpty> as PredicateSchema<String>>::schema(),
                            NonEmpty::str_schema()
                        );
                    }
                }
            }
        }
    }

    mod len_items {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{LenItems, PredicateSchema, Schema};

                    #[test]
                    fn returns_bounded_seq_schema() {
                        assert_eq!(
                            <LenItems<1, 5> as PredicateSchema<Vec<u8>>>::schema(),
                            Schema::Seq { min_items: 1, max_items: Some(5), unique_items: false }
                        );
                    }
                }
            }
        }
    }

    mod distinct {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{Distinct, PredicateSchema, Schema};

                    #[test]
                    fn returns_unique_seq_schema() {
                        assert_eq!(
                            <Distinct as PredicateSchema<Vec<u8>>>::schema(),
                            Schema::Seq { min_items: 0, max_items: None, unique_items: true }
                        );
                    }
                }
            }
        }
    }

    mod distinct_by {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{
                        DistinctBy, DistinctChecker, PredicateSchema, Schema,
                    };
                    use crate::primitive::{DuplicateError, check_distinct_by};

                    struct SelfKey;
                    impl DistinctChecker<u8> for SelfKey {
                        fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
                            check_distinct_by(items, |x| x)
                        }
                    }

                    #[test]
                    fn returns_conservative_non_unique_seq_schema() {
                        assert!(SelfKey::check_distinct(&[1, 2]).is_ok());
                        assert_eq!(
                            <DistinctBy<SelfKey> as PredicateSchema<Vec<u8>>>::schema(),
                            Schema::Seq { min_items: 0, max_items: None, unique_items: false }
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_in_range {
        mod predicate_schema {
            mod schema {
                mod decimal {
                    use rust_decimal::Decimal;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::decimal::DecimalInRange;

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DecimalInRange<0, 0, 100, 2> as PredicateSchema<Decimal>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_max_scale {
        mod predicate_schema {
            mod schema {
                mod decimal {
                    use rust_decimal::Decimal;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::decimal::DecimalMaxScale;

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DecimalMaxScale<2> as PredicateSchema<Decimal>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod http_url {
        mod predicate_schema {
            mod schema {
                mod url {
                    use ::url::Url;

                    use super::super::super::super::super::{CharSet, PredicateSchema, Schema};
                    use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl};

                    #[test]
                    fn returns_bounded_opaque_str_schema() {
                        assert_eq!(
                            <HttpUrl as PredicateSchema<Url>>::schema(),
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(HTTP_URL_MAX_LEN),
                                min_bytes: 1,
                                max_bytes: Some(HTTP_URL_MAX_LEN),
                                charset: CharSet::ANY,
                                opaque: true,
                            }
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version {
        mod predicate_schema {
            mod schema {
                mod uuid {
                    use ::uuid::Uuid;

                    use super::super::super::super::super::{CharSet, PredicateSchema, Schema};
                    use crate::boundary::uuid::{UUID_STR_LEN, UuidVersion};

                    #[test]
                    fn returns_exact_36_byte_hex_hyphen_str_schema() {
                        assert_eq!(
                            <UuidVersion<7> as PredicateSchema<Uuid>>::schema(),
                            Schema::Str {
                                min_chars: UUID_STR_LEN,
                                max_chars: Some(UUID_STR_LEN),
                                min_bytes: UUID_STR_LEN,
                                max_bytes: Some(UUID_STR_LEN),
                                charset: CharSet::ASCII_HEX_DIGIT.union(CharSet::literal('-')),
                                opaque: true,
                            }
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_in_range {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateInRange;

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DateInRange<730_000, 740_000> as PredicateSchema<NaiveDate>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_least {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateAtLeast;

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DateAtLeast<730_000> as PredicateSchema<NaiveDate>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_most {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateAtMost;

                    #[test]
                    fn returns_opaque_schema() {
                        assert_eq!(
                            <DateAtMost<740_000> as PredicateSchema<NaiveDate>>::schema(),
                            Schema::Opaque
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "regex")]
    mod matches_regex {
        mod str_schema_of {
            mod str_schema {
                extern crate std;
                use std::sync::LazyLock;

                use regex::Regex;

                use super::super::super::super::{CharSet, Schema, StrSchemaOf};
                use crate::boundary::pattern::{MatchesRegex, RegexPattern};

                struct DigitsRe;
                impl RegexPattern for DigitsRe {
                    fn regex() -> &'static Regex {
                        static RE: LazyLock<Regex> =
                            LazyLock::new(|| Regex::new("^[0-9]+$").unwrap());
                        &RE
                    }
                }

                #[test]
                fn returns_opaque_str_schema() {
                    assert!(DigitsRe::regex().is_match("42"));
                    assert_eq!(
                        <MatchesRegex<DigitsRe> as StrSchemaOf>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                    );
                }
            }
        }
    }

    #[cfg(feature = "unicode")]
    mod is_nfc {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, Schema, StrSchemaOf};
                use crate::boundary::unicode::IsNfc;

                #[test]
                fn returns_opaque_str_schema() {
                    assert_eq!(
                        <IsNfc as StrSchemaOf>::str_schema(),
                        Schema::Str {
                            min_chars: 0,
                            max_chars: None,
                            min_bytes: 0,
                            max_bytes: None,
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                    );
                }
            }
        }
    }

    mod len_entries {
        mod predicate_schema {
            mod schema {
                mod b_tree_map {
                    use alloc::collections::BTreeMap;

                    use super::super::super::super::super::{LenEntries, PredicateSchema, Schema};

                    #[test]
                    fn returns_bounded_map_schema() {
                        assert_eq!(
                            <LenEntries<0, 4> as PredicateSchema<BTreeMap<u8, u8>>>::schema(),
                            Schema::Map { min_entries: 0, max_entries: Some(4) }
                        );
                    }
                }
            }
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    mod str_sample_hint {
        use alloc::format;
        use alloc::vec;

        use super::super::{
            CharSetOf, PredicateSchema, StrSampleHint, StrSchemaOf, intersect_char_opt,
            intersect_str_sample_hints, intersect_usize_opt, non_ascii_literal_opt, union_char_opt,
            union_non_ascii_literals,
        };
        use crate::composition::And;
        use crate::primitive::{
            AsciiLowercase, CharLiteral, CharOr, EachChar, LenBytesEither, NonEmpty,
            NormalRelativePath, PrintableLineChar, StrRule, Within,
        };

        #[test]
        fn derives_helpers_and_trait_hints_combine_cleanly() {
            let empty = StrSampleHint::default();
            let cloned = empty.clone();
            assert_eq!(empty, cloned);
            assert!(format!("{empty:?}").contains("StrSampleHint"));

            assert_eq!(non_ascii_literal_opt('a'), None);
            assert_eq!(non_ascii_literal_opt('é'), Some(vec!['é']));

            assert_eq!(union_char_opt(None, None), None);
            assert_eq!(union_char_opt(Some(vec!['é']), None), Some(vec!['é']));
            assert_eq!(union_char_opt(None, Some(vec!['ß'])), Some(vec!['ß']));
            assert_eq!(union_char_opt(Some(vec!['é']), Some(vec!['é', 'ß'])), Some(vec!['é', 'ß']));

            assert_eq!(union_non_ascii_literals(true, None, true, Some(vec!['é'])), None);
            assert_eq!(union_non_ascii_literals(true, Some(vec!['é']), true, None), None);
            assert_eq!(
                union_non_ascii_literals(false, None, true, Some(vec!['é'])),
                Some(vec!['é'])
            );
            assert_eq!(
                union_non_ascii_literals(true, Some(vec!['é']), false, None),
                Some(vec!['é'])
            );
            assert_eq!(
                union_non_ascii_literals(true, Some(vec!['é']), true, Some(vec!['ß'])),
                Some(vec!['é', 'ß'])
            );
            assert_eq!(union_non_ascii_literals(false, None, false, None), None);
        }

        #[test]
        fn unrestricted_char_or_union_and_nfc_hints_preserve_support() {
            struct AnyTestChar;
            impl crate::primitive::CharPredicate for AnyTestChar {
                fn test(_: char) -> bool {
                    true
                }
            }
            impl CharSetOf for AnyTestChar {
                const CHAR_SET: super::super::CharSet = super::super::CharSet::ANY;
            }
            assert!(<AnyTestChar as crate::primitive::CharPredicate>::test('a'));
            assert_eq!(
                <CharOr<AnyTestChar, CharLiteral<'é'>> as CharSetOf>::__non_ascii_literals(),
                None
            );
            assert_eq!(
                <CharOr<CharLiteral<'é'>, AnyTestChar> as CharSetOf>::__non_ascii_literals(),
                None
            );
            assert_eq!(
                <CharOr<PrintableLineChar, CharLiteral<'é'>> as CharSetOf>::__non_ascii_literals(),
                Some(vec!['é'])
            );
            #[cfg(feature = "unicode")]
            {
                let nfc_hint =
                    <crate::boundary::unicode::IsNfc as StrSchemaOf>::__str_sample_hint();
                assert!(nfc_hint.require_nfc);
                assert!(
                    intersect_str_sample_hints(StrSampleHint::default(), nfc_hint.clone())
                        .require_nfc
                );
                assert!(intersect_str_sample_hints(nfc_hint, StrSampleHint::default()).require_nfc);
                assert!(
                    !intersect_str_sample_hints(StrSampleHint::default(), StrSampleHint::default())
                        .require_nfc
                );
            }
        }

        #[test]
        fn combines_trim_path_and_predicate_schema_hints() {
            assert_eq!(intersect_usize_opt(None, None), None);
            assert_eq!(intersect_usize_opt(Some(vec![4, 8]), None), Some(vec![4, 8]));
            assert_eq!(intersect_usize_opt(None, Some(vec![8, 16])), Some(vec![8, 16]));
            assert_eq!(intersect_usize_opt(Some(vec![4, 8]), Some(vec![8, 16])), Some(vec![8]));

            assert_eq!(intersect_char_opt(None, None), None);
            assert_eq!(intersect_char_opt(Some(vec!['é']), None), Some(vec!['é']));
            assert_eq!(intersect_char_opt(None, Some(vec!['ß'])), Some(vec!['ß']));
            assert_eq!(
                intersect_char_opt(Some(vec!['é', 'ß']), Some(vec!['ß', 'Ω'])),
                Some(vec!['ß'])
            );

            let path_hint = <NormalRelativePath as StrSchemaOf>::__str_sample_hint();
            let len_hint = <LenBytesEither<8, 16> as StrSchemaOf>::__str_sample_hint();
            let merged = intersect_str_sample_hints(path_hint, len_hint);
            assert!(merged.is_normal_relative_path);
            assert_eq!(merged.discrete_byte_lens, Some(vec![8, 16]));
            assert_eq!(merged.non_ascii_literals, None);
            assert_eq!(merged.trim_mode, super::super::StrTrimMode::None);

            let uni_trim = <crate::primitive::IsTrimmed as StrSchemaOf>::__str_sample_hint();
            let asc_trim = <crate::primitive::IsAsciiTrimmed as StrSchemaOf>::__str_sample_hint();
            assert_eq!(uni_trim.trim_mode, super::super::StrTrimMode::Unicode);
            assert_eq!(asc_trim.trim_mode, super::super::StrTrimMode::Ascii);
            assert_eq!(
                intersect_str_sample_hints(uni_trim.clone(), asc_trim.clone()).trim_mode,
                super::super::StrTrimMode::Unicode
            );
            assert_eq!(
                intersect_str_sample_hints(asc_trim.clone(), uni_trim).trim_mode,
                super::super::StrTrimMode::Unicode
            );
            assert_eq!(
                intersect_str_sample_hints(StrSampleHint::default(), asc_trim.clone()).trim_mode,
                super::super::StrTrimMode::Ascii
            );
            assert_eq!(
                intersect_str_sample_hints(asc_trim, StrSampleHint::default()).trim_mode,
                super::super::StrTrimMode::Ascii
            );

            assert_eq!(
                super::super::PredicateHint::<u8>::SELECT.__verin_sample_hint(),
                StrSampleHint::default()
            );
            assert!(
                super::super::PredicateHint::<NormalRelativePath>::SELECT
                    .__verin_sample_hint()
                    .is_normal_relative_path
            );

            assert_eq!(<AsciiLowercase as CharSetOf>::__non_ascii_literals(), None);
            assert_eq!(<CharLiteral<'é'> as CharSetOf>::__non_ascii_literals(), Some(vec!['é']));
            assert_eq!(
                <CharOr<CharLiteral<'a'>, CharLiteral<'ß'>> as CharSetOf>::__non_ascii_literals(),
                Some(vec!['ß'])
            );
            assert_eq!(<NonEmpty as StrSchemaOf>::__str_sample_hint(), StrSampleHint::default());
            assert_eq!(
                <EachChar<CharLiteral<'ß'>> as StrSchemaOf>::__str_sample_hint().non_ascii_literals,
                Some(vec!['ß'])
            );
            assert_eq!(
                <Within<0, 10> as PredicateSchema<u8>>::__str_sample_hint(),
                StrSampleHint::default()
            );
            assert_eq!(
                <And<StrRule<NormalRelativePath>, StrRule<LenBytesEither<4, 8>>> as PredicateSchema<
                    alloc::string::String,
                >>::__str_sample_hint(),
                StrSampleHint {
                    is_normal_relative_path: true,
                    discrete_byte_lens: Some(vec![4, 8]),
                    ..StrSampleHint::default()
                }
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod check {
        use crate::{FloatInRange, Predicate, PredicateSchema};

        #[test]
        fn compares_signed_fractions_before_rounding() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(
                &(0_usize..4, 0_u32..=48, proptest::arbitrary::any::<bool>()),
                |(limit, offset, negative)| {
                    fn accepts<P: Predicate<f32> + PredicateSchema<f32>>(x: f32) -> (bool, bool) {
                        (P::check(&x).is_ok(), P::schema().denotes_f64(x.into()))
                    }
                    type Check = fn(f32) -> (bool, bool);
                    let (above, below, accepts) = [
                        (8.0_f32, 10.0_f32, accepts::<FloatInRange<-8, 10, 8, 10>> as Check),
                        (7.0, 9.0, accepts::<FloatInRange<-7, 9, 7, 9>>),
                        (1.0, 3.0, accepts::<FloatInRange<-1, 3, 1, 3>>),
                        (22.0, 7.0, accepts::<FloatInRange<-22, 7, 22, 7>>),
                    ][limit];
                    let magnitude = f32::from_bits((above / below).to_bits() - 24 + offset);
                    let x = if negative { -magnitude } else { magnitude };
                    // Both products are exact in f64.
                    let expected = f64::from(magnitude) * f64::from(below) <= f64::from(above);
                    assert_eq!(accepts(x), (expected, expected));
                    Ok(())
                },
            )
            .unwrap();
        }
    }

    mod min_opt {
        use super::super::min_opt;

        proptest::proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]
            #[test]
            fn is_commutative_idempotent_and_exact_for_all_pairs(
                a in proptest::option::of(proptest::prelude::any::<usize>()),
                b in proptest::option::of(proptest::prelude::any::<usize>()),
            ) {
                let got = min_opt(a, b);
                proptest::prop_assert_eq!(got, min_opt(b, a));
                proptest::prop_assert_eq!(min_opt(a, a), a);
                match (a, b) {
                    (Some(x), Some(y)) => proptest::prop_assert_eq!(got, Some(x.min(y))),
                    (Some(x), None) | (None, Some(x)) => proptest::prop_assert_eq!(got, Some(x)),
                    (None, None) => proptest::prop_assert_eq!(got, None),
                }
            }
        }
    }

    mod mask_range {
        use super::super::mask_range;

        proptest::proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]
            #[test]
            fn sets_exact_inclusive_bit_range_and_empty_when_inverted(
                start in proptest::prelude::any::<u8>(),
                end in proptest::prelude::any::<u8>(),
            ) {
                let mask = mask_range(start, end);
                for bit in 0u8..128 {
                    proptest::prop_assert_eq!(
                        (mask & (1u128 << bit)) != 0,
                        start <= bit && bit <= end
                    );
                }
                proptest::prop_assert_eq!(mask_range(0, 127), u128::MAX);
                proptest::prop_assert_eq!(mask_range(0, 255), u128::MAX);
                proptest::prop_assert_eq!(mask_range(128, 255), 0);
                proptest::prop_assert_eq!(mask_range(1, 0), 0);
            }
        }
    }

    mod char_set {
        mod literal {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn classifies_ascii_vs_non_ascii_code_points(
                    ascii in 0u8..128u8,
                    any_ch in proptest::prelude::any::<char>(),
                ) {
                    let cs_ascii = CharSet::literal(char::from(ascii));
                    proptest::prop_assert_eq!(cs_ascii.ascii_mask, 1u128 << ascii);
                    proptest::prop_assert!(!cs_ascii.allow_non_ascii);

                    let cs_non_ascii = CharSet::literal('\u{80}');
                    proptest::prop_assert_eq!(cs_non_ascii.ascii_mask, 0);
                    proptest::prop_assert!(cs_non_ascii.allow_non_ascii);

                    let cs_any = CharSet::literal(any_ch);
                    let code = any_ch as u32;
                    if code < 128 {
                        proptest::prop_assert_eq!(cs_any.ascii_mask, 1u128 << code);
                        proptest::prop_assert!(!cs_any.allow_non_ascii);
                    } else {
                        proptest::prop_assert_eq!(cs_any.ascii_mask, 0);
                        proptest::prop_assert!(cs_any.allow_non_ascii);
                    }
                }
            }
        }

        mod union {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn is_bitwise_or_and_commutative_across_all_flag_pairs(
                    a in proptest::prelude::any::<CharSet>(),
                    b in proptest::prelude::any::<CharSet>(),
                ) {
                    let u_any = a.union(b);
                    proptest::prop_assert_eq!(u_any.ascii_mask, a.ascii_mask | b.ascii_mask);
                    proptest::prop_assert_eq!(u_any.allow_non_ascii, a.allow_non_ascii || b.allow_non_ascii);
                    proptest::prop_assert_eq!(u_any, b.union(a));

                    for (n1, n2) in [(false, false), (false, true), (true, false), (true, true)] {
                        let x = CharSet { ascii_mask: a.ascii_mask, allow_non_ascii: n1 };
                        let y = CharSet { ascii_mask: b.ascii_mask, allow_non_ascii: n2 };
                        let u = x.union(y);
                        proptest::prop_assert_eq!(u.ascii_mask, x.ascii_mask | y.ascii_mask);
                        proptest::prop_assert_eq!(u.allow_non_ascii, n1 || n2);
                        proptest::prop_assert_eq!(u, y.union(x));
                    }
                }
            }
        }

        mod intersect {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn is_bitwise_and_and_commutative_across_all_flag_pairs(
                    a in proptest::prelude::any::<CharSet>(),
                    b in proptest::prelude::any::<CharSet>(),
                ) {
                    let inter_any = a.intersect(b);
                    proptest::prop_assert_eq!(inter_any.ascii_mask, a.ascii_mask & b.ascii_mask);
                    proptest::prop_assert_eq!(
                        inter_any.allow_non_ascii,
                        a.allow_non_ascii && b.allow_non_ascii
                    );
                    proptest::prop_assert_eq!(inter_any, b.intersect(a));

                    for (n1, n2) in [(false, false), (false, true), (true, false), (true, true)] {
                        let x = CharSet { ascii_mask: a.ascii_mask, allow_non_ascii: n1 };
                        let y = CharSet { ascii_mask: b.ascii_mask, allow_non_ascii: n2 };
                        let inter = x.intersect(y);
                        proptest::prop_assert_eq!(inter.ascii_mask, x.ascii_mask & y.ascii_mask);
                        proptest::prop_assert_eq!(inter.allow_non_ascii, n1 && n2);
                        proptest::prop_assert_eq!(inter, y.intersect(x));
                    }
                }
            }
        }

        mod is_empty {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn agrees_with_zero_mask_and_no_non_ascii(
                    cs in proptest::prelude::any::<CharSet>(),
                ) {
                    let empty_cs = CharSet { ascii_mask: 0, allow_non_ascii: false };
                    let non_ascii_only = CharSet { ascii_mask: 0, allow_non_ascii: true };
                    let non_empty_ascii =
                        CharSet { ascii_mask: cs.ascii_mask | 1, allow_non_ascii: false };
                    proptest::prop_assert_eq!(
                        cs.is_empty(),
                        cs.ascii_mask == 0 && !cs.allow_non_ascii
                    );
                    proptest::prop_assert!(empty_cs.is_empty());
                    proptest::prop_assert!(!non_ascii_only.is_empty());
                    proptest::prop_assert!(!non_empty_ascii.is_empty());
                }
            }
        }

        mod contains {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn matches_bitmap_for_ascii_and_flag_for_non_ascii(
                    cs in proptest::prelude::any::<CharSet>(),
                    ascii in 0u8..128u8,
                    any_ch in proptest::prelude::any::<char>(),
                ) {
                    let bit = 1u128 << ascii;
                    let with_bit = CharSet { ascii_mask: cs.ascii_mask | bit, allow_non_ascii: true };
                    let without_bit =
                        CharSet { ascii_mask: cs.ascii_mask & !bit, allow_non_ascii: false };

                    let non_ascii_first = '\u{80}';
                    proptest::prop_assert!(with_bit.contains(char::from(ascii)));
                    proptest::prop_assert!(!without_bit.contains(char::from(ascii)));
                    proptest::prop_assert!(with_bit.contains(non_ascii_first));
                    proptest::prop_assert!(!without_bit.contains(non_ascii_first));

                    let code = any_ch as u32;
                    let expected = if code < 128 {
                        (cs.ascii_mask & (1u128 << code)) != 0
                    } else {
                        cs.allow_non_ascii
                    };
                    proptest::prop_assert_eq!(cs.contains(any_ch), expected);
                }
            }
        }

        mod ascii_chars {
            use super::super::super::CharSet;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn returns_sorted_chars_matching_popcount_and_bits(
                    cs in proptest::prelude::any::<CharSet>(),
                ) {
                    let chars = cs.ascii_chars();
                    proptest::prop_assert_eq!(chars.len(), cs.ascii_mask.count_ones() as usize);
                    for pair in chars.windows(2) {
                        proptest::prop_assert!(pair[0] < pair[1]);
                    }
                    for ch in chars {
                        proptest::prop_assert_ne!(cs.ascii_mask & (1u128 << (ch as u32)), 0);
                    }
                    proptest::prop_assert!(CharSet::EMPTY.ascii_chars().is_empty());
                    proptest::prop_assert_eq!(CharSet::ANY.ascii_chars().len(), 128);
                }
            }
        }

        mod to_regex_pattern {
            use alloc::string::String;

            use super::super::super::CharSet;

            #[test]
            fn returns_none_for_any_or_empty_and_valid_anchored_class_otherwise() {
                use proptest::test_runner::{Config, TestRunner};

                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(proptest::prelude::any::<CharSet>(), b'a'..=b'x'), |(cs, start)| {
                    let triple = CharSet::literal(char::from(start))
                        .union(CharSet::literal(char::from(start + 1)))
                        .union(CharSet::literal(char::from(start + 2)));
                    let expected =
                        alloc::format!("^[{}-{}]*$", char::from(start), char::from(start + 2));
                    proptest::prop_assert_eq!(triple.to_regex_pattern(), Some(expected));
                    let pat_any = cs.to_regex_pattern();
                    let expect_some = if cs.allow_non_ascii {
                        cs.ascii_mask != u128::MAX
                    } else {
                        cs.ascii_mask != 0
                    };
                    proptest::prop_assert_eq!(pat_any.is_some(), expect_some);
                    proptest::prop_assert_eq!(CharSet::ANY.to_regex_pattern(), None);
                    proptest::prop_assert_eq!(CharSet::EMPTY.to_regex_pattern(), None);

                    let neg_non_empty = CharSet {
                        ascii_mask: cs.ascii_mask & !(1u128 << b'z'),
                        allow_non_ascii: true,
                    };
                    let neg_pat = neg_non_empty.to_regex_pattern().unwrap();
                    proptest::prop_assert!(neg_pat.starts_with("^[^"));
                    proptest::prop_assert!(neg_pat.ends_with("]*$"));
                    proptest::prop_assert_eq!(
                        CharSet::literal('é').to_regex_pattern(),
                        Some(String::from("^[^\0-\x7f]*$"))
                    );
                    proptest::prop_assert_eq!(
                        CharSet { ascii_mask: u128::MAX ^ (1u128 << b'z'), allow_non_ascii: true }
                            .to_regex_pattern(),
                        Some(String::from("^[^z]*$"))
                    );

                    let non_empty =
                        CharSet { ascii_mask: cs.ascii_mask | 1, allow_non_ascii: false };
                    let pat = non_empty.to_regex_pattern().unwrap();
                    proptest::prop_assert!(pat.starts_with("^["));
                    proptest::prop_assert!(pat.ends_with("]*$"));
                    proptest::prop_assert!(!pat.starts_with("^[^"));

                    // Cover run lengths 1, 2, >=3, byte 0x7f boundary, and all 5 escaped chars:
                    proptest::prop_assert_eq!(
                        CharSet::literal('a').to_regex_pattern(),
                        Some(String::from("^[a]*$"))
                    );
                    proptest::prop_assert_eq!(
                        CharSet::literal('a').union(CharSet::literal('b')).to_regex_pattern(),
                        Some(String::from("^[ab]*$"))
                    );
                    proptest::prop_assert_eq!(
                        CharSet::ASCII_DIGIT.to_regex_pattern(),
                        Some(String::from("^[0-9]*$"))
                    );
                    proptest::prop_assert_eq!(
                        CharSet::literal('~').union(CharSet::literal('\x7f')).to_regex_pattern(),
                        Some(String::from("^[~\x7f]*$"))
                    );
                    for (ch, expected) in [
                        ('\\', "^[\\\\]*$"),
                        ('-', "^[\\-]*$"),
                        (']', "^[\\]]*$"),
                        ('^', "^[\\^]*$"),
                        ('[', "^[\\[]*$"),
                    ] {
                        proptest::prop_assert_eq!(
                            CharSet::literal(ch).to_regex_pattern(),
                            Some(String::from(expected))
                        );
                    }
                    Ok(())
                })
                .unwrap();
            }
        }
    }

    mod schema {
        mod intersect {
            use alloc::vec;

            use super::super::super::{CharSet, Schema};

            #[test]
            fn matches_direct_containment_between_adjacent_floats() {
                use proptest::test_runner::{Config, TestRunner};
                TestRunner::new(Config {
                    cases: 256,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(i16::MIN..=i16::MAX, -3_i32..=3, -3_i32..=3), |(n, a, b)| {
                    use crate::FloatCarrier;
                    let x = f32::from(n);
                    let points = [x.next_down(), x, x.next_up()];
                    let narrow = Schema::Float32Interval { min: points[0], max: points[2] };
                    let center = f64::from(x);
                    let cut = |offset: i32| {
                        let neighbor = if offset < 0 { points[0] } else { points[2] };
                        center + (f64::from(neighbor) - center) * f64::from(offset.abs()) / 4.0
                    };
                    let lo = cut(a.min(b));
                    let hi = cut(a.max(b));
                    let wide = Schema::FloatInterval { min: lo, max: hi };
                    let common = narrow.intersect(&wide);
                    assert_eq!(common, wide.intersect(&narrow));
                    let bounds = f32::clamp_range_inward(lo, hi);
                    let inside =
                        points.map(f64::from).into_iter().filter(|y| (lo..=hi).contains(y));
                    let ends = inside.fold(None, |ends: Option<(f64, f64)>, y| {
                        Some((ends.map_or(y, |(first, _)| first), y))
                    });
                    assert_eq!(Some(bounds).filter(|(min, max)| min <= max), ends);
                    for point in points {
                        let y = f64::from(point);
                        let expected = (lo..=hi).contains(&y);
                        assert_eq!(common.denotes_f64(y), expected);
                        assert_eq!((bounds.0..=bounds.1).contains(&y), expected);
                    }
                    assert_eq!(bounds.0 > bounds.1, !wide.denotes_f64(center));
                    assert_eq!(common == Schema::Empty, !wide.denotes_f64(center));
                    Ok(())
                })
                .unwrap();
            }

            #[test]
            fn clips_mixed_intervals_at_adjacent_f32_values() {
                use proptest::test_runner::{Config, TestRunner};

                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(1_u32..0x0080_0000, 0x0080_0000_u32..0x7f7f_ffff), |(tiny, normal)| {
                    for bits in [tiny, normal] {
                        let x = f32::from_bits(bits);
                        let y = f32::from_bits(bits + 1);
                        let lo = f64::from(x);
                        let hi = f64::from(y);
                        let mid = f64::midpoint(lo, hi);
                        let narrow = Schema::Float32Interval { min: 0.0, max: y };
                        for (min, max, expected) in [
                            (lo, mid, Schema::Float32Interval { min: x, max: x }),
                            (mid, hi, Schema::Float32Interval { min: y, max: y }),
                            (mid, mid, Schema::Empty),
                            (f64::NAN, hi, Schema::Empty),
                            (lo, f64::NAN, Schema::Empty),
                        ] {
                            let wide = Schema::FloatInterval { min, max };
                            assert_eq!(narrow.intersect(&wide), expected);
                            assert_eq!(wide.intersect(&narrow), expected);
                        }
                        let wide = Schema::FloatInterval { min: lo, max: hi };
                        for (min, max) in [(f32::NAN, y), (x, f32::NAN)] {
                            let invalid = Schema::Float32Interval { min, max };
                            assert_eq!(invalid.intersect(&wide), Schema::Empty);
                        }
                    }
                    Ok(())
                })
                .unwrap();
            }

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn int_float_and_opaque_intersection_preserves_denotation(
                    any_schema in proptest::prelude::any::<Schema>(),
                    a1 in -50i128..=50,
                    b1 in -50i128..=50,
                    a2 in -50i128..=50,
                    b2 in -50i128..=50,
                    probe in -60i128..=60,
                ) {
                    proptest::prop_assert_eq!(Schema::Opaque.intersect(&any_schema), any_schema.clone());
                    proptest::prop_assert_eq!(any_schema.intersect(&Schema::Opaque), any_schema.clone());
                    proptest::prop_assert_eq!(Schema::Empty.intersect(&any_schema), Schema::Empty);
                    proptest::prop_assert_eq!(any_schema.intersect(&Schema::Empty), Schema::Empty);
                    let s1 = Schema::IntInterval { min: a1.min(b1), max: a1.max(b1) };
                    let s2 = Schema::IntInterval { min: a2.min(b2), max: a2.max(b2) };
                    let inter = s1.intersect(&s2);
                    proptest::prop_assert_eq!(
                        inter.denotes_i128(probe),
                        s1.denotes_i128(probe) && s2.denotes_i128(probe)
                    );
                    proptest::prop_assert_eq!(Schema::Opaque.intersect(&s1), s1.clone());
                    proptest::prop_assert_eq!(s1.intersect(&Schema::Opaque), s1.clone());
                    proptest::prop_assert_eq!(Schema::Empty.intersect(&s1), Schema::Empty);
                    proptest::prop_assert_eq!(
                        Schema::IntInterval { min: 0, max: 5 }
                            .intersect(&Schema::IntInterval { min: 6, max: 10 }),
                        Schema::Empty
                    );
                    let nz_a = Schema::NonZeroIntInterval { min: -10, max: 10 };
                    let nz_b = Schema::NonZeroIntInterval { min: -4, max: 6 };
                    let nz_inter = nz_a.intersect(&nz_b);
                    proptest::prop_assert_eq!(
                        nz_inter.denotes_i128(probe),
                        nz_a.denotes_i128(probe) && nz_b.denotes_i128(probe)
                    );
                    let nz_with_int = nz_a.intersect(&s1);
                    proptest::prop_assert_eq!(
                        nz_with_int.denotes_i128(probe),
                        nz_a.denotes_i128(probe) && s1.denotes_i128(probe)
                    );
                    let int_with_nz = s1.intersect(&nz_a);
                    proptest::prop_assert_eq!(int_with_nz, nz_with_int);

                    #[allow(clippy::cast_precision_loss)]
                    let f1 = Schema::FloatInterval {
                        min: a1.min(b1) as f64,
                        max: a1.max(b1) as f64,
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let f2 = Schema::FloatInterval {
                        min: a2.min(b2) as f64,
                        max: a2.max(b2) as f64,
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let fprobe = probe as f64;
                    let finter = f1.intersect(&f2);
                    proptest::prop_assert_eq!(
                        finter.denotes_f64(fprobe),
                        f1.denotes_f64(fprobe) && f2.denotes_f64(fprobe)
                    );
                    proptest::prop_assert_eq!(
                        Schema::IntInterval { min: 5, max: 5 }
                            .intersect(&Schema::IntInterval { min: 5, max: 5 }),
                        Schema::IntInterval { min: 5, max: 5 }
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: 1.5, max: 1.5 }
                            .intersect(&Schema::FloatInterval { min: 1.5, max: 1.5 }),
                        Schema::FloatInterval { min: 1.5, max: 1.5 }
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: 0.0, max: 1.0 }
                            .intersect(&Schema::FloatInterval { min: 2.0, max: 3.0 }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: f64::NAN, max: 1.0 }.intersect(&f2),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: 0.0, max: f64::NAN }.intersect(&f2),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        f1.intersect(&Schema::FloatInterval { min: f64::NAN, max: 1.0 }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        f1.intersect(&Schema::FloatInterval { min: 0.0, max: f64::NAN }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: f64::INFINITY, max: f64::INFINITY }.intersect(
                            &Schema::FloatInterval { min: f64::INFINITY, max: f64::INFINITY }
                        ),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: f64::NEG_INFINITY, max: f64::NEG_INFINITY }
                            .intersect(&Schema::FloatInterval {
                                min: f64::NEG_INFINITY,
                                max: f64::NEG_INFINITY,
                            }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::FloatInterval { min: f64::NEG_INFINITY, max: f64::INFINITY }
                            .intersect(&Schema::FloatInterval {
                                min: f64::NEG_INFINITY,
                                max: f64::INFINITY,
                            }),
                        Schema::FloatInterval { min: f64::MIN, max: f64::MAX }
                    );
                    proptest::prop_assert_eq!(s1.intersect(&f1), Schema::Empty);

                    #[allow(clippy::cast_precision_loss)]
                    let f32_1 = Schema::Float32Interval {
                        min: a1.min(b1) as f32,
                        max: a1.max(b1) as f32,
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let f32_2 = Schema::Float32Interval {
                        min: a2.min(b2) as f32,
                        max: a2.max(b2) as f32,
                    };
                    let f32_inter = f32_1.intersect(&f32_2);
                    proptest::prop_assert_eq!(
                        f32_inter.denotes_f64(fprobe),
                        f32_1.denotes_f64(fprobe) && f32_2.denotes_f64(fprobe)
                    );
                    proptest::prop_assert_eq!(
                        Schema::Float32Interval { min: 0.0, max: 1.0 }
                            .intersect(&Schema::Float32Interval { min: 2.0, max: 3.0 }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::Float32Interval { min: f32::NAN, max: 1.0 }.intersect(&f32_2),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        Schema::Float32Interval { min: 0.0, max: f32::NAN }.intersect(&f32_2),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        f32_1.intersect(&Schema::Float32Interval { min: f32::NAN, max: 1.0 }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        f32_1.intersect(&Schema::Float32Interval { min: 0.0, max: f32::NAN }),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(f32_1.intersect(&f1), f32_1.clone());
                    proptest::prop_assert_eq!(f1.intersect(&f32_1), f32_1);
                }
            }

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn str_intersection_enforces_bounds_alphabet_utf8_and_opacity(
                    min_c in 0usize..=4,
                    max_c in proptest::option::of(0usize..=6),
                    min_b in 0usize..=6,
                    max_b in proptest::option::of(0usize..=8),
                    op1 in proptest::prelude::any::<bool>(),
                    op2 in proptest::prelude::any::<bool>(),
                    probe in proptest::string::string_regex("[0-9a-z]{0,6}")
                        .expect("valid pattern"),
                ) {
                    let s1 = Schema::Str {
                        min_chars: min_c,
                        max_chars: max_c,
                        min_bytes: min_b,
                        max_bytes: max_b,
                        charset: CharSet::ASCII_ALPHANUMERIC,
                        opaque: op1,
                    };
                    let s2 = Schema::Str {
                        min_chars: 1,
                        max_chars: Some(4),
                        min_bytes: 1,
                        max_bytes: Some(6),
                        charset: CharSet::ASCII_DIGIT,
                        opaque: op2,
                    };
                    let inter = s1.intersect(&s2);
                    if s1.denotes_str(&probe) && s2.denotes_str(&probe) {
                        proptest::prop_assert!(inter.denotes_str(&probe));
                    }

                    // Deterministically exercise every Str empty/non-empty & opacity branch:
                    let mk = |mc, xc, mb, xb, cs, op| Schema::Str {
                        min_chars: mc,
                        max_chars: xc,
                        min_bytes: mb,
                        max_bytes: xb,
                        charset: cs,
                        opaque: op,
                    };
                    proptest::prop_assert_eq!(
                        mk(4, None, 0, None, CharSet::ANY, false)
                            .intersect(&mk(0, Some(2), 0, None, CharSet::ANY, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(0, None, 4, None, CharSet::ANY, false)
                            .intersect(&mk(0, None, 0, Some(2), CharSet::ANY, false)),
                        Schema::Empty
                    );
                    let non_ascii_only = CharSet { ascii_mask: 0, allow_non_ascii: true };
                    proptest::prop_assert_eq!(
                        mk(0, None, 1, Some(1), non_ascii_only, false)
                            .intersect(&mk(0, None, 1, Some(1), non_ascii_only, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_ne!(
                        mk(0, None, 1, Some(2), non_ascii_only, false)
                            .intersect(&mk(0, None, 1, Some(2), non_ascii_only, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_ne!(
                        mk(0, None, 0, None, CharSet::ASCII_DIGIT, false)
                            .intersect(&mk(0, None, 0, None, CharSet::ASCII_UPPERCASE, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(1, None, 0, None, CharSet::ASCII_DIGIT, false)
                            .intersect(&mk(0, None, 0, None, CharSet::ASCII_UPPERCASE, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(0, None, 1, None, CharSet::ASCII_DIGIT, false)
                            .intersect(&mk(0, None, 0, None, CharSet::ASCII_UPPERCASE, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_ne!(
                        mk(0, Some(2), 8, None, CharSet::ANY, false)
                            .intersect(&mk(0, Some(2), 8, None, CharSet::ANY, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(0, Some(2), 9, None, CharSet::ANY, false)
                            .intersect(&mk(0, Some(2), 9, None, CharSet::ANY, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_ne!(
                        mk(3, None, 0, Some(3), CharSet::ANY, false)
                            .intersect(&mk(3, None, 0, Some(3), CharSet::ANY, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(4, None, 0, Some(3), CharSet::ANY, false)
                            .intersect(&mk(4, None, 0, Some(3), CharSet::ANY, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_ne!(
                        mk(1, Some(4), 4, Some(10), CharSet::ASCII_DIGIT, false)
                            .intersect(&mk(1, Some(4), 4, Some(10), CharSet::ASCII_DIGIT, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(1, Some(4), 5, Some(10), CharSet::ASCII_DIGIT, false)
                            .intersect(&mk(1, Some(4), 5, Some(10), CharSet::ASCII_DIGIT, false)),
                        Schema::Empty
                    );
                    let non_ascii = CharSet { ascii_mask: 0, allow_non_ascii: true };
                    proptest::prop_assert_ne!(
                        mk(3, Some(5), 0, Some(6), non_ascii, false)
                            .intersect(&mk(3, Some(5), 0, Some(6), non_ascii, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(3, Some(5), 0, Some(5), non_ascii, false)
                            .intersect(&mk(3, Some(5), 0, Some(5), non_ascii, false)),
                        Schema::Empty
                    );
                    let half_max = usize::MAX / 2;
                    proptest::prop_assert_ne!(
                        mk(half_max, None, 0, None, non_ascii, false)
                            .intersect(&mk(half_max, None, 0, None, non_ascii, false)),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        mk(half_max + 1, None, 0, None, non_ascii, false)
                            .intersect(&mk(half_max + 1, None, 0, None, non_ascii, false)),
                        Schema::Empty
                    );
                    for (l_op, r_op) in [(false, false), (false, true), (true, false), (true, true)]
                    {
                        proptest::prop_assert_eq!(
                            mk(0, None, 0, None, CharSet::ANY, l_op)
                                .intersect(&mk(0, None, 0, None, CharSet::ANY, r_op)),
                            mk(0, None, 0, None, CharSet::ANY, l_op || r_op)
                        );
                    }
                }
            }

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn closed_set_seq_and_map_intersection_laws(
                    a_min in 0usize..=5,
                    b_min in 0usize..=5,
                    a_max in proptest::option::of(0usize..=8),
                    b_max in proptest::option::of(0usize..=8),
                ) {
                    let cs1 = Schema::ClosedSet { variants: vec!["a", "b"], opaque: false };
                    let cs2 = Schema::ClosedSet { variants: vec!["b", "c"], opaque: false };
                    let cs3 = Schema::ClosedSet { variants: vec!["z"], opaque: false };
                    let tiers = Schema::ClosedSet { variants: vec!["free", "pro", "vip"], opaque: false };
                    let str_s = Schema::Str {
                        min_chars: a_min,
                        max_chars: a_max.map(|d| a_min + d),
                        min_bytes: 0,
                        max_bytes: None,
                        charset: CharSet::ASCII_LOWERCASE,
                        opaque: false,
                    };
                    let lr = str_s.intersect(&tiers);
                    let rl = tiers.intersect(&str_s);
                    proptest::prop_assert_eq!(&lr, &rl);
                    for probe in ["free", "pro", "vip", "other"] {
                        proptest::prop_assert_eq!(
                            lr.denotes_str(probe),
                            str_s.denotes_str(probe) && tiers.denotes_str(probe)
                        );
                    }
                    let opaque_str = Schema::Str {
                        min_chars: 1,
                        max_chars: Some(3),
                        min_bytes: 1,
                        max_bytes: Some(4),
                        charset: CharSet::ANY,
                        opaque: true,
                    };
                    let mixed_cs = Schema::ClosedSet { variants: vec!["aa", "bb", "toolong"], opaque: false };
                    let ab_cs = Schema::ClosedSet { variants: vec!["ab"], opaque: false };
                    let expected_opaque =
                        Schema::ClosedSet { variants: vec!["aa", "bb"], opaque: true };
                    proptest::prop_assert_eq!(opaque_str.intersect(&mixed_cs), expected_opaque.clone());
                    proptest::prop_assert_eq!(mixed_cs.intersect(&opaque_str), expected_opaque.clone());
                    proptest::prop_assert_eq!(expected_opaque.intersect(&ab_cs), Schema::Empty);
                    let cs_op_left = Schema::ClosedSet { variants: vec!["a", "b"], opaque: true };
                    let cs_op_right = Schema::ClosedSet { variants: vec!["b", "c"], opaque: true };
                    proptest::prop_assert_eq!(
                        cs_op_left.intersect(&cs2),
                        Schema::ClosedSet { variants: vec!["b"], opaque: true }
                    );
                    proptest::prop_assert_eq!(
                        cs1.intersect(&cs_op_right),
                        Schema::ClosedSet { variants: vec!["b"], opaque: true }
                    );
                    proptest::prop_assert_eq!(
                        Schema::Str {
                            min_chars: 1,
                            max_chars: Some(3),
                            min_bytes: 1,
                            max_bytes: Some(4),
                            charset: CharSet::ANY,
                            opaque: false,
                        }
                        .intersect(&cs_op_left),
                        Schema::ClosedSet { variants: vec!["a", "b"], opaque: true }
                    );
                    proptest::prop_assert_eq!(
                        Schema::Str {
                            min_chars: 5,
                            max_chars: Some(6),
                            min_bytes: 5,
                            max_bytes: Some(6),
                            charset: CharSet::ANY,
                            opaque: true,
                        }
                        .intersect(&mixed_cs),
                        Schema::Empty
                    );
                    proptest::prop_assert_eq!(
                        cs1.intersect(&cs2),
                        Schema::ClosedSet { variants: vec!["b"], opaque: false }
                    );
                    proptest::prop_assert_eq!(cs1.intersect(&cs3), Schema::Empty);

                    let expected_min = a_min.max(b_min);
                    let expected_max = match (a_max, b_max) {
                        (Some(x), Some(y)) => Some(x.min(y)),
                        (Some(x), None) | (None, Some(x)) => Some(x),
                        (None, None) => None,
                    };
                    for (u1, u2) in [(false, false), (false, true), (true, false), (true, true)] {
                        let seq1 = Schema::Seq { min_items: a_min, max_items: a_max, unique_items: u1 };
                        let seq2 = Schema::Seq { min_items: b_min, max_items: b_max, unique_items: u2 };
                        let expected_seq = if expected_max.is_some_and(|mx| expected_min > mx) {
                            Schema::Empty
                        } else {
                            Schema::Seq {
                                min_items: expected_min,
                                max_items: expected_max,
                                unique_items: u1 || u2,
                            }
                        };
                        proptest::prop_assert_eq!(seq1.intersect(&seq2), expected_seq);
                    }

                    let map1 = Schema::Map { min_entries: a_min, max_entries: a_max };
                    let map2 = Schema::Map { min_entries: b_min, max_entries: b_max };
                    let expected_map = if expected_max.is_some_and(|mx| expected_min > mx) {
                        Schema::Empty
                    } else {
                        Schema::Map { min_entries: expected_min, max_entries: expected_max }
                    };
                    proptest::prop_assert_eq!(map1.intersect(&map2), expected_map);

                    // Deterministically hit all 4 `min_opt` arms + empty/non-empty Seq & Map:
                    let exact_str = Schema::Str {
                        min_chars: 4,
                        max_chars: Some(4),
                        min_bytes: 4,
                        max_bytes: Some(4),
                        charset: CharSet::ASCII_DIGIT,
                        opaque: false,
                    };
                    proptest::prop_assert_eq!(exact_str.intersect(&exact_str), exact_str);
                    let s_some = Schema::Seq { min_items: 1, max_items: Some(4), unique_items: false };
                    let s_eq = Schema::Seq { min_items: 4, max_items: Some(4), unique_items: false };
                    proptest::prop_assert_eq!(s_eq.intersect(&s_eq), s_eq);
                    let m_eq = Schema::Map { min_entries: 4, max_entries: Some(4) };
                    proptest::prop_assert_eq!(m_eq.intersect(&m_eq), m_eq);
                    let s_none = Schema::Seq { min_items: 2, max_items: None, unique_items: false };
                    let s_hi = Schema::Seq { min_items: 5, max_items: Some(6), unique_items: false };
                    proptest::prop_assert_eq!(
                        s_some.intersect(&s_some),
                        Schema::Seq { min_items: 1, max_items: Some(4), unique_items: false }
                    );
                    proptest::prop_assert_eq!(
                        s_some.intersect(&s_none),
                        Schema::Seq { min_items: 2, max_items: Some(4), unique_items: false }
                    );
                    proptest::prop_assert_eq!(
                        s_none.intersect(&s_some),
                        Schema::Seq { min_items: 2, max_items: Some(4), unique_items: false }
                    );
                    proptest::prop_assert_eq!(
                        s_none.intersect(&s_none),
                        Schema::Seq { min_items: 2, max_items: None, unique_items: false }
                    );
                    proptest::prop_assert_eq!(s_some.intersect(&s_hi), Schema::Empty);

                    let m_some = Schema::Map { min_entries: 1, max_entries: Some(4) };
                    let m_none = Schema::Map { min_entries: 0, max_entries: None };
                    let m_hi = Schema::Map { min_entries: 5, max_entries: None };
                    proptest::prop_assert_eq!(m_some.intersect(&m_some), m_some.clone());
                    proptest::prop_assert_eq!(m_none.intersect(&m_none), m_none);
                    proptest::prop_assert_eq!(m_some.intersect(&m_hi), Schema::Empty);
                }
            }
        }

        mod denotes_i128 {
            use super::super::super::Schema;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn agrees_with_closed_interval_membership(
                    a in -1_000i128..=1_000,
                    b in -1_000i128..=1_000,
                    probe in -1_100i128..=1_100,
                ) {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    let s = Schema::IntInterval { min: lo, max: hi };
                    proptest::prop_assert_eq!(s.denotes_i128(probe), (lo..=hi).contains(&probe));
                    let nz = Schema::NonZeroIntInterval { min: -(lo.abs() + 1), max: hi.abs() + 1 };
                    proptest::prop_assert!(!nz.denotes_i128(0));
                    proptest::prop_assert_eq!(
                        nz.denotes_i128(probe),
                        probe != 0 && (-(lo.abs() + 1)..=(hi.abs() + 1)).contains(&probe)
                    );
                    proptest::prop_assert!(s.denotes_i128(lo));
                    proptest::prop_assert!(s.denotes_i128(hi));
                    proptest::prop_assert!(!s.denotes_i128(lo - 1));
                    proptest::prop_assert!(!s.denotes_i128(hi + 1));
                    proptest::prop_assert!(!Schema::Empty.denotes_i128(probe));
                    proptest::prop_assert!(!Schema::Opaque.denotes_i128(probe));
                }
            }
        }

        mod denotes_f64 {
            use super::super::super::Schema;

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn agrees_with_finite_interval_membership(
                    a in -100.0f64..=100.0,
                    b in -100.0f64..=100.0,
                    probe in -110.0f64..=110.0,
                ) {
                    let lo = a.min(b);
                    let hi = a.max(b);
                    let s = Schema::FloatInterval { min: lo, max: hi };
                    proptest::prop_assert_eq!(s.denotes_f64(probe), probe >= lo && probe <= hi);
                    proptest::prop_assert!(s.denotes_f64(lo));
                    proptest::prop_assert!(s.denotes_f64(hi));
                    proptest::prop_assert!(!s.denotes_f64(lo - 1.0));
                    proptest::prop_assert!(!s.denotes_f64(hi + 1.0));
                    proptest::prop_assert!(!s.denotes_f64(f64::NAN));
                    proptest::prop_assert!(!s.denotes_f64(f64::INFINITY));
                    proptest::prop_assert!(!s.denotes_f64(f64::NEG_INFINITY));
                    proptest::prop_assert!(!Schema::Empty.denotes_f64(lo));
                    proptest::prop_assert!(!Schema::Opaque.denotes_f64(lo));

                    #[allow(clippy::cast_possible_truncation)]
                    let lo32 = lo as f32;
                    #[allow(clippy::cast_possible_truncation)]
                    let hi32 = hi as f32;
                    let s32 = Schema::Float32Interval { min: lo32, max: hi32 };
                    proptest::prop_assert_eq!(
                        s32.denotes_f64(probe),
                        probe >= f64::from(lo32) && probe <= f64::from(hi32)
                    );
                    proptest::prop_assert!(s32.denotes_f64(f64::from(lo32)));
                    proptest::prop_assert!(s32.denotes_f64(f64::from(hi32)));
                    proptest::prop_assert!(!s32.denotes_f64(f64::from(lo32) - 1.0));
                    proptest::prop_assert!(!s32.denotes_f64(f64::from(hi32) + 1.0));
                }
            }
        }

        mod denotes_str {
            use alloc::{format, vec};

            use super::super::super::{CharSet, Schema};

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn agrees_with_str_and_closed_set_oracles(
                    s in proptest::string::string_regex(".*").expect("valid pattern"),
                    digit in b'0'..=b'9',
                ) {
                    let bounded = Schema::Str {
                        min_chars: 2,
                        max_chars: Some(3),
                        min_bytes: 2,
                        max_bytes: Some(4),
                        charset: CharSet::ASCII_DIGIT,
                        opaque: false,
                    };
                    let all_digits = s.chars().all(|ch| ch.is_ascii_digit());
                    let expected = (2..=4).contains(&s.len())
                        && (2..=3).contains(&s.chars().count())
                        && all_digits;
                    proptest::prop_assert_eq!(bounded.denotes_str(&s), expected);

                    let d = char::from(digit);
                    let one = format!("{d}");
                    let two = format!("{d}{d}");
                    let four = format!("{d}{d}{d}{d}");
                    let five = format!("{d}{d}{d}{d}{d}");
                    let bad_char = format!("{d}a");
                    proptest::prop_assert!(!bounded.denotes_str(&one));
                    proptest::prop_assert!(!bounded.denotes_str(&five));
                    proptest::prop_assert!(!bounded.denotes_str("é"));
                    proptest::prop_assert!(!bounded.denotes_str(&four));
                    proptest::prop_assert!(!bounded.denotes_str(&bad_char));
                    proptest::prop_assert!(bounded.denotes_str(&two));

                    // Byte-only and char-only schemas kill `||` -> `&&` independently:
                    let bytes_only = Schema::Str {
                        min_chars: 0,
                        max_chars: None,
                        min_bytes: 2,
                        max_bytes: Some(4),
                        charset: CharSet::ASCII_DIGIT,
                        opaque: false,
                    };
                    proptest::prop_assert!(!bytes_only.denotes_str(&one));
                    proptest::prop_assert!(!bytes_only.denotes_str(&five));
                    proptest::prop_assert!(bytes_only.denotes_str(&two));
                    proptest::prop_assert!(bytes_only.denotes_str(&four));

                    let chars_only = Schema::Str {
                        min_chars: 2,
                        max_chars: Some(3),
                        min_bytes: 0,
                        max_bytes: None,
                        charset: CharSet::ASCII_DIGIT,
                        opaque: false,
                    };
                    let three = format!("{d}{d}{d}");
                    proptest::prop_assert!(!chars_only.denotes_str(&one));
                    proptest::prop_assert!(!chars_only.denotes_str(&four));
                    proptest::prop_assert!(chars_only.denotes_str(&two));
                    proptest::prop_assert!(chars_only.denotes_str(&three));

                    let unbounded = Schema::Str {
                        min_chars: 0,
                        max_chars: None,
                        min_bytes: 0,
                        max_bytes: None,
                        charset: CharSet::ASCII_DIGIT,
                        opaque: false,
                    };
                    proptest::prop_assert!(unbounded.denotes_str(""));
                    proptest::prop_assert!(unbounded.denotes_str(&one));
                    proptest::prop_assert!(!unbounded.denotes_str("a"));

                    let cs = Schema::ClosedSet { variants: vec!["alpha", "beta"], opaque: false };
                    proptest::prop_assert_eq!(
                        cs.denotes_str(&s),
                        s == "alpha" || s == "beta"
                    );
                    proptest::prop_assert!(cs.denotes_str("alpha"));
                    proptest::prop_assert!(!cs.denotes_str("gamma"));

                    proptest::prop_assert!(!Schema::Opaque.denotes_str(&s));
                    proptest::prop_assert!(!Schema::Empty.denotes_str(""));
                }
            }
        }

        mod of_closed_set {
            use alloc::vec;

            use super::super::super::{ClosedSet, Schema};
            use crate::kernel::Value;

            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Tier {
                Free,
                Pro,
                Enterprise,
            }
            impl Value for Tier {}
            impl ClosedSet for Tier {
                const COUNT: usize = 3;
                fn index(self) -> usize {
                    match self {
                        Self::Free => 0,
                        Self::Pro => 1,
                        Self::Enterprise => 2,
                    }
                }
                fn as_str(self) -> &'static str {
                    match self {
                        Self::Free => "free",
                        Self::Pro => "pro",
                        Self::Enterprise => "enterprise",
                    }
                }
                fn members() -> &'static [Self] {
                    &[Self::Free, Self::Pro, Self::Enterprise]
                }
            }

            proptest::proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]
                #[test]
                fn denotes_every_member_and_matches_member_wire_list(
                    member in crate::boundary::testing::closed_set_strategy::<Tier>(),
                ) {
                    let schema = Schema::of_closed_set::<Tier>();
                    proptest::prop_assert_eq!(Tier::members()[member.index()], member);
                    proptest::prop_assert!(schema.denotes_str(member.as_str()));
                    proptest::prop_assert_eq!(
                        schema,
                        Schema::ClosedSet { variants: vec!["free", "pro", "enterprise"], opaque: false }
                    );
                }
            }
        }
    }

    mod len_chars {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{LenChars, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_len_chars_predicate(
                        s in proptest::string::string_regex(".*").expect("valid pattern"),
                    ) {
                        let schema = LenChars::<2, 6>::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            LenChars::<2, 6>::check(&s).is_ok()
                        );
                    }
                }
            }
        }
    }

    mod len_bytes {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{LenBytes, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_len_bytes_predicate(
                        s in proptest::string::string_regex(".*").expect("valid pattern"),
                    ) {
                        let schema = LenBytes::<1, 6>::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            LenBytes::<1, 6>::check(&s).is_ok()
                        );
                    }
                }
            }
        }
    }

    mod len_bytes_either {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{LenBytesEither, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn envelope_is_order_independent_and_overapproximates_predicate(
                        s in proptest::string::string_regex("[a-z]{0,10}").expect("valid pattern"),
                    ) {
                        let asc = LenBytesEither::<3, 6>::str_schema();
                        let desc = LenBytesEither::<6, 3>::str_schema();
                        proptest::prop_assert_eq!(&asc, &desc);
                        if LenBytesEither::<3, 6>::check(&s).is_ok() {
                            proptest::prop_assert!(asc.denotes_str(&s));
                        }
                    }
                }
            }
        }
    }

    mod non_empty {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{NonEmpty, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_non_empty_predicate(
                        s in proptest::string::string_regex(".*").expect("valid pattern"),
                    ) {
                        let schema = NonEmpty::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            NonEmpty::check(&s).is_ok()
                        );
                    }
                }
            }
        }
    }

    mod each_char {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{
                    AsciiDigit, CharLiteral, CharOr, EachChar, Schema, StrSchemaOf,
                };
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_each_char_predicate(
                        s in proptest::string::string_regex("[0-9a-z]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = EachChar::<AsciiDigit>::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            EachChar::<AsciiDigit>::check(&s).is_ok()
                        );
                        let non_ascii = EachChar::<CharLiteral<'é'>>::str_schema();
                        let non_ascii_opaque = matches!(non_ascii, Schema::Str { opaque: true, .. });
                        proptest::prop_assert!(non_ascii_opaque);
                        let mixed = EachChar::<CharOr<AsciiDigit, CharLiteral<'é'>>>::str_schema();
                        let mixed_opaque = matches!(mixed, Schema::Str { opaque: true, .. });
                        proptest::prop_assert!(mixed_opaque);
                    }
                }
            }
        }
    }

    mod normal_relative_path {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{NormalRelativePath, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn overapproximates_normal_relative_path_and_rejects_empty(
                        s in proptest::string::string_regex("[a-z/\\.]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = NormalRelativePath::str_schema();
                        proptest::prop_assert!(!schema.denotes_str(""));
                        if NormalRelativePath::check(&s).is_ok() {
                            proptest::prop_assert!(schema.denotes_str(&s));
                        }
                    }
                }
            }
        }
    }

    mod is_trimmed {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{IsTrimmed, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn overapproximates_is_trimmed(
                        s in proptest::string::string_regex("[ a-z\t]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = IsTrimmed::str_schema();
                        if IsTrimmed::check(&s).is_ok() {
                            proptest::prop_assert!(schema.denotes_str(&s));
                        }
                    }
                }
            }
        }
    }

    mod is_ascii_trimmed {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{IsAsciiTrimmed, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn overapproximates_is_ascii_trimmed(
                        s in proptest::string::string_regex("[ a-z\t]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = IsAsciiTrimmed::str_schema();
                        if IsAsciiTrimmed::check(&s).is_ok() {
                            proptest::prop_assert!(schema.denotes_str(&s));
                        }
                    }
                }
            }
        }
    }

    mod is_ascii_uppercase {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{IsAsciiUppercase, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_is_ascii_uppercase(
                        s in proptest::string::string_regex("[a-zA-Z0-9é]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = IsAsciiUppercase::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            IsAsciiUppercase::check(&s).is_ok()
                        );
                    }
                }
            }
        }
    }

    mod is_ascii_lowercase {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{IsAsciiLowercase, StrSchemaOf};
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_is_ascii_lowercase(
                        s in proptest::string::string_regex("[a-zA-Z0-9É]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = IsAsciiLowercase::str_schema();
                        proptest::prop_assert_eq!(
                            schema.denotes_str(&s),
                            IsAsciiLowercase::check(&s).is_ok()
                        );
                    }
                }
            }
        }
    }

    mod and {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{
                    And, AsciiDigit, EachChar, LenBytes, LenChars, Schema, StrSchemaOf,
                };
                use crate::kernel::Predicate;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn denotes_agrees_with_conjunction_of_str_predicates(
                        s in proptest::string::string_regex("[0-9a-z]{0,8}")
                            .expect("valid pattern"),
                    ) {
                        let schema = And::<LenChars<2, 5>, EachChar<AsciiDigit>>::str_schema();
                        let expected = LenChars::<2, 5>::check(&s).is_ok()
                            && EachChar::<AsciiDigit>::check(&s).is_ok();
                        proptest::prop_assert_eq!(schema.denotes_str(&s), expected);
                        proptest::prop_assert_eq!(
                            And::<LenChars<5, 10>, LenBytes<1, 3>>::str_schema(),
                            Schema::Empty
                        );
                    }
                }
            }
        }

        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{And, PredicateSchema, Schema, Within};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_conjunction_of_predicates(x in -5i32..=25) {
                            let schema =
                                <And<Within<1, 10>, Within<5, 20>> as PredicateSchema<i32>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_i128(i128::from(x)),
                                And::<Within<1, 10>, Within<5, 20>>::check(&x).is_ok()
                            );
                            proptest::prop_assert_eq!(
                                <And<Within<1, 4>, Within<5, 10>> as PredicateSchema<i32>>::schema(),
                                Schema::Empty
                            );
                        }
                    }
                }
            }
        }
    }

    mod within {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{PredicateSchema, Within};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_within_predicate(x in -20i32..=20) {
                            let schema = <Within<-5, 10> as PredicateSchema<i32>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_i128(i128::from(x)),
                                Within::<-5, 10>::check(&x).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod at_least {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{AtLeast, PredicateSchema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_at_least_predicate(
                            x in proptest::prelude::any::<u8>(),
                        ) {
                            let schema = <AtLeast<10> as PredicateSchema<u8>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_i128(i128::from(x)),
                                AtLeast::<10>::check(&x).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod at_most {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{AtMost, PredicateSchema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_at_most_predicate(
                            x in proptest::prelude::any::<i8>(),
                        ) {
                            let schema = <AtMost<50> as PredicateSchema<i8>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_i128(i128::from(x)),
                                AtMost::<50>::check(&x).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod index_below {
        mod predicate_schema {
            mod schema {
                mod usize {
                    use super::super::super::super::super::{IndexBelow, PredicateSchema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_index_below_predicate(
                            x in 0usize..16,
                        ) {
                            let schema =
                                <IndexBelow<6> as PredicateSchema<core::primitive::usize>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_i128(i128::try_from(x).unwrap()),
                                IndexBelow::<6>::check(&x).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod finite {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{Finite, PredicateSchema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_finite_predicate(
                            x64 in proptest::prelude::any::<f64>(),
                            x32 in proptest::prelude::any::<f32>(),
                        ) {
                            let schema64 = <Finite as PredicateSchema<f64>>::schema();
                            proptest::prop_assert_eq!(
                                schema64.denotes_f64(x64),
                                Finite::check(&x64).is_ok()
                            );
                            proptest::prop_assert!(!schema64.denotes_f64(f64::NAN));
                            proptest::prop_assert!(!schema64.denotes_f64(f64::INFINITY));

                            let schema32 = <Finite as PredicateSchema<f32>>::schema();
                            proptest::prop_assert_eq!(
                                schema32.denotes_f64(f64::from(x32)),
                                Finite::check(&x32).is_ok()
                            );
                            proptest::prop_assert!(!schema32.denotes_f64(1.0e39));
                            proptest::prop_assert!(!schema32.denotes_f64(-1.0e39));
                        }
                    }
                }
            }
        }
    }

    mod float_in_range {
        mod predicate_schema {
            mod schema {
                mod t {
                    use super::super::super::super::super::{FloatInRange, PredicateSchema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn denotes_agrees_with_float_in_range_predicate(x in -2.0f64..=2.0) {
                            let schema =
                                <FloatInRange<1, 4, 3, 4> as PredicateSchema<f64>>::schema();
                            proptest::prop_assert_eq!(
                                schema.denotes_f64(x),
                                FloatInRange::<1, 4, 3, 4>::check(&x).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod duration_in_range {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationInRange, PredicateSchema, Schema,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(nanos in 0u64..10_000) {
                            let _ = Duration::from_nanos(nanos);
                            proptest::prop_assert_eq!(
                                <DurationInRange<1, 1_000> as PredicateSchema<Duration>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    mod duration_at_least {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationAtLeast, PredicateSchema, Schema,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(nanos in 0u64..10_000) {
                            let _ = Duration::from_nanos(nanos);
                            proptest::prop_assert_eq!(
                                <DurationAtLeast<1> as PredicateSchema<Duration>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    mod duration_at_most {
        mod predicate_schema {
            mod schema {
                mod duration {
                    use core::time::Duration;

                    use super::super::super::super::super::{
                        DurationAtMost, PredicateSchema, Schema,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(nanos in 0u64..10_000) {
                            let _ = Duration::from_nanos(nanos);
                            proptest::prop_assert_eq!(
                                <DurationAtMost<1_000> as PredicateSchema<Duration>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    mod str_rule {
        mod predicate_schema {
            mod schema {
                mod string {
                    use alloc::string::String;

                    use super::super::super::super::super::{
                        LenChars, PredicateSchema, StrRule, StrSchemaOf,
                    };
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn matches_inner_str_schema_and_predicate_denotation(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                        ) {
                            let schema =
                                <StrRule<LenChars<1, 4>> as PredicateSchema<String>>::schema();
                            proptest::prop_assert_eq!(&schema, &LenChars::<1, 4>::str_schema());
                            proptest::prop_assert_eq!(
                                schema.denotes_str(&s),
                                StrRule::<LenChars<1, 4>>::check(&s).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod len_items {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{LenItems, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn schema_bounds_match_len_items_predicate(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 8),
                        ) {
                            let schema = <LenItems<1, 5> as PredicateSchema<Vec<u8>>>::schema();
                            proptest::prop_assert_eq!(
                                schema,
                                Schema::Seq { min_items: 1, max_items: Some(5), unique_items: false }
                            );
                            proptest::prop_assert_eq!(
                                (1..=5).contains(&items.len()),
                                LenItems::<1, 5>::check(&items).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    mod distinct {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{Distinct, PredicateSchema, Schema};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_unique_seq_schema(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 4),
                        ) {
                            drop(items);
                            proptest::prop_assert_eq!(
                                <Distinct as PredicateSchema<Vec<u8>>>::schema(),
                                Schema::Seq { min_items: 0, max_items: None, unique_items: true }
                            );
                        }
                    }
                }
            }
        }
    }

    mod distinct_by {
        mod predicate_schema {
            mod schema {
                mod vec {
                    use alloc::vec::Vec;

                    use super::super::super::super::super::{
                        DistinctBy, DistinctChecker, PredicateSchema, Schema,
                    };
                    use crate::primitive::{DuplicateError, check_distinct_by};

                    struct SelfKey;
                    impl DistinctChecker<u8> for SelfKey {
                        fn check_distinct(items: &[u8]) -> Result<(), DuplicateError> {
                            check_distinct_by(items, |x| x)
                        }
                    }

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_conservative_non_unique_seq_schema(
                            items in crate::boundary::testing::bounded_vec_strategy::<u8>(0, 4),
                        ) {
                            let _ = SelfKey::check_distinct(&items);
                            proptest::prop_assert_eq!(
                                <DistinctBy<SelfKey> as PredicateSchema<Vec<u8>>>::schema(),
                                Schema::Seq { min_items: 0, max_items: None, unique_items: false }
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_in_range {
        mod predicate_schema {
            mod schema {
                mod decimal {
                    use rust_decimal::Decimal;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::decimal::DecimalInRange;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(_x in 0_i64..=100_i64) {
                            proptest::prop_assert_eq!(
                                <DecimalInRange<0, 0, 100, 2> as PredicateSchema<Decimal>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "decimal")]
    mod decimal_max_scale {
        mod predicate_schema {
            mod schema {
                mod decimal {
                    use rust_decimal::Decimal;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::decimal::DecimalMaxScale;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(_x in 0_u32..=28_u32) {
                            proptest::prop_assert_eq!(
                                <DecimalMaxScale<2> as PredicateSchema<Decimal>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "url")]
    mod http_url {
        mod predicate_schema {
            mod schema {
                mod url {
                    use ::url::Url;

                    use super::super::super::super::super::{CharSet, PredicateSchema, Schema};
                    use crate::boundary::url::{HTTP_URL_MAX_LEN, HttpUrl};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_bounded_opaque_str_schema(len in 1_usize..=HTTP_URL_MAX_LEN) {
                            let schema = <HttpUrl as PredicateSchema<Url>>::schema();
                            proptest::prop_assert_eq!(
                                &schema,
                                &Schema::Str {
                                    min_chars: 1,
                                    max_chars: Some(HTTP_URL_MAX_LEN),
                                    min_bytes: 1,
                                    max_bytes: Some(HTTP_URL_MAX_LEN),
                                    charset: CharSet::ANY,
                                    opaque: true,
                                }
                            );
                            let sample = "a".repeat(len);
                            proptest::prop_assert!(schema.denotes_str(&sample));
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version {
        mod predicate_schema {
            mod schema {
                mod uuid {
                    use ::uuid::Uuid;

                    use super::super::super::super::super::{CharSet, PredicateSchema, Schema};
                    use crate::boundary::uuid::{UUID_STR_LEN, UuidVersion};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_36_byte_hex_hyphen_schema(mut bytes in proptest::prelude::any::<[u8; 16]>()) {
                            let schema = <UuidVersion<4> as PredicateSchema<Uuid>>::schema();
                            proptest::prop_assert_eq!(
                                &schema,
                                &Schema::Str {
                                    min_chars: UUID_STR_LEN,
                                    max_chars: Some(UUID_STR_LEN),
                                    min_bytes: UUID_STR_LEN,
                                    max_bytes: Some(UUID_STR_LEN),
                                    charset: CharSet::ASCII_HEX_DIGIT.union(CharSet::literal('-')),
                                    opaque: true,
                                }
                            );
                            bytes[6] = (bytes[6] & 0x0f) | (4 << 4);
                            bytes[8] = (bytes[8] & 0x3f) | 0x80;
                            let canon = alloc::format!("{}", Uuid::from_bytes(bytes));
                            proptest::prop_assert!(schema.denotes_str(&canon));
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_in_range {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateInRange;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(_d in 730_000_i32..=740_000_i32) {
                            proptest::prop_assert_eq!(
                                <DateInRange<730_000, 740_000> as PredicateSchema<NaiveDate>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_least {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateAtLeast;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(_d in 730_000_i32..=740_000_i32) {
                            proptest::prop_assert_eq!(
                                <DateAtLeast<730_000> as PredicateSchema<NaiveDate>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "chrono")]
    mod date_at_most {
        mod predicate_schema {
            mod schema {
                mod naive_date {
                    use chrono::NaiveDate;

                    use super::super::super::super::super::{PredicateSchema, Schema};
                    use crate::boundary::date::DateAtMost;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn always_returns_opaque_schema(_d in 730_000_i32..=740_000_i32) {
                            proptest::prop_assert_eq!(
                                <DateAtMost<740_000> as PredicateSchema<NaiveDate>>::schema(),
                                Schema::Opaque
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "regex")]
    mod matches_regex {
        mod str_schema_of {
            mod str_schema {
                extern crate std;
                use std::sync::LazyLock;

                use regex::Regex;

                use super::super::super::super::{CharSet, Schema, StrSchemaOf};
                use crate::boundary::pattern::{MatchesRegex, RegexPattern};

                struct DigitsRe;
                impl RegexPattern for DigitsRe {
                    fn regex() -> &'static Regex {
                        static RE: LazyLock<Regex> =
                            LazyLock::new(|| Regex::new("^[0-9]+$").unwrap());
                        &RE
                    }
                }

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn always_returns_opaque_str_schema(
                        s in proptest::prelude::any::<
                            crate::kernel::Refined<
                                alloc::string::String,
                                crate::primitive::StrRule<
                                    crate::composition::And<
                                        crate::primitive::LenChars<1, 8>,
                                        crate::primitive::EachChar<crate::primitive::AsciiDigit>,
                                    >,
                                >,
                            >,
                        >(),
                    ) {
                        let s = s.into_inner();
                        proptest::prop_assert!(DigitsRe::regex().is_match(&s));
                        proptest::prop_assert_eq!(
                            <MatchesRegex<DigitsRe> as StrSchemaOf>::str_schema(),
                            Schema::Str {
                                min_chars: 0,
                                max_chars: None,
                                min_bytes: 0,
                                max_bytes: None,
                                charset: CharSet::ANY,
                                opaque: true,
                            }
                        );
                    }
                }
            }
        }
    }

    #[cfg(feature = "unicode")]
    mod is_nfc {
        mod str_schema_of {
            mod str_schema {
                use super::super::super::super::{CharSet, Schema, StrSchemaOf};
                use crate::boundary::unicode::IsNfc;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn always_returns_opaque_str_schema(
                        s in proptest::string::string_regex(".*").expect("valid pattern"),
                    ) {
                        let schema = <IsNfc as StrSchemaOf>::str_schema();
                        proptest::prop_assert_eq!(
                            &schema,
                            &Schema::Str {
                                min_chars: 0,
                                max_chars: None,
                                min_bytes: 0,
                                max_bytes: None,
                                charset: CharSet::ANY,
                                opaque: true,
                            }
                        );
                        proptest::prop_assert!(schema.denotes_str(&s));
                    }
                }
            }
        }
    }

    mod len_entries {
        mod predicate_schema {
            mod schema {
                mod b_tree_map {
                    use alloc::collections::BTreeMap;

                    use super::super::super::super::super::{LenEntries, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn schema_bounds_match_len_entries_predicate(
                            entries in crate::boundary::testing::bounded_map_strategy::<u8, u8>(0, 6),
                        ) {
                            let schema =
                                <LenEntries<1, 4> as PredicateSchema<BTreeMap<u8, u8>>>::schema();
                            proptest::prop_assert_eq!(
                                schema,
                                Schema::Map { min_entries: 1, max_entries: Some(4) }
                            );
                            proptest::prop_assert_eq!(
                                (1..=4).contains(&entries.len()),
                                LenEntries::<1, 4>::check(&entries).is_ok()
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(any(test, feature = "proptest"))]
    mod str_sample_hint {
        use alloc::vec;
        use alloc::vec::Vec;

        use super::super::{
            CharSetOf, PredicateSchema, StrSampleHint, StrSchemaOf, intersect_char_opt,
            intersect_str_sample_hints, intersect_usize_opt, non_ascii_literal_opt, union_char_opt,
            union_non_ascii_literals,
        };
        use crate::composition::And;
        use crate::primitive::{
            AsciiLowercase, CharLiteral, CharOr, EachChar, LenBytesEither, NonEmpty,
            NormalRelativePath, PrintableLineChar, StrRule, Within,
        };

        struct AnyPropChar;
        impl crate::primitive::CharPredicate for AnyPropChar {
            fn test(_: char) -> bool {
                true
            }
        }
        impl CharSetOf for AnyPropChar {
            const CHAR_SET: super::super::CharSet = super::super::CharSet::ANY;
        }

        proptest::proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]
            #[test]
            fn sample_hint_operations_are_consistent_for_arbitrary_inputs(
                ch in proptest::prelude::any::<char>(),
                a_lens in proptest::option::of(proptest::collection::vec(1usize..32, 0..4)),
                b_lens in proptest::option::of(proptest::collection::vec(1usize..32, 0..4)),
                a_chars in proptest::option::of(proptest::collection::vec(proptest::sample::select(vec!['é', 'ß', '中', '🦀']), 0..4)),
                b_chars in proptest::option::of(proptest::collection::vec(proptest::sample::select(vec!['é', 'ß', '中', '🦀']), 0..4)),
                p1 in proptest::prelude::any::<bool>(),
                p2 in proptest::prelude::any::<bool>(),
            ) {
                let lit = non_ascii_literal_opt(ch);
                proptest::prop_assert_eq!(lit.is_some(), !ch.is_ascii());

                let u = union_char_opt(a_chars.clone(), b_chars.clone());
                if let Some(ref xs) = u {
                    for c in a_chars.iter().flatten() {
                        proptest::prop_assert!(xs.contains(c));
                    }
                    for c in b_chars.iter().flatten() {
                        proptest::prop_assert!(xs.contains(c));
                    }
                }

                let u_any = union_non_ascii_literals(p1, a_chars.clone(), p2, b_chars.clone());
                if (p1 && a_chars.is_none()) || (p2 && b_chars.is_none()) {
                    proptest::prop_assert_eq!(u_any, None);
                } else {
                    proptest::prop_assert_eq!(u_any, u);
                }
                proptest::prop_assert!(<AnyPropChar as crate::primitive::CharPredicate>::test(ch));
                proptest::prop_assert_eq!(
                    <CharOr<AnyPropChar, CharLiteral<'é'>> as CharSetOf>::__non_ascii_literals(),
                    None
                );
                proptest::prop_assert_eq!(
                    <CharOr<CharLiteral<'é'>, AnyPropChar> as CharSetOf>::__non_ascii_literals(),
                    None
                );
                proptest::prop_assert_eq!(
                    <CharOr<PrintableLineChar, CharLiteral<'é'>> as CharSetOf>::__non_ascii_literals(),
                    Some(vec!['é'])
                );

                let il = intersect_usize_opt(a_lens.clone(), b_lens.clone());
                if let (Some(xs), Some(ys)) = (&a_lens, &b_lens) {
                    let expected: Vec<usize> = xs.iter().copied().filter(|x| ys.contains(x)).collect();
                    proptest::prop_assert_eq!(il, Some(expected));
                }

                let ic = intersect_char_opt(a_chars.clone(), b_chars.clone());
                if let (Some(xs), Some(ys)) = (&a_chars, &b_chars) {
                    let expected: Vec<char> = xs.iter().copied().filter(|c| ys.contains(c)).collect();
                    proptest::prop_assert_eq!(ic, Some(expected));
                }

                let t1 = if p1 {
                    super::super::StrTrimMode::Unicode
                } else {
                    super::super::StrTrimMode::Ascii
                };
                let t2 = if p2 {
                    super::super::StrTrimMode::Ascii
                } else {
                    super::super::StrTrimMode::None
                };
                let h1 = StrSampleHint {
                    is_normal_relative_path: p1,
                    discrete_byte_lens: a_lens,
                    non_ascii_literals: a_chars,
                    trim_mode: t1,
                    #[cfg(feature = "unicode")]
                    require_nfc: p1,
                };
                let h2 = StrSampleHint {
                    is_normal_relative_path: p2,
                    discrete_byte_lens: b_lens,
                    non_ascii_literals: b_chars,
                    trim_mode: t2,
                    #[cfg(feature = "unicode")]
                    require_nfc: p2,
                };
                let merged = intersect_str_sample_hints(h1.clone(), h2);
                proptest::prop_assert_eq!(merged.is_normal_relative_path, p1 || p2);
                #[cfg(feature = "unicode")]
                {
                    proptest::prop_assert_eq!(merged.require_nfc, p1 || p2);
                    proptest::prop_assert!(
                        <crate::boundary::unicode::IsNfc as StrSchemaOf>::__str_sample_hint()
                            .require_nfc
                    );
                }
                proptest::prop_assert_eq!(
                    merged.trim_mode,
                    if p1 {
                        super::super::StrTrimMode::Unicode
                    } else {
                        super::super::StrTrimMode::Ascii
                    }
                );
                proptest::prop_assert_eq!(
                    <crate::primitive::IsTrimmed as StrSchemaOf>::__str_sample_hint().trim_mode,
                    super::super::StrTrimMode::Unicode
                );
                proptest::prop_assert_eq!(
                    <crate::primitive::IsAsciiTrimmed as StrSchemaOf>::__str_sample_hint()
                        .trim_mode,
                    super::super::StrTrimMode::Ascii
                );
                proptest::prop_assert_eq!(h1.clone(), h1);
                proptest::prop_assert_eq!(<AsciiLowercase as CharSetOf>::__non_ascii_literals(), None);
                proptest::prop_assert_eq!(
                    <CharOr<CharLiteral<'a'>, CharLiteral<'ß'>> as CharSetOf>::__non_ascii_literals(),
                    Some(vec!['ß'])
                );
                proptest::prop_assert_eq!(
                    <NonEmpty as StrSchemaOf>::__str_sample_hint(),
                    StrSampleHint::default()
                );
                proptest::prop_assert_eq!(
                    <Within<0, 10> as PredicateSchema<u8>>::__str_sample_hint(),
                    StrSampleHint::default()
                );
                let combined = <And<
                    StrRule<NormalRelativePath>,
                    StrRule<And<LenBytesEither<4, 8>, EachChar<CharLiteral<'é'>>>>,
                > as PredicateSchema<alloc::string::String>>::__str_sample_hint();
                proptest::prop_assert!(combined.is_normal_relative_path);
                proptest::prop_assert_eq!(combined.discrete_byte_lens, Some(vec![4, 8]));
                proptest::prop_assert_eq!(combined.non_ascii_literals, Some(vec!['é']));
            }
        }
    }
}
