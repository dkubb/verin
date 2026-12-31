//! Proof-carrying bound primitives shared across macro parsers and emitters.

use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

/// Inclusive range `[min, max]` guaranteed to satisfy `min <= max` by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OrderedRange<T> {
    min: T,
    max: T,
}

impl<T: PartialOrd> OrderedRange<T> {
    /// Construct an ordered inclusive range, returning `None` when `min > max`
    /// or the endpoints are incomparable.
    pub(crate) fn try_new(min: T, max: T) -> Option<Self> {
        (min <= max).then_some(Self { min, max })
    }
}

impl<T: Copy> OrderedRange<T> {
    /// Lower inclusive bound.
    pub(crate) const fn min(self) -> T {
        self.min
    }

    /// Upper inclusive bound.
    pub(crate) const fn max(self) -> T {
        self.max
    }
}

/// Pair of distinct values `(first, second)` guaranteed to satisfy `first != second`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DistinctPair<T> {
    first: T,
    second: T,
}

impl<T: PartialEq> DistinctPair<T> {
    /// Construct a distinct pair, returning `None` when `first == second`.
    pub(crate) fn try_new(first: T, second: T) -> Option<Self> {
        (first != second).then_some(Self { first, second })
    }
}

impl<T: Copy> DistinctPair<T> {
    /// First value.
    pub(crate) const fn first(self) -> T {
        self.first
    }

    /// Second value.
    pub(crate) const fn second(self) -> T {
        self.second
    }
}

/// Signed integer range endpoint: either a compile-time `i128` literal or a
/// named `const` path (e.g. `MAX_PLACES`, `crate::limits::MAX`, `Self::MAX`).
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) enum IntBound {
    Lit(i128),
    Const(Box<syn::ExprPath>),
}

impl IntBound {
    pub(crate) const fn lit_value(&self) -> Option<i128> {
        match self {
            Self::Lit(v) => Some(*v),
            Self::Const(_) => None,
        }
    }

    pub(crate) fn check_owner(&self, owner: &Ident) -> syn::Result<()> {
        if let Self::Const(path) = self {
            crate::name_owner(quote!(#path), owner)?;
        }
        Ok(())
    }

    pub(crate) fn const_i128_arg(&self, owner: &Ident) -> TokenStream {
        match self {
            Self::Lit(v) => quote!(#v),
            Self::Const(path) => {
                let resolved = crate::replace_self_tokens(quote!(#path), owner);
                quote!({ #resolved as ::core::primitive::i128 })
            }
        }
    }

    pub(crate) fn bound_guard(&self, owner: &Ident) -> TokenStream {
        match self {
            Self::Lit(_) => TokenStream::new(),
            Self::Const(path) => {
                let resolved = crate::replace_self_tokens(quote!(#path), owner);
                quote! {
                    const _: () = ::verin::__private::assert_int_bound(
                        #resolved,
                        #resolved as ::core::primitive::i128,
                    );
                }
            }
        }
    }

    pub(crate) fn collect_idents(&self, out: &mut std::collections::BTreeSet<String>) {
        if let Self::Const(path) = self {
            crate::verus_emit::collect_token_idents(quote!(#path), out);
        }
    }

    pub(crate) fn verus_const_i128_arg(&self, owner: &Ident) -> TokenStream {
        self.const_i128_arg(owner)
    }

    pub(crate) fn verus_int_expr(&self, owner: &Ident) -> TokenStream {
        match self {
            Self::Lit(v) => quote!((#v as ::verin::__private::vstd::prelude::int)),
            Self::Const(path) => {
                let resolved = crate::replace_self_tokens(quote!(#path), owner);
                quote!(((#resolved as ::core::primitive::i128) as ::verin::__private::vstd::prelude::int))
            }
        }
    }
}

/// Literal bound value emitted into expanded code as a `usize` token.
pub(crate) trait UsizeLiteral: Copy {
    fn usize_tokens(self) -> TokenStream;
}

impl UsizeLiteral for usize {
    fn usize_tokens(self) -> TokenStream {
        quote!(#self)
    }
}

/// Holds target `usize` bounds even when the host compiler has a narrower
/// `usize`. Callers emit a target-side `const` assert verifying the value fits.
impl UsizeLiteral for u64 {
    fn usize_tokens(self) -> TokenStream {
        let lit = syn::LitInt::new(&format!("{self}usize"), proc_macro2::Span::call_site());
        quote!(#lit)
    }
}

/// Non-negative `usize` bound endpoint: either a literal or a named `const`
/// path of type `usize`.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) enum UsizeBound<T = usize> {
    Lit(T),
    Const(Box<syn::ExprPath>),
}

impl<T: UsizeLiteral> UsizeBound<T> {
    pub(crate) const fn lit_value(&self) -> Option<T> {
        match self {
            Self::Lit(v) => Some(*v),
            Self::Const(_) => None,
        }
    }

    /// Validate that any `Self` inside a `Const` bound is not shadowed by a
    /// local declaration or import, returning the path when `Self` appeared.
    pub(crate) fn check_owner(&self, owner: &Ident) -> syn::Result<Option<&syn::ExprPath>> {
        let Self::Const(path) = self else {
            return Ok(None);
        };
        let tokens = quote!(#path);
        let resolved = crate::name_owner(tokens.clone(), owner)?;
        Ok((resolved.to_string() != tokens.to_string()).then_some(path.as_ref()))
    }

    pub(crate) fn collect_idents(&self, out: &mut std::collections::BTreeSet<String>) {
        if let Self::Const(path) = self {
            crate::verus_emit::collect_token_idents(quote!(#path), out);
        }
    }

    pub(crate) fn const_usize_arg(&self, owner: &Ident) -> TokenStream {
        match self {
            Self::Lit(v) => v.usize_tokens(),
            Self::Const(path) => {
                let resolved = crate::replace_self_tokens(quote!(#path), owner);
                quote!({ #resolved })
            }
        }
    }

    pub(crate) fn runtime_usize_expr(&self, owner: &Ident) -> TokenStream {
        match self {
            Self::Lit(v) => v.usize_tokens(),
            Self::Const(path) => crate::replace_self_tokens(quote!(#path), owner),
        }
    }

    pub(crate) fn verus_usize_expr(&self, owner: &Ident) -> TokenStream {
        self.runtime_usize_expr(owner)
    }

    pub(crate) fn verus_const_usize_arg(&self, owner: &Ident) -> TokenStream {
        self.const_usize_arg(owner)
    }
}

/// Inclusive `usize` range `[min, max]` where literal endpoints are guaranteed
/// ordered (`min <= max`) at macro-parse time and `const` path endpoints are
/// checked at compile time by `LenGate`.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) struct UsizeRange {
    min: UsizeBound,
    max: UsizeBound,
}

impl UsizeRange {
    pub(crate) fn try_new(min: UsizeBound, max: UsizeBound) -> Option<Self> {
        match (min.lit_value(), max.lit_value()) {
            (Some(lo), Some(hi)) if lo > hi => None,
            _ => Some(Self { min, max }),
        }
    }

    pub(crate) fn exact(bound: UsizeBound) -> Self {
        Self { min: bound.clone(), max: bound }
    }

    pub(crate) fn into_parts(self) -> (UsizeBound, UsizeBound) {
        (self.min, self.max)
    }

    pub(crate) const fn min(&self) -> &UsizeBound {
        &self.min
    }

    pub(crate) const fn max(&self) -> &UsizeBound {
        &self.max
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod ordered_range {
        pub(super) mod try_new {
            use super::super::super::OrderedRange;

            #[test]
            fn accepts_ordered_bounds_and_rejects_inverted_ones() {
                assert_eq!(
                    OrderedRange::try_new(0_usize, 0),
                    Some(OrderedRange { min: 0, max: 0 })
                );
                assert_eq!(
                    OrderedRange::try_new(-5_i128, 10),
                    Some(OrderedRange { min: -5, max: 10 })
                );
                assert_eq!(OrderedRange::try_new(8_usize, 3), None);
            }
        }

        pub(super) mod min {
            use super::super::super::OrderedRange;

            #[test]
            fn returns_lower_bound() {
                let range = OrderedRange::try_new(3_usize, 9).unwrap();
                assert_eq!(range.min(), 3);
            }
        }

        pub(super) mod max {
            use super::super::super::OrderedRange;

            #[test]
            fn returns_upper_bound() {
                let range = OrderedRange::try_new(3_usize, 9).unwrap();
                assert_eq!(range.max(), 9);
            }
        }
    }

    mod distinct_pair {
        pub(super) mod try_new {
            use super::super::super::DistinctPair;

            #[test]
            fn accepts_distinct_values_and_rejects_equal_ones() {
                assert_eq!(
                    DistinctPair::try_new(40_usize, 64),
                    Some(DistinctPair { first: 40, second: 64 })
                );
                assert_eq!(
                    DistinctPair::try_new(64_usize, 40),
                    Some(DistinctPair { first: 64, second: 40 })
                );
                assert_eq!(DistinctPair::try_new(40_usize, 40), None);
            }
        }

        pub(super) mod first {
            use super::super::super::DistinctPair;

            #[test]
            fn returns_first_value() {
                let pair = DistinctPair::try_new(40_usize, 64).unwrap();
                assert_eq!(pair.first(), 40);
            }
        }

        pub(super) mod second {
            use super::super::super::DistinctPair;

            #[test]
            fn returns_second_value() {
                let pair = DistinctPair::try_new(40_usize, 64).unwrap();
                assert_eq!(pair.second(), 64);
            }
        }
    }

    mod check_owner {
        use quote::format_ident;

        use super::super::{IntBound, UsizeBound};

        #[test]
        fn validates_int_and_usize_bounds_against_hidden_owner() {
            let owner = format_ident!("Band");
            assert!(IntBound::Lit(1).check_owner(&owner).is_ok());
            assert!(
                IntBound::Const(Box::new(syn::parse_quote!(Self::MAX))).check_owner(&owner).is_ok()
            );
            let int_err = IntBound::Const(Box::new(syn::parse_quote!(
                Limit::<
                    {
                        use Other as Band;
                        Self::MAX
                    },
                >::MAX
            )))
            .check_owner(&owner)
            .unwrap_err();
            assert!(int_err.to_string().contains("hides the type of this name"));

            assert!(UsizeBound::Lit(1_usize).check_owner(&owner).unwrap().is_none());
            assert!(
                UsizeBound::<usize>::Const(Box::new(syn::parse_quote!(super::MAX)))
                    .check_owner(&owner)
                    .unwrap()
                    .is_none()
            );
            assert!(
                UsizeBound::<usize>::Const(Box::new(syn::parse_quote!(Self::MAX)))
                    .check_owner(&owner)
                    .unwrap()
                    .is_some()
            );
            let usize_err = UsizeBound::<usize>::Const(Box::new(syn::parse_quote!(
                Limit::<
                    {
                        type Band = Other;
                        Self::MAX
                    },
                >::MAX
            )))
            .check_owner(&owner)
            .unwrap_err();
            assert!(usize_err.to_string().contains("hides the type of this name"));

            let exact = super::super::UsizeRange::exact(UsizeBound::Lit(4));
            assert_eq!(exact.into_parts(), (UsizeBound::Lit(4), UsizeBound::Lit(4)));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod ordered_range {
        pub(super) mod try_new {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_iff_min_le_max(a in any::<i128>(), b in any::<i128>()) {
                    let built = OrderedRange::try_new(a, b);
                    prop_assert_eq!(built.is_some(), a <= b);
                    if let Some(range) = built {
                        prop_assert_eq!(range.min(), a);
                        prop_assert_eq!(range.max(), b);
                    }
                    // Ensure equal and inverted cases are hit every run.
                    prop_assert!(OrderedRange::try_new(0_usize, 0).is_some());
                    prop_assert!(OrderedRange::try_new(2_usize, 1).is_none());
                }
            }
        }

        pub(super) mod min {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_lower_bound_for_any_ordered_range(lo in 0_usize..10_000, span in 0_usize..10_000) {
                    let range = OrderedRange::try_new(lo, lo + span).unwrap();
                    prop_assert_eq!(range.min(), lo);
                }
            }
        }

        pub(super) mod max {
            use proptest::prelude::*;

            use super::super::super::OrderedRange;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_upper_bound_for_any_ordered_range(lo in 0_usize..10_000, span in 0_usize..10_000) {
                    let range = OrderedRange::try_new(lo, lo + span).unwrap();
                    prop_assert_eq!(range.max(), lo + span);
                }
            }
        }
    }

    mod distinct_pair {
        pub(super) mod try_new {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_iff_values_are_distinct(a in 0_usize..10_000, b in 0_usize..10_000) {
                    let built = DistinctPair::try_new(a, b);
                    prop_assert_eq!(built.is_some(), a != b);
                    if let Some(pair) = built {
                        prop_assert_eq!(pair.first(), a);
                        prop_assert_eq!(pair.second(), b);
                    }
                    prop_assert!(DistinctPair::try_new(a, a).is_none());
                    prop_assert!(DistinctPair::try_new(a, a + 1).is_some());
                }
            }
        }

        pub(super) mod first {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_first_value_for_any_distinct_pair(a in 0_usize..10_000, delta in 1_usize..10_000) {
                    let pair = DistinctPair::try_new(a, a + delta).unwrap();
                    prop_assert_eq!(pair.first(), a);
                }
            }
        }

        pub(super) mod second {
            use proptest::prelude::*;

            use super::super::super::DistinctPair;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 64,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_second_value_for_any_distinct_pair(a in 0_usize..10_000, delta in 1_usize..10_000) {
                    let pair = DistinctPair::try_new(a, a + delta).unwrap();
                    prop_assert_eq!(pair.second(), a + delta);
                }
            }
        }
    }

    mod symbolic_bounds {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::{IntBound, UsizeBound, UsizeRange};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn renders_lit_and_const_bounds_and_validates_usize_range(
                lo in 0_usize..100,
                span in 0_usize..100,
                v in -1000_i128..1000,
            ) {
                let owner = format_ident!("Dom");
                let cpath: syn::ExprPath = syn::parse_quote!(super::MAX_VAL);
                let ib_lit = IntBound::Lit(v);
                let ib_const = IntBound::Const(Box::new(cpath.clone()));
                prop_assert_eq!(ib_lit.lit_value(), Some(v));
                prop_assert_eq!(ib_const.lit_value(), None);
                prop_assert!(
                    ib_lit.const_i128_arg(&owner).to_string().replace(' ', "").contains(&v.to_string())
                );
                prop_assert!(ib_const.const_i128_arg(&owner).to_string().contains("super :: MAX_VAL"));
                prop_assert!(
                    ib_lit
                        .verus_const_i128_arg(&owner)
                        .to_string()
                        .replace(' ', "")
                        .contains(&v.to_string())
                );
                prop_assert!(ib_const.verus_const_i128_arg(&owner).to_string().contains("super :: MAX_VAL"));
                prop_assert!(
                    ib_lit
                        .verus_int_expr(&owner)
                        .to_string()
                        .contains("as :: verin :: __private :: vstd :: prelude :: int")
                );
                prop_assert!(ib_const.verus_int_expr(&owner).to_string().contains("super :: MAX_VAL"));

                let ub_lit = UsizeBound::Lit(lo);
                let ub_hi = UsizeBound::Lit(lo + span);
                let ub_const = UsizeBound::Const(Box::new(cpath));
                prop_assert_eq!(ub_lit.lit_value(), Some(lo));
                prop_assert_eq!(ub_const.lit_value(), None);
                prop_assert!(ub_lit.const_usize_arg(&owner).to_string().contains(&lo.to_string()));
                prop_assert!(ub_const.const_usize_arg(&owner).to_string().contains("super :: MAX_VAL"));
                prop_assert!(ub_lit.runtime_usize_expr(&owner).to_string().contains(&lo.to_string()));
                prop_assert!(ub_const.runtime_usize_expr(&owner).to_string().contains("super :: MAX_VAL"));
                prop_assert!(ub_lit.verus_usize_expr(&owner).to_string().contains(&lo.to_string()));
                prop_assert!(ub_const.verus_usize_expr(&owner).to_string().contains("super :: MAX_VAL"));
                prop_assert!(ub_lit.verus_const_usize_arg(&owner).to_string().contains(&lo.to_string()));
                prop_assert!(ub_const.verus_const_usize_arg(&owner).to_string().contains("super :: MAX_VAL"));

                let r = UsizeRange::try_new(ub_lit.clone(), ub_hi).unwrap();
                prop_assert_eq!(r.min().lit_value(), Some(lo));
                prop_assert_eq!(r.max().lit_value(), Some(lo + span));
                prop_assert!(UsizeRange::try_new(ub_lit, ub_const).is_some());
                prop_assert!(UsizeRange::try_new(UsizeBound::Lit(lo + span + 1), UsizeBound::Lit(lo)).is_none());
            }
        }
    }
}
