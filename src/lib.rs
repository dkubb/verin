//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow untrusted inputs at a single audited construction boundary and carry
//! zero-cost domain invariants downstream.

#![no_std]
#![forbid(unsafe_code)]

pub use verin_core::{
    AboveMax, And, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase,
    AtLeast, AtMost, BelowMin, ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, Chain, CharLenError,
    CharLiteral, CharOr, CharPredicate, ClosedSet, ClosedSetError, DURATION_MAX_NANOS, DomainType,
    DurationAtLeast, DurationAtMost, DurationInRange, EachChar, Either, EmptyError, IndexBelow,
    IndexOutOfRange, InvalidCharError, LenBytes, LenChars, NonEmpty, NormalRelativePath, Normalize,
    Numeric, Or, ParseError, PathError, Predicate, PrintableLine, PrintableLineChar, RangeError,
    Refined, StrCarrier, StrRule, ToAsciiLowercase, ToAsciiUppercase, TotalMap, TotalMapError,
    Trim, Value, Within,
};
pub use verin_macros::{Value, closed_set, domain};

/// Hidden plumbing used by `verin-macros` expansions; not part of the public API.
#[doc(hidden)]
pub mod __private {
    extern crate alloc;
    pub use alloc::string::String;
    pub use verin_core::kernel::{Gate, Implies, force_gate};
    pub use verin_core::primitive::{
        AtLeastGate, AtMostGate, DurationBoundGate, DurationRangeGate, IndexGate, LenGate,
        WithinGate,
    };
}

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, ClosedSet, DomainType, Either, IndexBelow, Normalize, Or,
        Predicate, Refined, TotalMap, Value, Within, closed_set, domain,
    };
}
