//! Finite index predicate [`IndexBelow<N>`] admitting `0..N` with panic-free
//! fixed-array indexing.

use core::error::Error;
use core::fmt::{self, Display, Formatter};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Refined, force_gate};

/// Atomic error returned when an index is `>= N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IndexOutOfRange {
    /// Rejected index value.
    pub value: usize,
}

impl Display for IndexOutOfRange {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "index {} is out of range", self.value)
    }
}

impl Error for IndexOutOfRange {}

/// Compile-time gate rejecting `IndexBelow<0>`.
pub struct IndexGate<const N: usize>;

impl<const N: usize> Sealed for IndexGate<N> {}

impl<const N: usize> Gate for IndexGate<N> {
    const VALID: () = {
        assert!(N > 0, "IndexBelow<N>: N must be > 0");
    };
}

/// Finite index predicate admitting `0..N` (`N > 0`).
pub struct IndexBelow<const N: usize>;

impl<const N: usize> Predicate<usize> for IndexBelow<N> {
    type Error = IndexOutOfRange;

    #[inline]
    fn check(value: &usize) -> Result<(), Self::Error> {
        force_gate::<IndexGate<N>>();
        if *value < N { Ok(()) } else { Err(IndexOutOfRange { value: *value }) }
    }
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<const N: usize> Refined<usize, IndexBelow<N>> {
    /// Panic-free shared indexing into a fixed-size `[T; N]` array.
    #[inline]
    #[must_use]
    pub const fn get_from<'a, T>(&self, array: &'a [T; N]) -> &'a T {
        &array[*self.as_inner()]
    }

    /// Panic-free mutable indexing into a fixed-size `[T; N]` array.
    #[inline]
    #[must_use]
    pub const fn get_mut_from<'a, T>(&self, array: &'a mut [T; N]) -> &'a mut T {
        &mut array[*self.as_inner()]
    }

    /// Checked addition preserving the `0..N` bound.
    #[inline]
    #[must_use]
    pub const fn checked_add(self, rhs: usize) -> Option<Self> {
        match self.as_inner().checked_add(rhs) {
            Some(sum) => match Self::const_try_new(sum) {
                Ok(idx) => Some(idx),
                Err(_) => None,
            },
            None => None,
        }
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    impl<const N: usize> Refined<usize, IndexBelow<N>> {
        /// Verified panic-free shared indexing into a fixed-size `[T; N]` array.
        #[inline]
        #[must_use]
        pub fn get_from<'a, T>(&self, array: &'a [T; N]) -> (out: &'a T)
            requires
                (self.spec_inner() as int) < (N as int),
            ensures
                *out == array[self.spec_inner() as int],
        {
            let idx = *self.as_inner();
            &array[idx]
        }

        /// Verified checked addition preserving the `0..N` bound.
        #[inline]
        #[must_use]
        pub fn checked_add(self, rhs: usize) -> (out: Option<Self>)
            ensures
                out matches Some(v) ==> (
                    (v.spec_inner() as int) == (self.spec_inner() as int) + (rhs as int)
                    && (v.spec_inner() as int) < (N as int)
                ),
                out matches None ==> (self.spec_inner() as int) + (rhs as int) >= (N as int),
        {
            let cur = *self.as_inner();
            if rhs < N && cur < N - rhs {
                match Self::const_try_new(cur + rhs) {
                    Ok(idx) => Some(idx),
                    Err(_) => None,
                }
            } else {
                None
            }
        }
    }
}
