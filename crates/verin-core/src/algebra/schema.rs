//! Canonical [`Schema`] algebra, 128-bit ASCII [`CharSet`], exact
//! intersection (`Schema::intersect`), and denotation oracles.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use crate::boundary::float::{Finite, FloatCarrier, FloatInRange};
use crate::composition::And;
use crate::primitive::{
    AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiHexDigit, AsciiHexLower, AsciiHexUpper,
    AsciiLowercase, AsciiUppercase, AtLeast, AtMost, CharLiteral, CharOr, CharPredicate, ClosedSet,
    Distinct, DistinctBy, DistinctChecker, DurationAtLeast, DurationAtMost, DurationInRange,
    EachChar, IndexBelow, LenBytes, LenBytesEither, LenChars, LenEntries, LenItems, NonEmpty,
    NormalRelativePath, Numeric, PrintableLineChar, StrRule, Within,
};

/// Compact character-class representation backed by a 128-bit ASCII bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharSet {
    /// Bit `b` (for `0 <= b < 128`) is `1` iff ASCII byte `b` is admissible.
    pub ascii_mask: u128,
    /// Whether non-ASCII Unicode scalar values (`>= U+0080`) are admissible.
    pub allow_non_ascii: bool,
}

pub(crate) const fn mask_range(start: u8, end: u8) -> u128 {
    let mut mask = 0u128;
    let mut b = start;
    while b <= end {
        mask |= 1u128 << b;
        b += 1;
    }
    mask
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

    /// Character set containing a single character literal.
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
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self {
            ascii_mask: self.ascii_mask | other.ascii_mask,
            allow_non_ascii: self.allow_non_ascii || other.allow_non_ascii,
        }
    }

    /// Set intersection (`self & other`).
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self {
            ascii_mask: self.ascii_mask & other.ascii_mask,
            allow_non_ascii: self.allow_non_ascii && other.allow_non_ascii,
        }
    }

    /// Returns `true` when no character is admissible.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.ascii_mask == 0 && !self.allow_non_ascii
    }

    /// Exact membership test for a Unicode scalar value.
    #[must_use]
    pub const fn contains(self, ch: char) -> bool {
        let code = ch as u32;
        if code < 128 { (self.ascii_mask & (1u128 << code)) != 0 } else { self.allow_non_ascii }
    }

    /// Enumerate all admissible ASCII characters in ascending code-point order.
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

    /// Render a compact anchored ECMA-262 / JSON Schema regex (`^[...]*$`)
    /// when this set restricts characters to a proper ASCII subset.
    #[must_use]
    pub fn to_regex_pattern(self) -> Option<String> {
        if self.allow_non_ascii || self.ascii_mask == 0 {
            return None;
        }
        let mut out = String::from("^[");
        let mut b = 0u8;
        while b < 128 {
            if (self.ascii_mask & (1u128 << b)) == 0 {
                b += 1;
                continue;
            }
            let start = b;
            while b + 1 < 128 && (self.ascii_mask & (1u128 << (b + 1))) != 0 {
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
    /// Closed finite floating-point interval `[min, max]` (`min <= max`).
    FloatInterval {
        /// Inclusive finite lower bound.
        min: f64,
        /// Inclusive finite upper bound.
        max: f64,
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
    },
    /// Bounded sequence length.
    Seq {
        /// Inclusive minimum item count.
        min_items: usize,
        /// Optional inclusive maximum item count.
        max_items: Option<usize>,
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

fn min_opt(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

impl Schema {
    /// Exact intersection of two schemas (`self ∩ other`).
    ///
    /// Returns [`Schema::Empty`] whenever the two domains are provably disjoint.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Empty, _) | (_, Self::Empty) => Self::Empty,
            (Self::Opaque, x) | (x, Self::Opaque) => x.clone(),
            (Self::IntInterval { min: a1, max: b1 }, Self::IntInterval { min: a2, max: b2 }) => {
                let min = (*a1).max(*a2);
                let max = (*b1).min(*b2);
                if min > max { Self::Empty } else { Self::IntInterval { min, max } }
            }
            (
                Self::FloatInterval { min: a1, max: b1 },
                Self::FloatInterval { min: a2, max: b2 },
            ) => {
                let min = a1.max(*a2);
                let max = b1.min(*b2);
                if min > max { Self::Empty } else { Self::FloatInterval { min, max } }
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
            ) => {
                let min_chars = (*cmin1).max(*cmin2);
                let max_chars = min_opt(*cmax1, *cmax2);
                let min_bytes = (*bmin1).max(*bmin2);
                let max_bytes = min_opt(*bmax1, *bmax2);
                let charset = cs1.intersect(*cs2);
                let empty_chars = max_chars.is_some_and(|mx| min_chars > mx);
                let empty_bytes = max_bytes.is_some_and(|mx| min_bytes > mx);
                let empty_alphabet = charset.is_empty() && (min_chars > 0 || min_bytes > 0);
                let incompatible_utf8 = max_chars
                    .is_some_and(|mx| min_bytes > mx.saturating_mul(4))
                    || max_bytes.is_some_and(|mx| min_chars > mx);
                if empty_chars || empty_bytes || empty_alphabet || incompatible_utf8 {
                    Self::Empty
                } else {
                    Self::Str {
                        min_chars,
                        max_chars,
                        min_bytes,
                        max_bytes,
                        charset,
                        opaque: *op1 || *op2,
                    }
                }
            }
            (Self::ClosedSet { variants: v1 }, Self::ClosedSet { variants: v2 }) => {
                let common: Vec<&'static str> =
                    v1.iter().copied().filter(|v| v2.contains(v)).collect();
                if common.is_empty() { Self::Empty } else { Self::ClosedSet { variants: common } }
            }
            (
                Self::Seq { min_items: a1, max_items: b1 },
                Self::Seq { min_items: a2, max_items: b2 },
            ) => {
                let min_items = (*a1).max(*a2);
                let max_items = min_opt(*b1, *b2);
                if max_items.is_some_and(|mx| min_items > mx) {
                    Self::Empty
                } else {
                    Self::Seq { min_items, max_items }
                }
            }
            (
                Self::Map { min_entries: a1, max_entries: b1 },
                Self::Map { min_entries: a2, max_entries: b2 },
            ) => {
                let min_entries = (*a1).max(*a2);
                let max_entries = min_opt(*b1, *b2);
                if max_entries.is_some_and(|mx| min_entries > mx) {
                    Self::Empty
                } else {
                    Self::Map { min_entries, max_entries }
                }
            }
            _ => Self::Empty,
        }
    }

    /// Denotation oracle for integer schemas.
    #[must_use]
    pub fn denotes_i128(&self, value: i128) -> bool {
        matches!(self, Self::IntInterval { min, max } if value >= *min && value <= *max)
    }

    /// Denotation oracle for finite float schemas.
    #[must_use]
    pub fn denotes_f64(&self, value: f64) -> bool {
        value.is_finite()
            && matches!(self, Self::FloatInterval { min, max } if value >= *min && value <= *max)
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
            Self::ClosedSet { variants } => variants.contains(&value),
            _ => false,
        }
    }

    /// Build a canonical [`Schema::ClosedSet`] from any [`ClosedSet`] enum.
    #[must_use]
    pub fn of_closed_set<C: ClosedSet>() -> Self {
        Self::ClosedSet { variants: C::members().iter().map(|m| m.as_str()).collect() }
    }
}

/// Maps a built-in [`CharPredicate`] to its exact [`CharSet`].
pub trait CharSetOf: CharPredicate {
    /// Exact admissible character set.
    const CHAR_SET: CharSet;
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
}
impl<A: CharSetOf, B: CharSetOf> CharSetOf for CharOr<A, B> {
    const CHAR_SET: CharSet = A::CHAR_SET.union(B::CHAR_SET);
}

/// Maps a pure `Predicate<str>` to its canonical [`Schema`].
pub trait StrSchemaOf {
    /// Compute the canonical [`Schema`] for this string predicate.
    fn str_schema() -> Schema;
}

impl<const MIN: usize, const MAX: usize> StrSchemaOf for LenChars<MIN, MAX> {
    fn str_schema() -> Schema {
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
        Schema::Str {
            min_chars: 0,
            max_chars: None,
            min_bytes: A.min(B),
            max_bytes: Some(A.max(B)),
            charset: CharSet::ANY,
            opaque: true,
        }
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
            opaque: false,
        }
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
}

impl<L: StrSchemaOf, R: StrSchemaOf> StrSchemaOf for And<L, R> {
    fn str_schema() -> Schema {
        L::str_schema().intersect(&R::str_schema())
    }
}

/// Maps a carried predicate `P` over raw carrier `T` to its canonical [`Schema`].
pub trait PredicateSchema<T: ?Sized> {
    /// Compute the canonical [`Schema`] for `Self` on `T`.
    fn schema() -> Schema;
}

impl<T: Numeric, const MIN: i128, const MAX: i128> PredicateSchema<T> for Within<MIN, MAX> {
    fn schema() -> Schema {
        Schema::IntInterval { min: MIN, max: MAX }
    }
}

impl<T: Numeric, const MIN: i128> PredicateSchema<T> for AtLeast<MIN> {
    fn schema() -> Schema {
        Schema::IntInterval { min: MIN, max: T::MAX_I128 }
    }
}

impl<T: Numeric, const MAX: i128> PredicateSchema<T> for AtMost<MAX> {
    fn schema() -> Schema {
        Schema::IntInterval { min: T::MIN_I128, max: MAX }
    }
}

impl<const N: usize> PredicateSchema<usize> for IndexBelow<N> {
    fn schema() -> Schema {
        Schema::IntInterval { min: 0, max: (N - 1) as i128 }
    }
}

impl<T: FloatCarrier> PredicateSchema<T> for Finite {
    fn schema() -> Schema {
        Schema::FloatInterval { min: f64::MIN, max: f64::MAX }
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
    #[allow(clippy::cast_precision_loss)]
    fn schema() -> Schema {
        Schema::FloatInterval {
            min: (MIN_NUM as f64) / (MIN_DEN as f64),
            max: (MAX_NUM as f64) / (MAX_DEN as f64),
        }
    }
}

impl<const MIN_NANOS: u128, const MAX_NANOS: u128> PredicateSchema<Duration>
    for DurationInRange<MIN_NANOS, MAX_NANOS>
{
    fn schema() -> Schema {
        Schema::Opaque
    }
}

impl<const MIN_NANOS: u128> PredicateSchema<Duration> for DurationAtLeast<MIN_NANOS> {
    fn schema() -> Schema {
        Schema::Opaque
    }
}

impl<const MAX_NANOS: u128> PredicateSchema<Duration> for DurationAtMost<MAX_NANOS> {
    fn schema() -> Schema {
        Schema::Opaque
    }
}

impl<P: StrSchemaOf> PredicateSchema<String> for StrRule<P> {
    fn schema() -> Schema {
        P::str_schema()
    }
}

impl<T, const MIN: usize, const MAX: usize> PredicateSchema<Vec<T>> for LenItems<MIN, MAX> {
    fn schema() -> Schema {
        Schema::Seq { min_items: MIN, max_items: Some(MAX) }
    }
}

impl<T> PredicateSchema<Vec<T>> for Distinct {
    fn schema() -> Schema {
        Schema::Opaque
    }
}

impl<T, C: DistinctChecker<T>> PredicateSchema<Vec<T>> for DistinctBy<C> {
    fn schema() -> Schema {
        Schema::Opaque
    }
}

impl<K, V, const MIN: usize, const MAX: usize> PredicateSchema<BTreeMap<K, V>>
    for LenEntries<MIN, MAX>
{
    fn schema() -> Schema {
        Schema::Map { min_entries: MIN, max_entries: Some(MAX) }
    }
}

impl<T: ?Sized, L: PredicateSchema<T>, R: PredicateSchema<T>> PredicateSchema<T> for And<L, R> {
    fn schema() -> Schema {
        L::schema().intersect(&R::schema())
    }
}
