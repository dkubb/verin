//! Layer 0 refinement microkernel.
//!
//! Contains the single audited construction boundary `Refined::from_proven`,
//! which is `pub(in crate::kernel)` so no other module or crate can call it.

mod carrier;
mod const_ctor;
pub(crate) mod sealed;
mod traits;
mod value;

#[cfg(all(feature = "verus", verus_keep_ghost))]
pub(crate) use carrier::PredMarker;
pub use carrier::Refined;
#[doc(hidden)]
pub use const_ctor::ConstCtor;
pub(crate) use const_ctor::refined_truncated_chars;
pub use traits::{
    AlwaysValidGate, ClonePreservingFor, DomainType, Gate, Implies, Normalize, Predicate,
    SameWidenCarrier, force_gate,
};
pub use value::Value;
pub(crate) use value::for_all_boundary_flag_levels;
#[doc(hidden)]
pub use value::{
    AssertJsonMapKeyCarrier, AssertValue, CheckValueFields, CheckedModelSeal,
    DistinctMinWithinCardinality, FieldSupportsProptest, FieldSupportsSchemars, FieldSupportsSerde,
    JsonMapKeyCarrier, ModelCheck, ModelSeal, NoLossyOptionWire, NoRawBoundaryCarrier,
    OwnedBoundaryCarrier, SelfRefModelSeal, VALUE_FLAG_BORROWED, VALUE_FLAG_LOSSY_OPTION,
    VALUE_FLAG_NO_PROPTEST, VALUE_FLAG_NO_SCHEMARS, VALUE_FLAG_NO_SERDE,
    VALUE_FLAG_NON_JSON_MAP_KEY, VALUE_FLAG_NULLABLE_WIRE, VALUE_FLAG_RAW_CARRIER, ValueSeal,
    cardinality_limit, check_refined_json_map_key, distinct_min_within_cardinality,
    field_needs_drop, usize_cardinality, validate_candidate,
};
