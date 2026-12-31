//! `verin` — Verus-verified, parse-don't-validate refinement types for Rust.
//!
//! Narrow external inputs at a single audited construction boundary and carry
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
#[doc(alias = "size_limit")]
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
#[cfg(feature = "verus")]
pub use verin_core::verus_spec;
pub use verin_core::{
    AboveMax, And, AsciiAlphabetic, AsciiAlphanumeric, AsciiByte, AsciiDigit, AsciiHexDigit,
    AsciiHexLower, AsciiHexUpper, AsciiLowercase, AsciiUppercase, AtLeast, AtMost, BelowMin,
    ByteLenError, CLOSED_SET_ERROR_MAX_CHARS, Chain, CharLenError, CharLiteral, CharOr,
    CharPredicate, CharSet, CharSetOf, ClosedSet, ClosedSetError, DEFAULT_MAX_REPORT_ERRORS,
    DURATION_MAX_NANOS, Distinct, DistinctBy, DistinctChecker, DomainType, DuplicateError,
    DurationAboveMax, DurationAtLeast, DurationAtMost, DurationBelowMin, DurationInRange,
    DurationRangeError, EachChar, Either, EmptyError, Finite, FiniteError, FloatCarrier,
    FloatInRange, FloatRangeError, IdempotentChain, IndexBelow, IndexOutOfRange, InvalidCharError,
    IsAsciiLowercase, IsAsciiTrimmed, IsAsciiUppercase, IsTrimmed, LenBytes, LenBytesEither,
    LenChars, LenEntries, LenError, LenItems, NonEmpty, NonEmptyVec, NonNullWire,
    NormalRelativePath, Normalize, NotNormalizedError, Numeric, Or, OrError, ParseError, PathError,
    Predicate, PredicateSchema, PrintableLine, PrintableLineChar, RangeError, StrCarrier, StrRule,
    StrSchemaOf, ToAsciiLowercase, ToAsciiUppercase, TotalMapError, Trim, TrimAscii,
    ValidationCollector, ValidationReport, Value, WireInjective, Within, bytes_eq,
    check_distinct_by, check_distinct_last_by,
};
#[cfg(feature = "decimal")]
pub use verin_core::{DECIMAL_MAX_SCALE, DecimalInRange, DecimalMaxScale, DecimalScaleError};
#[cfg(feature = "chrono")]
pub use verin_core::{
    DateAtLeast, DateAtMost, DateInRange, DateParseError, NAIVE_DATE_MAX_WIRE_LEN,
    parse_canonical_naive_date, ymd_to_ce_days,
};
#[cfg(feature = "serde")]
pub use verin_core::{
    DeserializeRule, FieldLabel, SerializeRule, StrCap, StrCapPolicy, StrLenCap, WireKeyPreserving,
    deserialize_capped_map, deserialize_capped_string, deserialize_capped_vec,
    deserialize_normalized_str,
};

/// Size-limited streaming `serde` deserialization helpers and wire-injectivity traits.
#[cfg(feature = "serde")]
pub mod serde_caps {
    pub use verin_core::{
        CapPolicy, DeserializeRule, FieldLabel, NonNullWire, SerializeRule, StrCap, StrCapPolicy,
        StrLenCap, WireInjective, WireKeyPreserving, deserialize_capped_map,
        deserialize_capped_string, deserialize_capped_vec, deserialize_normalized_str,
    };
}
#[cfg(feature = "url")]
pub use verin_core::{HTTP_URL_MAX_LEN, HttpUrl, HttpUrlError, parse_http_url};
#[cfg(feature = "unicode")]
pub use verin_core::{IsNfc, NormalizeNfc, NotNfcError};
#[cfg(feature = "regex")]
pub use verin_core::{MatchesRegex, PatternMismatch, RegexPattern};
#[cfg(feature = "uuid")]
pub use verin_core::{
    UUID_STR_LEN, UuidVersion, UuidVersionError, check_uuid_version_bytes, parse_uuid_version,
};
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
    #[cfg(feature = "decimal")]
    pub use verin_core::boundary::testing::decimal_domain_strategy;
    #[cfg(feature = "url")]
    pub use verin_core::boundary::testing::http_url_strategy;
    #[cfg(feature = "uuid")]
    pub use verin_core::boundary::testing::uuid_version_strategy;
    pub use verin_core::boundary::testing::{
        BoundaryProbe, FloatSample, RefinedSample, assert_boundaries, bounded_int_strategy,
        bounded_map_strategy, bounded_str_strategy, bounded_vec_strategy, closed_set_strategy,
        duration_domain_strategy, float_finite_strategy, float_range_strategy, int_domain_strategy,
        map_domain_strategy, normal_relative_path_strategy,
        normal_relative_path_strategy_with_lens, prop_total, str_domain_strategy,
        str_domain_strategy_from_pred, str_domain_strategy_trimmed, str_domain_strategy_with_lens,
        text_field_strategy, try_assert_boundaries, vec_distinct_by_domain_strategy,
        vec_distinct_domain_strategy, vec_domain_strategy,
    };
    #[cfg(feature = "chrono")]
    pub use verin_core::boundary::testing::{date_domain_strategy, date_range_strategy};
}

// Cargo may unify extra features onto `verin-macros` (for example from a
// `[build-dependencies]` entry) that this library build of `verin` does not
// enable. Gate emitted feature-specific items through these helper macros so
// the target `verin` library's enabled features govern what compiles.

/// Emits `proptest` macro output when this `verin` build enables `proptest`.
#[cfg(feature = "proptest")]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_proptest {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `proptest` macro output when this `verin` build lacks `proptest`.
#[cfg(not(feature = "proptest"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_proptest {
    ($($tt:tt)*) => {};
}

/// Emits `schemars` macro output when this `verin` build enables `schemars`.
#[cfg(feature = "schemars")]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_schemars {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `schemars` macro output when this `verin` build lacks `schemars`.
#[cfg(not(feature = "schemars"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_schemars {
    ($($tt:tt)*) => {};
}

/// Emits `serde` macro output when this `verin` build enables `serde`.
#[cfg(feature = "serde")]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_serde {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `serde` macro output when this `verin` build lacks `serde`.
#[cfg(not(feature = "serde"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_serde {
    ($($tt:tt)*) => {};
}

/// Emits `chrono` + `serde` macro output when this `verin` build enables both.
#[cfg(all(feature = "serde", feature = "chrono"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_chrono_serde {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `chrono` + `serde` macro output when this `verin` build lacks either.
#[cfg(not(all(feature = "serde", feature = "chrono")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_chrono_serde {
    ($($tt:tt)*) => {};
}

/// Emits `decimal` + `serde` macro output when this `verin` build enables both.
#[cfg(all(feature = "serde", feature = "decimal"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_decimal_serde {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `decimal` + `serde` macro output when this `verin` build lacks either.
#[cfg(not(all(feature = "serde", feature = "decimal")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_decimal_serde {
    ($($tt:tt)*) => {};
}

/// Emits `url` + `serde` macro output when this `verin` build enables both.
#[cfg(all(feature = "serde", feature = "url"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_url_serde {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `url` + `serde` macro output when this `verin` build lacks either.
#[cfg(not(all(feature = "serde", feature = "url")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_url_serde {
    ($($tt:tt)*) => {};
}

/// Emits `uuid` + `serde` macro output when this `verin` build enables both.
#[cfg(all(feature = "serde", feature = "uuid"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_uuid_serde {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// Drops `uuid` + `serde` macro output when this `verin` build lacks either.
#[cfg(not(all(feature = "serde", feature = "uuid")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __verin_if_uuid_serde {
    ($($tt:tt)*) => {};
}

#[doc(hidden)]
pub use verin_core::{__verin_if_not_verus, __verin_if_verus};

/// Hidden plumbing used by `verin-macros` expansions; not part of the public API.
#[doc(hidden)]
pub mod __private {
    extern crate alloc;
    pub use alloc::borrow::Cow;
    pub use alloc::collections::BTreeMap;
    pub use alloc::format;
    pub use alloc::string::String;
    pub use alloc::vec::Vec;
    #[cfg(feature = "verus")]
    pub use verin_core::__verus_internal;
    #[cfg(feature = "uuid")]
    pub use verin_core::UuidVersionGate;
    #[cfg(feature = "proptest")]
    pub use verin_core::algebra::schema::{
        PredicateHint, StrSampleHint, intersect_str_sample_hints,
    };
    #[cfg(feature = "chrono")]
    pub use verin_core::boundary::date::NaiveDate;
    #[cfg(feature = "schemars")]
    pub use verin_core::boundary::schemars::{
        SchemarsGenerator, sanitize_schema_type_name, schemars,
    };
    #[cfg(feature = "serde")]
    pub use verin_core::boundary::serde::{
        ComposedSeedDispatch, SeedAt, SeedLeaf, SeedTagArr, SeedTagBox, SeedTagBoxSlice,
        SeedTagCow, SeedTagMap, SeedTagOpt, SeedTagRefinedMap, SeedTagRefinedVec, SeedTagRes,
        SeedTagSet, SeedTagTotalMap, SeedTagTup2, SeedTagTup3, SeedTagTup4, SeedTagTup5,
        SeedTagTup6, SeedTagTup7, SeedTagTup8, SeedTagVec, seed_leaf, seed_on, seed_run, seed_run2,
        serde,
    };
    #[cfg(all(feature = "proptest", not(all(feature = "verus", verus_keep_ghost))))]
    pub use verin_core::boundary::testing::lazy_total_map_strategy;
    #[cfg(feature = "proptest")]
    pub use verin_core::boundary::testing::{
        FieldLeaf, FieldTagArr, FieldTagBox, FieldTagBoxSlice, FieldTagCow, FieldTagMap,
        FieldTagOpt, FieldTagRes, FieldTagSet, FieldTagTotalMap, FieldTagTup2, FieldTagTup3,
        FieldTagTup4, FieldTagTup5, FieldTagTup6, FieldTagTup7, FieldTagTup8, FieldTagVec,
        ModelField, RecursiveField, bounded_map_strategy_with, field_bounded_vec,
        field_bounded_vec_on, field_item_part, field_item_part_on, field_leaf, field_on, field_run,
        field_run2, lazy_any, lazy_array_strategy, lazy_box_slice_strategy, lazy_box_strategy,
        lazy_cow_strategy, lazy_map_strategy, lazy_option_strategy, lazy_result_strategy,
        lazy_set_strategy, lazy_vec_strategy, map_container_part, model_strategy, proptest,
    };
    #[cfg(feature = "url")]
    pub use verin_core::boundary::url::Url;
    #[cfg(feature = "uuid")]
    pub use verin_core::boundary::uuid::Uuid;
    #[cfg(all(feature = "proptest", feature = "decimal"))]
    pub use verin_core::decimal_domain_strategy;
    #[cfg(all(feature = "proptest", feature = "url"))]
    pub use verin_core::http_url_strategy;
    // `ValueSeal` is macro-only plumbing under `#![forbid(unsafe_code)]`; do
    // not implement it manually outside `verin` proc-macro expansions.
    pub use verin_core::kernel::{
        AssertJsonMapKeyCarrier, AssertValue, CheckValueFields, CheckedModelSeal, ConstCtor,
        DistinctMinWithinCardinality, FieldSupportsProptest, FieldSupportsSchemars,
        FieldSupportsSerde, Gate, Implies, JsonMapKeyCarrier, ModelCheck, ModelSeal,
        NoLossyOptionWire, NoRawBoundaryCarrier, OwnedBoundaryCarrier, SameWidenCarrier,
        SelfRefModelSeal, VALUE_FLAG_BORROWED, VALUE_FLAG_LOSSY_OPTION, VALUE_FLAG_NO_PROPTEST,
        VALUE_FLAG_NO_SCHEMARS, VALUE_FLAG_NO_SERDE, VALUE_FLAG_NON_JSON_MAP_KEY,
        VALUE_FLAG_NULLABLE_WIRE, VALUE_FLAG_RAW_CARRIER, ValueSeal, cardinality_limit,
        check_refined_json_map_key, distinct_min_within_cardinality, field_needs_drop, force_gate,
        usize_cardinality, validate_candidate,
    };
    pub use verin_core::primitive::{
        AsciiByteGate, AtLeastGate, AtMostGate, DurationBoundGate, DurationRangeGate, IndexGate,
        IntBoundScalar, IntSuffixCarrier, LenEitherGate, LenGate, NonEmptyGate, StrImpliesHere,
        StrImpliesLeft, StrImpliesPair, StrImpliesRight, WithinGate, assert_int_bound,
        assert_int_suffix_carrier, const_value_gate, numeric_range_cardinality,
        str_lengths_satisfiable,
    };
    #[cfg(all(feature = "schemars", feature = "uuid"))]
    pub use verin_core::uuid_version_schemars;
    #[cfg(all(feature = "proptest", feature = "uuid"))]
    pub use verin_core::uuid_version_strategy;
    #[cfg(feature = "verus")]
    pub use verin_core::vstd;
    #[cfg(feature = "verus")]
    pub use verin_core::vstd::prelude::{FnSpec, verus};
    #[cfg(all(feature = "proptest", feature = "chrono"))]
    pub use verin_core::{date_domain_strategy, date_range_strategy};
    /// Zero-sized placeholder for Verus `spec_fn(...) -> ...` types in plain
    /// builds without the `verus` feature.
    #[cfg(not(feature = "verus"))]
    pub struct FnSpec<Args, Output>(core::marker::PhantomData<(Args, Output)>);
    #[cfg(feature = "serde")]
    pub use verin_core::{
        CapPolicy, DeserializeLabeled, FieldLabel, Labeled, LabeledRefinedFieldSeed, LabeledSeed,
        ModelFieldKeySeed, Plain, PlainDispatch, RefinedFieldSeed, RefinedMapSeed, RefinedSeqSeed,
        SpecDispatch, StrCap, StrLenCap, TupleElem, TupleSeeds, deserialize_capped_map,
        deserialize_capped_map_with_seeds, deserialize_capped_string,
        deserialize_capped_string_with_label, deserialize_capped_vec,
        deserialize_capped_vec_with_seed, deserialize_closed_set_with_label,
        deserialize_labeled_struct, deserialize_map_with_policy_and_seeds,
        deserialize_normalized_str, deserialize_str_domain_with_label,
        deserialize_vec_with_policy_and_seed, deserialize_vec_with_seed, prefix_structural_err,
    };
    #[cfg(feature = "chrono")]
    pub use verin_core::{DateBoundGate, DateRangeGate};
    #[cfg(feature = "decimal")]
    pub use verin_core::{DecimalRangeGate, DecimalRangeScaleGate, DecimalScaleGate};
    pub use verin_core::{
        FloatCarrierRangeGate, FloatOrDecimalRange, FloatOrDecimalRangeKind, FloatRangeGate,
        FloatSuffixCarrier, IntOrDecimalRange, IntOrDecimalRangeKind, MapCarrier, SeqCarrier,
        assert_float_suffix_carrier,
    };
    #[cfg(feature = "schemars")]
    pub use verin_core::{
        StrSchemaCase, StrSchemaTrim, date_field_schemars, decimal_domain_schemars,
        domain_seq_schemars, domain_seq_schemars_with_unique, duration_domain_schemars,
        extended_date_field_schemars, field_map_schemars, field_rule_schemars, field_schemars,
        field_seq_schemars, float_domain_schemars, http_url_schemars, model_map_schemars,
        model_map_schemars_for, model_object_schemars, model_schema_guarded, model_seq_schemars,
        schema_to_schemars, singleton_date_field_schemars, str_discrete_lens_schemars,
        str_normalized_schemars, type_schema_id,
    };
    #[cfg(feature = "proptest")]
    pub use verin_core::{
        bounded_int_strategy, bounded_map_strategy, bounded_str_strategy, bounded_vec_strategy,
        closed_set_strategy, duration_domain_strategy, float_finite_strategy, float_range_strategy,
        int_domain_strategy, map_domain_strategy, normal_relative_path_strategy,
        normal_relative_path_strategy_with_lens, str_domain_strategy,
        str_domain_strategy_from_pred, str_domain_strategy_trimmed, str_domain_strategy_with_lens,
        text_field_strategy, vec_distinct_by_domain_strategy, vec_distinct_domain_strategy,
        vec_domain_strategy,
    };
}

/// Curated everyday imports for `verin` domain modelling.
pub mod prelude {
    pub use crate::{
        And, AtLeast, AtMost, Chain, ClosedSet, Distinct, DistinctBy, DomainType, DurationAtLeast,
        DurationAtMost, DurationInRange, Either, Finite, FloatInRange, IndexBelow, LenBytes,
        LenBytesEither, LenChars, LenEntries, LenItems, NonEmpty, NonEmptyVec, NormalRelativePath,
        Normalize, Or, ParseError, Predicate, PrintableLine, Refined, Schema, ToAsciiLowercase,
        ToAsciiUppercase, TotalMap, Trim, TrimAscii, ValidationReport, Value, Within, closed_set,
        domain, model, verus,
    };
}
