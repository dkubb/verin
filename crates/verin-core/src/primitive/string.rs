//! Pure string predicates (`LenChars`, `LenBytes`, `NonEmpty`, `EachChar`,
//! `PrintableLine`), character predicates, and the [`StrRule`] carrier bridge.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Value, force_gate};

/// Sealed trait for standard string carriers (`String`, `&str`, `Box<str>`, `Cow<'_, str>`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a string carrier supported by `chars(...)`, `bytes(...)`, or `non_empty`",
    label = "`chars(...)`, `bytes(...)`, and `non_empty` require a string carrier (`String`, `&str`, `Box<str>`, or `Cow<'_, str>`)",
    note = "use `len(...)` for `Vec<T>`, `len_entries(...)` for `BTreeMap<K, V>`, or integer/date ranges for numeric or date fields"
)]
pub trait StrCarrier: Sealed + Value {
    /// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bits contributed by this
    /// carrier when wrapped in [`crate::Refined<Self, StrRule<P>>`].
    #[doc(hidden)]
    const __VERIN_STR_CARRIER_REFINED_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_SERDE | crate::kernel::VALUE_FLAG_NO_PROPTEST;

    /// Borrow the underlying UTF-8 string slice.
    fn as_str(&self) -> &str;
}

impl Sealed for String {}
impl StrCarrier for String {
    const __VERIN_STR_CARRIER_REFINED_FLAGS: u8 = 0;

    #[inline]
    fn as_str(&self) -> &str {
        self.as_str()
    }
}

impl Sealed for &str {}
impl StrCarrier for &str {
    #[inline]
    fn as_str(&self) -> &str {
        self
    }
}

impl Sealed for Box<str> {}
impl StrCarrier for Box<str> {
    #[inline]
    fn as_str(&self) -> &str {
        self
    }
}

impl Sealed for Cow<'_, str> {}
impl StrCarrier for Cow<'_, str> {
    #[inline]
    fn as_str(&self) -> &str {
        self.as_ref()
    }
}

/// Lift any pure [`Predicate<str>`] onto any [`StrCarrier`] (`String`, `&str`,
/// `Box<str>`, `Cow<'_, str>`).
pub struct StrRule<P>(PhantomData<fn() -> P>);

impl<S: StrCarrier, P: Predicate<str>> Predicate<S> for StrRule<P> {
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        S::__VERIN_STR_CARRIER_REFINED_FLAGS | P::__VERIN_STR_RULE_REFINED_FLAGS;

    type Error = P::Error;

    #[inline]
    fn check(value: &S) -> Result<(), Self::Error> {
        P::check(value.as_str())
    }
}

/// Exact satisfiability check for a single intersected `(min_c..=max_c,
/// min_b..=max_b)` box under a 4-bit UTF-8 width mask (`mask & 0b1111`).
const fn str_box_satisfiable(
    min_c: usize,
    max_c: usize,
    min_b: usize,
    max_b: usize,
    mask: u8,
) -> bool {
    if min_c == 0 && min_b == 0 {
        return true;
    }
    if mask == 0 {
        return false;
    }
    let min_w = (mask.trailing_zeros() + 1) as usize;
    let max_w = (8 - mask.leading_zeros()) as usize;
    let base_nc = if min_c >= 1 { min_c } else { 1 };
    let nc_from_b = min_b.div_ceil(max_w);
    let nc_lo = if nc_from_b > base_nc { nc_from_b } else { base_nc };
    let nc_from_max_b = max_b / min_w;
    let nc_hi = if nc_from_max_b < max_c { nc_from_max_b } else { max_c };
    if nc_lo > nc_hi {
        return false;
    }
    match mask {
        0b0101 | 0b1010 | 0b1001 => {
            let step = if mask == 0b1001 { 3 } else { 2 };
            let span = nc_hi - nc_lo;
            let mut offset = 0;
            while offset < step && offset <= span {
                let nc = nc_lo + offset;
                let min_for_nc = nc * min_w;
                let max_for_nc = nc.saturating_mul(max_w);
                let lo_b = if min_b > min_for_nc { min_b } else { min_for_nc };
                let hi_b = if max_b < max_for_nc { max_b } else { max_for_nc };
                let rem = (lo_b - min_for_nc) % step;
                let bump = if rem == 0 { 0 } else { step - rem };
                if bump <= hi_b - lo_b {
                    return true;
                }
                offset += 1;
            }
            false
        }
        0b1011 => nc_lo < nc_hi || min_b < max_b || min_b % 4 != 3 || min_b / 4 + 1 != nc_lo,
        0b1101 => nc_lo < nc_hi || min_b < max_b || min_b - 1 != nc_lo,
        _ => true,
    }
}

/// Return `true` iff at least one UTF-8 string exists whose Unicode scalar
/// count, UTF-8 byte length, discrete byte-length set (when non-empty), and
/// per-character UTF-8 byte widths (encoded as a 4-bit `width_mask`, where
/// bit `k` permits `(k + 1)`-byte scalars for `k in 0..4`) satisfy all given
/// bounds simultaneously.
#[must_use]
pub const fn str_lengths_satisfiable(
    char_mins: &[usize],
    char_maxs: &[usize],
    byte_mins: &[usize],
    byte_maxs: &[usize],
    discrete_bytes: &[usize],
    width_mask: u8,
) -> bool {
    let mut min_c = 0_usize;
    let mut i = 0;
    while i < char_mins.len() {
        if char_mins[i] > min_c {
            min_c = char_mins[i];
        }
        i += 1;
    }
    let mut max_c = usize::MAX;
    i = 0;
    while i < char_maxs.len() {
        if char_maxs[i] < max_c {
            max_c = char_maxs[i];
        }
        i += 1;
    }
    let mut min_b = 0_usize;
    i = 0;
    while i < byte_mins.len() {
        if byte_mins[i] > min_b {
            min_b = byte_mins[i];
        }
        i += 1;
    }
    let mut max_b = usize::MAX;
    i = 0;
    while i < byte_maxs.len() {
        if byte_maxs[i] < max_b {
            max_b = byte_maxs[i];
        }
        i += 1;
    }
    if min_c > max_c || min_b > max_b {
        return false;
    }
    let mask = width_mask & 0b1111;
    if discrete_bytes.is_empty() {
        return str_box_satisfiable(min_c, max_c, min_b, max_b, mask);
    }
    i = 0;
    while i < discrete_bytes.len() {
        let b = discrete_bytes[i];
        if b >= min_b && b <= max_b && str_box_satisfiable(min_c, max_c, b, b, mask) {
            return true;
        }
        i += 1;
    }
    false
}

/// Compile-time gate validating `MIN <= MAX` for length predicates.
pub struct LenGate<const MIN: usize, const MAX: usize>;

impl<const MIN: usize, const MAX: usize> Sealed for LenGate<MIN, MAX> {}

impl<const MIN: usize, const MAX: usize> Gate for LenGate<MIN, MAX> {
    const VALID: () = {
        assert!(MIN <= MAX, "length range MIN must be <= MAX");
    };
}

/// Atomic error returned when a string's Unicode scalar count is outside `MIN..=MAX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharLenError {
    /// Observed Unicode scalar value (`char`) count.
    pub actual: usize,
}

impl Display for CharLenError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "character count {} is out of allowed range", self.actual)
    }
}

impl Error for CharLenError {}

/// Pure string predicate checking `MIN <= s.chars().count() <= MAX`.
pub struct LenChars<const MIN: usize, const MAX: usize>;

impl<const MIN: usize, const MAX: usize> Sealed for LenChars<MIN, MAX> {}

impl<const MIN: usize, const MAX: usize> Predicate<str> for LenChars<MIN, MAX> {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = CharLenError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        let byte_len = value.len();
        if byte_len <= MAX && byte_len.div_ceil(4) >= MIN {
            return Ok(());
        }
        let actual = value.chars().count();
        if actual < MIN || actual > MAX { Err(CharLenError { actual }) } else { Ok(()) }
    }
}

/// Atomic error returned when a string's UTF-8 byte length is outside `MIN..=MAX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ByteLenError {
    /// Observed UTF-8 byte length.
    pub actual: usize,
}

impl Display for ByteLenError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "byte length {} is out of allowed range", self.actual)
    }
}

impl Error for ByteLenError {}

/// Pure string predicate checking `MIN <= s.len() <= MAX` in UTF-8 bytes.
pub struct LenBytes<const MIN: usize, const MAX: usize>;

impl<const MIN: usize, const MAX: usize> Sealed for LenBytes<MIN, MAX> {}

impl<const MIN: usize, const MAX: usize> Predicate<str> for LenBytes<MIN, MAX> {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = ByteLenError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
        let actual = value.len();
        if actual < MIN || actual > MAX { Err(ByteLenError { actual }) } else { Ok(()) }
    }
}

/// Compile-time gate validating `A != B` for [`LenBytesEither`].
pub struct LenEitherGate<const A: usize, const B: usize>;

impl<const A: usize, const B: usize> Sealed for LenEitherGate<A, B> {}

impl<const A: usize, const B: usize> Gate for LenEitherGate<A, B> {
    const VALID: () = {
        assert!(
            A != B,
            "discrete byte lengths A and B must be distinct (use LenBytes<A, A> for one exact length)"
        );
    };
}

/// Pure string predicate checking `s.len() == A || s.len() == B` in UTF-8 bytes
/// (e.g. Git SHA-1 40-byte or SHA-256 64-byte hex object IDs).
pub struct LenBytesEither<const A: usize, const B: usize>;

impl<const A: usize, const B: usize> Sealed for LenBytesEither<A, B> {}

impl<const A: usize, const B: usize> Predicate<str> for LenBytesEither<A, B> {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = ByteLenError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        force_gate::<LenEitherGate<A, B>>();
        let actual = value.len();
        if actual == A || actual == B { Ok(()) } else { Err(ByteLenError { actual }) }
    }
}

/// Atomic error returned when a string is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EmptyError;

impl Display for EmptyError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string must not be empty")
    }
}

impl Error for EmptyError {}

/// Pure string predicate rejecting `""`.
pub struct NonEmpty;

impl Sealed for NonEmpty {}

impl Predicate<str> for NonEmpty {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = EmptyError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.is_empty() { Err(EmptyError) } else { Ok(()) }
    }
}

/// Pure character class predicate used by [`EachChar`].
pub trait CharPredicate {
    /// Whether `verin-core` implements `CharSetOf` (and thus `StrSchemaOf` for
    /// [`EachChar<Self>`]) so `Refined<String, StrRule<EachChar<Self>>>`
    /// implements `proptest::Arbitrary`.
    #[doc(hidden)]
    const __VERIN_HAS_CHAR_SET_OF: bool = false;

    /// Return `true` iff `ch` belongs to this character class.
    fn test(ch: char) -> bool;
}

/// Disjunction of two character predicates (`A | B`).
pub struct CharOr<A, B>(PhantomData<fn() -> (A, B)>);

impl<A, B> Sealed for CharOr<A, B> {}

impl<A: CharPredicate, B: CharPredicate> CharPredicate for CharOr<A, B> {
    const __VERIN_HAS_CHAR_SET_OF: bool = A::__VERIN_HAS_CHAR_SET_OF && B::__VERIN_HAS_CHAR_SET_OF;

    #[inline]
    fn test(ch: char) -> bool {
        A::test(ch) || B::test(ch)
    }
}

/// Exact single-character literal predicate (e.g. `CharLiteral<'-'>`).
pub struct CharLiteral<const C: char>;

impl<const C: char> Sealed for CharLiteral<C> {}

impl<const C: char> CharPredicate for CharLiteral<C> {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch == C
    }
}

/// Compile-time gate validating `B < 128` for [`AsciiByte`].
pub struct AsciiByteGate<const B: u8>;

impl<const B: u8> Sealed for AsciiByteGate<B> {}

impl<const B: u8> Gate for AsciiByteGate<B> {
    const VALID: () = {
        assert!(B < 128, "AsciiByte<B> requires an ASCII byte (0..128)");
    };
}

/// Exact single ASCII byte literal predicate (`0..128`, Verus-compatible `const B: u8`).
pub struct AsciiByte<const B: u8>;

impl<const B: u8> Sealed for AsciiByte<B> {}

impl<const B: u8> CharPredicate for AsciiByte<B> {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        force_gate::<AsciiByteGate<B>>();
        (ch as u32) == u32::from(B)
    }
}

/// ASCII uppercase letters (`'A'..='Z'`).
pub struct AsciiUppercase;
impl Sealed for AsciiUppercase {}
impl CharPredicate for AsciiUppercase {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_uppercase()
    }
}

/// ASCII lowercase letters (`'a'..='z'`).
pub struct AsciiLowercase;
impl Sealed for AsciiLowercase {}
impl CharPredicate for AsciiLowercase {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_lowercase()
    }
}

/// ASCII digits (`'0'..='9'`).
pub struct AsciiDigit;
impl Sealed for AsciiDigit {}
impl CharPredicate for AsciiDigit {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_digit()
    }
}

/// ASCII alphabetic letters (`'A'..='Z'` | `'a'..='z'`).
pub struct AsciiAlphabetic;
impl Sealed for AsciiAlphabetic {}
impl CharPredicate for AsciiAlphabetic {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_alphabetic()
    }
}

/// ASCII alphanumeric characters (`'A'..='Z'` | `'a'..='z'` | `'0'..='9'`).
pub struct AsciiAlphanumeric;
impl Sealed for AsciiAlphanumeric {}
impl CharPredicate for AsciiAlphanumeric {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_alphanumeric()
    }
}

/// ASCII hexadecimal digits (`'0'..='9'` | `'a'..='f'` | `'A'..='F'`).
pub struct AsciiHexDigit;
impl Sealed for AsciiHexDigit {}
impl CharPredicate for AsciiHexDigit {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_hexdigit()
    }
}

/// Lowercase ASCII hexadecimal digits (`'0'..='9'` | `'a'..='f'`).
pub struct AsciiHexLower;
impl Sealed for AsciiHexLower {}
impl CharPredicate for AsciiHexLower {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        matches!(ch, '0'..='9' | 'a'..='f')
    }
}

/// Uppercase ASCII hexadecimal digits (`'0'..='9'` | `'A'..='F'`).
pub struct AsciiHexUpper;
impl Sealed for AsciiHexUpper {}
impl CharPredicate for AsciiHexUpper {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        matches!(ch, '0'..='9' | 'A'..='F')
    }
}

/// Single-line printable ASCII (`0x20..=0x7E`, excluding control characters and newlines).
pub struct PrintableLineChar;
impl Sealed for PrintableLineChar {}
impl CharPredicate for PrintableLineChar {
    const __VERIN_HAS_CHAR_SET_OF: bool = true;

    #[inline]
    fn test(ch: char) -> bool {
        matches!(ch, ' '..='~')
    }
}

/// Atomic error returned when a character fails [`EachChar`] or [`PrintableLine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InvalidCharError {
    /// UTF-8 byte offset of the offending character.
    pub byte_offset: usize,
    /// Offending Unicode scalar value.
    pub ch: char,
}

impl Display for InvalidCharError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "invalid character {:?} at byte offset {}", self.ch, self.byte_offset)
    }
}

impl Error for InvalidCharError {}

/// Pure string predicate checking that every character satisfies `C`.
pub struct EachChar<C>(PhantomData<fn() -> C>);

impl<C> Sealed for EachChar<C> {}

impl<C: CharPredicate> Predicate<str> for EachChar<C> {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS
        | if C::__VERIN_HAS_CHAR_SET_OF { 0 } else { crate::kernel::VALUE_FLAG_NO_PROPTEST };

    type Error = InvalidCharError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        for (byte_offset, ch) in value.char_indices() {
            if !C::test(ch) {
                return Err(InvalidCharError { byte_offset, ch });
            }
        }
        Ok(())
    }
}

/// Pure string predicate admitting single-line printable ASCII (`' '..='~'`).
pub type PrintableLine = EachChar<PrintableLineChar>;

/// Atomic error returned when a string is not already in canonical normalized form.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotNormalizedError;

/// Pure string predicate checking that a string has no leading or trailing
/// ASCII whitespace (postcondition of [`crate::TrimAscii`]).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct IsAsciiTrimmed;

/// Pure string predicate checking that a string contains no ASCII lowercase
/// letters `'a'..='z'` (postcondition of [`crate::ToAsciiUppercase`]).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct IsAsciiUppercase;

/// Pure string predicate checking that a string contains no ASCII uppercase
/// letters `'A'..='Z'` (postcondition of [`crate::ToAsciiLowercase`]).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub struct IsAsciiLowercase;

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Atomic error returned when a string is not already in canonical normalized form.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct NotNormalizedError;

    /// Pure string predicate checking that a string has no leading or trailing
    /// ASCII whitespace (postcondition of [`crate::TrimAscii`]).
    pub struct IsAsciiTrimmed;

    /// Pure string predicate checking that a string contains no ASCII lowercase
    /// letters `'a'..='z'` (postcondition of [`crate::ToAsciiUppercase`]).
    pub struct IsAsciiUppercase;

    /// Pure string predicate checking that a string contains no ASCII uppercase
    /// letters `'A'..='Z'` (postcondition of [`crate::ToAsciiLowercase`]).
    pub struct IsAsciiLowercase;
}

impl Display for NotNormalizedError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string is not in canonical normalized form")
    }
}

impl Error for NotNormalizedError {}

/// Pure string predicate checking that a string has no leading or trailing
/// Unicode whitespace (postcondition of [`crate::Trim`]).
pub struct IsTrimmed;

impl Sealed for IsTrimmed {}

impl Predicate<str> for IsTrimmed {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = NotNormalizedError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.trim().len() == value.len() { Ok(()) } else { Err(NotNormalizedError) }
    }
}

impl Sealed for IsAsciiTrimmed {}

impl Predicate<str> for IsAsciiTrimmed {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = NotNormalizedError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.trim_ascii().len() == value.len() { Ok(()) } else { Err(NotNormalizedError) }
    }
}

impl Sealed for IsAsciiUppercase {}

impl Predicate<str> for IsAsciiUppercase {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = NotNormalizedError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.bytes().any(|b| b.is_ascii_lowercase()) { Err(NotNormalizedError) } else { Ok(()) }
    }
}

impl Sealed for IsAsciiLowercase {}

impl Predicate<str> for IsAsciiLowercase {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = NotNormalizedError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.bytes().any(|b| b.is_ascii_uppercase()) { Err(NotNormalizedError) } else { Ok(()) }
    }
}

/// Sealed compile-time witness that every character accepted by `Self`
/// satisfies normalization postcondition `Post`, proving that `EachChar<Self>`
/// implies `Post` for all strings.
///
/// The `(Self, Post)` pair itself is sealed so downstream crates cannot forge
/// an implication for a built-in character predicate and a local predicate:
///
/// ```compile_fail,E0277
/// use verin_core::AsciiUppercase;
/// use verin_core::kernel::Predicate;
/// use verin_core::primitive::CharImplies;
///
/// struct NotEmpty;
///
/// impl Predicate<str> for NotEmpty {
///     type Error = ();
///     fn check(value: &str) -> Result<(), ()> {
///         if value.is_empty() { Err(()) } else { Ok(()) }
///     }
/// }
///
/// impl CharImplies<NotEmpty> for AsciiUppercase {}
/// ```
///
/// Generic callers bounding on `CharImplies` need no extra bounds:
///
/// ```
/// use verin_core::AsciiUppercase;
/// use verin_core::primitive::{CharImplies, IsAsciiUppercase};
///
/// fn assert_implies<C: CharImplies<Post>, Post>() {}
///
/// assert_implies::<AsciiUppercase, IsAsciiUppercase>();
/// ```
#[doc(hidden)]
pub trait CharImplies<Post>: CharPredicate + sealed_implies::SealedPair<Post> {
    /// Compile-time assertion anchor checked by [`Refined::try_new_implied_post`].
    const GATE: () = ();
}

macro_rules! impl_char_implies {
    ($post:ty => $($atom:ty),* $(,)?) => {
        $(
            impl sealed_implies::SealedPair<$post> for $atom {}
            impl CharImplies<$post> for $atom {}
        )*
    };
}

impl_char_implies!(
    IsTrimmed =>
        AsciiUppercase,
        AsciiLowercase,
        AsciiDigit,
        AsciiAlphabetic,
        AsciiAlphanumeric,
        AsciiHexDigit,
        AsciiHexLower,
        AsciiHexUpper,
);
impl_char_implies!(
    IsAsciiTrimmed =>
        AsciiUppercase,
        AsciiLowercase,
        AsciiDigit,
        AsciiAlphabetic,
        AsciiAlphanumeric,
        AsciiHexDigit,
        AsciiHexLower,
        AsciiHexUpper,
);
impl_char_implies!(IsAsciiUppercase => AsciiUppercase, AsciiDigit, AsciiHexUpper);
impl_char_implies!(IsAsciiLowercase => AsciiLowercase, AsciiDigit, AsciiHexLower);

impl<const B: u8> CharImplies<IsTrimmed> for AsciiByte<B> {
    // Unicode `char::is_whitespace` treats ASCII 0x0B (vertical tab) as
    // whitespace even though `u8::is_ascii_whitespace` does not.
    const GATE: () = assert!(B < 128 && !B.is_ascii_whitespace() && B != 0x0B);
}

impl<const B: u8> CharImplies<IsAsciiTrimmed> for AsciiByte<B> {
    const GATE: () = assert!(B < 128 && !B.is_ascii_whitespace());
}

impl<const B: u8> CharImplies<IsAsciiUppercase> for AsciiByte<B> {
    const GATE: () = assert!(B < 128 && !B.is_ascii_lowercase());
}

impl<const B: u8> CharImplies<IsAsciiLowercase> for AsciiByte<B> {
    const GATE: () = assert!(B < 128 && !B.is_ascii_uppercase());
}

impl<const C: char> CharImplies<IsTrimmed> for CharLiteral<C> {
    const GATE: () = assert!(!C.is_whitespace());
}

impl<const C: char> CharImplies<IsAsciiTrimmed> for CharLiteral<C> {
    const GATE: () = assert!(!C.is_ascii_whitespace());
}

impl<const C: char> CharImplies<IsAsciiUppercase> for CharLiteral<C> {
    const GATE: () = assert!(!C.is_ascii_lowercase());
}

impl<const C: char> CharImplies<IsAsciiLowercase> for CharLiteral<C> {
    const GATE: () = assert!(!C.is_ascii_uppercase());
}

impl<A, B, Post> CharImplies<Post> for CharOr<A, B>
where
    A: CharImplies<Post>,
    B: CharImplies<Post>,
{
    const GATE: () = {
        let () = A::GATE;
        let () = B::GATE;
    };
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
/// Witness marker selecting the root predicate in [`StrImpliesPost`].
#[doc(hidden)]
pub struct StrImpliesHere;

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
/// Witness marker selecting the left conjunct of `And<L, R>` in [`StrImpliesPost`].
#[doc(hidden)]
pub struct StrImpliesLeft<W>(PhantomData<fn() -> W>);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
/// Witness marker selecting the right conjunct of `And<L, R>` in [`StrImpliesPost`].
#[doc(hidden)]
pub struct StrImpliesRight<W>(PhantomData<fn() -> W>);

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
/// Witness marker proving both halves of a conjunctive postcondition `And<PL, PR>`.
#[doc(hidden)]
pub struct StrImpliesPair<WL, WR>(PhantomData<fn() -> (WL, WR)>);

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Witness marker selecting the root predicate in [`StrImpliesPost`].
    #[doc(hidden)]
    pub struct StrImpliesHere;

    /// Witness marker selecting the left conjunct of `And<L, R>` in [`StrImpliesPost`].
    #[verifier::reject_recursive_types(W)]
    #[doc(hidden)]
    pub struct StrImpliesLeft<W>(PhantomData<W>);

    /// Witness marker selecting the right conjunct of `And<L, R>` in [`StrImpliesPost`].
    #[verifier::reject_recursive_types(W)]
    #[doc(hidden)]
    pub struct StrImpliesRight<W>(PhantomData<W>);

    /// Witness marker proving both halves of a conjunctive postcondition `And<PL, PR>`.
    #[verifier::reject_recursive_types(WL)]
    #[verifier::reject_recursive_types(WR)]
    #[doc(hidden)]
    pub struct StrImpliesPair<WL, WR>(PhantomData<(WL, WR)>);
}

mod sealed_implies {
    use super::{
        AsciiByte, CharImplies, CharLiteral, CharOr, EachChar, Sealed, StrImpliesHere,
        StrImpliesLeft, StrImpliesPair, StrImpliesRight,
    };

    pub trait SealedPair<Post> {}

    impl<const B: u8, Post: Sealed> SealedPair<Post> for AsciiByte<B> {}
    impl<const C: char, Post: Sealed> SealedPair<Post> for CharLiteral<C> {}
    impl<A: SealedPair<Post>, B: SealedPair<Post>, Post> SealedPair<Post> for CharOr<A, B> {}

    pub trait SealedImplies<Post, W> {}

    impl<C: CharImplies<Post>, Post> SealedImplies<Post, StrImpliesHere> for EachChar<C> {}
    impl<L, R, Post, W> SealedImplies<Post, StrImpliesLeft<W>> for crate::composition::And<L, R> where
        L: SealedImplies<Post, W>
    {
    }
    impl<L, R, Post, W> SealedImplies<Post, StrImpliesRight<W>> for crate::composition::And<L, R> where
        R: SealedImplies<Post, W>
    {
    }
    impl<U, PL, PR, WL, WR> SealedImplies<crate::composition::And<PL, PR>, StrImpliesPair<WL, WR>> for U where
        U: SealedImplies<PL, WL> + SealedImplies<PR, WR>
    {
    }
}

/// Sealed compile-time implication witness proving that string predicate `Self`
/// implies normalization postcondition `Post` along proof path `W`.
#[doc(hidden)]
pub trait StrImpliesPost<Post, W>: sealed_implies::SealedImplies<Post, W> {
    /// Compile-time assertion anchor checked by [`Refined::try_new_implied_post`].
    const GATE: ();
}

// Only the built-in normalization postconditions hold unconditionally on "".
macro_rules! empty_implies {
    ($len:ident, $($post:ty),+) => {$(
        impl<const MIN: usize> sealed_implies::SealedImplies<$post, StrImpliesHere>
            for $len<MIN, 0> {}
        impl<const MIN: usize> StrImpliesPost<$post, StrImpliesHere> for $len<MIN, 0> {
            const GATE: () = ();
        }
    )+};
}

empty_implies!(LenChars, IsTrimmed, IsAsciiTrimmed, IsAsciiLowercase, IsAsciiUppercase);
empty_implies!(LenBytes, IsTrimmed, IsAsciiTrimmed, IsAsciiLowercase, IsAsciiUppercase);

impl<C, Post> StrImpliesPost<Post, StrImpliesHere> for EachChar<C>
where
    C: CharImplies<Post>,
{
    const GATE: () = C::GATE;
}

impl<L, R, Post, W> StrImpliesPost<Post, StrImpliesLeft<W>> for crate::composition::And<L, R>
where
    L: StrImpliesPost<Post, W>,
{
    const GATE: () = L::GATE;
}

impl<L, R, Post, W> StrImpliesPost<Post, StrImpliesRight<W>> for crate::composition::And<L, R>
where
    R: StrImpliesPost<Post, W>,
{
    const GATE: () = R::GATE;
}

impl<U, PL, PR, WL, WR> StrImpliesPost<crate::composition::And<PL, PR>, StrImpliesPair<WL, WR>>
    for U
where
    U: StrImpliesPost<PL, WL> + StrImpliesPost<PR, WR>,
{
    const GATE: () = {
        let () = <U as StrImpliesPost<PL, WL>>::GATE;
        let () = <U as StrImpliesPost<PR, WR>>::GATE;
    };
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod str {
        mod str_carrier {
            mod as_str {
                use super::super::super::super::StrCarrier;

                #[test]
                fn returns_underlying_slice_for_empty_ascii_and_unicode() {
                    let long = "é".repeat(33);
                    for text in ["", "verin", "héllo", "a\nb", long.as_str()] {
                        assert_eq!(StrCarrier::as_str(&text), text);
                    }
                }
            }
        }
    }

    mod string {
        mod str_carrier {
            mod as_str {
                use alloc::string::String;

                use super::super::super::super::StrCarrier;

                #[test]
                fn borrows_underlying_utf8_slice() {
                    let empty = String::new();
                    let text = String::from("verin-core");
                    let unicode = String::from("café");
                    assert_eq!(<String as StrCarrier>::as_str(&empty), "");
                    assert_eq!(<String as StrCarrier>::as_str(&text), "verin-core");
                    assert_eq!(<String as StrCarrier>::as_str(&unicode), "café");
                }
            }
        }
    }

    mod r#box {
        mod str {
            mod str_carrier {
                mod as_str {
                    use alloc::boxed::Box;

                    use super::super::super::super::super::StrCarrier;

                    #[test]
                    fn borrows_underlying_boxed_str_slice() {
                        let long = "é".repeat(33);
                        for text in ["", "boxed", "αβγ", "a\nb", long.as_str()] {
                            let boxed: Box<core::primitive::str> = Box::from(text);
                            assert_eq!(StrCarrier::as_str(&boxed), text);
                        }
                    }
                }
            }
        }
    }

    mod cow {
        mod str {
            mod str_carrier {
                mod as_str {
                    use alloc::borrow::Cow;
                    use alloc::string::String;

                    use super::super::super::super::super::StrCarrier;

                    #[test]
                    fn borrows_both_borrowed_and_owned_cow_variants() {
                        let long = "é".repeat(33);
                        for text in ["", "borrowed", "owned", "a\nb", long.as_str()] {
                            let borrowed = Cow::Borrowed(text);
                            let owned: Cow<'_, core::primitive::str> =
                                Cow::Owned(String::from(text));
                            assert_eq!(StrCarrier::as_str(&borrowed), text);
                            assert_eq!(StrCarrier::as_str(&owned), text);
                        }
                    }
                }
            }
        }
    }

    mod str_rule {
        mod predicate {
            mod check {
                mod s {
                    use alloc::borrow::Cow;
                    use alloc::boxed::Box;
                    use alloc::string::String;

                    use super::super::super::super::super::{
                        EmptyError, NonEmpty, Predicate, StrRule,
                    };

                    #[test]
                    fn delegates_str_predicate_across_all_str_carriers() {
                        assert_eq!(StrRule::<NonEmpty>::check(&String::from("ok")), Ok(()));
                        assert_eq!(StrRule::<NonEmpty>::check(&String::new()), Err(EmptyError));
                        assert_eq!(StrRule::<NonEmpty>::check(&"ok"), Ok(()));
                        assert_eq!(StrRule::<NonEmpty>::check(&""), Err(EmptyError));
                        assert_eq!(StrRule::<NonEmpty>::check(&Box::<str>::from("ok")), Ok(()));
                        assert_eq!(
                            StrRule::<NonEmpty>::check(&Box::<str>::from("")),
                            Err(EmptyError)
                        );
                        assert_eq!(StrRule::<NonEmpty>::check(&Cow::Borrowed("ok")), Ok(()));
                        assert_eq!(
                            StrRule::<NonEmpty>::check(&Cow::Owned(String::new())),
                            Err(EmptyError)
                        );
                    }
                }
            }
        }
    }

    mod char_len_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::CharLenError;

                #[test]
                fn formats_actual_character_count() {
                    assert_eq!(
                        format!("{}", CharLenError { actual: 0 }),
                        "character count 0 is out of allowed range"
                    );
                    assert_eq!(
                        format!("{}", CharLenError { actual: 42 }),
                        "character count 42 is out of allowed range"
                    );
                }
            }
        }
    }

    mod len_chars {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{CharLenError, LenChars, Predicate};

                    #[test]
                    fn accepts_inclusive_char_count_bounds_and_rejects_outside() {
                        assert_eq!(LenChars::<2, 4>::check(""), Err(CharLenError { actual: 0 }));
                        assert_eq!(LenChars::<2, 4>::check("a"), Err(CharLenError { actual: 1 }));
                        assert_eq!(LenChars::<2, 4>::check("ab"), Ok(()));
                        assert_eq!(LenChars::<2, 4>::check("éé"), Ok(()));
                        assert_eq!(LenChars::<2, 4>::check("abcd"), Ok(()));
                        assert_eq!(LenChars::<1, 4>::check("abcd"), Ok(()));
                        assert_eq!(LenChars::<2, 4>::check("🦀"), Err(CharLenError { actual: 1 }));
                        assert_eq!(
                            LenChars::<2, 4>::check("abcde"),
                            Err(CharLenError { actual: 5 })
                        );
                    }
                }
            }
        }
    }

    mod byte_len_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::ByteLenError;

                #[test]
                fn formats_actual_byte_length() {
                    assert_eq!(
                        format!("{}", ByteLenError { actual: 0 }),
                        "byte length 0 is out of allowed range"
                    );
                    assert_eq!(
                        format!("{}", ByteLenError { actual: 17 }),
                        "byte length 17 is out of allowed range"
                    );
                }
            }
        }
    }

    mod len_bytes {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{ByteLenError, LenBytes, Predicate};

                    #[test]
                    fn accepts_inclusive_byte_len_bounds_and_rejects_outside() {
                        assert_eq!(LenBytes::<2, 4>::check(""), Err(ByteLenError { actual: 0 }));
                        assert_eq!(LenBytes::<2, 4>::check("a"), Err(ByteLenError { actual: 1 }));
                        assert_eq!(LenBytes::<2, 4>::check("ab"), Ok(()));
                        assert_eq!(LenBytes::<2, 4>::check("é"), Ok(()));
                        assert_eq!(LenBytes::<2, 4>::check("abcd"), Ok(()));
                        assert_eq!(
                            LenBytes::<2, 4>::check("abcde"),
                            Err(ByteLenError { actual: 5 })
                        );
                        assert_eq!(LenBytes::<2, 4>::check("ééé"), Err(ByteLenError { actual: 6 }));
                    }
                }
            }
        }
    }

    mod len_bytes_either {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        ByteLenError, LenBytesEither, Predicate,
                    };

                    #[test]
                    fn accepts_either_discrete_length_and_rejects_all_others() {
                        assert_eq!(
                            LenBytesEither::<2, 5>::check(""),
                            Err(ByteLenError { actual: 0 })
                        );
                        assert_eq!(LenBytesEither::<2, 5>::check("ab"), Ok(()));
                        assert_eq!(
                            LenBytesEither::<2, 5>::check("abc"),
                            Err(ByteLenError { actual: 3 })
                        );
                        assert_eq!(LenBytesEither::<2, 5>::check("abcde"), Ok(()));
                        assert_eq!(
                            LenBytesEither::<2, 5>::check("abcdef"),
                            Err(ByteLenError { actual: 6 })
                        );
                    }
                }
            }
        }
    }

    mod empty_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::EmptyError;

                #[test]
                fn formats_non_empty_message() {
                    assert_eq!(format!("{EmptyError}"), "string must not be empty");
                }
            }
        }
    }

    mod non_empty {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{EmptyError, NonEmpty, Predicate};

                    #[test]
                    fn rejects_empty_and_accepts_non_empty_strings() {
                        assert_eq!(NonEmpty::check(""), Err(EmptyError));
                        assert_eq!(NonEmpty::check("x"), Ok(()));
                        assert_eq!(NonEmpty::check(" "), Ok(()));
                    }
                }
            }
        }
    }

    mod char_or {
        mod char_predicate {
            mod test {
                use super::super::super::super::{
                    AsciiDigit, AsciiUppercase, CharOr, CharPredicate,
                };

                #[test]
                fn disjunction_covers_left_right_and_neither() {
                    assert!(CharOr::<AsciiUppercase, AsciiDigit>::test('A'));
                    assert!(CharOr::<AsciiUppercase, AsciiDigit>::test('7'));
                    assert!(!CharOr::<AsciiUppercase, AsciiDigit>::test('a'));
                    assert!(!CharOr::<AsciiUppercase, AsciiDigit>::test('é'));
                }
            }
        }
    }

    mod ascii_byte {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiByte, CharPredicate};

                #[test]
                fn matches_only_exact_ascii_byte_and_rejects_non_ascii_param() {
                    assert!(AsciiByte::<b'-'>::test('-'));
                    assert!(!AsciiByte::<b'-'>::test('+'));
                    assert!(!AsciiByte::<b'-'>::test('é'));
                    assert!(AsciiByte::<0x00>::test('\0'));
                    assert!(AsciiByte::<0x7F>::test('\x7F'));
                    assert!(!AsciiByte::<0x7F>::test('\u{0080}'));
                }
            }
        }
    }

    mod char_literal {
        mod char_predicate {
            mod test {
                use super::super::super::super::{CharLiteral, CharPredicate};

                #[test]
                fn matches_only_exact_character_literal() {
                    assert!(CharLiteral::<'-'>::test('-'));
                    assert!(!CharLiteral::<'-'>::test('+'));
                    assert!(CharLiteral::<'é'>::test('é'));
                    assert!(!CharLiteral::<'é'>::test('e'));
                }
            }
        }
    }

    mod ascii_uppercase {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiUppercase, CharPredicate};

                #[test]
                fn matches_ascii_uppercase_boundaries() {
                    assert!(AsciiUppercase::test('A'));
                    assert!(AsciiUppercase::test('Z'));
                    assert!(!AsciiUppercase::test('@'));
                    assert!(!AsciiUppercase::test('['));
                    assert!(!AsciiUppercase::test('a'));
                    assert!(!AsciiUppercase::test('É'));
                }
            }
        }
    }

    mod ascii_lowercase {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiLowercase, CharPredicate};

                #[test]
                fn matches_ascii_lowercase_boundaries() {
                    assert!(AsciiLowercase::test('a'));
                    assert!(AsciiLowercase::test('z'));
                    assert!(!AsciiLowercase::test('`'));
                    assert!(!AsciiLowercase::test('{'));
                    assert!(!AsciiLowercase::test('A'));
                    assert!(!AsciiLowercase::test('é'));
                }
            }
        }
    }

    mod ascii_digit {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiDigit, CharPredicate};

                #[test]
                fn matches_ascii_digit_boundaries() {
                    assert!(AsciiDigit::test('0'));
                    assert!(AsciiDigit::test('9'));
                    assert!(!AsciiDigit::test('/'));
                    assert!(!AsciiDigit::test(':'));
                    assert!(!AsciiDigit::test('a'));
                }
            }
        }
    }

    mod ascii_alphabetic {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiAlphabetic, CharPredicate};

                #[test]
                fn matches_ascii_alphabetic_boundaries() {
                    assert!(AsciiAlphabetic::test('A'));
                    assert!(AsciiAlphabetic::test('Z'));
                    assert!(AsciiAlphabetic::test('a'));
                    assert!(AsciiAlphabetic::test('z'));
                    assert!(!AsciiAlphabetic::test('@'));
                    assert!(!AsciiAlphabetic::test('['));
                    assert!(!AsciiAlphabetic::test('`'));
                    assert!(!AsciiAlphabetic::test('{'));
                    assert!(!AsciiAlphabetic::test('0'));
                }
            }
        }
    }

    mod ascii_alphanumeric {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiAlphanumeric, CharPredicate};

                #[test]
                fn matches_ascii_alphanumeric_boundaries() {
                    assert!(AsciiAlphanumeric::test('0'));
                    assert!(AsciiAlphanumeric::test('9'));
                    assert!(AsciiAlphanumeric::test('A'));
                    assert!(AsciiAlphanumeric::test('Z'));
                    assert!(AsciiAlphanumeric::test('a'));
                    assert!(AsciiAlphanumeric::test('z'));
                    assert!(!AsciiAlphanumeric::test('-'));
                    assert!(!AsciiAlphanumeric::test('é'));
                }
            }
        }
    }

    mod ascii_hex_digit {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexDigit, CharPredicate};

                #[test]
                fn matches_ascii_hex_digit_boundaries() {
                    assert!(AsciiHexDigit::test('0'));
                    assert!(AsciiHexDigit::test('9'));
                    assert!(AsciiHexDigit::test('a'));
                    assert!(AsciiHexDigit::test('f'));
                    assert!(AsciiHexDigit::test('A'));
                    assert!(AsciiHexDigit::test('F'));
                    assert!(!AsciiHexDigit::test('g'));
                    assert!(!AsciiHexDigit::test('G'));
                    assert!(!AsciiHexDigit::test('/'));
                }
            }
        }
    }

    mod ascii_hex_lower {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexLower, CharPredicate};

                #[test]
                fn matches_lowercase_hex_digits_only() {
                    assert!(AsciiHexLower::test('0'));
                    assert!(AsciiHexLower::test('9'));
                    assert!(AsciiHexLower::test('a'));
                    assert!(AsciiHexLower::test('f'));
                    assert!(!AsciiHexLower::test('A'));
                    assert!(!AsciiHexLower::test('F'));
                    assert!(!AsciiHexLower::test('g'));
                    assert!(!AsciiHexLower::test('/'));
                }
            }
        }
    }

    mod ascii_hex_upper {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexUpper, CharPredicate};

                #[test]
                fn matches_uppercase_hex_digits_only() {
                    assert!(AsciiHexUpper::test('0'));
                    assert!(AsciiHexUpper::test('9'));
                    assert!(AsciiHexUpper::test('A'));
                    assert!(AsciiHexUpper::test('F'));
                    assert!(!AsciiHexUpper::test('a'));
                    assert!(!AsciiHexUpper::test('f'));
                    assert!(!AsciiHexUpper::test('G'));
                    assert!(!AsciiHexUpper::test('/'));
                }
            }
        }
    }

    mod printable_line_char {
        mod char_predicate {
            mod test {
                use super::super::super::super::{CharPredicate, PrintableLineChar};

                #[test]
                fn matches_printable_ascii_line_range_only() {
                    assert!(PrintableLineChar::test(' '));
                    assert!(PrintableLineChar::test('A'));
                    assert!(PrintableLineChar::test('~'));
                    assert!(!PrintableLineChar::test('\x1f'));
                    assert!(!PrintableLineChar::test('\n'));
                    assert!(!PrintableLineChar::test('\x7f'));
                    assert!(!PrintableLineChar::test('é'));
                }
            }
        }
    }

    mod invalid_char_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::InvalidCharError;

                #[test]
                fn formats_offending_char_and_byte_offset() {
                    assert_eq!(
                        format!("{}", InvalidCharError { byte_offset: 1, ch: '\n' }),
                        "invalid character '\\n' at byte offset 1"
                    );
                    assert_eq!(
                        format!("{}", InvalidCharError { byte_offset: 4, ch: 'é' }),
                        "invalid character 'é' at byte offset 4"
                    );
                }
            }
        }
    }

    mod each_char {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        AsciiDigit, CharLiteral, EachChar, InvalidCharError, Predicate,
                    };

                    #[test]
                    fn accepts_empty_and_all_matching_and_reports_first_invalid_offset() {
                        assert_eq!(EachChar::<AsciiDigit>::check(""), Ok(()));
                        assert_eq!(EachChar::<AsciiDigit>::check("0123456789"), Ok(()));
                        assert_eq!(
                            EachChar::<AsciiDigit>::check("a12"),
                            Err(InvalidCharError { byte_offset: 0, ch: 'a' })
                        );
                        assert_eq!(
                            EachChar::<AsciiDigit>::check("12a4"),
                            Err(InvalidCharError { byte_offset: 2, ch: 'a' })
                        );
                        assert_eq!(
                            EachChar::<CharLiteral<'é'>>::check("ééx"),
                            Err(InvalidCharError { byte_offset: 4, ch: 'x' })
                        );
                    }
                }
            }
        }
    }

    mod not_normalized_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::NotNormalizedError;

                #[test]
                fn formats_not_normalized_message() {
                    assert_eq!(
                        format!("{NotNormalizedError}"),
                        "string is not in canonical normalized form"
                    );
                }
            }
        }
    }

    mod is_trimmed {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsTrimmed, NotNormalizedError, Predicate,
                    };

                    #[test]
                    fn accepts_unicode_trimmed_and_rejects_outer_whitespace() {
                        assert_eq!(IsTrimmed::check(""), Ok(()));
                        assert_eq!(IsTrimmed::check("a b"), Ok(()));
                        assert_eq!(IsTrimmed::check(" x"), Err(NotNormalizedError));
                        assert_eq!(IsTrimmed::check("x "), Err(NotNormalizedError));
                        assert_eq!(IsTrimmed::check("\u{000B}x"), Err(NotNormalizedError));
                        assert_eq!(IsTrimmed::check("\u{00A0}x"), Err(NotNormalizedError));
                    }
                }
            }
        }
    }

    mod is_ascii_trimmed {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiTrimmed, NotNormalizedError, Predicate,
                    };

                    #[test]
                    fn accepts_ascii_trimmed_including_unicode_ws_and_rejects_ascii_ws() {
                        assert_eq!(IsAsciiTrimmed::check(""), Ok(()));
                        assert_eq!(IsAsciiTrimmed::check("a b"), Ok(()));
                        assert_eq!(IsAsciiTrimmed::check("\u{000B}x"), Ok(()));
                        assert_eq!(IsAsciiTrimmed::check("\u{00A0}x"), Ok(()));
                        assert_eq!(IsAsciiTrimmed::check(" x"), Err(NotNormalizedError));
                        assert_eq!(IsAsciiTrimmed::check("x\t"), Err(NotNormalizedError));
                    }
                }
            }
        }
    }

    mod is_ascii_uppercase {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiUppercase, NotNormalizedError, Predicate,
                    };

                    #[test]
                    fn accepts_strings_without_ascii_lowercase_and_rejects_lowercase() {
                        assert_eq!(IsAsciiUppercase::check(""), Ok(()));
                        assert_eq!(IsAsciiUppercase::check("AB12-é"), Ok(()));
                        assert_eq!(IsAsciiUppercase::check("Ab"), Err(NotNormalizedError));
                        assert_eq!(IsAsciiUppercase::check("z"), Err(NotNormalizedError));
                    }
                }
            }
        }
    }

    mod is_ascii_lowercase {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiLowercase, NotNormalizedError, Predicate,
                    };

                    #[test]
                    fn accepts_strings_without_ascii_uppercase_and_rejects_uppercase() {
                        assert_eq!(IsAsciiLowercase::check(""), Ok(()));
                        assert_eq!(IsAsciiLowercase::check("ab12-É"), Ok(()));
                        assert_eq!(IsAsciiLowercase::check("aB"), Err(NotNormalizedError));
                        assert_eq!(IsAsciiLowercase::check("Z"), Err(NotNormalizedError));
                    }
                }
            }
        }
    }

    mod str_lengths_satisfiable {
        use super::super::str_lengths_satisfiable;

        #[test]
        fn covers_all_width_masks_discrete_sets_and_usize_max_boundaries() {
            assert!(str_lengths_satisfiable(&[0], &[0], &[0], &[0], &[], 0));
            assert!(!str_lengths_satisfiable(&[1], &[2], &[], &[], &[], 0));
            assert!(!str_lengths_satisfiable(&[4, 2], &[3, 5], &[], &[], &[], 0b1111));
            assert!(!str_lengths_satisfiable(&[], &[], &[5, 1], &[4, 8], &[], 0b1111));

            assert!(!str_lengths_satisfiable(&[1], &[1], &[3], &[3], &[], 0b0010));
            assert!(!str_lengths_satisfiable(&[1], &[1], &[], &[], &[3, 4], 0b0010));
            assert!(str_lengths_satisfiable(&[1], &[2], &[], &[], &[3, 4], 0b0010));
            assert!(!str_lengths_satisfiable(&[1], &[1], &[2], &[2], &[], 0b0101));
            assert!(str_lengths_satisfiable(&[1], &[2], &[2], &[2], &[], 0b0101));
            assert!(!str_lengths_satisfiable(&[1], &[2], &[3], &[3], &[], 0b1010));
            assert!(!str_lengths_satisfiable(&[2], &[3], &[7], &[7], &[], 0b1010));
            assert!(str_lengths_satisfiable(&[1], &[2], &[4], &[4], &[], 0b1010));
            assert!(!str_lengths_satisfiable(&[1], &[1], &[2], &[3], &[], 0b1001));
            assert!(str_lengths_satisfiable(&[1], &[2], &[2], &[3], &[], 0b1001));
            assert!(str_lengths_satisfiable(&[1], &[3], &[3], &[3], &[], 0b1001));
            assert!(!str_lengths_satisfiable(&[1], &[1], &[3], &[3], &[], 0b1011));
            assert!(str_lengths_satisfiable(&[1], &[2], &[3], &[3], &[], 0b1011));
            assert!(str_lengths_satisfiable(&[1], &[1], &[2], &[3], &[], 0b1011));
            assert!(str_lengths_satisfiable(&[1], &[1], &[4], &[4], &[], 0b1011));
            assert!(str_lengths_satisfiable(&[2], &[2], &[3], &[3], &[], 0b1011));
            assert!(!str_lengths_satisfiable(&[1], &[1], &[2], &[2], &[], 0b1101));
            assert!(str_lengths_satisfiable(&[1], &[2], &[2], &[2], &[], 0b1101));
            assert!(str_lengths_satisfiable(&[1], &[1], &[2], &[3], &[], 0b1101));
            assert!(str_lengths_satisfiable(&[1], &[1], &[3], &[3], &[], 0b1101));

            let q = usize::MAX / 4 + 1;
            assert!(!str_lengths_satisfiable(
                &[q],
                &[q],
                &[usize::MAX],
                &[usize::MAX],
                &[],
                0b1011
            ));
            assert!(str_lengths_satisfiable(&[q], &[q], &[usize::MAX], &[usize::MAX], &[], 0b1111));
            assert!(str_lengths_satisfiable(
                &[usize::MAX],
                &[usize::MAX],
                &[usize::MAX],
                &[usize::MAX],
                &[],
                0b1101,
            ));
            assert!(!str_lengths_satisfiable(&[2], &[4], &[2], &[3], &[1, 5], 0b1111));
            assert!(str_lengths_satisfiable(&[], &[2], &[2], &[4], &[], 0b0010));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod try_new_implied_post {
        use proptest::test_runner::{Config, TestRunner};

        #[test]
        #[allow(clippy::unwrap_used)]
        fn trim_gate_agrees_with_str_trim() {
            let mut runner = TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&proptest::prelude::any::<char>(), |c| {
                    for ch in [
                        c, 'é', ' ', '\u{b}', '\u{85}', '\u{a0}', '\u{1680}', '\u{2001}',
                        '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
                    ] {
                        assert_eq!(
                            ch.is_whitespace(),
                            ch.encode_utf8(&mut [0; 4]).trim().is_empty()
                        );
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod str {
        mod str_carrier {
            mod as_str {
                use super::super::super::super::StrCarrier;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn identity_on_arbitrary_str_slices(
                        s in proptest::string::string_regex("(?s:.{0,40})").expect("valid pattern"),
                    ) {
                        let slice: &core::primitive::str = s.as_str();
                        proptest::prop_assert_eq!(
                            <&core::primitive::str as StrCarrier>::as_str(&slice),
                            slice
                        );
                    }
                }
            }
        }
    }

    mod string {
        mod str_carrier {
            mod as_str {
                use alloc::string::String;

                use super::super::super::super::StrCarrier;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn matches_inherent_string_as_str(
                        s in proptest::string::string_regex(".*").expect("valid pattern"),
                    ) {
                        proptest::prop_assert_eq!(<String as StrCarrier>::as_str(&s), s.as_str());
                    }
                }
            }
        }
    }

    mod r#box {
        mod str {
            mod str_carrier {
                mod as_str {
                    use alloc::boxed::Box;

                    use super::super::super::super::super::StrCarrier;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn matches_source_slice_for_boxed_str(
                            s in proptest::string::string_regex("(?s:.{0,40})")
                                .expect("valid pattern"),
                        ) {
                            let boxed: Box<core::primitive::str> = s.clone().into_boxed_str();
                            proptest::prop_assert_eq!(
                                <Box<core::primitive::str> as StrCarrier>::as_str(&boxed),
                                s.as_str()
                            );
                        }
                    }
                }
            }
        }
    }

    mod cow {
        mod str {
            mod str_carrier {
                mod as_str {
                    use alloc::borrow::Cow;

                    use super::super::super::super::super::StrCarrier;

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn matches_source_slice_for_borrowed_and_owned_cow(
                            s in proptest::string::string_regex("(?s:.{0,40})")
                                .expect("valid pattern"),
                        ) {
                            let borrowed: Cow<'_, core::primitive::str> = Cow::Borrowed(s.as_str());
                            let owned: Cow<'_, core::primitive::str> = Cow::Owned(s.clone());
                            proptest::prop_assert_eq!(
                                <Cow<'_, core::primitive::str> as StrCarrier>::as_str(&borrowed),
                                s.as_str()
                            );
                            proptest::prop_assert_eq!(
                                <Cow<'_, core::primitive::str> as StrCarrier>::as_str(&owned),
                                s.as_str()
                            );
                        }
                    }
                }
            }
        }
    }

    mod str_rule {
        mod predicate {
            mod check {
                mod s {
                    use alloc::borrow::Cow;
                    use alloc::boxed::Box;
                    use alloc::format;
                    use alloc::string::String;

                    use super::super::super::super::super::{
                        EmptyError, NonEmpty, Predicate, StrRule,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_inner_predicate_across_carriers(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                        ) {
                            let expected = NonEmpty::check(&s);
                            let slice = s.as_str();
                            let boxed: Box<str> = s.clone().into_boxed_str();
                            let cow_b: Cow<'_, str> = Cow::Borrowed(slice);
                            let cow_o: Cow<'_, str> = Cow::Owned(s.clone());
                            proptest::prop_assert_eq!(StrRule::<NonEmpty>::check(&s), expected);
                            proptest::prop_assert_eq!(StrRule::<NonEmpty>::check(&slice), expected);
                            proptest::prop_assert_eq!(StrRule::<NonEmpty>::check(&boxed), expected);
                            proptest::prop_assert_eq!(StrRule::<NonEmpty>::check(&cow_b), expected);
                            proptest::prop_assert_eq!(StrRule::<NonEmpty>::check(&cow_o), expected);

                            let empty = String::new();
                            let non_empty = format!("a{s}");
                            proptest::prop_assert_eq!(
                                StrRule::<NonEmpty>::check(&empty),
                                Err(EmptyError)
                            );
                            proptest::prop_assert_eq!(
                                StrRule::<NonEmpty>::check(&non_empty),
                                Ok(())
                            );
                        }
                    }
                }
            }
        }
    }

    mod char_len_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::CharLenError;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn displays_exact_char_count(actual in proptest::prelude::any::<usize>()) {
                        proptest::prop_assert_eq!(
                            format!("{}", CharLenError { actual }),
                            format!("character count {actual} is out of allowed range")
                        );
                    }
                }
            }
        }
    }

    mod len_chars {
        mod predicate {
            mod check {
                mod str {
                    use alloc::string::String;

                    use super::super::super::super::super::{CharLenError, LenChars, Predicate};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_unicode_scalar_count_and_boundaries(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                            ch in proptest::prelude::any::<char>(),
                        ) {
                            let count = s.chars().count();
                            let expected = if (2..=4).contains(&count) {
                                Ok(())
                            } else {
                                Err(CharLenError { actual: count })
                            };
                            proptest::prop_assert_eq!(LenChars::<2, 4>::check(&s), expected);
                            let expected_wide = if (1..=4).contains(&count) {
                                Ok(())
                            } else {
                                Err(CharLenError { actual: count })
                            };
                            proptest::prop_assert_eq!(LenChars::<1, 4>::check(&s), expected_wide);
                            proptest::prop_assert_eq!(LenChars::<1, 4>::check("abcd"), Ok(()));

                            let below: String = core::iter::repeat_n(ch, 1).collect();
                            let at_min: String = core::iter::repeat_n(ch, 2).collect();
                            let at_max: String = core::iter::repeat_n(ch, 4).collect();
                            let above: String = core::iter::repeat_n(ch, 5).collect();
                            proptest::prop_assert_eq!(
                                LenChars::<2, 4>::check(&below),
                                Err(CharLenError { actual: 1 })
                            );
                            proptest::prop_assert_eq!(LenChars::<2, 4>::check(&at_min), Ok(()));
                            proptest::prop_assert_eq!(LenChars::<2, 4>::check(&at_max), Ok(()));
                            proptest::prop_assert_eq!(
                                LenChars::<2, 4>::check(&above),
                                Err(CharLenError { actual: 5 })
                            );
                        }
                    }
                }
            }
        }
    }

    mod byte_len_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::ByteLenError;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn displays_exact_byte_length(actual in proptest::prelude::any::<usize>()) {
                        proptest::prop_assert_eq!(
                            format!("{}", ByteLenError { actual }),
                            format!("byte length {actual} is out of allowed range")
                        );
                    }
                }
            }
        }
    }

    mod len_bytes {
        mod predicate {
            mod check {
                mod str {
                    use alloc::string::String;

                    use super::super::super::super::super::{ByteLenError, LenBytes, Predicate};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_utf8_byte_length_and_boundaries(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                            byte in b'a'..=b'z',
                        ) {
                            let len = s.len();
                            let expected = if (2..=4).contains(&len) {
                                Ok(())
                            } else {
                                Err(ByteLenError { actual: len })
                            };
                            proptest::prop_assert_eq!(LenBytes::<2, 4>::check(&s), expected);

                            let ch = char::from(byte);
                            let below: String = core::iter::repeat_n(ch, 1).collect();
                            let at_min: String = core::iter::repeat_n(ch, 2).collect();
                            let at_max: String = core::iter::repeat_n(ch, 4).collect();
                            let above: String = core::iter::repeat_n(ch, 5).collect();
                            proptest::prop_assert_eq!(
                                LenBytes::<2, 4>::check(&below),
                                Err(ByteLenError { actual: 1 })
                            );
                            proptest::prop_assert_eq!(LenBytes::<2, 4>::check(&at_min), Ok(()));
                            proptest::prop_assert_eq!(LenBytes::<2, 4>::check(&at_max), Ok(()));
                            proptest::prop_assert_eq!(
                                LenBytes::<2, 4>::check(&above),
                                Err(ByteLenError { actual: 5 })
                            );
                        }
                    }
                }
            }
        }
    }

    mod len_bytes_either {
        mod predicate {
            mod check {
                mod str {
                    use alloc::string::String;

                    use super::super::super::super::super::{
                        ByteLenError, LenBytesEither, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn accepts_exact_either_length_and_rejects_others(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                            byte in b'a'..=b'z',
                        ) {
                            let len = s.len();
                            let expected = if len == 2 || len == 5 {
                                Ok(())
                            } else {
                                Err(ByteLenError { actual: len })
                            };
                            proptest::prop_assert_eq!(LenBytesEither::<2, 5>::check(&s), expected);

                            let ch = char::from(byte);
                            let len_a: String = core::iter::repeat_n(ch, 2).collect();
                            let len_mid: String = core::iter::repeat_n(ch, 3).collect();
                            let len_b: String = core::iter::repeat_n(ch, 5).collect();
                            proptest::prop_assert_eq!(LenBytesEither::<2, 5>::check(&len_a), Ok(()));
                            proptest::prop_assert_eq!(
                                LenBytesEither::<2, 5>::check(&len_mid),
                                Err(ByteLenError { actual: 3 })
                            );
                            proptest::prop_assert_eq!(LenBytesEither::<2, 5>::check(&len_b), Ok(()));
                        }
                    }
                }
            }
        }
    }

    mod empty_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::EmptyError;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn consistently_formats_constant_message(count in 1usize..=4) {
                        for _ in 0..count {
                            proptest::prop_assert_eq!(
                                format!("{EmptyError}"),
                                "string must not be empty"
                            );
                        }
                    }
                }
            }
        }
    }

    mod non_empty {
        mod predicate {
            mod check {
                mod str {
                    use alloc::format;

                    use super::super::super::super::super::{EmptyError, NonEmpty, Predicate};

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_is_empty(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                            ch in proptest::prelude::any::<char>(),
                        ) {
                            let expected = if s.is_empty() { Err(EmptyError) } else { Ok(()) };
                            proptest::prop_assert_eq!(NonEmpty::check(&s), expected);
                            proptest::prop_assert_eq!(NonEmpty::check(""), Err(EmptyError));
                            let extended = format!("{ch}{s}");
                            proptest::prop_assert_eq!(NonEmpty::check(&extended), Ok(()));
                        }
                    }
                }
            }
        }
    }

    mod char_or {
        mod char_predicate {
            mod test {
                use super::super::super::super::{
                    AsciiDigit, AsciiUppercase, CharOr, CharPredicate,
                };

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn equals_boolean_disjunction_of_component_predicates(
                        any_ch in proptest::prelude::any::<char>(),
                        upper in b'A'..=b'Z',
                        digit in b'0'..=b'9',
                        lower in b'a'..=b'z',
                    ) {
                        proptest::prop_assert_eq!(
                            CharOr::<AsciiUppercase, AsciiDigit>::test(any_ch),
                            AsciiUppercase::test(any_ch) || AsciiDigit::test(any_ch)
                        );
                        proptest::prop_assert!(CharOr::<AsciiUppercase, AsciiDigit>::test(
                            char::from(upper)
                        ));
                        proptest::prop_assert!(CharOr::<AsciiUppercase, AsciiDigit>::test(
                            char::from(digit)
                        ));
                        proptest::prop_assert!(!CharOr::<AsciiUppercase, AsciiDigit>::test(
                            char::from(lower)
                        ));
                    }
                }
            }
        }
    }

    mod ascii_byte {
        mod char_predicate {
            mod test {
                use proptest::prelude::*;

                use super::super::super::super::{AsciiByte, CharPredicate};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_only_exact_ascii_byte_for_arbitrary_chars(ch in any::<char>()) {
                        prop_assert_eq!(AsciiByte::<b'-'>::test(ch), ch == '-');
                        prop_assert!(AsciiByte::<b'-'>::test('-'));
                        prop_assert!(!AsciiByte::<b'-'>::test('a'));
                        prop_assert!(!AsciiByte::<b'-'>::test('é'));
                        prop_assert_eq!(AsciiByte::<0x00>::test(ch), ch == '\0');
                        prop_assert_eq!(AsciiByte::<0x7F>::test(ch), ch == '\x7F');
                    }
                }
            }
        }
    }

    mod char_literal {
        mod char_predicate {
            mod test {
                use super::super::super::super::{CharLiteral, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_char_equality(ch in proptest::prelude::any::<char>()) {
                        proptest::prop_assert_eq!(CharLiteral::<'-'>::test(ch), ch == '-');
                        proptest::prop_assert!(CharLiteral::<'-'>::test('-'));
                        proptest::prop_assert!(!CharLiteral::<'-'>::test('a'));
                    }
                }
            }
        }
    }

    mod ascii_uppercase {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiUppercase, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_uppercase(
                        any_ch in proptest::prelude::any::<char>(),
                        upper in b'A'..=b'Z',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiUppercase::test(any_ch),
                            any_ch.is_ascii_uppercase()
                        );
                        let valid = char::from(upper);
                        proptest::prop_assert!(AsciiUppercase::test(valid));
                        proptest::prop_assert!(!AsciiUppercase::test(valid.to_ascii_lowercase()));
                    }
                }
            }
        }
    }

    mod ascii_lowercase {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiLowercase, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_lowercase(
                        any_ch in proptest::prelude::any::<char>(),
                        lower in b'a'..=b'z',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiLowercase::test(any_ch),
                            any_ch.is_ascii_lowercase()
                        );
                        let valid = char::from(lower);
                        proptest::prop_assert!(AsciiLowercase::test(valid));
                        proptest::prop_assert!(!AsciiLowercase::test(valid.to_ascii_uppercase()));
                    }
                }
            }
        }
    }

    mod ascii_digit {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiDigit, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_digit(
                        any_ch in proptest::prelude::any::<char>(),
                        digit in b'0'..=b'9',
                        letter in b'a'..=b'z',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiDigit::test(any_ch),
                            any_ch.is_ascii_digit()
                        );
                        proptest::prop_assert!(AsciiDigit::test(char::from(digit)));
                        proptest::prop_assert!(!AsciiDigit::test(char::from(letter)));
                    }
                }
            }
        }
    }

    mod ascii_alphabetic {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiAlphabetic, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_alphabetic(
                        any_ch in proptest::prelude::any::<char>(),
                        upper in b'A'..=b'Z',
                        lower in b'a'..=b'z',
                        digit in b'0'..=b'9',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiAlphabetic::test(any_ch),
                            any_ch.is_ascii_alphabetic()
                        );
                        proptest::prop_assert!(AsciiAlphabetic::test(char::from(upper)));
                        proptest::prop_assert!(AsciiAlphabetic::test(char::from(lower)));
                        proptest::prop_assert!(!AsciiAlphabetic::test(char::from(digit)));
                    }
                }
            }
        }
    }

    mod ascii_alphanumeric {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiAlphanumeric, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_alphanumeric(
                        any_ch in proptest::prelude::any::<char>(),
                        upper in b'A'..=b'Z',
                        lower in b'a'..=b'z',
                        digit in b'0'..=b'9',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiAlphanumeric::test(any_ch),
                            any_ch.is_ascii_alphanumeric()
                        );
                        proptest::prop_assert!(AsciiAlphanumeric::test(char::from(upper)));
                        proptest::prop_assert!(AsciiAlphanumeric::test(char::from(lower)));
                        proptest::prop_assert!(AsciiAlphanumeric::test(char::from(digit)));
                        proptest::prop_assert!(!AsciiAlphanumeric::test('-'));
                    }
                }
            }
        }
    }

    mod ascii_hex_digit {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexDigit, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn agrees_with_is_ascii_hexdigit(
                        any_ch in proptest::prelude::any::<char>(),
                        digit in b'0'..=b'9',
                        hex_lower in b'a'..=b'f',
                        hex_upper in b'A'..=b'F',
                        non_hex in b'g'..=b'z',
                    ) {
                        proptest::prop_assert_eq!(
                            AsciiHexDigit::test(any_ch),
                            any_ch.is_ascii_hexdigit()
                        );
                        proptest::prop_assert!(AsciiHexDigit::test(char::from(digit)));
                        proptest::prop_assert!(AsciiHexDigit::test(char::from(hex_lower)));
                        proptest::prop_assert!(AsciiHexDigit::test(char::from(hex_upper)));
                        proptest::prop_assert!(!AsciiHexDigit::test(char::from(non_hex)));
                    }
                }
            }
        }
    }

    mod ascii_hex_lower {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexLower, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn accepts_only_digits_and_lowercase_a_to_f(
                        any_ch in proptest::prelude::any::<char>(),
                        digit in b'0'..=b'9',
                        hex_lower in b'a'..=b'f',
                        hex_upper in b'A'..=b'F',
                    ) {
                        let expected =
                            any_ch.is_ascii_digit() || ('a'..='f').contains(&any_ch);
                        proptest::prop_assert_eq!(AsciiHexLower::test(any_ch), expected);
                        proptest::prop_assert!(AsciiHexLower::test(char::from(digit)));
                        proptest::prop_assert!(AsciiHexLower::test(char::from(hex_lower)));
                        proptest::prop_assert!(!AsciiHexLower::test(char::from(hex_upper)));
                    }
                }
            }
        }
    }

    mod ascii_hex_upper {
        mod char_predicate {
            mod test {
                use super::super::super::super::{AsciiHexUpper, CharPredicate};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn accepts_only_digits_and_uppercase_a_to_f(
                        any_ch in proptest::prelude::any::<char>(),
                        digit in b'0'..=b'9',
                        hex_upper in b'A'..=b'F',
                        hex_lower in b'a'..=b'f',
                    ) {
                        let expected =
                            any_ch.is_ascii_digit() || ('A'..='F').contains(&any_ch);
                        proptest::prop_assert_eq!(AsciiHexUpper::test(any_ch), expected);
                        proptest::prop_assert!(AsciiHexUpper::test(char::from(digit)));
                        proptest::prop_assert!(AsciiHexUpper::test(char::from(hex_upper)));
                        proptest::prop_assert!(!AsciiHexUpper::test(char::from(hex_lower)));
                    }
                }
            }
        }
    }

    mod printable_line_char {
        mod char_predicate {
            mod test {
                use super::super::super::super::{CharPredicate, PrintableLineChar};

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn accepts_only_single_line_printable_ascii(
                        any_ch in proptest::prelude::any::<char>(),
                        printable in 0x20u8..=0x7Eu8,
                        control in 0x00u8..=0x1Fu8,
                    ) {
                        proptest::prop_assert_eq!(
                            PrintableLineChar::test(any_ch),
                            (' '..='~').contains(&any_ch)
                        );
                        proptest::prop_assert!(PrintableLineChar::test(char::from(printable)));
                        proptest::prop_assert!(!PrintableLineChar::test(char::from(control)));
                        proptest::prop_assert!(!PrintableLineChar::test('\x7f'));
                    }
                }
            }
        }
    }

    mod invalid_char_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::InvalidCharError;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn displays_debug_char_and_byte_offset(
                        byte_offset in proptest::prelude::any::<usize>(),
                        ch in proptest::prelude::any::<char>(),
                    ) {
                        proptest::prop_assert_eq!(
                            format!("{}", InvalidCharError { byte_offset, ch }),
                            format!("invalid character {ch:?} at byte offset {byte_offset}")
                        );
                    }
                }
            }
        }
    }

    mod each_char {
        mod predicate {
            mod check {
                mod str {
                    use alloc::format;

                    use super::super::super::super::super::{
                        AsciiDigit, EachChar, InvalidCharError, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn matches_first_failing_char_index_oracle(
                            s in proptest::string::string_regex(".*").expect("valid pattern"),
                            prefix in proptest::string::string_regex("[0-9]{0,6}")
                                .expect("valid pattern"),
                            bad in b'a'..=b'z',
                            suffix in proptest::string::string_regex(".*").expect("valid pattern"),
                        ) {
                            let expected = s
                                .char_indices()
                                .find(|&(_, ch)| !ch.is_ascii_digit())
                                .map_or(Ok(()), |(byte_offset, ch)| {
                                    Err(InvalidCharError { byte_offset, ch })
                                });
                            proptest::prop_assert_eq!(EachChar::<AsciiDigit>::check(&s), expected);

                            proptest::prop_assert_eq!(EachChar::<AsciiDigit>::check(""), Ok(()));
                            proptest::prop_assert_eq!(EachChar::<AsciiDigit>::check(&prefix), Ok(()));
                            let bad_ch = char::from(bad);
                            let failing = format!("{prefix}{bad_ch}{suffix}");
                            proptest::prop_assert_eq!(
                                EachChar::<AsciiDigit>::check(&failing),
                                Err(InvalidCharError { byte_offset: prefix.len(), ch: bad_ch })
                            );
                        }
                    }
                }
            }
        }
    }

    mod not_normalized_error {
        mod display {
            mod fmt {
                use alloc::format;

                use super::super::super::super::NotNormalizedError;

                proptest::proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 8,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]
                    #[test]
                    fn displays_fixed_message(_n in 0u8..8u8) {
                        proptest::prop_assert_eq!(
                            format!("{NotNormalizedError}"),
                            "string is not in canonical normalized form"
                        );
                    }
                }
            }
        }
    }

    mod is_trimmed {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsTrimmed, NotNormalizedError, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_str_trim_len(
                            s in proptest::string::string_regex("[ a-z\t\u{000B}\u{00A0}]{0,8}")
                                .expect("valid pattern"),
                        ) {
                            let expected = if s.trim().len() == s.len() {
                                Ok(())
                            } else {
                                Err(NotNormalizedError)
                            };
                            proptest::prop_assert_eq!(IsTrimmed::check(&s), expected);
                        }
                    }
                }
            }
        }
    }

    mod is_ascii_trimmed {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiTrimmed, NotNormalizedError, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn agrees_with_str_trim_ascii_len(
                            s in proptest::string::string_regex("[ a-z\t\u{000B}\u{00A0}]{0,8}")
                                .expect("valid pattern"),
                        ) {
                            let expected = if s.trim_ascii().len() == s.len() {
                                Ok(())
                            } else {
                                Err(NotNormalizedError)
                            };
                            proptest::prop_assert_eq!(IsAsciiTrimmed::check(&s), expected);
                        }
                    }
                }
            }
        }
    }

    mod is_ascii_uppercase {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiUppercase, NotNormalizedError, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn rejects_iff_any_ascii_lowercase_present(
                            s in proptest::string::string_regex("[a-zA-Z0-9é]{0,8}")
                                .expect("valid pattern"),
                        ) {
                            let expected = if s.bytes().any(|b| b.is_ascii_lowercase()) {
                                Err(NotNormalizedError)
                            } else {
                                Ok(())
                            };
                            proptest::prop_assert_eq!(IsAsciiUppercase::check(&s), expected);
                        }
                    }
                }
            }
        }
    }

    mod is_ascii_lowercase {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::super::{
                        IsAsciiLowercase, NotNormalizedError, Predicate,
                    };

                    proptest::proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]
                        #[test]
                        fn rejects_iff_any_ascii_uppercase_present(
                            s in proptest::string::string_regex("[a-zA-Z0-9É]{0,8}")
                                .expect("valid pattern"),
                        ) {
                            let expected = if s.bytes().any(|b| b.is_ascii_uppercase()) {
                                Err(NotNormalizedError)
                            } else {
                                Ok(())
                            };
                            proptest::prop_assert_eq!(IsAsciiLowercase::check(&s), expected);
                        }
                    }
                }
            }
        }
    }

    mod str_lengths_satisfiable {
        use super::super::str_lengths_satisfiable;

        fn brute_satisfiable(
            char_mins: &[usize],
            char_maxs: &[usize],
            byte_mins: &[usize],
            byte_maxs: &[usize],
            discrete_bytes: &[usize],
            width_mask: u8,
        ) -> bool {
            let min_c = char_mins.iter().copied().max().unwrap_or(0);
            let max_c = char_maxs.iter().copied().min().unwrap_or(usize::MAX);
            let min_b = byte_mins.iter().copied().max().unwrap_or(0);
            let max_b = byte_maxs.iter().copied().min().unwrap_or(usize::MAX);
            if min_c > max_c || min_b > max_b {
                return false;
            }
            let widths: alloc::vec::Vec<usize> =
                (1..=4).filter(|&w| (width_mask & (1 << (w - 1))) != 0).collect();
            let mut reachable = alloc::vec![alloc::vec![false; max_b + 1]; max_c + 1];
            reachable[0][0] = true;
            for c in 0..max_c {
                for b in 0..=max_b {
                    if !reachable[c][b] {
                        continue;
                    }
                    for &w in &widths {
                        if b + w <= max_b {
                            reachable[c + 1][b + w] = true;
                        }
                    }
                }
            }
            for row in &reachable[min_c..=max_c] {
                for (b, &ok) in row.iter().enumerate().take(max_b + 1).skip(min_b) {
                    if ok && (discrete_bytes.is_empty() || discrete_bytes.contains(&b)) {
                        return true;
                    }
                }
            }
            false
        }

        proptest::proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 512,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_exact_dp_witness_across_all_masks_and_discrete_sets(
                char_mins in proptest::collection::vec(0_usize..=10, 0..=2),
                char_maxs in proptest::collection::vec(0_usize..=10, 1..=2),
                byte_mins in proptest::collection::vec(0_usize..=24, 0..=2),
                byte_maxs in proptest::collection::vec(0_usize..=24, 1..=2),
                discrete in proptest::collection::vec(0_usize..=24, 0..=3),
                width_mask in 0_u8..=15_u8,
            ) {
                let actual = str_lengths_satisfiable(
                    &char_mins,
                    &char_maxs,
                    &byte_mins,
                    &byte_maxs,
                    &discrete,
                    width_mask,
                );
                let expected = brute_satisfiable(
                    &char_mins,
                    &char_maxs,
                    &byte_mins,
                    &byte_maxs,
                    &discrete,
                    width_mask,
                );
                proptest::prop_assert_eq!(actual, expected);
            }
        }
    }
}
