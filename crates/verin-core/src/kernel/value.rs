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
use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize,
};
use core::time::Duration;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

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

/// Zero-sized un-derivable seal embedded in `#[verin::model]` structs so
/// `Default`, `Deserialize`, and third-party constructor derives cannot
/// bypass `try_new` regardless of attribute ordering or `cfg_attr` nesting.
#[doc(hidden)]
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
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

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[allow(clippy::expl_impl_clone_on_copy)]
impl Clone for ModelSeal {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl Copy for ModelSeal {}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl PartialEq for ModelSeal {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl Eq for ModelSeal {}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl PartialOrd for ModelSeal {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl Ord for ModelSeal {
    #[inline]
    fn cmp(&self, _other: &Self) -> Ordering {
        Ordering::Equal
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl Hash for ModelSeal {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        0_u8.hash(state);
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Zero-sized un-derivable seal embedded in `#[verin::model]` structs.
    #[doc(hidden)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ModelSeal(());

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
        use core::hash::{Hash, Hasher};

        use super::super::ModelSeal;

        struct NoopHasher(u64);

        impl Hasher for NoopHasher {
            fn finish(&self) -> u64 {
                self.0
            }

            fn write(&mut self, bytes: &[u8]) {
                for &b in bytes {
                    self.0 = self.0.wrapping_add(u64::from(b));
                }
            }
        }

        mod new {
            use super::*;

            #[test]
            fn constructs_zero_sized_seal() {
                let s = ModelSeal::new();
                assert_eq!(core::mem::size_of_val(&s), 0);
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

        mod clone {
            use super::*;

            #[test]
            #[allow(clippy::clone_on_copy)]
            fn clones_identically() {
                let a = ModelSeal::new();
                let b = a.clone();
                assert_eq!(a, b);
            }
        }

        mod partial_eq {
            use super::*;

            mod eq {
                use super::*;

                #[test]
                fn all_seals_compare_equal() {
                    assert!(ModelSeal::new().eq(&ModelSeal::new()));
                }
            }
        }

        mod partial_ord {
            use super::*;

            mod partial_cmp {
                use super::*;

                #[test]
                fn partial_cmp_returns_some_equal() {
                    assert_eq!(
                        ModelSeal::new().partial_cmp(&ModelSeal::new()),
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
                    assert_eq!(ModelSeal::new().cmp(&ModelSeal::new()), Ordering::Equal);
                }
            }
        }

        mod hash {
            use super::*;

            #[test]
            fn hash_is_deterministic_noop() {
                let mut h = NoopHasher(42);
                ModelSeal::new().hash(&mut h);
                assert_eq!(h.finish(), 42);
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod model_seal {
        use alloc::format;
        use core::cmp::Ordering;
        use core::hash::{Hash, Hasher};

        use proptest::prelude::*;

        use super::super::ModelSeal;

        struct SeedHasher(u64);

        impl Hasher for SeedHasher {
            fn finish(&self) -> u64 {
                self.0
            }

            fn write(&mut self, bytes: &[u8]) {
                for &b in bytes {
                    self.0 = self.0.wrapping_add(u64::from(b));
                }
            }
        }

        mod new {
            use super::*;

            proptest! {
                #[test]
                fn always_zero_sized(seed in any::<u64>()) {
                    let s = ModelSeal::new();
                    prop_assert_eq!(core::mem::size_of_val(&s), 0);
                    let _ = seed;
                }
            }
        }

        mod debug {
            use super::*;

            mod fmt {
                use super::*;

                proptest! {
                    #[test]
                    fn always_formats_consistently(_n in 0u8..8u8) {
                        prop_assert_eq!(format!("{:?}", ModelSeal::new()), "ModelSeal");
                    }
                }
            }
        }

        mod clone {
            use super::*;

            proptest! {
                #[test]
                #[allow(clippy::clone_on_copy)]
                fn clone_equals_original(_n in 0u8..8u8) {
                    let a = ModelSeal::new();
                    prop_assert_eq!(a.clone(), a);
                }
            }
        }

        mod partial_eq {
            use super::*;

            mod eq {
                use super::*;

                proptest! {
                    #[test]
                    fn eq_is_always_true(_n in 0u8..8u8) {
                        prop_assert!(ModelSeal::new().eq(&ModelSeal::new()));
                    }
                }
            }
        }

        mod partial_ord {
            use super::*;

            mod partial_cmp {
                use super::*;

                proptest! {
                    #[test]
                    fn partial_cmp_is_always_equal(_n in 0u8..8u8) {
                        prop_assert_eq!(
                            ModelSeal::new().partial_cmp(&ModelSeal::new()),
                            Some(Ordering::Equal)
                        );
                    }
                }
            }
        }

        mod ord {
            use super::*;

            mod cmp {
                use super::*;

                proptest! {
                    #[test]
                    fn cmp_is_always_equal(_n in 0u8..8u8) {
                        prop_assert_eq!(ModelSeal::new().cmp(&ModelSeal::new()), Ordering::Equal);
                    }
                }
            }
        }

        mod hash {
            use super::*;

            proptest! {
                #[test]
                fn hash_preserves_state(seed in any::<u64>()) {
                    let mut h = SeedHasher(seed);
                    ModelSeal::new().hash(&mut h);
                    prop_assert_eq!(h.finish(), seed);
                }
            }
        }
    }
}
