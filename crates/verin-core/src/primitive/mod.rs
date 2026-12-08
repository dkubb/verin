//! Built-in verified Layer 1 primitives with atomic per-rule error types.

pub mod index;
pub mod normalize;
pub mod numeric;
pub mod path;
pub mod string;

pub use index::{IndexBelow, IndexGate, IndexOutOfRange};
pub use normalize::{ToAsciiLowercase, ToAsciiUppercase, Trim};
pub use numeric::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, Numeric, ParseError, RangeError,
    Within, WithinGate,
};
pub use path::{NormalRelativePath, PathError};
pub use string::{
    AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase, ByteLenError,
    CharLenError, CharLiteral, CharOr, CharPredicate, EachChar, EmptyError, InvalidCharError,
    LenBytes, LenChars, LenGate, NonEmpty, PrintableLine, PrintableLineChar, StrCarrier, StrRule,
};
