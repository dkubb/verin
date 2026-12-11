//! Sealed library-proved subtyping edges (`Implies`) for zero-cost weakening.

use core::marker::PhantomData;

use crate::kernel::sealed::{Sealed, SealedImplies};
use crate::kernel::{Gate, Implies};
use crate::primitive::{
    AtLeast, AtLeastGate, AtMost, AtMostGate, IndexBelow, IndexGate, Numeric, Within, WithinGate,
};

/// Compile-time gate proving `Within<A, B>` implies `Within<C, D>`.
pub struct WithinImpliesGate<T: Numeric, const A: i128, const B: i128, const C: i128, const D: i128>(
    PhantomData<fn() -> T>,
);

impl<T: Numeric, const A: i128, const B: i128, const C: i128, const D: i128> Sealed
    for WithinImpliesGate<T, A, B, C, D>
{
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128, const D: i128> Gate
    for WithinImpliesGate<T, A, B, C, D>
{
    const VALID: () = {
        let () = WithinGate::<T, A, B>::VALID;
        let () = WithinGate::<T, C, D>::VALID;
        assert!(
            C <= A,
            "cannot weaken Within<A, B> to Within<C, D>: target minimum C must be <= A"
        );
        assert!(
            B <= D,
            "cannot weaken Within<A, B> to Within<C, D>: target maximum D must be >= B"
        );
    };
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128, const D: i128>
    SealedImplies<T, Within<C, D>> for Within<A, B>
{
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128, const D: i128>
    Implies<T, Within<C, D>> for Within<A, B>
{
    type EdgeGate = WithinImpliesGate<T, A, B, C, D>;
}

/// Compile-time gate proving `Within<A, B>` implies `AtLeast<C>`.
pub struct WithinToAtLeastGate<T: Numeric, const A: i128, const B: i128, const C: i128>(
    PhantomData<fn() -> T>,
);

impl<T: Numeric, const A: i128, const B: i128, const C: i128> Sealed
    for WithinToAtLeastGate<T, A, B, C>
{
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128> Gate
    for WithinToAtLeastGate<T, A, B, C>
{
    const VALID: () = {
        let () = WithinGate::<T, A, B>::VALID;
        let () = AtLeastGate::<T, C>::VALID;
        assert!(C <= A, "cannot weaken Within<A, B> to AtLeast<C>: target minimum C must be <= A");
    };
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128> SealedImplies<T, AtLeast<C>>
    for Within<A, B>
{
}

impl<T: Numeric, const A: i128, const B: i128, const C: i128> Implies<T, AtLeast<C>>
    for Within<A, B>
{
    type EdgeGate = WithinToAtLeastGate<T, A, B, C>;
}

/// Compile-time gate proving `Within<A, B>` implies `AtMost<D>`.
pub struct WithinToAtMostGate<T: Numeric, const A: i128, const B: i128, const D: i128>(
    PhantomData<fn() -> T>,
);

impl<T: Numeric, const A: i128, const B: i128, const D: i128> Sealed
    for WithinToAtMostGate<T, A, B, D>
{
}

impl<T: Numeric, const A: i128, const B: i128, const D: i128> Gate
    for WithinToAtMostGate<T, A, B, D>
{
    const VALID: () = {
        let () = WithinGate::<T, A, B>::VALID;
        let () = AtMostGate::<T, D>::VALID;
        assert!(B <= D, "cannot weaken Within<A, B> to AtMost<D>: target maximum D must be >= B");
    };
}

impl<T: Numeric, const A: i128, const B: i128, const D: i128> SealedImplies<T, AtMost<D>>
    for Within<A, B>
{
}

impl<T: Numeric, const A: i128, const B: i128, const D: i128> Implies<T, AtMost<D>>
    for Within<A, B>
{
    type EdgeGate = WithinToAtMostGate<T, A, B, D>;
}

/// Compile-time gate proving `AtLeast<A>` implies `AtLeast<C>`.
pub struct AtLeastImpliesGate<T: Numeric, const A: i128, const C: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const A: i128, const C: i128> Sealed for AtLeastImpliesGate<T, A, C> {}

impl<T: Numeric, const A: i128, const C: i128> Gate for AtLeastImpliesGate<T, A, C> {
    const VALID: () = {
        let () = AtLeastGate::<T, A>::VALID;
        let () = AtLeastGate::<T, C>::VALID;
        assert!(C <= A, "cannot weaken AtLeast<A> to AtLeast<C>: target minimum C must be <= A");
    };
}

impl<T: Numeric, const A: i128, const C: i128> SealedImplies<T, AtLeast<C>> for AtLeast<A> {}

impl<T: Numeric, const A: i128, const C: i128> Implies<T, AtLeast<C>> for AtLeast<A> {
    type EdgeGate = AtLeastImpliesGate<T, A, C>;
}

/// Compile-time gate proving `AtMost<B>` implies `AtMost<D>`.
pub struct AtMostImpliesGate<T: Numeric, const B: i128, const D: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const B: i128, const D: i128> Sealed for AtMostImpliesGate<T, B, D> {}

impl<T: Numeric, const B: i128, const D: i128> Gate for AtMostImpliesGate<T, B, D> {
    const VALID: () = {
        let () = AtMostGate::<T, B>::VALID;
        let () = AtMostGate::<T, D>::VALID;
        assert!(B <= D, "cannot weaken AtMost<B> to AtMost<D>: target maximum D must be >= B");
    };
}

impl<T: Numeric, const B: i128, const D: i128> SealedImplies<T, AtMost<D>> for AtMost<B> {}

impl<T: Numeric, const B: i128, const D: i128> Implies<T, AtMost<D>> for AtMost<B> {
    type EdgeGate = AtMostImpliesGate<T, B, D>;
}

/// Compile-time gate proving `IndexBelow<N>` implies `IndexBelow<M>`.
pub struct IndexImpliesGate<const N: usize, const M: usize>;

impl<const N: usize, const M: usize> Sealed for IndexImpliesGate<N, M> {}

impl<const N: usize, const M: usize> Gate for IndexImpliesGate<N, M> {
    const VALID: () = {
        let () = IndexGate::<N>::VALID;
        let () = IndexGate::<M>::VALID;
        assert!(N <= M, "cannot weaken IndexBelow<N> to IndexBelow<M>: N must be <= M");
    };
}

impl<const N: usize, const M: usize> SealedImplies<usize, IndexBelow<M>> for IndexBelow<N> {}

impl<const N: usize, const M: usize> Implies<usize, IndexBelow<M>> for IndexBelow<N> {
    type EdgeGate = IndexImpliesGate<N, M>;
}
