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
