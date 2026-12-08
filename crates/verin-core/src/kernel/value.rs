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
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;

/// Marker trait for carriers with no interior mutability.
///
/// Every built-in immutable primitive and standard collection implements
/// `Value`. Custom domain structs should derive `#[derive(verin::Value)]`,
/// which statically verifies that every field implements `Value`.
///
/// Types with interior mutability (`Cell`, `RefCell`, `Mutex`, `RwLock`,
/// `OnceCell`, `Atomic*`) intentionally do **not** implement `Value`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `verin::Value` (immutable carrier)",
    label = "carriers inside `Refined` must have no interior mutability",
    note = "add `#[derive(verin::Value)]` to immutable structs; never wrap `Cell`, `RefCell`, `Mutex`, or `Atomic*`"
)]
pub trait Value {}

macro_rules! impl_value_primitives {
    ($($ty:ty),* $(,)?) => {
        $(impl Value for $ty {})*
    };
}

impl_value_primitives!(
    (),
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
    f32,
    f64,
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
    Duration,
    str,
    String,
);

impl<T: Value + ?Sized> Value for &T {}
impl<T: Value> Value for [T] {}
impl<T: Value, const N: usize> Value for [T; N] {}
impl<T: Value + ?Sized> Value for Box<T> {}
impl<B: ToOwned + Value + ?Sized> Value for Cow<'_, B> where B::Owned: Value {}
impl<T: Value> Value for Vec<T> {}
impl<K: Value, V: Value> Value for BTreeMap<K, V> {}
impl<T: Value> Value for BTreeSet<T> {}
impl<T: Value> Value for Option<T> {}
impl<T: Value, E: Value> Value for Result<T, E> {}

macro_rules! impl_value_tuples {
    ($($($name:ident),+);+ $(;)?) => {
        $(impl<$($name: Value),+> Value for ($($name,)+) {})+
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
