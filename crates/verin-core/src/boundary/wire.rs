//! Wire-injectivity marker traits ([`WireInjective`] and [`NonNullWire`])
//! available across all Cargo feature sets so `distinct` collection acceptance
//! is feature-additive with and without `serde`.

use alloc::borrow::{Cow, ToOwned};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4};
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;

use crate::kernel::{Refined, Value};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::primitive::total_map::VerusClosedSet;
use crate::primitive::{ClosedSet, TotalMap};

/// Marker trait for types whose `serde` round-trip preserves identity: when a
/// value is serialized and decoded back successfully, the decoded value equals
/// the original. Distinct Rust values (`a != b`) therefore stay distinct, so
/// deserializing a serialized [`crate::Distinct`] collection never collapses
/// elements into duplicates. Writing distinct text is not sufficient if
/// decoding normalizes it.
///
/// For [`Refined<T, P>`], this relies on the rule preserving identity as
/// documented on `DeserializeRule`.
///
/// Implemented automatically for proved-injective built-in scalars, strings,
/// `NonZero*`, `Duration`, `IpAddr`/`Ipv4Addr`/`Ipv6Addr`/`SocketAddrV4`,
/// `Uuid`, `NaiveDate`, `Refined<Url, HttpUrl>`, homogeneous
/// arrays/tuples/collections of wire-injective types, `Option<T>` when
/// `T: NonNullWire`, `#[verin::closed_set]` enums, integer/string/url/uuid/
/// duration `#[verin::domain]` wrappers, and collection `#[verin::domain]`
/// wrappers whose carrier is wire-injective. Macros emit this marker unless
/// `no_serde`, `manual_serde`, or in-memory `distinct_by` (without
/// `wire_key_preserving`) is used (and under `serde_cfg(...)` when
/// configured), independent of whether the `serde` Cargo feature is enabled;
/// a `manual_serde` element used inside a default `distinct` vector must
/// implement `WireInjective` manually if its handwritten codec is injective.
///
/// Intentionally **not** implemented for:
/// - `Option<Option<T>>` and `Option<()>` (multiple values collapse to `null`),
/// - `SocketAddrV6` / `SocketAddr` (human-readable serialization drops `flowinfo`),
/// - `Url` outside `Refined<Url, HttpUrl>` (it can hold text that re-parsing
///   changes, such as a `localhost` file host or `..` path segments),
/// - `f32`, `f64`, and float `#[verin::domain]` wrappers (JSON float parsing
///   without `serde_json/float_roundtrip` can shift a value to a neighbor),
/// - `rust_decimal::Decimal` (downstream `rust_decimal/serde-float` feature
///   unification can switch serialization to lossy `f64`),
/// - arbitrary user structs (for example structs with `#[serde(skip)]` fields).
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not guarantee wire-injective `serde` serialization (`verin::WireInjective`)",
    label = "distinct collection `serde` requires wire-injective elements so serialized values round-trip without collapsing into duplicates",
    note = "`Option<Option<T>>`, `Option<()>`, `SocketAddrV6`/`SocketAddr`, `Url` without `HttpUrl`, feature-dependent `Decimal`, and custom structs with skipped/lossy fields are intentionally excluded; implement `verin::WireInjective` only when a value that is written and read back is always equal to the original, or pass `no_serde` on the domain to keep `distinct` in memory only"
)]
pub trait WireInjective<Marker = ()> {}

/// Marker trait for [`WireInjective`] types whose canonical `serde` wire
/// representation is never `null`, allowing `Option<Self>` to remain
/// [`WireInjective`] (`None` -> `null`, `Some(x)` -> non-null wire value).
pub trait NonNullWire<Marker = ()>: WireInjective<Marker> {}

macro_rules! impl_non_null_wire {
    ($($ty:ty),* $(,)?) => {
        $(
            impl WireInjective for $ty {}
            impl NonNullWire for $ty {}
        )*
    };
}

impl_non_null_wire!(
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
    Duration,
    IpAddr,
    Ipv4Addr,
    Ipv6Addr,
    SocketAddrV4,
);

#[cfg(feature = "chrono")]
impl_non_null_wire!(chrono::NaiveDate);

#[cfg(feature = "url")]
impl_non_null_wire!(Refined<url::Url, crate::boundary::url::HttpUrl>);

#[cfg(feature = "uuid")]
impl_non_null_wire!(uuid::Uuid);

/// Unit has cardinality 1 (vacuously wire-injective) but serializes as `null`,
/// so it intentionally does **not** implement [`NonNullWire`] — preventing
/// `Option<()>` from implementing [`WireInjective`].
impl WireInjective for () {}

/// Single-layer `Option<T>` is wire-injective only when `T` never serializes as
/// `null`. `Option<T>` intentionally does **not** implement [`NonNullWire`], so
/// `Option<Option<T>>` cannot implement [`WireInjective`].
impl<T: NonNullWire> WireInjective for Option<T> {}

impl<T: WireInjective + ?Sized> WireInjective for &T {}
impl<T: NonNullWire + ?Sized> NonNullWire for &T {}

impl<T: WireInjective + ?Sized> WireInjective for Box<T> {}
impl<T: NonNullWire + ?Sized> NonNullWire for Box<T> {}

impl<T: WireInjective + ToOwned + ?Sized> WireInjective for Cow<'_, T> {}
impl<T: NonNullWire + ToOwned + ?Sized> NonNullWire for Cow<'_, T> {}

impl<T: Value + WireInjective, P> WireInjective for Refined<T, P> {}
impl<T: Value + NonNullWire, P> NonNullWire for Refined<T, P> {}

impl<T: WireInjective, const N: usize> WireInjective for [T; N] {}
impl<T: WireInjective, const N: usize> NonNullWire for [T; N] {}

impl<T: WireInjective> WireInjective for Vec<T> {}
impl<T: WireInjective> NonNullWire for Vec<T> {}

impl<T: WireInjective> WireInjective for BTreeSet<T> {}
impl<T: WireInjective> NonNullWire for BTreeSet<T> {}

impl<K: WireInjective, V: WireInjective> WireInjective for BTreeMap<K, V> {}
impl<K: WireInjective, V: WireInjective> NonNullWire for BTreeMap<K, V> {}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: WireInjective> WireInjective for TotalMap<K, V> {}
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: WireInjective> NonNullWire for TotalMap<K, V> {}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: ClosedSet + VerusClosedSet, V: WireInjective> WireInjective for TotalMap<K, V> {}
#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: ClosedSet + VerusClosedSet, V: WireInjective> NonNullWire for TotalMap<K, V> {}

macro_rules! impl_non_null_wire_tuples {
    ($(($($t:ident),+)),* $(,)?) => {
        $(
            impl<$($t: WireInjective),+> WireInjective for ($($t,)+) {}
            impl<$($t: WireInjective),+> NonNullWire for ($($t,)+) {}
        )*
    };
}

impl_non_null_wire_tuples!(
    (T0),
    (T0, T1),
    (T0, T1, T2),
    (T0, T1, T2, T3),
    (T0, T1, T2, T3, T4),
    (T0, T1, T2, T3, T4, T5),
    (T0, T1, T2, T3, T4, T5, T6),
    (T0, T1, T2, T3, T4, T5, T6, T7),
);

#[cfg(test)]
mod tests {
    use alloc::borrow::Cow;
    use alloc::boxed::Box;
    use alloc::collections::{BTreeMap, BTreeSet};
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4};
    use core::num::{NonZeroI8, NonZeroU8};
    use core::time::Duration;

    use super::{NonNullWire, WireInjective};
    use crate::kernel::Refined;
    use crate::primitive::Within;

    fn assert_wire<T: WireInjective + ?Sized>() {}
    fn assert_non_null<T: NonNullWire + ?Sized>() {}

    #[test]
    fn implements_wire_markers_for_proved_injective_carriers() {
        assert_non_null::<u8>();
        assert_non_null::<NonZeroI8>();
        assert_non_null::<NonZeroU8>();
        assert_non_null::<str>();
        assert_non_null::<String>();
        assert_non_null::<Duration>();
        assert_non_null::<IpAddr>();
        assert_non_null::<Ipv4Addr>();
        assert_non_null::<Ipv6Addr>();
        assert_non_null::<SocketAddrV4>();
        assert_wire::<()>();
        assert_wire::<Option<u8>>();
        assert_non_null::<&str>();
        assert_non_null::<Box<str>>();
        assert_non_null::<Cow<'static, str>>();
        assert_non_null::<Refined<u8, Within<0, 10>>>();
        assert_non_null::<[u8; 2]>();
        assert_non_null::<Vec<Option<u8>>>();
        assert_non_null::<BTreeSet<u8>>();
        assert_non_null::<BTreeMap<String, Option<u8>>>();
        assert_non_null::<(u8, Option<u8>)>();
        #[cfg(feature = "chrono")]
        assert_non_null::<chrono::NaiveDate>();
        #[cfg(feature = "url")]
        assert_non_null::<Refined<url::Url, crate::boundary::url::HttpUrl>>();
        #[cfg(feature = "uuid")]
        assert_non_null::<uuid::Uuid>();
    }
}
