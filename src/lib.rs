//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow untrusted inputs at a single audited construction boundary and carry
//! zero-cost domain invariants downstream.

#![no_std]
#![forbid(unsafe_code)]

pub use verin_core::{
    AboveMax, And, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase,
    AtLeast, AtMost, BelowMin, ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, Chain, CharLenError,
    CharLiteral, CharOr, CharPredicate, ClosedSet, ClosedSetError, DEFAULT_MAX_REPORT_ERRORS,
    DURATION_MAX_NANOS, Distinct, DistinctBy, DistinctChecker, DomainType, DuplicateError,
    DurationAtLeast, DurationAtMost, DurationInRange, EachChar, Either, EmptyError, Finite,
    FiniteError, FloatCarrier, FloatInRange, FloatRangeError, IndexBelow, IndexOutOfRange,
    InvalidCharError, LenBytes, LenChars, LenEntries, LenError, LenItems, NonEmpty, NonEmptyVec,
    NormalRelativePath, Normalize, Numeric, Or, ParseError, PathError, Predicate, PrintableLine,
    PrintableLineChar, RangeError, Refined, StrCarrier, StrRule, ToAsciiLowercase,
    ToAsciiUppercase, TotalMap, TotalMapError, Trim, ValidationCollector, ValidationReport, Value,
    Within, check_distinct_by,
};
#[cfg(feature = "serde")]
pub use verin_core::{CapPolicy, DeserializeRule, StrCapPolicy, deserialize_normalized_str};
#[cfg(feature = "decimal")]
pub use verin_core::{DECIMAL_MAX_SCALE, DecimalInRange, DecimalMaxScale, DecimalScaleError};
#[cfg(feature = "chrono")]
pub use verin_core::{DateAtLeast, DateAtMost, DateInRange, ymd_to_ce_days};
#[cfg(feature = "url")]
pub use verin_core::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, parse_http_url};
#[cfg(feature = "unicode")]
pub use verin_core::{IsNfc, NormalizeNfc, NotNfcError};
#[cfg(feature = "regex")]
pub use verin_core::{MatchesRegex, PatternMismatch, RegexPattern};
pub use verin_macros::{Value, closed_set, domain, model};

/// Hidden plumbing used by `verin-macros` expansions; not part of the public API.
#[doc(hidden)]
pub mod __private {
    extern crate alloc;
    pub use alloc::string::String;
    pub use alloc::vec::Vec;
    #[cfg(feature = "chrono")]
    pub use verin_core::DateRangeGate;
    pub use verin_core::FloatRangeGate;
    #[cfg(feature = "serde")]
    pub use verin_core::boundary::serde::serde;
    pub use verin_core::kernel::{Gate, Implies, force_gate};
    pub use verin_core::primitive::{
        AtLeastGate, AtMostGate, DurationBoundGate, DurationRangeGate, IndexGate, LenGate,
        NonEmptyGate, WithinGate,
    };
    #[cfg(feature = "serde")]
    pub use verin_core::{
        CapPolicy, RefinedFieldSeed, deserialize_capped_map, deserialize_capped_string,
        deserialize_capped_vec, deserialize_normalized_str,
    };
    #[cfg(feature = "decimal")]
    pub use verin_core::{DecimalRangeGate, DecimalScaleGate};
}

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, ClosedSet, DomainType, Either, IndexBelow, Normalize, Or,
        Predicate, Refined, TotalMap, ValidationReport, Value, Within, closed_set, domain, model,
    };
}
