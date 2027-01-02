//! Built-in verified Layer 1 primitives with atomic per-rule error types.

pub mod bytes;
pub mod closed_set;
pub mod collection;
pub mod duration;
pub mod index;
pub mod normalize;
pub mod numeric;
pub mod path;
pub mod report;
pub mod string;
pub mod total_map;

pub use bytes::bytes_eq;
pub use closed_set::{CLOSED_SET_ERROR_MAX_CHARS, ClosedSet, ClosedSetError};
pub use collection::{
    Distinct, DistinctBy, DistinctChecker, DuplicateError, LenEntries, LenError, LenItems,
    MapCarrier, NonEmptyGate, NonEmptyVec, SeqCarrier, check_distinct_by, check_distinct_last_by,
};
pub use duration::{
    DURATION_MAX_NANOS, DurationAboveMax, DurationAtLeast, DurationAtMost, DurationBelowMin,
    DurationBoundGate, DurationInRange, DurationRangeError, DurationRangeGate,
};
pub use index::{IndexBelow, IndexGate, IndexOutOfRange};
pub use normalize::{NormalizedPostcondition, ToAsciiLowercase, ToAsciiUppercase, Trim, TrimAscii};
pub use numeric::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, CanonicalFromStr, IntBoundScalar,
    IntSuffixCarrier, Numeric, ParseError, RangeError, Within, WithinGate, assert_int_bound,
    assert_int_suffix_carrier, const_value_gate, is_canonical_int_str, numeric_range_cardinality,
};
pub use path::{NormalRelativePath, PathError};
pub use report::{DEFAULT_MAX_REPORT_ERRORS, ValidationCollector, ValidationReport};
pub use string::{
    AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiByteGate, AsciiDigit, AsciiHexDigit,
    AsciiHexLower, AsciiHexUpper, AsciiLowercase, AsciiUppercase, ByteLenError, CharImplies,
    CharLenError, CharLiteral, CharOr, CharPredicate, EachChar, EmptyError, InvalidCharError,
    IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, LenBytes, LenBytesEither,
    LenChars, LenEitherGate, LenGate, NonEmpty, NotNormalizedError, PrintableLine,
    PrintableLineChar, StrCarrier, StrImpliesHere, StrImpliesLeft, StrImpliesPair, StrImpliesPost,
    StrImpliesRight, StrRule, str_lengths_satisfiable,
};
pub use total_map::{TotalMap, TotalMapError};
