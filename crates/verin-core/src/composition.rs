//! Pure predicate combinators (`And`, `Or`), normalizer chaining (`Chain`),
//! and disjoint error sum (`Either`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Normalize, Predicate};

/// Disjoint error sum returned by heterogeneous [`And<A, B>`] conjunctions.
///
/// Holds the error of the operand that failed. See [`And`] for cases where one
/// variant is unreachable because the left operand implies the right.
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
/// Evaluates `A` first, then `B` if `A` succeeds. Both operands must be pure as
/// required by [`Predicate`]; operand order determines which error is returned
/// when a value violates both.
///
/// When every value accepted by `A` is also accepted by `B`, `Either::Right` is
/// unreachable. In the example below, placing the wider predicate first makes
/// both error variants reachable. That does not hold in general: when `A`
/// accepts every value, as `AtMost<255>` does for `u8`, `Either::Left` is
/// unreachable whatever `B` is.
///
/// ```
/// use verin_core::kernel::Predicate;
/// use verin_core::{And, AtMost, Either, Within};
///
/// fn counts<A: Predicate<u8>, B: Predicate<u8>>() -> (usize, usize, usize) {
///     let (mut accepted, mut left, mut right) = (0, 0, 0);
///     for value in 0..=u8::MAX {
///         match And::<A, B>::check(&value) {
///             Ok(()) => accepted += 1,
///             Err(Either::Left(_)) => left += 1,
///             Err(Either::Right(_)) => right += 1,
///         }
///     }
///     (accepted, left, right)
/// }
///
/// type Narrow = Within<10, 100>;
/// type Wide = AtMost<150>;
/// type Overlap = AtMost<80>;
/// type Total = AtMost<255>;
/// assert_eq!(counts::<Narrow, Wide>(), (91, 165, 0));
/// assert_eq!(counts::<Wide, Narrow>(), (91, 105, 60));
/// assert_eq!(counts::<Narrow, Overlap>(), (71, 165, 20));
/// assert_eq!(counts::<Overlap, Narrow>(), (71, 175, 10));
/// assert_eq!(counts::<Total, Narrow>(), (91, 0, 165));
/// ```
pub struct And<A, B>(PhantomData<fn() -> (A, B)>);

impl<A, B> Sealed for And<A, B> {}

impl<T: ?Sized, A: Predicate<T>, B: Predicate<T>> Predicate<T> for And<A, B> {
    type Error = Either<A::Error, B::Error>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        A::__VERIN_REFINED_BOUNDARY_FLAGS | B::__VERIN_REFINED_BOUNDARY_FLAGS;
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 =
        A::__VERIN_STR_RULE_REFINED_FLAGS | B::__VERIN_STR_RULE_REFINED_FLAGS;
    const __VERIN_PRESERVES_RAW_CARRIER: bool =
        A::__VERIN_PRESERVES_RAW_CARRIER || B::__VERIN_PRESERVES_RAW_CARRIER;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        A::check(value).map_err(Either::Left)?;
        B::check(value).map_err(Either::Right)?;
        Ok(())
    }

    #[inline]
    fn __check_vec_len_before_push(existing: &T, existing_len: usize) -> Result<(), Self::Error> {
        A::__check_vec_len_before_push(existing, existing_len).map_err(Either::Left)?;
        // `Vec::push` panics at `usize::MAX`, so let `B` reject before pushing.
        // At smaller lengths `B` still runs after `A` inspects the pushed item.
        if existing_len == usize::MAX {
            return B::__check_vec_len_before_push(existing, existing_len).map_err(Either::Right);
        }
        Ok(())
    }

    #[inline]
    fn __check_after_push(value: &T) -> Result<(), Self::Error> {
        A::__check_after_push(value).map_err(Either::Left)?;
        B::__check_after_push(value).map_err(Either::Right)?;
        Ok(())
    }
}

/// Conjunctive error pair returned when both branches of [`Or<A, B>`] fail.
///
/// Preserves both branch errors as public fields `.0` and `.1` while
/// implementing [`Display`] and [`Error`] so disjunction predicates compose
/// with `?`, normalized string deserializers, and `#[verin::domain(predicate(...))]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OrError<L, R>(pub L, pub R);

impl<L: Display, R: Display> Display for OrError<L, R> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "neither alternative matched: {}; and {}", self.0, self.1)
    }
}

impl<L: Error + 'static, R: Error + 'static> Error for OrError<L, R> {}

/// Disjunction of two pure [`Predicate`]s.
///
/// Succeeds if either `A` or `B` admits `value`; otherwise returns both
/// structured errors wrapped in [`OrError`].
pub struct Or<A, B>(PhantomData<fn() -> (A, B)>);

impl<T: ?Sized, A: Predicate<T>, B: Predicate<T>> Predicate<T> for Or<A, B> {
    type Error = OrError<A::Error, B::Error>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SERDE
        | crate::kernel::VALUE_FLAG_NO_PROPTEST
        | crate::kernel::VALUE_FLAG_NO_SCHEMARS;
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = A::__VERIN_STR_RULE_REFINED_FLAGS
        | B::__VERIN_STR_RULE_REFINED_FLAGS
        | crate::kernel::VALUE_FLAG_NO_PROPTEST;
    const __VERIN_PRESERVES_RAW_CARRIER: bool =
        A::__VERIN_PRESERVES_RAW_CARRIER || B::__VERIN_PRESERVES_RAW_CARRIER;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        match A::check(value) {
            Ok(()) => Ok(()),
            Err(err_a) => match B::check(value) {
                Ok(()) => Ok(()),
                Err(err_b) => Err(OrError(err_a, err_b)),
            },
        }
    }

    // Reject before pushing only when both alternatives refuse the existing vector.
    #[inline]
    fn __check_vec_len_before_push(existing: &T, existing_len: usize) -> Result<(), Self::Error> {
        A::__check_vec_len_before_push(existing, existing_len).or_else(|err_a| {
            B::__check_vec_len_before_push(existing, existing_len)
                .map_err(|err_b| OrError(err_a, err_b))
        })
    }
}

/// Marker trait certifying that sequentially composing ingress normalizer
/// `Self` followed by `B` yields an idempotent [`Chain<Self, B>`]
/// (`B(Self(B(Self(x)))) == B(Self(x))` for all `x: T`).
///
/// Intentionally **not** implemented for non-idempotent Unicode compositions
/// such as `Chain<NormalizeNfc, ToAsciiLowercase>` (`"H\u{0331}"`),
/// `Chain<NormalizeNfc, ToAsciiUppercase>` (`"i\u{0307}"`), or
/// `Chain<ToAsciiLowercase, NormalizeNfc>` (`"\u{212a}"`).
#[diagnostic::on_unimplemented(
    message = "chaining `{Self}` before `{B}` is not certified idempotent (`verin::IdempotentChain<{T}, {B}>`)",
    label = "`Chain<A, B>` requires `A: IdempotentChain<T, B>` so `normalize(normalize(x)) == normalize(x)` holds",
    note = "Unicode NFC + ASCII case-folding compositions (such as `Chain<NormalizeNfc, ToAsciiLowercase>`) change on a second pass for concrete Unicode inputs (e.g. H+U+0331, i+U+0307, U+212A); implement `IdempotentChain` only when idempotence is proved"
)]
pub trait IdempotentChain<T, B: Normalize<T>>: Normalize<T> {}

/// Sequential composition of two ingress [`Normalize`] stages (`A` then `B`).
///
/// `verin` certifies selected pairs of built-in string stages:
///
/// ```
/// use verin_core::Chain;
/// use verin_core::kernel::Normalize;
/// use verin_core::primitive::{ToAsciiUppercase, Trim};
///
/// type Code = Chain<Trim, ToAsciiUppercase>;
/// assert_eq!(Code::normalize(" ab ".to_owned()), "AB");
/// ```
///
/// Nested `Chain<Chain<...>, ...>` compositions are not automatically
/// certified even when idempotent:
///
/// ```compile_fail,E0277
/// use verin_core::Chain;
/// use verin_core::kernel::Normalize;
/// use verin_core::primitive::{ToAsciiUppercase, Trim, TrimAscii};
///
/// type Code = Chain<Chain<TrimAscii, Trim>, ToAsciiUppercase>;
/// let _ = <Code as Normalize<String>>::normalize(String::new());
/// ```
///
/// Drop any stage already subsumed by another (`Trim` subsumes `TrimAscii`), or
/// write a single custom idempotent [`Normalize`] implementation that applies
/// all stages:
///
/// ```
/// use verin_core::kernel::Normalize;
/// use verin_core::primitive::{ToAsciiUppercase, Trim, TrimAscii};
///
/// struct Code;
///
/// impl Normalize<String> for Code {
///     fn normalize(raw: String) -> String {
///         ToAsciiUppercase::normalize(Trim::normalize(TrimAscii::normalize(raw)))
///     }
/// }
///
/// assert_eq!(Code::normalize(" ab ".to_owned()), "AB");
/// ```
pub struct Chain<A, B>(PhantomData<fn() -> (A, B)>);

impl<T, A: IdempotentChain<T, B>, B: Normalize<T>> Normalize<T> for Chain<A, B> {
    #[inline]
    fn normalize(raw: T) -> T {
        B::normalize(A::normalize(raw))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod try_push {
        use crate::{
            And, Distinct, DuplicateError, Either, LenError, LenItems, Or, OrError, Predicate,
            Refined,
        };
        use alloc::vec;
        use alloc::vec::Vec;

        #[test]
        fn reports_first_failure_and_rolls_back() {
            type Full = And<Distinct, LenItems<1, 1>>;
            type Reversed = And<LenItems<1, 1>, Distinct>;
            let mut full = Refined::<Vec<u8>, Full>::try_new(vec![7]).unwrap();
            let mut reversed = Refined::<Vec<u8>, Reversed>::try_new(vec![7]).unwrap();
            let mut room =
                Refined::<Vec<u8>, And<Distinct, LenItems<1, 2>>>::try_new(vec![7]).unwrap();
            let duplicate = DuplicateError { index: 1 };
            let length = LenError { actual: 2 };
            assert_eq!(Full::check(&vec![7_u8, 7]), Err(Either::Left(duplicate)));
            assert_eq!(full.try_push(7), Err(Either::Left(duplicate)));
            assert_eq!(full.as_inner(), &[7]);
            assert_eq!(reversed.try_push(7), Err(Either::Left(length)));
            assert_eq!(reversed.as_inner(), &[7]);
            assert_eq!(full.try_push(8), Err(Either::Right(length)));
            assert_eq!(full.as_inner(), &[7]);
            assert_eq!(room.try_push(7), Err(Either::Left(duplicate)));
            assert_eq!(room.as_inner(), &[7]);
            room.try_push(8).unwrap();
            assert_eq!(room.as_inner(), &[7, 8]);
        }

        /// Accepts every vector, rejecting a pre-push check only at length `N`.
        struct NoPushAt<const N: usize>;

        impl<T, const N: usize> Predicate<Vec<T>> for NoPushAt<N> {
            type Error = usize;

            fn check(_: &Vec<T>) -> Result<(), usize> {
                Ok(())
            }

            fn __check_vec_len_before_push(_: &Vec<T>, existing_len: usize) -> Result<(), usize> {
                if existing_len == N { Err(existing_len) } else { Ok(()) }
            }
        }

        #[test]
        fn checks_second_predicate_before_push_at_usize_max() {
            use crate::primitive::{
                Distinct, DistinctBy, DistinctChecker, DuplicateError, check_distinct_by,
            };

            struct UnitKey;
            impl DistinctChecker<()> for UnitKey {
                fn check_distinct(items: &[()]) -> Result<(), DuplicateError> {
                    check_distinct_by(items, |item| item)
                }
            }

            type Rule = And<NoPushAt<2>, LenItems<0, { usize::MAX }>>;
            type Full = LenItems<0, { usize::MAX }>;
            let push = |len| {
                let mut items = Refined::<Vec<()>, Rule>::try_new(vec![(); len]).unwrap();
                let result = items.try_push(());
                (result, items.as_inner().len())
            };
            let full = LenError { actual: usize::MAX };
            let dup = DuplicateError { index: 1 };

            assert_eq!(push(1), (Ok(()), 2));
            assert_eq!(push(2), (Err(Either::Left(2)), 2));
            assert_eq!(push(usize::MAX), (Err(Either::Right(full)), usize::MAX));

            let mut or_left =
                Refined::<Vec<()>, Or<Full, Distinct>>::try_new(vec![(); usize::MAX]).unwrap();
            assert_eq!(or_left.try_push(()), Err(OrError(full, dup)));
            assert_eq!(or_left.as_inner().len(), usize::MAX);

            let mut or_right =
                Refined::<Vec<()>, Or<Distinct, Full>>::try_new(vec![(); usize::MAX]).unwrap();
            assert_eq!(or_right.try_push(()), Err(OrError(dup, full)));
            assert_eq!(or_right.as_inner().len(), usize::MAX);

            let mut or_by_left =
                Refined::<Vec<()>, Or<Full, DistinctBy<UnitKey>>>::try_new(vec![(); usize::MAX])
                    .unwrap();
            assert_eq!(or_by_left.try_push(()), Err(OrError(full, dup)));
            assert_eq!(or_by_left.as_inner().len(), usize::MAX);

            let mut or_by_right =
                Refined::<Vec<()>, Or<DistinctBy<UnitKey>, Full>>::try_new(vec![(); usize::MAX])
                    .unwrap();
            assert_eq!(or_by_right.try_push(()), Err(OrError(dup, full)));
            assert_eq!(or_by_right.as_inner().len(), usize::MAX);

            let mut small_by =
                Refined::<Vec<()>, Or<LenItems<0, 2>, DistinctBy<UnitKey>>>::try_new(vec![()])
                    .unwrap();
            assert_eq!(small_by.try_push(()), Ok(()));
            assert_eq!(small_by.as_inner().len(), 2);
        }

        #[test]
        fn pushes_unless_both_alternatives_refuse_the_length() {
            type Pairs = Or<LenItems<1, 2>, LenItems<4, 4>>;
            type Swapped = Or<LenItems<4, 4>, LenItems<1, 2>>;
            let mut items = Refined::<Vec<u8>, Pairs>::try_new(vec![7]).unwrap();
            let mut swapped = Refined::<Vec<u8>, Swapped>::try_new(vec![7]).unwrap();
            let mut four = Refined::<Vec<u8>, Pairs>::try_new(vec![7; 4]).unwrap();
            let error = |actual| Err(OrError(LenError { actual }, LenError { actual }));

            assert_eq!((items.try_push(8), swapped.try_push(8)), (Ok(()), Ok(())));
            assert_eq!((items.try_push(9), swapped.try_push(9)), (error(3), error(3)));
            assert_eq!(four.try_push(9), error(5));

            assert_eq!((items.as_inner(), swapped.as_inner()), (&vec![7, 8], &vec![7, 8]));
            assert_eq!(four.as_inner(), &[7; 4]);
        }

        #[test]
        fn pushes_past_the_greatest_length_of_one_alternative() {
            type Grows = Or<LenItems<1, 2>, LenItems<3, 4>>;
            type Swapped = Or<LenItems<3, 4>, LenItems<1, 2>>;
            let mut items = Refined::<Vec<u8>, Grows>::try_new(vec![7, 8]).unwrap();
            let mut swapped = Refined::<Vec<u8>, Swapped>::try_new(vec![7, 8]).unwrap();

            assert_eq!((items.try_push(9), swapped.try_push(9)), (Ok(()), Ok(())));

            assert_eq!(items.as_inner(), &[7, 8, 9]);
            assert_eq!(swapped.as_inner(), &[7, 8, 9]);
        }

        #[test]
        fn refuses_a_push_onto_a_vector_of_the_greatest_length() {
            type Full = LenItems<0, { usize::MAX }>;
            let mut items =
                Refined::<Vec<()>, Or<Full, Full>>::try_new(vec![(); usize::MAX]).unwrap();
            let error = LenError { actual: usize::MAX };

            assert_eq!(items.try_push(()), Err(OrError(error, error)));
            assert_eq!(items.as_inner().len(), usize::MAX);
        }
    }

    use alloc::format;
    use core::error::Error;
    use core::fmt::{self, Display, Formatter};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct LeftErr(i32);

    impl Display for LeftErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "left:{0}", self.0)
        }
    }

    impl Error for LeftErr {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RightErr(i32);

    impl Display for RightErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "right:{0}", self.0)
        }
    }

    impl Error for RightErr {}

    struct IsEven;
    impl Predicate<i32> for IsEven {
        type Error = LeftErr;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if value % 2 == 0 { Ok(()) } else { Err(LeftErr(*value)) }
        }
    }

    struct NonNegative;
    impl Predicate<i32> for NonNegative {
        type Error = RightErr;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if *value >= 0 { Ok(()) } else { Err(RightErr(*value)) }
        }
    }

    struct ClampAtLeast1;
    impl Normalize<i32> for ClampAtLeast1 {
        fn normalize(raw: i32) -> i32 {
            raw.max(1)
        }
    }

    struct FloorEven;
    impl Normalize<i32> for FloorEven {
        fn normalize(raw: i32) -> i32 {
            raw & !1
        }
    }

    impl IdempotentChain<i32, FloorEven> for ClampAtLeast1 {}
    impl IdempotentChain<i32, ClampAtLeast1> for FloorEven {}

    mod and {
        mod predicate {
            mod check {
                mod t {
                    use super::super::super::super::{
                        And, Either, IsEven, LeftErr, NonNegative, Predicate, RightErr,
                    };

                    #[test]
                    fn passes_when_both_predicates_hold() {
                        assert_eq!(And::<IsEven, NonNegative>::check(&0), Ok(()));
                        assert_eq!(And::<IsEven, NonNegative>::check(&4), Ok(()));
                    }

                    #[test]
                    fn returns_left_error_when_first_fails() {
                        assert_eq!(
                            And::<IsEven, NonNegative>::check(&3),
                            Err(Either::Left(LeftErr(3)))
                        );
                        assert_eq!(
                            And::<IsEven, NonNegative>::check(&-3),
                            Err(Either::Left(LeftErr(-3)))
                        );
                    }

                    #[test]
                    fn returns_right_error_when_only_second_fails() {
                        assert_eq!(
                            And::<IsEven, NonNegative>::check(&-4),
                            Err(Either::Right(RightErr(-4)))
                        );
                        assert_eq!(And::<IsEven, NonNegative>::__check_after_push(&0), Ok(()));
                        assert_eq!(
                            And::<IsEven, NonNegative>::__check_after_push(&3),
                            Err(Either::Left(LeftErr(3)))
                        );
                        assert_eq!(
                            And::<IsEven, NonNegative>::__check_after_push(&-4),
                            Err(Either::Right(RightErr(-4)))
                        );
                        assert_eq!(
                            And::<IsEven, NonNegative>::__check_vec_len_before_push(&0, 0),
                            Ok(())
                        );
                    }
                }
            }
        }
    }

    mod chain {
        mod normalize {
            mod t {
                use super::super::super::{Chain, ClampAtLeast1, FloorEven, Normalize};

                #[test]
                fn applies_first_stage_then_second_stage() {
                    assert_eq!(Chain::<ClampAtLeast1, FloorEven>::normalize(0), 0);
                    assert_eq!(Chain::<FloorEven, ClampAtLeast1>::normalize(0), 1);
                    assert_eq!(Chain::<ClampAtLeast1, FloorEven>::normalize(5), 4);
                    assert_eq!(Chain::<FloorEven, ClampAtLeast1>::normalize(5), 4);
                    for x in [-3, 0, 1, 2, 5] {
                        let a = Chain::<ClampAtLeast1, FloorEven>::normalize(x);
                        assert_eq!(Chain::<ClampAtLeast1, FloorEven>::normalize(a), a);
                        let b = Chain::<FloorEven, ClampAtLeast1>::normalize(x);
                        assert_eq!(Chain::<FloorEven, ClampAtLeast1>::normalize(b), b);
                    }
                }
            }
        }
    }

    mod either {
        mod display {
            mod fmt {
                use super::super::super::{Either, LeftErr, RightErr, format};

                #[test]
                fn formats_left_and_right_variants() {
                    let left: Either<LeftErr, RightErr> = Either::Left(LeftErr(7));
                    let right: Either<LeftErr, RightErr> = Either::Right(RightErr(9));
                    assert_eq!(format!("{left}"), "left:7");
                    assert_eq!(format!("{right}"), "right:9");
                }
            }
        }

        mod error {
            mod source {
                use super::super::super::{Either, Error, LeftErr, RightErr, format};

                #[test]
                fn exposes_inner_error_for_both_variants() {
                    let left: Either<LeftErr, RightErr> = Either::Left(LeftErr(1));
                    let right: Either<LeftErr, RightErr> = Either::Right(RightErr(2));
                    assert_eq!(format!("{}", left.source().unwrap()), "left:1");
                    assert_eq!(format!("{}", right.source().unwrap()), "right:2");
                }
            }
        }
    }

    mod or_error {
        mod display {
            mod fmt {
                use super::super::super::{Error, LeftErr, OrError, RightErr, format};

                #[test]
                fn formats_both_branch_errors_and_implements_error() {
                    let err = OrError(LeftErr(3), RightErr(-5));
                    assert_eq!(
                        format!("{err}"),
                        "neither alternative matched: left:3; and right:-5"
                    );
                    let boxed: alloc::boxed::Box<dyn Error> = alloc::boxed::Box::new(err);
                    assert_eq!(
                        format!("{boxed}"),
                        "neither alternative matched: left:3; and right:-5"
                    );
                }
            }
        }
    }

    mod or {
        mod predicate {
            mod check {
                mod t {
                    use super::super::super::super::{
                        IsEven, LeftErr, NonNegative, Or, OrError, Predicate, RightErr,
                    };

                    #[test]
                    fn passes_when_first_holds() {
                        assert_eq!(Or::<IsEven, NonNegative>::check(&-2), Ok(()));
                        assert_eq!(Or::<IsEven, NonNegative>::check(&4), Ok(()));
                    }

                    #[test]
                    fn passes_when_only_second_holds() {
                        assert_eq!(Or::<IsEven, NonNegative>::check(&5), Ok(()));
                    }

                    #[test]
                    fn returns_both_errors_when_both_fail() {
                        assert_eq!(
                            Or::<IsEven, NonNegative>::check(&-5),
                            Err(OrError(LeftErr(-5), RightErr(-5)))
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod try_push {
        use crate::{And, Distinct, LenItems, Predicate, Refined};
        use alloc::vec::Vec;

        #[test]
        fn matches_full_validation() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(proptest::arbitrary::any::<u8>(), 1_u8..=4, 0_u8..=4), |(first, len, pick)| {
                type Full = And<Distinct, LenItems<1, 4>>;
                let raw: Vec<u8> = (0..len).map(|i| first.wrapping_add(i)).collect();
                let next = first.wrapping_add(pick);
                let mut longer = raw.clone();
                longer.push(next);
                let expected = Full::check(&longer);
                let mut items = Refined::<Vec<u8>, Full>::try_new(raw.clone()).unwrap();
                assert_eq!(items.try_push(next), expected);
                assert_eq!(items.into_inner(), if expected.is_ok() { longer } else { raw });
                Ok(())
            })
            .unwrap();
        }
    }

    use alloc::format;
    use core::error::Error;
    use core::fmt::{self, Display, Formatter};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct LeftErr(i32);

    impl Display for LeftErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "left:{0}", self.0)
        }
    }

    impl Error for LeftErr {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RightErr(i32);

    impl Display for RightErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "right:{0}", self.0)
        }
    }

    impl Error for RightErr {}

    struct IsEven;
    impl Predicate<i32> for IsEven {
        type Error = LeftErr;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if value % 2 == 0 { Ok(()) } else { Err(LeftErr(*value)) }
        }
    }

    struct NonNegative;
    impl Predicate<i32> for NonNegative {
        type Error = RightErr;

        fn check(value: &i32) -> Result<(), Self::Error> {
            if *value >= 0 { Ok(()) } else { Err(RightErr(*value)) }
        }
    }

    struct ClampAtLeast1;
    impl Normalize<i32> for ClampAtLeast1 {
        fn normalize(raw: i32) -> i32 {
            raw.max(1)
        }
    }

    struct FloorEven;
    impl Normalize<i32> for FloorEven {
        fn normalize(raw: i32) -> i32 {
            raw & !1
        }
    }

    impl IdempotentChain<i32, FloorEven> for ClampAtLeast1 {}
    impl IdempotentChain<i32, ClampAtLeast1> for FloorEven {}

    mod and {
        mod predicate {
            mod check {
                mod t {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        And, Either, IsEven, LeftErr, NonNegative, Predicate, RightErr,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_conjunction_across_all_partitions(k in 0_i32..100_000) {
                            let both_ok = k * 2;
                            let left_fail = k * 2 + 1;
                            let right_fail = -(k * 2 + 2);
                            prop_assert_eq!(And::<IsEven, NonNegative>::check(&both_ok), Ok(()));
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::check(&left_fail),
                                Err(Either::Left(LeftErr(left_fail)))
                            );
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::check(&right_fail),
                                Err(Either::Right(RightErr(right_fail)))
                            );
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::__check_after_push(&both_ok),
                                Ok(())
                            );
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::__check_after_push(&left_fail),
                                Err(Either::Left(LeftErr(left_fail)))
                            );
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::__check_after_push(&right_fail),
                                Err(Either::Right(RightErr(right_fail)))
                            );
                            prop_assert_eq!(
                                And::<IsEven, NonNegative>::__check_vec_len_before_push(&0, 0),
                                Ok(())
                            );
                        }
                    }
                }
            }
        }
    }

    mod chain {
        mod normalize {
            mod t {
                use proptest::prelude::*;

                use super::super::super::{Chain, ClampAtLeast1, FloorEven, Normalize};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn equals_sequential_application(x in any::<i32>()) {
                        let ab = Chain::<ClampAtLeast1, FloorEven>::normalize(x);
                        prop_assert_eq!(ab, FloorEven::normalize(ClampAtLeast1::normalize(x)));
                        prop_assert_eq!(Chain::<ClampAtLeast1, FloorEven>::normalize(ab), ab);

                        let ba = Chain::<FloorEven, ClampAtLeast1>::normalize(x);
                        prop_assert_eq!(ba, ClampAtLeast1::normalize(FloorEven::normalize(x)));
                        prop_assert_eq!(Chain::<FloorEven, ClampAtLeast1>::normalize(ba), ba);

                        // Order-sensitive witness distinguishing `Chain<A, B>` from `Chain<B, A>`.
                        prop_assert_eq!(Chain::<ClampAtLeast1, FloorEven>::normalize(0), 0);
                        prop_assert_eq!(Chain::<FloorEven, ClampAtLeast1>::normalize(0), 1);
                    }
                }
            }
        }
    }

    mod either {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{Either, LeftErr, RightErr, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn delegates_display_to_inner_variant(l in any::<i32>(), r in any::<i32>()) {
                        let left: Either<LeftErr, RightErr> = Either::Left(LeftErr(l));
                        let right: Either<LeftErr, RightErr> = Either::Right(RightErr(r));
                        prop_assert_eq!(format!("{left}"), format!("{}", LeftErr(l)));
                        prop_assert_eq!(format!("{right}"), format!("{}", RightErr(r)));
                    }
                }
            }
        }

        mod error {
            mod source {
                use proptest::prelude::*;

                use super::super::super::{Either, Error, LeftErr, RightErr, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn returns_some_inner_error_for_both_variants(
                        l in any::<i32>(),
                        r in any::<i32>(),
                    ) {
                        let left: Either<LeftErr, RightErr> = Either::Left(LeftErr(l));
                        let right: Either<LeftErr, RightErr> = Either::Right(RightErr(r));
                        prop_assert_eq!(
                            format!("{}", left.source().unwrap()),
                            format!("{}", LeftErr(l))
                        );
                        prop_assert_eq!(
                            format!("{}", right.source().unwrap()),
                            format!("{}", RightErr(r))
                        );
                    }
                }
            }
        }
    }

    mod or_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{LeftErr, OrError, RightErr, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_branch_errors(l in any::<i32>(), r in any::<i32>()) {
                        let err = OrError(LeftErr(l), RightErr(r));
                        prop_assert_eq!(
                            format!("{err}"),
                            format!("neither alternative matched: {}; and {}", LeftErr(l), RightErr(r))
                        );
                    }
                }
            }
        }
    }

    mod or {
        mod predicate {
            mod check {
                mod t {
                    use proptest::prelude::*;

                    use super::super::super::super::{
                        IsEven, LeftErr, NonNegative, Or, OrError, Predicate, RightErr,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn matches_disjunction_across_all_partitions(k in 0_i32..100_000) {
                            let first_ok = -(k * 2 + 2);
                            let second_ok = k * 2 + 1;
                            let both_fail = -(k * 2 + 1);
                            prop_assert_eq!(Or::<IsEven, NonNegative>::check(&first_ok), Ok(()));
                            prop_assert_eq!(Or::<IsEven, NonNegative>::check(&second_ok), Ok(()));
                            prop_assert_eq!(
                                Or::<IsEven, NonNegative>::check(&both_fail),
                                Err(OrError(LeftErr(both_fail), RightErr(both_fail)))
                            );
                        }
                    }
                }
            }
        }
    }
}
