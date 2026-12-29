//! Immutable carrier marker trait (`Value`).
//!
//! Types implementing [`Value`] guarantee that their logical value cannot be
//! mutated through a shared `&self` reference (no interior mutability such as
//! `Cell`, `RefCell`, `Mutex`, or `Atomic*`). This protects refined invariants
//! against post-construction mutation in both ordinary Rust and Verus.

use alloc::borrow::{Cow, ToOwned};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt::{self, Debug, Formatter};
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

/// Marker trait for carriers with no interior mutability.
///
/// The following standard library types implement `Value`:
///
/// - `()`, `bool`, `char`, primitive integers and their `NonZero` forms, `f32`,
///   `f64`, `str`, `String`, [`Duration`], and `PhantomData<T>` for any `T`;
/// - `&T`, `Box<T>`, slices, arrays, `Vec<T>`, `BTreeSet<T>`, and `Option<T>`
///   when `T: Value`;
/// - `Result`, `BTreeMap`, and tuples of two to eight elements when every
///   component implements `Value`;
/// - `Cow` when both its borrowed and owned types implement `Value`.
///
/// Other standard collections (such as `VecDeque`) do not implement `Value`.
/// Custom domain structs should derive `#[derive(verin::Value)]`, which
/// statically verifies that every field implements `Value`.
///
/// ```
/// use std::collections::{BTreeMap, BTreeSet};
///
/// fn assert_value<T: verin_core::kernel::Value>() {}
///
/// assert_value::<(Vec<u8>, BTreeMap<u8, String>)>();
/// assert_value::<(BTreeSet<char>, Option<[u8; 4]>)>();
/// ```
///
/// ```compile_fail,E0277
/// fn assert_value<T: verin_core::kernel::Value>() {}
///
/// assert_value::<std::collections::VecDeque<u8>>();
/// ```
///
/// Types with interior mutability (`Cell`, `RefCell`, `Mutex`, `RwLock`,
/// `OnceCell`, `Atomic*`) intentionally do **not** implement `Value`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `verin::Value` (immutable carrier)",
    label = "carriers inside `Refined` must have no interior mutability",
    note = "add `#[derive(verin::Value)]` to immutable structs; never wrap `Cell`, `RefCell`, `Mutex`, or `Atomic*`"
)]
pub trait Value {
    /// Internal bitmask tracking whether this carrier (or any contained type)
    /// is a raw foreign boundary carrier (`VALUE_FLAG_RAW_CARRIER`), a
    /// borrowed reference (`VALUE_FLAG_BORROWED`), or a macro-generated type
    /// that omits `proptest::Arbitrary` (`VALUE_FLAG_NO_PROPTEST`), `serde`
    /// (`VALUE_FLAG_NO_SERDE`), or `schemars::JsonSchema`
    /// (`VALUE_FLAG_NO_SCHEMARS`). Defaults to `0` so custom `Value`
    /// implementations remain backwards-compatible.
    #[doc(hidden)]
    const __VERIN_BOUNDARY_FLAGS: u8 = 0;

    /// Internal flag indicating that distinct Rust values of `Self` serialize
    /// to JSON values distinct under JSON Schema equality (`uniqueItems`).
    #[doc(hidden)]
    const __VERIN_JSON_UNIQUE: bool = false;

    /// Internal flag indicating that `Self` is JSON-unique and never serializes
    /// to JSON `null`, so `Option<Self>` remains JSON-unique.
    #[doc(hidden)]
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = false;

    /// Internal flag indicating that distinct Rust values of `Self` serialize
    /// to distinct JSON object keys in `BTreeMap<Self, V>`.
    #[doc(hidden)]
    const __VERIN_JSON_KEY_UNIQUE: bool = false;
}

/// Hidden trait implemented by `#[derive(verin::Value)]` to type-check every
/// field against [`Value`] without declaring any local trait name in caller scope.
#[doc(hidden)]
pub trait CheckValueFields {
    /// Compile-time-only field assertion hook (never called at runtime).
    fn __verin_check_fields();
}

/// Hidden trait used by `#[derive(verin::Value)]` to assert `T: Value + ?Sized`
/// via an associated constant without introducing any local function, type
/// parameter, or bare `Sized` reference in caller scope.
#[doc(hidden)]
pub trait AssertValue: Value {
    /// Zero-cost compile-time assertion anchor checking `Self: Value`.
    const CHECK: () = ();
}

impl<T: Value + ?Sized> AssertValue for T {}

/// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bit for raw foreign boundary
/// carriers (`chrono::NaiveDate`, `rust_decimal::Decimal`, `uuid::Uuid`,
/// `url::Url`).
#[doc(hidden)]
pub const VALUE_FLAG_RAW_CARRIER: u8 = 1 << 0;

/// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bit for borrowed references
/// (`&T`) and borrowed domain views.
#[doc(hidden)]
pub const VALUE_FLAG_BORROWED: u8 = 1 << 1;

/// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bit for macro-generated types
/// that omit `proptest::Arbitrary` (`no_proptest`, custom string predicates,
/// non-ASCII-only `each_char`, or unsafe-only path charsets).
#[doc(hidden)]
pub const VALUE_FLAG_NO_PROPTEST: u8 = 1 << 2;

/// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bit for macro-generated types
/// that omit `serde::Serialize`/`serde::Deserialize` (`no_serde`, inactive
/// `serde_cfg(...)`, or in-memory `distinct_by` without
/// `wire_key_preserving`).
#[doc(hidden)]
pub const VALUE_FLAG_NO_SERDE: u8 = 1 << 3;

/// Internal [`Value::__VERIN_BOUNDARY_FLAGS`] bit for macro-generated types
/// that omit `schemars::JsonSchema` (`no_schemars`, inactive
/// `schemars_cfg(...)`, or borrowed string views).
#[doc(hidden)]
pub const VALUE_FLAG_NO_SCHEMARS: u8 = 1 << 4;

/// Compile-time guard rejecting raw foreign boundary carriers in unconstrained
/// `#[verin::model]` fields and collection domains across all feature sets.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` contains a raw foreign boundary carrier (`chrono::NaiveDate`, `rust_decimal::Decimal`, `uuid::Uuid`, `url::Url`) that is not allowed unconstrained across all Cargo feature sets",
    label = "add an inline `#[verin(...)]` constraint or wrap the carrier in a `#[verin::domain(...)]` newtype",
    note = "raw foreign boundary carriers lack `proptest::Arbitrary` and `schemars::JsonSchema`; add an inline `#[verin(...)]` constraint, wrap the value in a `#[verin::domain(...)]` newtype, or opt out with `no_proptest, no_schemars`"
)]
pub trait NoRawBoundaryCarrier<T: ?Sized, const FLAGS: u8> {
    /// Zero-cost compile-time assertion anchor.
    const CHECK: () = ();
}

impl<T: ?Sized> NoRawBoundaryCarrier<T, 0> for () {}

/// Compile-time guard rejecting borrowed references and borrowed domain views
/// in `#[verin::model]` fields and collection domains across all feature sets.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` contains a borrowed reference (`&T` or borrowed domain view) that is not allowed across all Cargo feature sets",
    label = "use an owned type such as `String`, `Box<str>`, or `Cow<'static, str>`",
    note = "borrowed references lack `proptest::Arbitrary` and `serde::Deserialize`; use an owned carrier or opt out with `no_proptest, no_serde, no_schemars`"
)]
pub trait OwnedBoundaryCarrier<T: ?Sized, const FLAGS: u8> {
    /// Zero-cost compile-time assertion anchor.
    const CHECK: () = ();
}

impl<T: ?Sized> OwnedBoundaryCarrier<T, 0> for () {}

/// Compile-time guard rejecting field or collection-element types that omit
/// generated `proptest::Arbitrary` (`no_proptest`, custom string predicates,
/// non-ASCII-only `each_char`, or unsafe-only path charsets) unless the
/// enclosing model or collection opts out with `no_proptest` or
/// `manual_proptest`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` omits generated `proptest::Arbitrary` (`no_proptest`, custom string predicate, non-ASCII-only `each_char`, or unsafe-only path charset) and cannot be used in a `proptest`-emitting model or collection across all Cargo feature sets",
    label = "add `no_proptest` or `manual_proptest` to the enclosing `#[verin::model]` or `#[verin::domain]`, or mark the omitting domain or model inside `{T}` with `manual_proptest` when supplying a handwritten `Arbitrary` impl",
    note = "enclosing types that emit `proptest::Arbitrary` require every field and element to emit `Arbitrary` so compilation stays feature-additive when `verin/proptest` is enabled"
)]
pub trait FieldSupportsProptest<T: ?Sized, const FLAGS: u8> {
    /// Zero-cost compile-time assertion anchor.
    const CHECK: () = ();
}

impl<T: ?Sized> FieldSupportsProptest<T, 0> for () {}

/// Compile-time guard rejecting field or collection-element types that omit
/// generated `serde` impls (`no_serde`, inactive `serde_cfg(...)`, or
/// in-memory `distinct_by` without `wire_key_preserving`) unless the enclosing
/// model or collection opts out with `no_serde`, `manual_serde`, or matching
/// `serde_cfg(...)`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` omits generated `serde` impls (`no_serde`, inactive `serde_cfg(...)`, or in-memory `distinct_by` without `wire_key_preserving`) and cannot be used in a `serde`-emitting model or collection across all Cargo feature sets",
    label = "add `no_serde`, `manual_serde`, or matching `serde_cfg(...)` to the enclosing `#[verin::model]` or `#[verin::domain]`, or mark the omitting domain or model inside `{T}` with `manual_serde` when supplying handwritten `Serialize`/`Deserialize` impls",
    note = "enclosing types that emit `serde` impls require every field and element to emit `serde` so compilation stays feature-additive when `verin/serde` is enabled"
)]
pub trait FieldSupportsSerde<T: ?Sized, const FLAGS: u8> {
    /// Zero-cost compile-time assertion anchor.
    const CHECK: () = ();
}

impl<T: ?Sized> FieldSupportsSerde<T, 0> for () {}

/// Compile-time guard rejecting field or collection-element types that omit
/// generated `schemars::JsonSchema` (`no_schemars`, inactive
/// `schemars_cfg(...)`, or borrowed string views) unless the enclosing model
/// or collection opts out with `no_schemars`, `manual_schemars`, or matching
/// `schemars_cfg(...)`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` omits generated `schemars::JsonSchema` (`no_schemars`, inactive `schemars_cfg(...)`, or borrowed domain view) and cannot be used in a `schemars`-emitting model or collection across all Cargo feature sets",
    label = "add `no_schemars`, `manual_schemars`, or matching `schemars_cfg(...)` to the enclosing `#[verin::model]` or `#[verin::domain]`, or mark the omitting domain or model inside `{T}` with `manual_schemars` when supplying a handwritten `JsonSchema` impl",
    note = "enclosing types that emit `schemars::JsonSchema` require every field and element to emit `JsonSchema` so compilation stays feature-additive when `verin/schemars` is enabled"
)]
pub trait FieldSupportsSchemars<T: ?Sized, const FLAGS: u8> {
    /// Zero-cost compile-time assertion anchor.
    const CHECK: () = ();
}

impl<T: ?Sized> FieldSupportsSchemars<T, 0> for () {}

macro_rules! impl_value_json_key_primitives {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Value for $ty {
                const __VERIN_JSON_UNIQUE: bool = true;
                const __VERIN_NON_NULL_JSON_UNIQUE: bool = true;
                const __VERIN_JSON_KEY_UNIQUE: bool = true;
            }
        )*
    };
}

impl Value for () {
    const __VERIN_JSON_UNIQUE: bool = true;
}
impl Value for f32 {}
impl Value for f64 {}
impl Value for Duration {
    const __VERIN_JSON_UNIQUE: bool = true;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = true;
}

impl_value_json_key_primitives!(
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
    str,
    String,
);

impl<T: ?Sized> Value for PhantomData<T> {}
impl<T: Value + ?Sized> Value for &T {
    const __VERIN_BOUNDARY_FLAGS: u8 = VALUE_FLAG_BORROWED | T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_NON_NULL_JSON_UNIQUE;
    const __VERIN_JSON_KEY_UNIQUE: bool = T::__VERIN_JSON_KEY_UNIQUE;
}
impl<T: Value> Value for [T] {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
}
impl<T: Value, const N: usize> Value for [T; N] {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
}
impl<T: Value + ?Sized> Value for Box<T> {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_NON_NULL_JSON_UNIQUE;
    const __VERIN_JSON_KEY_UNIQUE: bool = T::__VERIN_JSON_KEY_UNIQUE;
}
impl<B: ToOwned + Value + ?Sized> Value for Cow<'_, B>
where
    B::Owned: Value,
{
    const __VERIN_BOUNDARY_FLAGS: u8 = B::__VERIN_BOUNDARY_FLAGS | B::Owned::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = B::__VERIN_JSON_UNIQUE && B::Owned::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool =
        B::__VERIN_NON_NULL_JSON_UNIQUE && B::Owned::__VERIN_NON_NULL_JSON_UNIQUE;
    const __VERIN_JSON_KEY_UNIQUE: bool =
        B::__VERIN_JSON_KEY_UNIQUE && B::Owned::__VERIN_JSON_KEY_UNIQUE;
}
impl<T: Value> Value for Vec<T> {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
}
impl<K: Value, V: Value> Value for BTreeMap<K, V> {
    const __VERIN_BOUNDARY_FLAGS: u8 = K::__VERIN_BOUNDARY_FLAGS | V::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = K::__VERIN_JSON_KEY_UNIQUE && V::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = K::__VERIN_JSON_KEY_UNIQUE && V::__VERIN_JSON_UNIQUE;
}
impl<T: Value> Value for BTreeSet<T> {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
    const __VERIN_NON_NULL_JSON_UNIQUE: bool = T::__VERIN_JSON_UNIQUE;
}
impl<T: Value> Value for Option<T> {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS;
    const __VERIN_JSON_UNIQUE: bool = T::__VERIN_NON_NULL_JSON_UNIQUE;
}
impl<T: Value, E: Value> Value for Result<T, E> {
    const __VERIN_BOUNDARY_FLAGS: u8 = T::__VERIN_BOUNDARY_FLAGS | E::__VERIN_BOUNDARY_FLAGS;
}

macro_rules! impl_value_tuples {
    ($($($name:ident),+);+ $(;)?) => {
        $(
            impl<$($name: Value),+> Value for ($($name,)+) {
                const __VERIN_BOUNDARY_FLAGS: u8 = $($name::__VERIN_BOUNDARY_FLAGS)|*;
                const __VERIN_JSON_UNIQUE: bool = $($name::__VERIN_JSON_UNIQUE)&&*;
                const __VERIN_NON_NULL_JSON_UNIQUE: bool = $($name::__VERIN_JSON_UNIQUE)&&*;
            }
        )+
    };
}

impl_value_tuples!(
    A, B;
    A, B, C;
    A, B, C, D;
    A, B, C, D, E;
    A, B, C, D, E, F;
    A, B, C, D, E, F, G;
    A, B, C, D, E, F, G, H;
);

/// Zero-sized un-derivable seal embedded in `#[verin::model]` structs so
/// `Default`, `Deserialize`, and third-party constructor derives cannot
/// bypass `try_new` regardless of attribute ordering or `cfg_attr` nesting.
#[doc(hidden)]
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelSeal(());

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl ModelSeal {
    /// Construct a seal inside macro-generated `#[verin::model]` constructors.
    ///
    /// Intentionally does **not** implement `Default` so `#[derive(Default)]`
    /// cannot bypass model invariants.
    #[inline]
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(())
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl Debug for ModelSeal {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("ModelSeal")
    }
}

/// Marker certifying that a checked `#[verin::model]`'s field tuple is `Copy`,
/// so bitwise `Clone` cannot drop representation properties (such as `Vec`
/// spare capacity) observed by opaque `#[verin::check]` predicates.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "infallible `Clone` on a `#[verin::model]` with `#[verin::check]` requires every field to be `Copy`",
    label = "non-`Copy` field types can change capacity or representation during `Clone`",
    note = "remove `#[derive(Clone)]` and re-validate via `Self::try_new(...)`, or use only `Copy` fields"
)]
pub trait CopyFields {}

#[diagnostic::do_not_recommend]
impl<F: Copy> CopyFields for F {}

/// Zero-sized un-derivable seal for `#[verin::model]` structs carrying `&Self`
/// `#[verin::check]` predicates.
///
/// Intentionally implements neither `Clone` nor `Copy`, so a model that derives
/// one of them does not compile, and a `&Self` check callback cannot use the
/// derive to keep a rejected candidate. Attribute ordering and `cfg_attr` make
/// no difference, and a manual `impl Copy` fails for the same reason:
///
/// ```compile_fail,E0277
/// use verin_core::kernel::SelfRefModelSeal;
///
/// fn require_clone<T: Clone>() {}
/// require_clone::<SelfRefModelSeal>();
/// ```
///
/// ```compile_fail,E0277
/// use verin_core::kernel::SelfRefModelSeal;
///
/// fn require_copy<T: Copy>() {}
/// require_copy::<SelfRefModelSeal>();
/// ```
///
/// Models needing `Clone` or `Copy` should use borrowed-field checks
/// (`#[verin::check(Variant, "message", exec = ...)]`), which validate fields
/// before `Self` is ever constructed.
#[doc(hidden)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SelfRefModelSeal(());

impl SelfRefModelSeal {
    /// Construct a `&Self`-checked model seal inside macro-generated constructors.
    #[inline]
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(())
    }
}

impl Debug for SelfRefModelSeal {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("SelfRefModelSeal")
    }
}

/// Zero-sized un-derivable seal for `#[verin::model]` structs carrying plain
/// borrowed-field `#[verin::check(..., exec = ...)]` predicates.
///
/// Implements `Clone` and `Copy` **only** when every field in `F` is `Copy`,
/// blocking `#[derive(Clone)]` on non-`Copy` checked models regardless of
/// attribute order or `cfg_attr` nesting:
///
/// ```compile_fail
/// use verin_core::kernel::CheckedModelSeal;
///
/// #[derive(Clone)]
/// struct BadBatch {
///     items: Vec<u8>,
///     seal: CheckedModelSeal<(Vec<u8>,)>,
/// }
/// ```
#[doc(hidden)]
pub struct CheckedModelSeal<F>(PhantomData<fn() -> F>);

impl<F> CheckedModelSeal<F> {
    /// Construct a checked-model seal inside macro-generated constructors.
    #[inline]
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<F: CopyFields> Copy for CheckedModelSeal<F> {}

impl<F: CopyFields> Clone for CheckedModelSeal<F> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<F> PartialEq for CheckedModelSeal<F> {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<F> Eq for CheckedModelSeal<F> {}

impl<F> PartialOrd for CheckedModelSeal<F> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<F> Ord for CheckedModelSeal<F> {
    #[inline]
    fn cmp(&self, _other: &Self) -> Ordering {
        Ordering::Equal
    }
}

impl<F> Hash for CheckedModelSeal<F> {
    #[inline]
    fn hash<H: Hasher>(&self, _state: &mut H) {}
}

impl<F> Debug for CheckedModelSeal<F> {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("CheckedModelSeal")
    }
}

/// Cross-field invariant check implemented directly on a `#[verin::model]`
/// type, indexed by position `CHECK`, so `Self` inside check callbacks natively
/// resolves to the model without rewriting tokens or exposing generated names.
#[doc(hidden)]
pub trait ModelCheck<Args, const CHECK: usize> {
    /// Returns `true` when the invariant holds for `args`.
    fn holds(args: Args) -> bool;
}

/// Return whether the field borrowed by `_field` needs drop, inferring its type
/// without repeating the written field type in macro-generated code.
#[doc(hidden)]
#[inline]
#[must_use]
pub const fn field_needs_drop<M, T>(_field: fn(&M) -> &T) -> bool {
    core::mem::needs_drop::<T>()
}

/// Validate a constructed `#[verin::model]` candidate without exposing rejected
/// values to `Self::drop`, while still dropping owned fields on error or unwind.
///
/// Callers pass `drop_on_reject = true` iff at least one field has
/// [`core::mem::needs_drop`]. Because every `#[verin::model]` generates
/// `into_parts(self)` moving every field out of `Self`, Rust forbids a custom
/// `Drop` implementation on `Self` whenever any field is `!Copy` (and thus
/// whenever any field needs drop). Holding `candidate` directly on that branch
/// ensures owned fields are cleaned up on both `Err` returns and panics, while
/// `ManuallyDrop` on the `!drop_on_reject` branch prevents `Self::drop` from
/// observing an unvalidated candidate.
///
/// # Errors
///
/// Returns whatever error `check` produces when the candidate is invalid.
#[doc(hidden)]
#[inline]
pub fn validate_candidate<T, E, F>(candidate: T, drop_on_reject: bool, check: F) -> Result<T, E>
where
    F: FnOnce(&T) -> Result<(), E>,
{
    if drop_on_reject {
        check(&candidate)?;
        Ok(candidate)
    } else {
        let candidate = ManuallyDrop::new(candidate);
        check(&candidate)?;
        Ok(ManuallyDrop::into_inner(candidate))
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Zero-sized un-derivable seal embedded in `#[verin::model]` structs.
    #[doc(hidden)]
    #[derive(Debug, Clone, Copy, Eq, PartialOrd, Ord, Hash)]
    pub struct ModelSeal(());

    /// All seals are equal, so a model is equal iff all of its fields are equal.
    impl vstd::std_specs::cmp::PartialEqSpecImpl for ModelSeal {
        open spec fn obeys_eq_spec() -> bool {
            true
        }

        open spec fn eq_spec(&self, other: &Self) -> bool {
            true
        }
    }

    impl PartialEq for ModelSeal {
        #[inline]
        fn eq(&self, _other: &Self) -> bool {
            true
        }
    }

    impl ModelSeal {
        /// Construct a seal inside macro-generated `#[verin::model]` constructors.
        #[inline]
        #[must_use]
        #[allow(clippy::new_without_default)]
        pub const fn new() -> Self {
            Self(())
        }
    }
}

#[cfg(test)]
mod tests {
    mod model_seal {
        use alloc::format;
        use core::cmp::Ordering;

        use super::super::ModelSeal;

        mod new {
            use super::*;

            #[test]
            fn constructs_zero_sized_comparable_seal() {
                let a = ModelSeal::new();
                let b = ModelSeal::new();
                assert_eq!(core::mem::size_of_val(&a), 0);
                assert_eq!(a, b);
                assert_eq!(a.cmp(&b), Ordering::Equal);
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                #[test]
                fn debug_formats_as_model_seal() {
                    assert_eq!(format!("{:?}", ModelSeal::new()), "ModelSeal");
                }
            }
        }
    }

    mod self_ref_model_seal {
        use alloc::format;
        use core::cmp::Ordering;

        use super::super::SelfRefModelSeal;

        mod new {
            use super::*;

            #[test]
            fn constructs_zero_sized_non_copy_seal() {
                let a = SelfRefModelSeal::new();
                let b = SelfRefModelSeal::new();
                assert_eq!(core::mem::size_of_val(&a), 0);
                assert_eq!(a, b);
                assert_eq!(a.cmp(&b), Ordering::Equal);
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                #[test]
                fn debug_formats_as_self_ref_model_seal() {
                    assert_eq!(format!("{:?}", SelfRefModelSeal::new()), "SelfRefModelSeal");
                }
            }
        }
    }

    mod checked_model_seal {
        use alloc::format;
        use alloc::vec::Vec;
        use core::cmp::Ordering;
        use core::hash::{Hash, Hasher};

        use super::super::CheckedModelSeal;

        #[derive(Default)]
        struct CountHasher(usize);
        impl Hasher for CountHasher {
            fn finish(&self) -> u64 {
                self.0 as u64
            }
            fn write(&mut self, bytes: &[u8]) {
                self.0 += bytes.len();
            }
        }

        mod new {
            use super::*;

            #[test]
            fn constructs_zero_sized_seal_for_copy_and_non_copy_fields() {
                let a = CheckedModelSeal::<(u8, u16)>::new();
                let b = CheckedModelSeal::<(Vec<u8>,)>::new();
                assert_eq!(core::mem::size_of_val(&a), 0);
                assert_eq!(core::mem::size_of_val(&b), 0);
            }
        }

        mod clone {
            use super::*;

            #[test]
            #[allow(clippy::clone_on_copy)]
            fn clones_copy_field_seal() {
                let a = CheckedModelSeal::<(u8,)>::new();
                let b = a.clone();
                assert_eq!(a, b);
            }
        }

        mod partial_eq {
            use super::*;

            mod eq {
                use super::*;

                #[test]
                fn seals_always_compare_equal() {
                    assert_eq!(
                        CheckedModelSeal::<(Vec<u8>,)>::new(),
                        CheckedModelSeal::<(Vec<u8>,)>::new()
                    );
                }
            }
        }

        mod partial_ord {
            use super::*;

            mod partial_cmp {
                use super::*;

                #[test]
                fn partial_cmp_returns_equal() {
                    assert_eq!(
                        CheckedModelSeal::<(Vec<u8>,)>::new()
                            .partial_cmp(&CheckedModelSeal::<(Vec<u8>,)>::new()),
                        Some(Ordering::Equal)
                    );
                }
            }
        }

        mod ord {
            use super::*;

            mod cmp {
                use super::*;

                #[test]
                fn cmp_returns_equal() {
                    assert_eq!(
                        CheckedModelSeal::<(Vec<u8>,)>::new()
                            .cmp(&CheckedModelSeal::<(Vec<u8>,)>::new()),
                        Ordering::Equal
                    );
                }
            }
        }

        mod hash {
            use super::*;

            #[test]
            fn hashes_zero_bytes() {
                let mut h = CountHasher::default();
                h.write(&[1]);
                CheckedModelSeal::<(Vec<u8>,)>::new().hash(&mut h);
                assert_eq!(h.finish(), 1);
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                #[test]
                fn debug_formats_as_checked_model_seal() {
                    assert_eq!(
                        format!("{:?}", CheckedModelSeal::<(Vec<u8>,)>::new()),
                        "CheckedModelSeal"
                    );
                }
            }
        }
    }

    mod field_needs_drop {
        use alloc::string::String;
        use core::borrow::Borrow;

        use super::super::field_needs_drop;

        #[test]
        fn reports_drop_need_of_borrowed_field_type() {
            let plain: fn(&u8) -> &u8 = <u8 as Borrow<u8>>::borrow;
            let owned: fn(&String) -> &String = <String as Borrow<String>>::borrow;

            assert!(!field_needs_drop(plain));
            assert!(field_needs_drop(owned));
        }
    }

    mod validate_candidate {
        use core::cell::Cell;

        use super::super::validate_candidate;

        struct Probe<'a> {
            val: u32,
            drops: &'a Cell<usize>,
        }

        impl Drop for Probe<'_> {
            fn drop(&mut self) {
                self.drops.set(self.drops.get() + 1);
            }
        }

        #[test]
        fn honors_drop_on_reject_policy_for_ok_and_err() {
            let drops_ok_true = Cell::new(0);
            let accepted_true =
                validate_candidate(Probe { val: 7, drops: &drops_ok_true }, true, |p| {
                    assert_eq!(p.val, 7);
                    Ok::<(), &'static str>(())
                })
                .unwrap();
            assert_eq!(accepted_true.val, 7);
            assert_eq!(drops_ok_true.get(), 0);
            drop(accepted_true);
            assert_eq!(drops_ok_true.get(), 1);

            let drops_err_true = Cell::new(0);
            let rejected_true =
                validate_candidate(Probe { val: 3, drops: &drops_err_true }, true, |_| Err("bad"));
            assert_eq!(rejected_true.err(), Some("bad"));
            assert_eq!(drops_err_true.get(), 1);

            let drops_ok_false = Cell::new(0);
            let accepted_false =
                validate_candidate(Probe { val: 9, drops: &drops_ok_false }, false, |p| {
                    assert_eq!(p.val, 9);
                    Ok::<(), &'static str>(())
                })
                .unwrap();
            assert_eq!(accepted_false.val, 9);
            assert_eq!(drops_ok_false.get(), 0);
            drop(accepted_false);
            assert_eq!(drops_ok_false.get(), 1);

            let drops_err_false = Cell::new(0);
            let rejected_false =
                validate_candidate(Probe { val: 4, drops: &drops_err_false }, false, |_| {
                    Err("bad")
                });
            assert_eq!(rejected_false.err(), Some("bad"));
            assert_eq!(drops_err_false.get(), 0);
        }
    }

    mod boundary_flags {
        use alloc::borrow::Cow;
        use alloc::boxed::Box;
        use alloc::collections::{BTreeMap, BTreeSet};
        use alloc::string::String;
        use alloc::vec::Vec;

        use super::super::{
            FieldSupportsProptest, FieldSupportsSchemars, FieldSupportsSerde, NoRawBoundaryCarrier,
            OwnedBoundaryCarrier, VALUE_FLAG_BORROWED, VALUE_FLAG_NO_PROPTEST,
            VALUE_FLAG_NO_SCHEMARS, VALUE_FLAG_NO_SERDE, VALUE_FLAG_RAW_CARRIER, Value,
        };
        use crate::kernel::Refined;
        use crate::primitive::Within;

        #[test]
        fn propagates_borrowed_and_raw_carrier_flags_through_containers() {
            assert_eq!(<u8 as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_ne!(VALUE_FLAG_RAW_CARRIER, 0);
            assert_ne!(VALUE_FLAG_BORROWED, 0);
            assert_eq!(VALUE_FLAG_RAW_CARRIER & VALUE_FLAG_BORROWED, 0);
            assert_eq!(<String as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<Box<str> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<Vec<Option<u8>> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<BTreeMap<String, BTreeSet<u8>> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<Result<u8, String> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<(u8, String) as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            assert_eq!(<Refined<u8, Within<0, 10>> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
            let () = <() as NoRawBoundaryCarrier<
                Cow<'static, str>,
                { <Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS & VALUE_FLAG_RAW_CARRIER },
            >>::CHECK;
            let () = <() as OwnedBoundaryCarrier<
                Cow<'static, str>,
                { <Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS & VALUE_FLAG_BORROWED },
            >>::CHECK;

            assert_eq!(<&'static str as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
            assert_eq!(
                <Option<&'static str> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_BORROWED
            );
            assert_eq!(<Vec<&'static str> as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
            assert_eq!(<Box<[&'static str]> as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
            assert_eq!(<[&'static str; 2] as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
            assert_eq!(
                <BTreeMap<u8, &'static str> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_BORROWED
            );
            assert_eq!(
                <Result<u8, &'static str> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_BORROWED
            );
            assert_eq!(<(u8, &'static str) as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_BORROWED);
            assert_eq!(
                <Refined<&'static str, ()> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_BORROWED
            );

            #[cfg(feature = "chrono")]
            {
                assert_eq!(
                    <chrono::NaiveDate as Value>::__VERIN_BOUNDARY_FLAGS,
                    VALUE_FLAG_RAW_CARRIER
                );
                assert_eq!(
                    <Option<chrono::NaiveDate> as Value>::__VERIN_BOUNDARY_FLAGS,
                    VALUE_FLAG_RAW_CARRIER
                );
                assert_eq!(<Refined<chrono::NaiveDate, ()> as Value>::__VERIN_BOUNDARY_FLAGS, 0);
                assert_eq!(
                    <(chrono::NaiveDate, &'static str) as Value>::__VERIN_BOUNDARY_FLAGS,
                    VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_BORROWED
                );
            }
            #[cfg(feature = "decimal")]
            assert_eq!(
                <rust_decimal::Decimal as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_RAW_CARRIER
            );
            #[cfg(feature = "uuid")]
            assert_eq!(<uuid::Uuid as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_RAW_CARRIER);
            #[cfg(feature = "url")]
            assert_eq!(<url::Url as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_RAW_CARRIER);
        }

        #[test]
        fn clears_only_raw_carrier_flag_on_refined_preserving_arbitrary_bits() {
            const SENTINEL: u8 = 1 << 7;

            struct Synthetic(u8);
            impl Value for Synthetic {
                const __VERIN_BOUNDARY_FLAGS: u8 =
                    VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_BORROWED | SENTINEL;
            }

            assert_eq!(Synthetic(1).0, 1);
            assert_eq!(
                <Option<Synthetic> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_BORROWED | SENTINEL
            );
            assert_eq!(
                <Refined<Synthetic, ()> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_BORROWED | SENTINEL
            );
        }

        #[test]
        fn propagates_proptest_opt_out_flag_through_containers_and_refined() {
            struct OptOutProptest(u8);
            impl Value for OptOutProptest {
                const __VERIN_BOUNDARY_FLAGS: u8 = VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_NO_PROPTEST;
            }

            assert_eq!(OptOutProptest(1).0, 1);
            assert_ne!(VALUE_FLAG_NO_PROPTEST, 0);
            assert_eq!(VALUE_FLAG_NO_PROPTEST & (VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_BORROWED), 0);
            let () = <() as FieldSupportsProptest<
                Cow<'static, str>,
                { <Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS & VALUE_FLAG_NO_PROPTEST },
            >>::CHECK;
            assert_eq!(
                <Option<OptOutProptest> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_NO_PROPTEST
            );
            assert_eq!(
                <Vec<OptOutProptest> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_NO_PROPTEST
            );
            assert_eq!(
                <BTreeMap<u8, OptOutProptest> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_NO_PROPTEST
            );
            assert_eq!(
                <Refined<OptOutProptest, ()> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_PROPTEST
            );
        }

        #[test]
        fn propagates_serde_opt_out_flag_through_containers_and_refined() {
            struct NoSerdeCarrier(u8);
            impl Value for NoSerdeCarrier {
                const __VERIN_BOUNDARY_FLAGS: u8 = VALUE_FLAG_NO_SERDE;
            }

            assert_eq!(NoSerdeCarrier(1).0, 1);
            assert_ne!(VALUE_FLAG_NO_SERDE, 0);
            assert_eq!(
                VALUE_FLAG_NO_SERDE
                    & (VALUE_FLAG_RAW_CARRIER | VALUE_FLAG_BORROWED | VALUE_FLAG_NO_PROPTEST),
                0
            );
            let () = <() as FieldSupportsSerde<
                Cow<'static, str>,
                { <Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS & VALUE_FLAG_NO_SERDE },
            >>::CHECK;
            assert_eq!(
                <Option<NoSerdeCarrier> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SERDE
            );
            assert_eq!(<Vec<NoSerdeCarrier> as Value>::__VERIN_BOUNDARY_FLAGS, VALUE_FLAG_NO_SERDE);
            assert_eq!(
                <BTreeMap<u8, NoSerdeCarrier> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SERDE
            );
            assert_eq!(
                <Refined<NoSerdeCarrier, ()> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SERDE
            );
            assert_eq!(
                <(NoSerdeCarrier, &'static str) as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SERDE | VALUE_FLAG_BORROWED
            );
        }

        #[test]
        fn propagates_schemars_opt_out_flag_through_containers_and_refined() {
            struct NoSchemarsCarrier(u8);
            impl Value for NoSchemarsCarrier {
                const __VERIN_BOUNDARY_FLAGS: u8 = VALUE_FLAG_NO_SCHEMARS;
            }

            assert_eq!(NoSchemarsCarrier(1).0, 1);
            assert_ne!(VALUE_FLAG_NO_SCHEMARS, 0);
            assert_eq!(
                VALUE_FLAG_NO_SCHEMARS
                    & (VALUE_FLAG_RAW_CARRIER
                        | VALUE_FLAG_BORROWED
                        | VALUE_FLAG_NO_PROPTEST
                        | VALUE_FLAG_NO_SERDE),
                0
            );
            let () = <() as FieldSupportsSchemars<
                Cow<'static, str>,
                { <Cow<'static, str> as Value>::__VERIN_BOUNDARY_FLAGS & VALUE_FLAG_NO_SCHEMARS },
            >>::CHECK;
            assert_eq!(
                <Option<NoSchemarsCarrier> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SCHEMARS
            );
            assert_eq!(
                <Vec<NoSchemarsCarrier> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SCHEMARS
            );
            assert_eq!(
                <BTreeMap<u8, NoSchemarsCarrier> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SCHEMARS
            );
            assert_eq!(
                <Refined<NoSchemarsCarrier, ()> as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SCHEMARS
            );
            assert_eq!(
                <(NoSchemarsCarrier, &'static str) as Value>::__VERIN_BOUNDARY_FLAGS,
                VALUE_FLAG_NO_SCHEMARS | VALUE_FLAG_BORROWED
            );
        }

        #[test]
        fn computes_json_uniqueness_constants_for_builtin_and_custom_carriers() {
            use core::marker::PhantomData;
            use core::num::NonZeroU8;
            use core::time::Duration;

            type OptU8 = Option<u8>;

            struct CustomSign;
            impl Value for CustomSign {}

            struct UntaggedKey;
            impl Value for UntaggedKey {}

            const {
                assert!(<u8 as Value>::__VERIN_JSON_UNIQUE);
                assert!(<u8 as Value>::__VERIN_NON_NULL_JSON_UNIQUE);
                assert!(<u8 as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<String as Value>::__VERIN_JSON_UNIQUE);
                assert!(<String as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<str as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<bool as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<char as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<NonZeroU8 as Value>::__VERIN_JSON_KEY_UNIQUE);

                assert!(<() as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<() as Value>::__VERIN_NON_NULL_JSON_UNIQUE);
                assert!(!<() as Value>::__VERIN_JSON_KEY_UNIQUE);

                assert!(<Duration as Value>::__VERIN_JSON_UNIQUE);
                assert!(<Duration as Value>::__VERIN_NON_NULL_JSON_UNIQUE);
                assert!(!<Duration as Value>::__VERIN_JSON_KEY_UNIQUE);

                assert!(!<f32 as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<f64 as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<PhantomData<u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<Result<u8, u8> as Value>::__VERIN_JSON_UNIQUE);

                assert!(<Option<u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<Option<u8> as Value>::__VERIN_NON_NULL_JSON_UNIQUE);
                assert!(!<Option<OptU8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<Option<()> as Value>::__VERIN_JSON_UNIQUE);

                assert!(<&u8 as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<Box<u8> as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<Cow<'static, str> as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(<[u8] as Value>::__VERIN_JSON_UNIQUE);
                assert!(<[u8; 2] as Value>::__VERIN_JSON_UNIQUE);
                assert!(<Vec<u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(<BTreeSet<u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(<(u8, String) as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<(u8, f64) as Value>::__VERIN_JSON_UNIQUE);
                assert!(<Refined<u8, ()> as Value>::__VERIN_JSON_KEY_UNIQUE);
                assert!(!<Refined<f64, ()> as Value>::__VERIN_JSON_UNIQUE);

                assert!(<BTreeMap<String, u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(<BTreeMap<u8, Option<u8>> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<BTreeMap<u8, f64> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<BTreeMap<Duration, u8> as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<CustomSign as Value>::__VERIN_JSON_UNIQUE);
                assert!(!<BTreeMap<UntaggedKey, u8> as Value>::__VERIN_JSON_UNIQUE);

                #[cfg(feature = "chrono")]
                assert!(<chrono::NaiveDate as Value>::__VERIN_JSON_KEY_UNIQUE);
                #[cfg(feature = "uuid")]
                assert!(<uuid::Uuid as Value>::__VERIN_JSON_KEY_UNIQUE);
                #[cfg(feature = "decimal")]
                assert!(!<rust_decimal::Decimal as Value>::__VERIN_JSON_UNIQUE);
                #[cfg(feature = "url")]
                assert!(!<url::Url as Value>::__VERIN_JSON_UNIQUE);
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod model_seal {
        use alloc::format;
        use alloc::vec::Vec;
        use core::cmp::Ordering;

        use proptest::prelude::*;

        use super::super::ModelSeal;

        mod new {
            use super::*;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn always_zero_sized_and_equal(count in 1usize..16usize) {
                    let seals: Vec<ModelSeal> = (0..count).map(|_| ModelSeal::new()).collect();
                    prop_assert_eq!(seals.len(), count);
                    prop_assert_eq!(core::mem::size_of_val(&seals[0]), 0);
                    for s in &seals {
                        prop_assert_eq!(*s, seals[0]);
                        prop_assert_eq!(s.cmp(&seals[0]), Ordering::Equal);
                    }
                }
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_formats_consistently(alternate in any::<bool>()) {
                        let rendered = if alternate {
                            format!("{:#?}", ModelSeal::new())
                        } else {
                            format!("{:?}", ModelSeal::new())
                        };
                        prop_assert_eq!(rendered, "ModelSeal");
                    }
                }
            }
        }
    }

    mod self_ref_model_seal {
        use alloc::format;
        use alloc::vec::Vec;
        use core::cmp::Ordering;

        use proptest::prelude::*;

        use super::super::SelfRefModelSeal;

        mod new {
            use super::*;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn always_zero_sized_and_equal(count in 1usize..16usize) {
                    let seals: Vec<SelfRefModelSeal> =
                        (0..count).map(|_| SelfRefModelSeal::new()).collect();
                    prop_assert_eq!(seals.len(), count);
                    prop_assert_eq!(core::mem::size_of_val(&seals[0]), 0);
                    for s in &seals {
                        prop_assert_eq!(s, &seals[0]);
                        prop_assert_eq!(s.cmp(&seals[0]), Ordering::Equal);
                    }
                }
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_formats_consistently(alternate in any::<bool>()) {
                        let rendered = if alternate {
                            format!("{:#?}", SelfRefModelSeal::new())
                        } else {
                            format!("{:?}", SelfRefModelSeal::new())
                        };
                        prop_assert_eq!(rendered, "SelfRefModelSeal");
                    }
                }
            }
        }
    }

    mod checked_model_seal {
        use alloc::format;
        use alloc::vec::Vec;
        use core::cmp::Ordering;
        use core::hash::{Hash, Hasher};

        use proptest::prelude::*;

        use super::super::CheckedModelSeal;

        #[derive(Default)]
        struct CountHasher(usize);
        impl Hasher for CountHasher {
            fn finish(&self) -> u64 {
                self.0 as u64
            }
            fn write(&mut self, bytes: &[u8]) {
                self.0 += bytes.len();
            }
        }

        mod new {
            use super::*;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn always_zero_sized(count in 1usize..16usize) {
                    let copy_seals: Vec<CheckedModelSeal<(u8, u16)>> =
                        (0..count).map(|_| CheckedModelSeal::new()).collect();
                    let non_copy_seals: Vec<CheckedModelSeal<(Vec<u8>,)>> =
                        (0..count).map(|_| CheckedModelSeal::new()).collect();
                    prop_assert_eq!(copy_seals.len(), count);
                    prop_assert_eq!(non_copy_seals.len(), count);
                    prop_assert_eq!(core::mem::size_of_val(&copy_seals[0]), 0);
                    prop_assert_eq!(core::mem::size_of_val(&non_copy_seals[0]), 0);
                }
            }
        }

        mod clone {
            use super::*;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                #[allow(clippy::clone_on_copy)]
                fn always_clones_copy_seal(count in 1usize..16usize) {
                    let seals: Vec<CheckedModelSeal<(u8,)>> =
                        (0..count).map(|_| CheckedModelSeal::new()).collect();
                    let cloned: Vec<CheckedModelSeal<(u8,)>> =
                        seals.iter().map(Clone::clone).collect();
                    prop_assert_eq!(cloned, seals);
                }
            }
        }

        mod partial_eq {
            use super::*;

            mod eq {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_equal(count in 1usize..8usize) {
                        let seals: Vec<CheckedModelSeal<(Vec<u8>,)>> =
                            (0..count).map(|_| CheckedModelSeal::new()).collect();
                        for s in &seals {
                            prop_assert_eq!(s, &seals[0]);
                        }
                    }
                }
            }
        }

        mod partial_ord {
            use super::*;

            mod partial_cmp {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_partial_equal(count in 1usize..8usize) {
                        let seals: Vec<CheckedModelSeal<(Vec<u8>,)>> =
                            (0..count).map(|_| CheckedModelSeal::new()).collect();
                        for s in &seals {
                            prop_assert_eq!(s.partial_cmp(&seals[0]), Some(Ordering::Equal));
                        }
                    }
                }
            }
        }

        mod ord {
            use super::*;

            mod cmp {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_cmp_equal(count in 1usize..8usize) {
                        let seals: Vec<CheckedModelSeal<(Vec<u8>,)>> =
                            (0..count).map(|_| CheckedModelSeal::new()).collect();
                        for s in &seals {
                            prop_assert_eq!(s.cmp(&seals[0]), Ordering::Equal);
                        }
                    }
                }
            }
        }

        mod hash {
            use super::*;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn always_hashes_zero_bytes(prefix in prop::collection::vec(any::<u8>(), 0..32)) {
                    let mut h = CountHasher::default();
                    h.write(&prefix);
                    CheckedModelSeal::<(Vec<u8>,)>::new().hash(&mut h);
                    prop_assert_eq!(h.finish(), prefix.len() as u64);
                }
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn always_formats_consistently(alternate in any::<bool>()) {
                        let rendered = if alternate {
                            format!("{:#?}", CheckedModelSeal::<(Vec<u8>,)>::new())
                        } else {
                            format!("{:?}", CheckedModelSeal::<(Vec<u8>,)>::new())
                        };
                        prop_assert_eq!(rendered, "CheckedModelSeal");
                    }
                }
            }
        }
    }

    mod field_needs_drop {
        use alloc::string::String;
        use core::borrow::Borrow;

        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::field_needs_drop;

        #[test]
        fn matches_drop_need_of_borrowed_type() {
            let config = Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let plain = field_needs_drop(<u64 as Borrow<u64>>::borrow as fn(&u64) -> &u64);
            let owned =
                field_needs_drop(<String as Borrow<String>>::borrow as fn(&String) -> &String);

            TestRunner::new(config)
                .run(&any::<bool>(), |owns| {
                    prop_assert_eq!(if owns { owned } else { plain }, owns);
                    Ok(())
                })
                .unwrap();
        }
    }

    mod validate_candidate {
        use core::cell::Cell;

        use proptest::prelude::*;

        use super::super::validate_candidate;

        struct Probe<'a> {
            val: u32,
            drops: &'a Cell<usize>,
        }

        impl Drop for Probe<'_> {
            fn drop(&mut self) {
                self.drops.set(self.drops.get() + 1);
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn honors_drop_on_reject_policy_for_all_inputs(
                val in any::<u32>(),
                err_code in any::<u32>(),
                drop_on_reject in any::<bool>(),
                accept in any::<bool>(),
            ) {
                let drops = Cell::new(0);
                let result = validate_candidate(
                    Probe { val, drops: &drops },
                    drop_on_reject,
                    |p| {
                        assert_eq!(p.val, val);
                        if accept { Ok(()) } else { Err(err_code) }
                    },
                );
                if accept {
                    let ok = result.unwrap();
                    prop_assert_eq!(ok.val, val);
                    prop_assert_eq!(drops.get(), 0);
                    drop(ok);
                    prop_assert_eq!(drops.get(), 1);
                } else {
                    prop_assert_eq!(result.err(), Some(err_code));
                    prop_assert_eq!(drops.get(), usize::from(drop_on_reject));
                }
            }
        }
    }
}
