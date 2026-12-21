//! Sealed library-proved subtyping edges (`Implies`) for zero-cost weakening.

use core::marker::PhantomData;

use crate::kernel::sealed::{Sealed, SealedImplies};
use crate::kernel::{Gate, Implies};
use crate::primitive::{
    AtLeast, AtLeastGate, AtMost, AtMostGate, IndexBelow, IndexGate, Numeric, Within, WithinGate,
};

// A valid NonZero interval starting or ending at zero begins at 1 or ends at -1.
const fn endpoint(bound: i128, adjacent: i128, allows_zero: bool) -> i128 {
    if bound == 0 && !allows_zero { adjacent } else { bound }
}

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
            C <= endpoint(A, 1, T::ALLOWS_ZERO),
            "cannot weaken Within<A, B> to Within<C, D>: target minimum C must be <= the first source value"
        );
        assert!(
            endpoint(B, -1, T::ALLOWS_ZERO) <= D,
            "cannot weaken Within<A, B> to Within<C, D>: target maximum D must be >= the last source value"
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
        assert!(
            C <= endpoint(A, 1, T::ALLOWS_ZERO),
            "cannot weaken Within<A, B> to AtLeast<C>: target minimum C must be <= the first source value"
        );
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
        assert!(
            endpoint(B, -1, T::ALLOWS_ZERO) <= D,
            "cannot weaken Within<A, B> to AtMost<D>: target maximum D must be >= the last source value"
        );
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

/// Compile-time gate proving `Within<A, B>` implies `IndexBelow<M>` on `usize`.
pub struct WithinToIndexGate<const A: i128, const B: i128, const M: usize>;

impl<const A: i128, const B: i128, const M: usize> Sealed for WithinToIndexGate<A, B, M> {}

impl<const A: i128, const B: i128, const M: usize> Gate for WithinToIndexGate<A, B, M> {
    const VALID: () = {
        let () = WithinGate::<usize, A, B>::VALID;
        let () = IndexGate::<M>::VALID;
        assert!(B < M as i128, "cannot weaken Within<A, B> to IndexBelow<M>: B must be < M");
    };
}

impl<const A: i128, const B: i128, const M: usize> SealedImplies<usize, IndexBelow<M>>
    for Within<A, B>
{
}

impl<const A: i128, const B: i128, const M: usize> Implies<usize, IndexBelow<M>> for Within<A, B> {
    type EdgeGate = WithinToIndexGate<A, B, M>;
}

/// Compile-time gate proving `AtLeast<A>` implies `AtLeast<C>`.
pub struct AtLeastImpliesGate<T: Numeric, const A: i128, const C: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const A: i128, const C: i128> Sealed for AtLeastImpliesGate<T, A, C> {}

impl<T: Numeric, const A: i128, const C: i128> Gate for AtLeastImpliesGate<T, A, C> {
    const VALID: () = {
        let () = AtLeastGate::<T, A>::VALID;
        let () = AtLeastGate::<T, C>::VALID;
        assert!(
            C <= endpoint(A, 1, T::ALLOWS_ZERO),
            "cannot weaken AtLeast<A> to AtLeast<C>: target minimum C must be <= the first source value"
        );
    };
}

impl<T: Numeric, const A: i128, const C: i128> SealedImplies<T, AtLeast<C>> for AtLeast<A> {}

impl<T: Numeric, const A: i128, const C: i128> Implies<T, AtLeast<C>> for AtLeast<A> {
    type EdgeGate = AtLeastImpliesGate<T, A, C>;
}

/// Compile-time gate proving `AtLeast<A>` implies `Within<C, D>`.
pub struct AtLeastToWithinGate<T: Numeric, const A: i128, const C: i128, const D: i128>(
    PhantomData<fn() -> T>,
);

impl<T: Numeric, const A: i128, const C: i128, const D: i128> Sealed
    for AtLeastToWithinGate<T, A, C, D>
{
}

impl<T: Numeric, const A: i128, const C: i128, const D: i128> Gate
    for AtLeastToWithinGate<T, A, C, D>
{
    const VALID: () = {
        let () = AtLeastGate::<T, A>::VALID;
        let () = WithinGate::<T, C, D>::VALID;
        assert!(
            C <= endpoint(A, 1, T::ALLOWS_ZERO),
            "cannot weaken AtLeast<A> to Within<C, D>: target minimum C must be <= the first source value"
        );
        assert!(
            T::MAX_I128 <= D,
            "cannot weaken AtLeast<A> to Within<C, D>: target maximum D must cover T::MAX"
        );
    };
}

impl<T: Numeric, const A: i128, const C: i128, const D: i128> SealedImplies<T, Within<C, D>>
    for AtLeast<A>
{
}

impl<T: Numeric, const A: i128, const C: i128, const D: i128> Implies<T, Within<C, D>>
    for AtLeast<A>
{
    type EdgeGate = AtLeastToWithinGate<T, A, C, D>;
}

/// Compile-time gate proving `AtLeast<A>` implies `AtMost<D>`.
pub struct AtLeastToAtMostGate<T: Numeric, const A: i128, const D: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const A: i128, const D: i128> Sealed for AtLeastToAtMostGate<T, A, D> {}

impl<T: Numeric, const A: i128, const D: i128> Gate for AtLeastToAtMostGate<T, A, D> {
    const VALID: () = {
        let () = AtLeastGate::<T, A>::VALID;
        let () = AtMostGate::<T, D>::VALID;
        assert!(
            T::MAX_I128 <= D,
            "cannot weaken AtLeast<A> to AtMost<D>: target maximum D must cover T::MAX"
        );
    };
}

impl<T: Numeric, const A: i128, const D: i128> SealedImplies<T, AtMost<D>> for AtLeast<A> {}

impl<T: Numeric, const A: i128, const D: i128> Implies<T, AtMost<D>> for AtLeast<A> {
    type EdgeGate = AtLeastToAtMostGate<T, A, D>;
}

/// Compile-time gate proving `AtMost<B>` implies `AtMost<D>`.
pub struct AtMostImpliesGate<T: Numeric, const B: i128, const D: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const B: i128, const D: i128> Sealed for AtMostImpliesGate<T, B, D> {}

impl<T: Numeric, const B: i128, const D: i128> Gate for AtMostImpliesGate<T, B, D> {
    const VALID: () = {
        let () = AtMostGate::<T, B>::VALID;
        let () = AtMostGate::<T, D>::VALID;
        assert!(
            endpoint(B, -1, T::ALLOWS_ZERO) <= D,
            "cannot weaken AtMost<B> to AtMost<D>: target maximum D must be >= the last source value"
        );
    };
}

impl<T: Numeric, const B: i128, const D: i128> SealedImplies<T, AtMost<D>> for AtMost<B> {}

impl<T: Numeric, const B: i128, const D: i128> Implies<T, AtMost<D>> for AtMost<B> {
    type EdgeGate = AtMostImpliesGate<T, B, D>;
}

/// Compile-time gate proving `AtMost<B>` implies `AtLeast<C>`.
pub struct AtMostToAtLeastGate<T: Numeric, const B: i128, const C: i128>(PhantomData<fn() -> T>);

impl<T: Numeric, const B: i128, const C: i128> Sealed for AtMostToAtLeastGate<T, B, C> {}

impl<T: Numeric, const B: i128, const C: i128> Gate for AtMostToAtLeastGate<T, B, C> {
    const VALID: () = {
        let () = AtMostGate::<T, B>::VALID;
        let () = AtLeastGate::<T, C>::VALID;
        assert!(
            C <= T::MIN_I128,
            "cannot weaken AtMost<B> to AtLeast<C>: target minimum C must cover T::MIN"
        );
    };
}

impl<T: Numeric, const B: i128, const C: i128> SealedImplies<T, AtLeast<C>> for AtMost<B> {}

impl<T: Numeric, const B: i128, const C: i128> Implies<T, AtLeast<C>> for AtMost<B> {
    type EdgeGate = AtMostToAtLeastGate<T, B, C>;
}

/// Compile-time gate proving `AtMost<B>` implies `Within<C, D>`.
pub struct AtMostToWithinGate<T: Numeric, const B: i128, const C: i128, const D: i128>(
    PhantomData<fn() -> T>,
);

impl<T: Numeric, const B: i128, const C: i128, const D: i128> Sealed
    for AtMostToWithinGate<T, B, C, D>
{
}

impl<T: Numeric, const B: i128, const C: i128, const D: i128> Gate
    for AtMostToWithinGate<T, B, C, D>
{
    const VALID: () = {
        let () = AtMostGate::<T, B>::VALID;
        let () = WithinGate::<T, C, D>::VALID;
        assert!(
            C <= T::MIN_I128,
            "cannot weaken AtMost<B> to Within<C, D>: target minimum C must cover T::MIN"
        );
        assert!(
            endpoint(B, -1, T::ALLOWS_ZERO) <= D,
            "cannot weaken AtMost<B> to Within<C, D>: target maximum D must be >= the last source value"
        );
    };
}

impl<T: Numeric, const B: i128, const C: i128, const D: i128> SealedImplies<T, Within<C, D>>
    for AtMost<B>
{
}

impl<T: Numeric, const B: i128, const C: i128, const D: i128> Implies<T, Within<C, D>>
    for AtMost<B>
{
    type EdgeGate = AtMostToWithinGate<T, B, C, D>;
}

/// Compile-time gate proving `AtMost<B>` implies `IndexBelow<M>` on `usize`.
pub struct AtMostToIndexGate<const B: i128, const M: usize>;

impl<const B: i128, const M: usize> Sealed for AtMostToIndexGate<B, M> {}

impl<const B: i128, const M: usize> Gate for AtMostToIndexGate<B, M> {
    const VALID: () = {
        let () = AtMostGate::<usize, B>::VALID;
        let () = IndexGate::<M>::VALID;
        assert!(B < M as i128, "cannot weaken AtMost<B> to IndexBelow<M>: B must be < M");
    };
}

impl<const B: i128, const M: usize> SealedImplies<usize, IndexBelow<M>> for AtMost<B> {}

impl<const B: i128, const M: usize> Implies<usize, IndexBelow<M>> for AtMost<B> {
    type EdgeGate = AtMostToIndexGate<B, M>;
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

/// Compile-time gate proving `IndexBelow<N>` implies `AtMost<D>` on `usize`.
pub struct IndexToAtMostGate<const N: usize, const D: i128>;

impl<const N: usize, const D: i128> Sealed for IndexToAtMostGate<N, D> {}

impl<const N: usize, const D: i128> Gate for IndexToAtMostGate<N, D> {
    const VALID: () = {
        let () = IndexGate::<N>::VALID;
        let () = AtMostGate::<usize, D>::VALID;
        assert!(
            (N as i128) - 1 <= D,
            "cannot weaken IndexBelow<N> to AtMost<D>: target maximum D must be >= N - 1"
        );
    };
}

impl<const N: usize, const D: i128> SealedImplies<usize, AtMost<D>> for IndexBelow<N> {}

impl<const N: usize, const D: i128> Implies<usize, AtMost<D>> for IndexBelow<N> {
    type EdgeGate = IndexToAtMostGate<N, D>;
}

/// Compile-time gate proving `IndexBelow<N>` implies `AtLeast<C>` on `usize`.
pub struct IndexToAtLeastGate<const N: usize, const C: i128>;

impl<const N: usize, const C: i128> Sealed for IndexToAtLeastGate<N, C> {}

impl<const N: usize, const C: i128> Gate for IndexToAtLeastGate<N, C> {
    const VALID: () = {
        let () = IndexGate::<N>::VALID;
        let () = AtLeastGate::<usize, C>::VALID;
        assert!(C <= 0, "cannot weaken IndexBelow<N> to AtLeast<C>: target minimum C must be <= 0");
    };
}

impl<const N: usize, const C: i128> SealedImplies<usize, AtLeast<C>> for IndexBelow<N> {}

impl<const N: usize, const C: i128> Implies<usize, AtLeast<C>> for IndexBelow<N> {
    type EdgeGate = IndexToAtLeastGate<N, C>;
}

/// Compile-time gate proving `IndexBelow<N>` implies `Within<C, D>` on `usize`.
pub struct IndexToWithinGate<const N: usize, const C: i128, const D: i128>;

impl<const N: usize, const C: i128, const D: i128> Sealed for IndexToWithinGate<N, C, D> {}

impl<const N: usize, const C: i128, const D: i128> Gate for IndexToWithinGate<N, C, D> {
    const VALID: () = {
        let () = IndexGate::<N>::VALID;
        let () = WithinGate::<usize, C, D>::VALID;
        assert!(
            C <= 0,
            "cannot weaken IndexBelow<N> to Within<C, D>: target minimum C must be <= 0"
        );
        assert!(
            (N as i128) - 1 <= D,
            "cannot weaken IndexBelow<N> to Within<C, D>: target maximum D must be >= N - 1"
        );
    };
}

impl<const N: usize, const C: i128, const D: i128> SealedImplies<usize, Within<C, D>>
    for IndexBelow<N>
{
}

impl<const N: usize, const C: i128, const D: i128> Implies<usize, Within<C, D>> for IndexBelow<N> {
    type EdgeGate = IndexToWithinGate<N, C, D>;
}

#[cfg(test)]
fn check_endpoints(bound: i8) {
    use core::num::NonZeroI8;

    let values = (i8::MIN..=i8::MAX).filter(|&v| NonZeroI8::new(v).is_some());
    let n = i128::from(bound);
    assert_eq!(
        Some(endpoint(n, 1, NonZeroI8::ALLOWS_ZERO)),
        values.clone().find(|&v| v >= bound).map(i128::from)
    );
    assert_eq!(
        Some(endpoint(n, -1, NonZeroI8::ALLOWS_ZERO)),
        values.rev().find(|&v| v <= bound).map(i128::from)
    );
    assert_eq!(endpoint(n, 1, i8::ALLOWS_ZERO), n);
    assert_eq!(endpoint(n, -1, i8::ALLOWS_ZERO), n);
}

#[cfg(test)]
mod tests {
    mod weaken {
        #[test]
        fn includes_zero_only_for_plain_integers() {
            (i8::MIN..=i8::MAX).for_each(super::super::check_endpoints);
        }
    }
}

#[cfg(test)]
mod proptests {
    mod weaken {
        use proptest::test_runner::{Config, TestRunner};

        #[test]
        #[allow(clippy::unwrap_used)]
        fn endpoints_match_carrier_values() {
            let mut runner = TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&proptest::prelude::any::<i8>(), |bound| {
                    super::super::check_endpoints(0);
                    super::super::check_endpoints(bound);
                    Ok(())
                })
                .unwrap();
        }
    }
}
