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
pub trait StrCarrier: Sealed + Value {
    /// Borrow the underlying UTF-8 string slice.
    fn as_str(&self) -> &str;
}

impl Sealed for String {}
impl StrCarrier for String {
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
    type Error = P::Error;

    #[inline]
    fn check(value: &S) -> Result<(), Self::Error> {
        P::check(value.as_str())
    }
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

impl<const MIN: usize, const MAX: usize> Predicate<str> for LenChars<MIN, MAX> {
    type Error = CharLenError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        force_gate::<LenGate<MIN, MAX>>();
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

impl<const MIN: usize, const MAX: usize> Predicate<str> for LenBytes<MIN, MAX> {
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

impl<const A: usize, const B: usize> Predicate<str> for LenBytesEither<A, B> {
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

impl Predicate<str> for NonEmpty {
    type Error = EmptyError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if value.is_empty() { Err(EmptyError) } else { Ok(()) }
    }
}

/// Pure character class predicate used by [`EachChar`].
pub trait CharPredicate {
    /// Return `true` iff `ch` belongs to this character class.
    fn test(ch: char) -> bool;
}

/// Disjunction of two character predicates (`A | B`).
pub struct CharOr<A, B>(PhantomData<fn() -> (A, B)>);

impl<A: CharPredicate, B: CharPredicate> CharPredicate for CharOr<A, B> {
    #[inline]
    fn test(ch: char) -> bool {
        A::test(ch) || B::test(ch)
    }
}

/// Exact single-character literal predicate (e.g. `CharLiteral<'-'>`).
pub struct CharLiteral<const C: char>;

impl<const C: char> CharPredicate for CharLiteral<C> {
    #[inline]
    fn test(ch: char) -> bool {
        ch == C
    }
}

/// ASCII uppercase letters (`'A'..='Z'`).
pub struct AsciiUppercase;
impl CharPredicate for AsciiUppercase {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_uppercase()
    }
}

/// ASCII lowercase letters (`'a'..='z'`).
pub struct AsciiLowercase;
impl CharPredicate for AsciiLowercase {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_lowercase()
    }
}

/// ASCII digits (`'0'..='9'`).
pub struct AsciiDigit;
impl CharPredicate for AsciiDigit {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_digit()
    }
}

/// ASCII alphabetic letters (`'A'..='Z'` | `'a'..='z'`).
pub struct AsciiAlphabetic;
impl CharPredicate for AsciiAlphabetic {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_alphabetic()
    }
}

/// ASCII alphanumeric characters (`'A'..='Z'` | `'a'..='z'` | `'0'..='9'`).
pub struct AsciiAlphanumeric;
impl CharPredicate for AsciiAlphanumeric {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_alphanumeric()
    }
}

/// ASCII hexadecimal digits (`'0'..='9'` | `'a'..='f'` | `'A'..='F'`).
pub struct AsciiHexDigit;
impl CharPredicate for AsciiHexDigit {
    #[inline]
    fn test(ch: char) -> bool {
        ch.is_ascii_hexdigit()
    }
}

/// Lowercase ASCII hexadecimal digits (`'0'..='9'` | `'a'..='f'`).
pub struct AsciiHexLower;
impl CharPredicate for AsciiHexLower {
    #[inline]
    fn test(ch: char) -> bool {
        matches!(ch, '0'..='9' | 'a'..='f')
    }
}

/// Uppercase ASCII hexadecimal digits (`'0'..='9'` | `'A'..='F'`).
pub struct AsciiHexUpper;
impl CharPredicate for AsciiHexUpper {
    #[inline]
    fn test(ch: char) -> bool {
        matches!(ch, '0'..='9' | 'A'..='F')
    }
}

/// Single-line printable ASCII (`0x20..=0x7E`, excluding control characters and newlines).
pub struct PrintableLineChar;
impl CharPredicate for PrintableLineChar {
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

impl<C: CharPredicate> Predicate<str> for EachChar<C> {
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
