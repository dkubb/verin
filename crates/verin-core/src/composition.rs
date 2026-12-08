//! Pure predicate combinators (`And`, `Or`), normalizer chaining (`Chain`),
//! and disjoint error sum (`Either`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::{Normalize, Predicate};

/// Disjoint error sum returned by heterogeneous [`And<A, B>`] conjunctions.
///
/// Unlike monolithic error enums, `Either` contains strictly the two operand
/// error types with zero unreachable variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Either<L, R> {
    /// Failure produced by the left predicate.
    Left(L),
    /// Failure produced by the right predicate.
    Right(R),
}

impl<L: Display, R: Display> Display for Either<L, R> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Left(left) => Display::fmt(left, f),
            Self::Right(right) => Display::fmt(right, f),
        }
    }
}

impl<L: Error + 'static, R: Error + 'static> Error for Either<L, R> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Left(left) => Some(left),
            Self::Right(right) => Some(right),
        }
    }
}

/// Heterogeneous conjunction of two pure [`Predicate`]s.
///
/// Checks `A` first, then `B`. Because both operands are pure (`&T`), `And`
/// is itself a pure [`Predicate`] with no pipeline-ordering hazards and no
/// `ErrorLift` boilerplate.
pub struct And<A, B>(PhantomData<fn() -> (A, B)>);

impl<T: ?Sized, A: Predicate<T>, B: Predicate<T>> Predicate<T> for And<A, B> {
    type Error = Either<A::Error, B::Error>;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        A::check(value).map_err(Either::Left)?;
        B::check(value).map_err(Either::Right)?;
        Ok(())
    }
}

/// Disjunction of two pure [`Predicate`]s.
///
/// Succeeds if either `A` or `B` admits `value`; otherwise returns both
/// structured errors `(A::Error, B::Error)`.
pub struct Or<A, B>(PhantomData<fn() -> (A, B)>);

impl<T: ?Sized, A: Predicate<T>, B: Predicate<T>> Predicate<T> for Or<A, B> {
    type Error = (A::Error, B::Error);

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        match A::check(value) {
            Ok(()) => Ok(()),
            Err(err_a) => match B::check(value) {
                Ok(()) => Ok(()),
                Err(err_b) => Err((err_a, err_b)),
            },
        }
    }
}

/// Sequential composition of two ingress [`Normalize`] stages (`A` then `B`).
pub struct Chain<A, B>(PhantomData<fn() -> (A, B)>);

impl<T, A: Normalize<T>, B: Normalize<T>> Normalize<T> for Chain<A, B> {
    #[inline]
    fn normalize(raw: T) -> T {
        B::normalize(A::normalize(raw))
    }
}
