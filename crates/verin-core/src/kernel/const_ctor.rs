//! Audited `const fn` constructors inside `crate::kernel`.
//!
//! Because `Refined::from_proven` is `pub(in crate::kernel)`, these tiny
//! `const fn` constructors keep every const-checked construction strictly
//! inside the kernel boundary without exposing `from_proven` to Layer 1–4 or
//! proc-macros.

use core::time::Duration;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use super::carrier::Refined;
use super::traits::force_gate;
use crate::primitive::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, DurationAtLeast, DurationAtMost,
    DurationBoundGate, DurationInRange, DurationRangeGate, IndexBelow, IndexGate, IndexOutOfRange,
    RangeError, Within, WithinGate,
};

impl<const MIN_NANOS: u128, const MAX_NANOS: u128>
    Refined<Duration, DurationInRange<MIN_NANOS, MAX_NANOS>>
{
    /// Const-compatible checked constructor for `DurationInRange`.
    ///
    /// # Errors
    ///
    /// Returns [`RangeError::BelowMin`] or [`RangeError::AboveMax`] when out of range.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, RangeError<Duration>> {
        force_gate::<DurationRangeGate<MIN_NANOS, MAX_NANOS>>();
        let nanos = raw.as_nanos();
        if nanos < MIN_NANOS {
            Err(RangeError::BelowMin { value: raw })
        } else if nanos > MAX_NANOS {
            Err(RangeError::AboveMax { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

impl<const MIN_NANOS: u128> Refined<Duration, DurationAtLeast<MIN_NANOS>> {
    /// Const-compatible checked constructor for `DurationAtLeast`.
    ///
    /// # Errors
    ///
    /// Returns [`BelowMin`] when `raw < MIN_NANOS`.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, BelowMin<Duration>> {
        force_gate::<DurationBoundGate<MIN_NANOS>>();
        if raw.as_nanos() < MIN_NANOS {
            Err(BelowMin { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

impl<const MAX_NANOS: u128> Refined<Duration, DurationAtMost<MAX_NANOS>> {
    /// Const-compatible checked constructor for `DurationAtMost`.
    ///
    /// # Errors
    ///
    /// Returns [`AboveMax`] when `raw > MAX_NANOS`.
    #[inline]
    pub const fn const_try_new(raw: Duration) -> Result<Self, AboveMax<Duration>> {
        force_gate::<DurationBoundGate<MAX_NANOS>>();
        if raw.as_nanos() > MAX_NANOS {
            Err(AboveMax { value: raw })
        } else {
            Ok(Self::from_proven(raw))
        }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<const N: usize> Refined<usize, IndexBelow<N>> {
    /// Const-compatible checked constructor for `IndexBelow<N>`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexOutOfRange`] when `raw >= N`.
    #[inline]
    pub const fn const_try_new(raw: usize) -> Result<Self, IndexOutOfRange> {
        force_gate::<IndexGate<N>>();
        if raw < N { Ok(Self::from_proven(raw)) } else { Err(IndexOutOfRange { value: raw }) }
    }

    /// Checked subtraction preserving the `0..N` bound without redundant upper check.
    #[inline]
    #[must_use]
    pub const fn checked_sub(self, rhs: usize) -> Option<Self> {
        match self.as_inner().checked_sub(rhs) {
            Some(diff) => Some(Self::from_proven(diff)),
            None => None,
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    impl<const N: usize> Refined<usize, IndexBelow<N>> {
        /// Verified checked constructor for `IndexBelow<N>`.
        #[inline]
        pub fn const_try_new(raw: usize) -> (out: Result<Self, IndexOutOfRange>)
            ensures
                out matches Ok(v) ==> (v.spec_inner() == raw && (raw as int) < (N as int)),
                out matches Err(_) ==> (raw as int) >= (N as int),
        {
            force_gate::<IndexGate<N>>();
            if raw < N {
                Ok(Self::from_proven(raw))
            } else {
                Err(IndexOutOfRange { value: raw })
            }
        }

        /// Verified checked subtraction preserving `0..N`.
        #[inline]
        #[must_use]
        pub fn checked_sub(self, rhs: usize) -> (out: Option<Self>)
            requires
                (self.spec_inner() as int) < (N as int),
            ensures
                out matches Some(v) ==> (
                    (v.spec_inner() as int) == (self.spec_inner() as int) - (rhs as int)
                    && (v.spec_inner() as int) < (N as int)
                ),
                out matches None ==> (self.spec_inner() as int) < (rhs as int),
        {
            let cur = *self.as_inner();
            if cur >= rhs {
                Some(Self::from_proven(cur - rhs))
            } else {
                None
            }
        }
    }
}

macro_rules! impl_numeric_const_ctors {
    ($($ty:ty),* $(,)?) => {
        $(
            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                /// Const-compatible checked constructor for `Within<MIN, MAX>`.
                ///
                /// # Errors
                ///
                /// Returns [`RangeError::BelowMin`] or [`RangeError::AboveMax`] when out of range.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, RangeError<$ty>> {
                    force_gate::<WithinGate<$ty, MIN, MAX>>();
                    let v = raw as i128;
                    if v < MIN {
                        Err(RangeError::BelowMin { value: raw })
                    } else if v > MAX {
                        Err(RangeError::AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128, const MAX: i128> Refined<$ty, Within<MIN, MAX>> {
                    /// Verified checked constructor for `Within<MIN, MAX>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub fn const_try_new(raw: $ty) -> (out: Result<Self, RangeError<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw as int)
                                && (raw as int) <= (MAX as int)
                            ),
                            out matches Err(_) ==> (
                                (raw as int) < (MIN as int) || (raw as int) > (MAX as int)
                            ),
                    {
                        force_gate::<WithinGate<$ty, MIN, MAX>>();
                        let v = raw as i128;
                        if v < MIN {
                            Err(RangeError::BelowMin { value: raw })
                        } else if v > MAX {
                            Err(RangeError::AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                /// Const-compatible checked constructor for `AtLeast<MIN>`.
                ///
                /// # Errors
                ///
                /// Returns [`BelowMin`] when `raw < MIN`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, BelowMin<$ty>> {
                    force_gate::<AtLeastGate<$ty, MIN>>();
                    if (raw as i128) < MIN {
                        Err(BelowMin { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MIN: i128> Refined<$ty, AtLeast<MIN>> {
                    /// Verified checked constructor for `AtLeast<MIN>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub fn const_try_new(raw: $ty) -> (out: Result<Self, BelowMin<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (MIN as int) <= (raw as int)
                            ),
                            out matches Err(_) ==> (raw as int) < (MIN as int),
                    {
                        force_gate::<AtLeastGate<$ty, MIN>>();
                        if (raw as i128) < MIN {
                            Err(BelowMin { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }

            #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
            impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                /// Const-compatible checked constructor for `AtMost<MAX>`.
                ///
                /// # Errors
                ///
                /// Returns [`AboveMax`] when `raw > MAX`.
                #[inline]
                #[allow(clippy::cast_lossless)]
                pub const fn const_try_new(raw: $ty) -> Result<Self, AboveMax<$ty>> {
                    force_gate::<AtMostGate<$ty, MAX>>();
                    if (raw as i128) > MAX {
                        Err(AboveMax { value: raw })
                    } else {
                        Ok(Self::from_proven(raw))
                    }
                }
            }

            #[cfg(all(feature = "verus", verus_keep_ghost))]
            vstd::prelude::verus! {
                impl<const MAX: i128> Refined<$ty, AtMost<MAX>> {
                    /// Verified checked constructor for `AtMost<MAX>`.
                    #[inline]
                    #[allow(clippy::cast_lossless)]
                    pub fn const_try_new(raw: $ty) -> (out: Result<Self, AboveMax<$ty>>)
                        ensures
                            out matches Ok(v) ==> (
                                v.spec_inner() == raw
                                && (raw as int) <= (MAX as int)
                            ),
                            out matches Err(_) ==> (raw as int) > (MAX as int),
                    {
                        force_gate::<AtMostGate<$ty, MAX>>();
                        if (raw as i128) > MAX {
                            Err(AboveMax { value: raw })
                        } else {
                            Ok(Self::from_proven(raw))
                        }
                    }
                }
            }
        )*
    };
}

impl_numeric_const_ctors!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod refined {
        pub(super) mod duration {
            pub(super) mod duration_in_range {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationInRange, RangeError};

                    type Window = Refined<Duration, DurationInRange<250_000_000, 30_000_000_000>>;

                    #[test]
                    fn accepts_bounds_and_interior_and_rejects_outside() {
                        const CONST_OK: Result<Window, RangeError<Duration>> =
                            Window::const_try_new(Duration::from_secs(1));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(1));

                        let d_min = Duration::from_millis(250);
                        let d_max = Duration::from_secs(30);
                        let d_low = Duration::from_millis(249);
                        let d_high = Duration::from_secs(31);

                        assert_eq!(*Window::const_try_new(d_min).unwrap().as_inner(), d_min);
                        assert_eq!(*Window::const_try_new(d_max).unwrap().as_inner(), d_max);
                        assert_eq!(
                            Window::const_try_new(d_low),
                            Err(RangeError::BelowMin { value: d_low })
                        );
                        assert_eq!(
                            Window::const_try_new(d_high),
                            Err(RangeError::AboveMax { value: d_high })
                        );
                    }
                }
            }

            pub(super) mod duration_at_least {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{BelowMin, DurationAtLeast};

                    type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;

                    #[test]
                    fn accepts_at_or_above_min_and_rejects_below() {
                        const CONST_OK: Result<MinDelay, BelowMin<Duration>> =
                            MinDelay::const_try_new(Duration::from_secs(1));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(1));

                        let low = Duration::from_millis(999);
                        let above = Duration::from_secs(5);
                        assert_eq!(MinDelay::const_try_new(low), Err(BelowMin { value: low }));
                        assert_eq!(*MinDelay::const_try_new(above).unwrap().as_inner(), above);
                    }
                }
            }

            pub(super) mod duration_at_most {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use crate::kernel::Refined;
                    use crate::primitive::{AboveMax, DurationAtMost};

                    type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

                    #[test]
                    fn accepts_at_or_below_max_and_rejects_above() {
                        const CONST_OK: Result<MaxDelay, AboveMax<Duration>> =
                            MaxDelay::const_try_new(Duration::from_secs(5));
                        assert_eq!(*CONST_OK.unwrap().as_inner(), Duration::from_secs(5));

                        let below = Duration::from_secs(1);
                        let high = Duration::new(5, 1);
                        assert_eq!(*MaxDelay::const_try_new(below).unwrap().as_inner(), below);
                        assert_eq!(MaxDelay::const_try_new(high), Err(AboveMax { value: high }));
                    }
                }
            }
        }

        pub(super) mod usize {
            pub(super) mod index_below {
                pub(super) mod const_try_new {
                    use crate::kernel::Refined;
                    use crate::primitive::{IndexBelow, IndexOutOfRange};

                    type Idx4 = Refined<core::primitive::usize, IndexBelow<4>>;

                    #[test]
                    fn accepts_in_bounds_and_rejects_at_or_above_n() {
                        const CONST_OK: Result<Idx4, IndexOutOfRange> = Idx4::const_try_new(0);
                        assert_eq!(*CONST_OK.unwrap().as_inner(), 0);
                        assert_eq!(*Idx4::const_try_new(3).unwrap().as_inner(), 3);
                        assert_eq!(Idx4::const_try_new(4), Err(IndexOutOfRange { value: 4 }));
                        assert_eq!(Idx4::const_try_new(99), Err(IndexOutOfRange { value: 99 }));
                    }
                }

                pub(super) mod checked_sub {
                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx8 = Refined<core::primitive::usize, IndexBelow<8>>;

                    #[test]
                    fn subtracts_within_bounds_and_returns_none_on_underflow() {
                        const SUB_OK: Option<Idx8> = match Idx8::const_try_new(5) {
                            Ok(v) => v.checked_sub(3),
                            Err(_) => None,
                        };
                        assert_eq!(*SUB_OK.unwrap().as_inner(), 2);

                        let idx = Idx8::const_try_new(5).unwrap();
                        assert_eq!(*idx.checked_sub(5).unwrap().as_inner(), 0);
                        assert_eq!(idx.checked_sub(6), None);
                        assert_eq!(idx.checked_sub(core::primitive::usize::MAX), None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod refined {
        pub(super) mod duration {
            pub(super) mod duration_in_range {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{DurationInRange, RangeError};

                    const MIN: u128 = 1_000_000_000;
                    const MAX: u128 = 10_000_000_000;
                    type Window = Refined<Duration, DurationInRange<MIN, MAX>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_below_inside_and_above_nanos(
                            low_ns in 0_u64..=999_999_999_u64,
                            in_ns in 1_000_000_000_u64..=10_000_000_000_u64,
                            high_ns in 10_000_000_001_u64..=60_000_000_000_u64,
                        ) {
                            let low = Duration::from_nanos(low_ns);
                            let mid = Duration::from_nanos(in_ns);
                            let high = Duration::from_nanos(high_ns);

                            prop_assert_eq!(
                                *Window::const_try_new(Duration::from_nanos(1_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(1_000_000_000)
                            );
                            prop_assert_eq!(
                                *Window::const_try_new(Duration::from_nanos(10_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(10_000_000_000)
                            );
                            prop_assert_eq!(
                                Window::const_try_new(low),
                                Err(RangeError::BelowMin { value: low })
                            );
                            prop_assert_eq!(*Window::const_try_new(mid).unwrap().as_inner(), mid);
                            prop_assert_eq!(
                                Window::const_try_new(high),
                                Err(RangeError::AboveMax { value: high })
                            );
                        }
                    }
                }
            }

            pub(super) mod duration_at_least {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{BelowMin, DurationAtLeast};

                    type MinDelay = Refined<Duration, DurationAtLeast<1_000_000_000>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_durations_at_min_nanos(
                            low_ns in 0_u64..=999_999_999_u64,
                            ok_ns in 1_000_000_000_u64..=60_000_000_000_u64,
                        ) {
                            let low = Duration::from_nanos(low_ns);
                            let ok = Duration::from_nanos(ok_ns);

                            prop_assert_eq!(
                                *MinDelay::const_try_new(Duration::from_nanos(1_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(1_000_000_000)
                            );
                            prop_assert_eq!(
                                MinDelay::const_try_new(low),
                                Err(BelowMin { value: low })
                            );
                            prop_assert_eq!(*MinDelay::const_try_new(ok).unwrap().as_inner(), ok);
                        }
                    }
                }
            }

            pub(super) mod duration_at_most {
                pub(super) mod const_try_new {
                    use core::time::Duration;

                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{AboveMax, DurationAtMost};

                    type MaxDelay = Refined<Duration, DurationAtMost<5_000_000_000>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn partitions_durations_at_max_nanos(
                            ok_ns in 0_u64..=5_000_000_000_u64,
                            high_ns in 5_000_000_001_u64..=60_000_000_000_u64,
                        ) {
                            let ok = Duration::from_nanos(ok_ns);
                            let high = Duration::from_nanos(high_ns);

                            prop_assert_eq!(
                                *MaxDelay::const_try_new(Duration::from_nanos(5_000_000_000))
                                    .unwrap()
                                    .as_inner(),
                                Duration::from_nanos(5_000_000_000)
                            );
                            prop_assert_eq!(*MaxDelay::const_try_new(ok).unwrap().as_inner(), ok);
                            prop_assert_eq!(
                                MaxDelay::const_try_new(high),
                                Err(AboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }

        pub(super) mod usize {
            pub(super) mod index_below {
                pub(super) mod const_try_new {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::{IndexBelow, IndexOutOfRange};

                    type Idx16 = Refined<core::primitive::usize, IndexBelow<16>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_below_n_and_rejects_at_or_above_n(
                            ok in 0_usize..16_usize,
                            bad in 16_usize..=10_000_usize,
                        ) {
                            prop_assert_eq!(*Idx16::const_try_new(15).unwrap().as_inner(), 15);
                            prop_assert_eq!(
                                Idx16::const_try_new(16),
                                Err(IndexOutOfRange { value: 16 })
                            );
                            prop_assert_eq!(*Idx16::const_try_new(ok).unwrap().as_inner(), ok);
                            prop_assert_eq!(
                                Idx16::const_try_new(bad),
                                Err(IndexOutOfRange { value: bad })
                            );
                        }
                    }
                }

                pub(super) mod checked_sub {
                    use proptest::prelude::*;

                    use crate::kernel::Refined;
                    use crate::primitive::IndexBelow;

                    type Idx32 = Refined<core::primitive::usize, IndexBelow<32>>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn agrees_with_usize_checked_sub_for_valid_and_underflow(
                            val in 0_usize..32_usize,
                            extra in 1_usize..=64_usize,
                        ) {
                            let idx = Idx32::const_try_new(val).unwrap();
                            let ok_rhs = val / 2;
                            let ok_res = idx.checked_sub(ok_rhs);
                            prop_assert_eq!(ok_res.map(Refined::into_inner), val.checked_sub(ok_rhs));

                            let underflow_rhs = val + extra;
                            prop_assert_eq!(idx.checked_sub(underflow_rhs), None);
                        }
                    }
                }
            }
        }
    }
}
