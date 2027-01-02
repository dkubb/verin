//! `verin-core` — `#![no_std]` + `alloc` refinement kernel and verified primitives.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod algebra;
pub mod boundary;
pub mod composition;
pub mod implies;
#[cfg(kani)]
mod kani_proofs;
pub mod kernel;
pub mod primitive;
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
pub mod verus_proofs;

#[cfg(all(verus_keep_ghost, not(feature = "verus")))]
compile_error!(
    "verin-core is being compiled under `cargo-verus`, which requires enabling the `verus` feature on `verin` (e.g. `verin = { ..., features = [\"verus\"] }`)."
);

#[cfg(feature = "verus")]
pub use vstd;

/// Internal macro-level Verus dispatcher evaluated when compiling `verin-core`,
/// so downstream crates never see `#[cfg(verus_keep_ghost)]` or trigger
/// `unexpected_cfgs` warnings.
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level Verus dispatcher (no-op under plain `cargo`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_verus {
    ($($tt:tt)*) => {};
}

/// Internal macro-level plain-Rust dispatcher (active under plain `cargo`).
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Internal macro-level plain-Rust dispatcher (no-op under Verus).
#[cfg(all(feature = "verus", verus_keep_ghost))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_not_verus {
    ($($tt:tt)*) => {};
}

pub use algebra::{CharSet, CharSetOf, PredicateSchema, Schema, StrSchemaOf};
#[cfg(feature = "chrono")]
pub use boundary::date::{
    DateAtLeast, DateAtMost, DateBoundGate, DateInRange, DateParseError, DateRangeGate,
    parse_canonical_naive_date,
};
pub use boundary::date::{
    NAIVE_DATE_MAX_CE_DAYS, NAIVE_DATE_MAX_WIRE_LEN, NAIVE_DATE_MIN_CE_DAYS, ymd_to_ce_days,
};
#[cfg(feature = "decimal")]
pub use boundary::decimal::{
    DecimalInRange, DecimalMaxScale, DecimalRangeError, DecimalRangeGate, DecimalRangeScaleGate,
    DecimalScaleError, DecimalScaleGate, is_canonical_decimal_str,
};
/// Maximum unsigned 96-bit mantissa supported by `rust_decimal::Decimal` (`2^96 - 1`).
pub const DECIMAL_MAX_MANTISSA: u128 = (1_u128 << 96) - 1;
/// Maximum fractional scale supported by `rust_decimal::Decimal` (`28`).
pub const DECIMAL_MAX_SCALE: u32 = 28;
/// Maximum allowed byte length for both raw input and canonical serialized
/// HTTP/HTTPS URLs.
pub const HTTP_URL_MAX_LEN: usize = 2_048;
pub use boundary::float::{
    DecimalRationalError, Finite, FiniteError, FloatCarrier, FloatCarrierRangeGate, FloatInRange,
    FloatRangeError, FloatRangeGate, FloatSuffixCarrier, assert_float_suffix_carrier,
    f32_inward_bounds, is_canonical_float_str, rational_to_f64_exact, reduce_decimal_to_rational,
};
#[cfg(feature = "serde")]
pub use boundary::labeled_de::deserialize_labeled_struct;
#[cfg(feature = "regex")]
pub use boundary::pattern::{MatchesRegex, PatternMismatch, RegexPattern};
pub use boundary::range_dispatch::{
    FloatOrDecimalRange, FloatOrDecimalRangeKind, IntOrDecimalRange, IntOrDecimalRangeKind,
};
#[cfg(all(feature = "schemars", feature = "uuid"))]
pub use boundary::schemars::uuid_version_schemars;
#[cfg(feature = "schemars")]
pub use boundary::schemars::{
    StrSchemaCase, StrSchemaTrim, date_field_schemars, decimal_domain_schemars,
    domain_seq_schemars, domain_seq_schemars_with_unique, duration_domain_schemars,
    extended_date_field_schemars, field_map_schemars, field_rule_schemars, field_schemars,
    field_seq_schemars, float_domain_schemars, http_url_schemars, model_map_schemars,
    model_map_schemars_for, model_object_schemars, model_schema_guarded, model_seq_schemars,
    schema_to_schemars, singleton_date_field_schemars, str_discrete_lens_schemars,
    str_normalized_schemars, type_schema_id,
};
#[cfg(feature = "serde")]
pub use boundary::serde::{
    CapPolicy, DeserializeLabeled, DeserializeRule, FieldLabel, Labeled, LabeledRefinedFieldSeed,
    LabeledSeed, ModelFieldKeySeed, Plain, PlainDispatch, RefinedFieldSeed, RefinedMapSeed,
    RefinedSeqSeed, SerializeRule, SpecDispatch, StrCap, StrCapPolicy, StrLenCap, TupleElem,
    TupleSeeds, WireKeyPreserving, deserialize_capped_map, deserialize_capped_map_with_seeds,
    deserialize_capped_string, deserialize_capped_string_with_label, deserialize_capped_vec,
    deserialize_capped_vec_with_seed, deserialize_closed_set_with_label,
    deserialize_map_with_policy_and_seeds, deserialize_normalized_str,
    deserialize_str_domain_with_label, deserialize_vec_with_policy_and_seed,
    deserialize_vec_with_seed, prefix_structural_err,
};
#[cfg(all(feature = "proptest", feature = "decimal"))]
pub use boundary::testing::decimal_domain_strategy;
#[cfg(all(feature = "proptest", feature = "url"))]
pub use boundary::testing::http_url_strategy;
#[cfg(all(feature = "proptest", feature = "uuid"))]
pub use boundary::testing::uuid_version_strategy;
#[cfg(feature = "proptest")]
pub use boundary::testing::{
    BoundaryProbe, FloatSample, RefinedSample, assert_boundaries, bounded_int_strategy,
    bounded_map_strategy, bounded_str_strategy, bounded_vec_strategy, closed_set_strategy,
    duration_domain_strategy, float_finite_strategy, float_range_strategy, int_domain_strategy,
    map_domain_strategy, normal_relative_path_strategy, normal_relative_path_strategy_with_lens,
    prop_total, str_domain_strategy, str_domain_strategy_from_pred, str_domain_strategy_trimmed,
    str_domain_strategy_with_lens, text_field_strategy, try_assert_boundaries,
    vec_distinct_by_domain_strategy, vec_distinct_domain_strategy, vec_domain_strategy,
};
#[cfg(all(feature = "proptest", feature = "chrono"))]
pub use boundary::testing::{date_domain_strategy, date_range_strategy};
#[cfg(feature = "unicode")]
pub use boundary::unicode::{IsNfc, NormalizeNfc, NotNfcError};
#[cfg(feature = "url")]
pub use boundary::url::{HttpUrl, HttpUrlError, parse_http_url};
#[cfg(feature = "uuid")]
pub use boundary::uuid::{
    UUID_STR_LEN, UuidVersion, UuidVersionError, UuidVersionGate, check_uuid_version_bytes,
    parse_uuid_version,
};
pub use boundary::wire::{NonNullWire, WireInjective};
pub use composition::{And, Chain, Either, IdempotentChain, Or, OrError};
pub use kernel::{
    AlwaysValidGate, ClonePreservingFor, DomainType, Gate, Implies, Normalize, Predicate, Refined,
    Value, force_gate,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use primitive::normalize::{
    spec_ascii_lower_chars, spec_ascii_upper_chars, spec_trim_ascii_chars,
    verus_ascii_lowercase_string, verus_ascii_uppercase_string, verus_trim_ascii_string,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use primitive::path::{lemma_path_err_unique, spec_normal_relative_path, spec_path_err};
#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use primitive::total_map::VerusClosedSet;
pub use primitive::{
    AboveMax, AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiByteGate, AsciiDigit,
    AsciiHexDigit, AsciiHexLower, AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast, AtMost,
    BelowMin, ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, CanonicalFromStr, CharLenError,
    CharLiteral, CharOr, CharPredicate, ClosedSet, ClosedSetError, DEFAULT_MAX_REPORT_ERRORS,
    DURATION_MAX_NANOS, Distinct, DistinctBy, DistinctChecker, DuplicateError, DurationAboveMax,
    DurationAtLeast, DurationAtMost, DurationBelowMin, DurationInRange, DurationRangeError,
    EachChar, EmptyError, IndexBelow, IndexOutOfRange, InvalidCharError, IsAsciiLowercase,
    IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, LenBytes, LenBytesEither, LenChars, LenEitherGate,
    LenEntries, LenError, LenItems, MapCarrier, NonEmpty, NonEmptyGate, NonEmptyVec,
    NormalRelativePath, NormalizedPostcondition, NotNormalizedError, Numeric, ParseError,
    PathError, PrintableLine, PrintableLineChar, RangeError, SeqCarrier, StrCarrier, StrRule,
    ToAsciiLowercase, ToAsciiUppercase, TotalMap, TotalMapError, Trim, TrimAscii,
    ValidationCollector, ValidationReport, Within, bytes_eq, check_distinct_by,
    check_distinct_last_by, is_canonical_int_str, str_lengths_satisfiable,
};
#[cfg(all(feature = "verus", verus_keep_ghost))]
pub use verus_proofs::{VerusAsciiCharPred, VerusStrPred, spec_distinct};

/// Public Verus specification traits and helpers available under `cargo verus verify`.
#[cfg(feature = "verus")]
pub mod verus_spec {
    #[cfg(verus_keep_ghost)]
    pub use crate::primitive::total_map::VerusClosedSet;
    #[cfg(verus_keep_ghost)]
    pub use crate::verus_proofs::VerusCloneEq;
}

/// Internal Verus-only re-export namespace used by `verin-macros` expansions.
#[cfg(feature = "verus")]
#[doc(hidden)]
pub mod __verus_internal {
    #[cfg(verus_keep_ghost)]
    pub use crate::primitive::normalize::{
        spec_ascii_lower_chars, spec_ascii_upper_chars, spec_trim_ascii_chars,
        verus_ascii_lowercase_string, verus_ascii_uppercase_string, verus_trim_ascii_string,
    };
    #[cfg(verus_keep_ghost)]
    pub use crate::primitive::path::spec_normal_relative_path;
    #[cfg(verus_keep_ghost)]
    pub use crate::primitive::total_map::VerusClosedSet;
    #[cfg(verus_keep_ghost)]
    pub use crate::verus_proofs::{
        VerusAsciiCharPred, VerusCloneEq, VerusDistinctEq, VerusStrImpliesPost, VerusStrPred,
        lemma_spec_push_if, spec_distinct, spec_push_if,
    };
}
