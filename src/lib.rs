//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow untrusted inputs at a single audited construction boundary and carry
//! zero-cost domain invariants downstream.
//!
//! # Quick Start
//!
//! ```rust
//! #[verin::domain(..=100)]
//! #[derive(Debug, Clone, Copy, PartialEq, Eq)]
//! pub struct DiscountRate(u8);
//!
//! let pct = DiscountRate::const_new::<20>();
//! assert_eq!(*pct.as_inner(), 20);
//! assert!(DiscountRate::try_new(101).is_err());
//! ```

#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "serde")]
#[doc(alias = "dos_cap")]
#[doc(alias = "serde_cap")]
pub use verin_core::CapPolicy;
#[doc(alias = "newtype")]
#[doc(alias = "refinement")]
#[doc(alias = "parse_dont_validate")]
#[doc(alias = "validated")]
pub use verin_core::Refined;
#[doc(alias = "openapi")]
#[doc(alias = "json_schema")]
pub use verin_core::Schema;
#[doc(alias = "enum_map")]
#[doc(alias = "total_map")]
pub use verin_core::TotalMap;
#[cfg(feature = "schemars")]
#[doc(alias = "openapi")]
#[doc(alias = "json_schema")]
pub use verin_core::schema_to_schemars;
pub use verin_core::{
    AboveMax, And, AsciiAlphabetic, AsciiAlphanumeric, AsciiDigit, AsciiLowercase, AsciiUppercase,
    AtLeast, AtMost, BelowMin, ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, Chain, CharLenError,
    CharLiteral, CharOr, CharPredicate, CharSet, CharSetOf, ClosedSet, ClosedSetError,
    DEFAULT_MAX_REPORT_ERRORS, DURATION_MAX_NANOS, Distinct, DistinctBy, DistinctChecker,
    DomainType, DuplicateError, DurationAtLeast, DurationAtMost, DurationInRange, EachChar, Either,
    EmptyError, Finite, FiniteError, FloatCarrier, FloatInRange, FloatRangeError, IndexBelow,
    IndexOutOfRange, InvalidCharError, LenBytes, LenChars, LenEntries, LenError, LenItems,
    NonEmpty, NonEmptyVec, NormalRelativePath, Normalize, Numeric, Or, ParseError, PathError,
    Predicate, PredicateSchema, PrintableLine, PrintableLineChar, RangeError, StrCarrier, StrRule,
    StrSchemaOf, ToAsciiLowercase, ToAsciiUppercase, TotalMapError, Trim, ValidationCollector,
    ValidationReport, Value, Within, check_distinct_by,
};
#[cfg(feature = "decimal")]
pub use verin_core::{DECIMAL_MAX_SCALE, DecimalInRange, DecimalMaxScale, DecimalScaleError};
#[cfg(feature = "chrono")]
pub use verin_core::{DateAtLeast, DateAtMost, DateInRange, ymd_to_ce_days};
#[cfg(feature = "serde")]
pub use verin_core::{DeserializeRule, StrCapPolicy, deserialize_normalized_str};
#[cfg(feature = "url")]
pub use verin_core::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, parse_http_url};
#[cfg(feature = "unicode")]
pub use verin_core::{IsNfc, NormalizeNfc, NotNfcError};
#[cfg(feature = "regex")]
pub use verin_core::{MatchesRegex, PatternMismatch, RegexPattern};
pub use verin_macros::Value;
#[doc(alias = "enum_wire")]
#[doc(alias = "finite_set")]
pub use verin_macros::closed_set;
#[doc(alias = "newtype")]
#[doc(alias = "refinement")]
#[doc(alias = "bounded")]
#[doc(alias = "nonempty")]
#[doc(alias = "validated")]
pub use verin_macros::domain;
#[doc(alias = "record")]
#[doc(alias = "struct_validation")]
#[doc(alias = "invariant")]
pub use verin_macros::model;
#[doc(alias = "formal_verification")]
#[doc(alias = "proof")]
pub use verin_macros::verus;

/// Boundary testing matrices and constructive `proptest` utilities.
#[cfg(feature = "proptest")]
pub mod testing {
    pub use verin_core::boundary::testing::{
        BoundaryProbe, assert_boundaries, closed_set_strategy, int_domain_strategy, prop_total,
        str_domain_strategy,
    };
}

/// Internal macro-level `cfg(verus_keep_ghost)` dispatcher evaluated when
/// compiling `verin` itself, so downstream crates never see `#[cfg(verus_keep_ghost)]`
/// or trigger `unexpected_cfgs` warnings.
#[cfg(verus_keep_ghost)]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level `cfg(verus_keep_ghost)` dispatcher (no-op under plain `cargo`).
#[cfg(not(verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {};
}

/// Internal macro-level `cfg(not(verus_keep_ghost))` dispatcher (active under plain `cargo`).
#[cfg(not(verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level `cfg(not(verus_keep_ghost))` dispatcher (no-op under Verus).
#[cfg(verus_keep_ghost)]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {};
}

/// Hidden plumbing used by `verin-macros` expansions; not part of the public API.
#[doc(hidden)]
pub mod __private {
    extern crate alloc;
    pub use alloc::string::String;
    pub use alloc::vec::Vec;
    #[cfg(feature = "chrono")]
    pub use verin_core::DateRangeGate;
    pub use verin_core::FloatRangeGate;
    #[cfg(feature = "schemars")]
    pub use verin_core::boundary::schemars::{SchemarsGenerator, schemars};
    #[cfg(feature = "serde")]
    pub use verin_core::boundary::serde::serde;
    #[cfg(feature = "proptest")]
    pub use verin_core::boundary::testing::proptest;
    pub use verin_core::kernel::{Gate, Implies, force_gate};
    pub use verin_core::primitive::{
        AtLeastGate, AtMostGate, DurationBoundGate, DurationRangeGate, IndexGate, LenGate,
        NonEmptyGate, WithinGate,
    };
    #[cfg(feature = "schemars")]
    pub use verin_core::schema_to_schemars;
    #[cfg(feature = "verus")]
    pub use verin_core::vstd;
    #[cfg(feature = "verus")]
    pub use verin_core::vstd::prelude::verus;
    #[cfg(feature = "serde")]
    pub use verin_core::{
        CapPolicy, RefinedFieldSeed, deserialize_capped_map, deserialize_capped_string,
        deserialize_capped_vec, deserialize_normalized_str,
    };
    #[cfg(feature = "decimal")]
    pub use verin_core::{DecimalRangeGate, DecimalScaleGate};
    #[cfg(feature = "proptest")]
    pub use verin_core::{closed_set_strategy, int_domain_strategy, str_domain_strategy};
}

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, ClosedSet, Distinct, DistinctBy, DomainType, DurationAtLeast,
        DurationAtMost, DurationInRange, Either, Finite, FloatInRange, IndexBelow, LenBytes,
        LenChars, LenEntries, LenItems, NonEmpty, NonEmptyVec, NormalRelativePath, Normalize, Or,
        ParseError, Predicate, PrintableLine, Refined, Schema, ToAsciiLowercase, ToAsciiUppercase,
        TotalMap, Trim, ValidationReport, Value, Within, closed_set, domain, model, verus,
    };
}
