//! Duration literal range parsing and codegen for `#[verin::domain(...)]`.

use core::time::Duration;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, ExprRange, Ident, Lit, RangeLimits, Visibility};
use verin_core::DURATION_MAX_NANOS;

use crate::bounds::OrderedRange;
use crate::schema_emit::{emit_duration_arbitrary, emit_duration_json_schema};
use crate::serde_emit::{emit_refined_serde, emit_wire_injective};

#[cfg_attr(test, derive(Debug, Clone, Copy))]
pub enum DurationConstraint {
    InRange(OrderedRange<Duration>),
    AtLeast(Duration),
    AtMost(Duration),
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
impl proptest::arbitrary::Arbitrary for DurationConstraint {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy as _;

        proptest::prop_oneof![
            (0_u64..1_000_000_u64, 0_u64..1_000_000_u64).prop_map(|(a, span)| {
                Self::InRange(
                    OrderedRange::try_new(Duration::from_nanos(a), Duration::from_nanos(a + span))
                        .unwrap(),
                )
            }),
            (0_u64..1_000_000_u64).prop_map(|n| Self::AtLeast(Duration::from_nanos(n))),
            (0_u64..1_000_000_u64).prop_map(|n| Self::AtMost(Duration::from_nanos(n))),
        ]
        .boxed()
    }
}

pub fn looks_like_duration_range(range: &ExprRange) -> bool {
    let is_dur = |expr: &Expr| {
        matches!(
            crate::peel_expr_group(expr),
            Expr::Lit(ExprLit { lit: Lit::Int(lit), .. })
                if !lit.suffix().is_empty()
                    && !crate::is_rust_int_suffix(lit.suffix())
                    && !crate::is_rust_float_suffix(lit.suffix())
        )
    };
    range.start.as_deref().is_some_and(is_dur) || range.end.as_deref().is_some_and(is_dur)
}

/// Reject a literal suffix that is neither a Rust numeric suffix nor a duration
/// unit, pointing directly at the offending bound.
fn reject_unknown_suffix(expr: &Expr) -> syn::Result<()> {
    if let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = crate::peel_expr_group(expr)
        && !matches!(lit.suffix(), "" | "ns" | "us" | "ms" | "s" | "m" | "h" | "d")
        && !crate::is_rust_int_suffix(lit.suffix())
        && !crate::is_rust_float_suffix(lit.suffix())
    {
        return Err(syn::Error::new(
            lit.span(),
            format!(
                "unsupported literal suffix `{}`; expected a Rust number type or a duration unit: ns, us, ms, s, m, h, or d",
                lit.suffix()
            ),
        ));
    }
    Ok(())
}

pub fn parse_duration_range(range: &ExprRange) -> syn::Result<DurationConstraint> {
    for end in [&range.start, &range.end].into_iter().flatten() {
        reject_unknown_suffix(end)?;
    }
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            let min = parse_duration_nanos(start)?;
            let max = parse_duration_nanos(end)?;
            let ordered = OrderedRange::try_new(min, max).ok_or_else(|| {
                syn::Error::new(range.span(), "duration range minimum must be <= maximum")
            })?;
            Ok(DurationConstraint::InRange(ordered))
        }
        (None, RangeLimits::Closed(_), Some(end)) => {
            Ok(DurationConstraint::AtMost(parse_duration_nanos(end)?))
        }
        (Some(start), RangeLimits::HalfOpen(_), None) => {
            Ok(DurationConstraint::AtLeast(parse_duration_nanos(start)?))
        }
        _ => Err(syn::Error::new(
            range.span(),
            "duration bounds require `lo..=hi`, `lo..`, or `..=hi`",
        )),
    }
}

fn parse_duration_nanos(expr: &Expr) -> syn::Result<Duration> {
    let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = crate::peel_expr_group(expr) else {
        return Err(syn::Error::new(
            expr.span(),
            "expected duration literal like `250ms` or `30s`",
        ));
    };
    let multiplier: u128 = match lit.suffix() {
        "ns" => 1,
        "us" => 1_000,
        "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "m" => 60 * 1_000_000_000,
        "h" => 3_600 * 1_000_000_000,
        "d" => 86_400 * 1_000_000_000,
        other => {
            return Err(syn::Error::new(
                lit.span(),
                format!("unsupported duration unit `{other}`; expected ns, us, ms, s, m, h, or d"),
            ));
        }
    };
    let base: u128 = lit
        .base10_digits()
        .parse()
        .map_err(|err| syn::Error::new(lit.span(), format!("invalid duration integer: {err}")))?;
    base.checked_mul(multiplier)
        .and_then(|nanos| {
            u64::try_from(nanos / 1_000_000_000).ok().map(|secs| {
                #[allow(clippy::cast_possible_truncation)]
                let subsec_nanos = (nanos % 1_000_000_000) as u32;
                Duration::new(secs, subsec_nanos)
            })
        })
        .ok_or_else(|| syn::Error::new(lit.span(), "duration literal exceeds Duration::MAX"))
}

#[cfg(test)]
pub fn expand_duration_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    inner_ty: &syn::Type,
    constraint: &DurationConstraint,
    no_proptest: bool,
) -> TokenStream {
    let emit = crate::EmitControls {
        proptest: if no_proptest {
            crate::ProptestControl::Never
        } else {
            crate::ProptestControl::Default
        },
        ..crate::EmitControls::default()
    };
    expand_duration_domain_with_emit(vis, name, attrs, inner_ty, constraint, &emit)
}

#[allow(clippy::too_many_lines)]
pub fn expand_duration_domain_with_emit(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    inner_ty: &syn::Type,
    constraint: &DurationConstraint,
    emit: &crate::EmitControls,
) -> TokenStream {
    let attrs = &crate::relax_deprecated_expect(attrs);
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));
    let panic_msg = format!("constant duration violates domain invariant for `{name}`");
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let local_masks = crate::emit_local_masks(&[&raw_var, &refined_var, &val_var, &fmt_var]);

    // Auto-canonicalize ranges pinned to `Duration::ZERO` or `Duration::MAX`
    // into one-sided `AtMost` / `AtLeast` so no unreachable `BelowMin` or
    // `AboveMax` error variant is generated.
    let constraint = match *constraint {
        DurationConstraint::InRange(range)
            if range.min().is_zero() && range.max() != Duration::MAX =>
        {
            DurationConstraint::AtMost(range.max())
        }
        DurationConstraint::InRange(range)
            if range.max() == Duration::MAX && !range.min().is_zero() =>
        {
            DurationConstraint::AtLeast(range.min())
        }
        DurationConstraint::InRange(range) => DurationConstraint::InRange(range),
        DurationConstraint::AtLeast(min) => DurationConstraint::AtLeast(min),
        DurationConstraint::AtMost(max) => DurationConstraint::AtMost(max),
    };

    let (pred_ty, gate_ty, err_def, try_new_map) = match constraint {
        DurationConstraint::InRange(range) => {
            let min = range.min().as_nanos();
            let max = range.max().as_nanos();
            (
                quote!(::verin::DurationInRange<#min, #max>),
                quote!(::verin::__private::DurationRangeGate<#min, #max>),
                quote! {
                    /// Domain validation error returned when constructing this duration.
                    #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Duration fell below the allowed minimum.
                        BelowMin {
                            /// Rejected duration.
                            value: ::core::time::Duration,
                        },
                        /// Duration exceeded the allowed maximum.
                        AboveMax {
                            /// Rejected duration.
                            value: ::core::time::Duration,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::BelowMin { value: #val_var } => {
                                        ::core::write!(#fmt_var, "duration {:?} is below the allowed minimum", #val_var)
                                    }
                                    Self::AboveMax { value: #val_var } => {
                                        ::core::write!(#fmt_var, "duration {:?} exceeds the allowed maximum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<::core::time::Duration, ::verin::DurationInRange<#min, #max>>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::DurationRangeError::BelowMin { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                        ::core::result::Result::Err(::verin::DurationRangeError::AboveMax { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                },
            )
        }
        DurationConstraint::AtLeast(min) => {
            let min = min.as_nanos();
            (
                quote!(::verin::DurationAtLeast<#min>),
                quote!(::verin::__private::DurationBoundGate<#min>),
                quote! {
                    /// Domain validation error returned when constructing this duration.
                    #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Duration fell below the allowed minimum.
                        BelowMin {
                            /// Rejected duration.
                            value: ::core::time::Duration,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::BelowMin { value: #val_var } => {
                                        ::core::write!(#fmt_var, "duration {:?} is below the allowed minimum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<::core::time::Duration, ::verin::DurationAtLeast<#min>>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::DurationBelowMin { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                    }
                },
            )
        }
        DurationConstraint::AtMost(max) => {
            let max = max.as_nanos();
            (
                quote!(::verin::DurationAtMost<#max>),
                quote!(::verin::__private::DurationBoundGate<#max>),
                quote! {
                    /// Domain validation error returned when constructing this duration.
                    #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Duration exceeded the allowed maximum.
                        AboveMax {
                            /// Rejected duration.
                            value: ::core::time::Duration,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::AboveMax { value: #val_var } => {
                                        ::core::write!(#fmt_var, "duration {:?} exceeds the allowed maximum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<::core::time::Duration, ::verin::DurationAtMost<#max>>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::DurationAboveMax { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                },
            )
        }
    };

    let dur_ty: syn::Type = syn::parse_quote!(::core::time::Duration);
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let serde_impls = emit.apply_serde(emit_refined_serde(name, &dur_ty, &pred_ty));
    let manual_serde = emit.apply_manual_serde_check(name);
    let serde_impls = quote! { #wire_impls #serde_impls #manual_serde };
    let schema_impls = emit.apply_schemars(emit_duration_json_schema(name));
    let manual_schemars = emit.apply_manual_schemars_check(name);
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let (arb_min, arb_max) = match constraint {
        DurationConstraint::InRange(range) => (range.min().as_nanos(), range.max().as_nanos()),
        DurationConstraint::AtLeast(min) => (min.as_nanos(), DURATION_MAX_NANOS),
        DurationConstraint::AtMost(max) => (0, max.as_nanos()),
    };
    let max_cardinality = (arb_max - arb_min) + 1;
    let arb_impl = emit.proptest.apply(name, emit_duration_arbitrary(name, arb_min, arb_max));
    let value_flags = emit.value_flags_body(false, None);
    let value_json_unique = emit.value_json_unique_body(crate::ValueJsonUnique::NonNull);
    let value_non_json_map_key =
        emit.value_non_json_map_key_body(crate::ValueNonJsonMapKey::Forbidden);

    let allow_dep = crate::domain_allow(attrs);
    let serde_impls = crate::wrap_with_attrs(&allow_dep, serde_impls);
    let schema_impls = crate::wrap_with_attrs(&allow_dep, schema_impls);
    let arb_impl = crate::wrap_with_attrs(&allow_dep, arb_impl);

    let val_mask_ident = syn::Ident::new("__verin_val", proc_macro2::Span::call_site());
    let val_mask = crate::emit_local_masks(&[&val_mask_ident]);
    let identity_closure = quote::quote_spanned! { inner_ty.span() => |__verin_val| __verin_val };
    let carrier_check = quote! {
        const _: () = {
            #allow_dep
            const _: fn(::core::time::Duration) -> #inner_ty = {
                #val_mask
                #identity_closure
            };
        };
    };

    let opaque_verus = crate::verus_emit::emit_opaque_ex_type_spec(name, None, None, &allow_dep);

    quote! {
        #carrier_check
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<::core::time::Duration, #pred_ty>);

        #opaque_verus

        #err_def

        #allow_dep
        const _: () = {
            #local_masks

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the duration invariant and construct `Self`.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the duration bounds.
                #[inline]
                #vis const fn try_new(
                    #raw_var: ::core::time::Duration,
                ) -> ::core::result::Result<Self, #err_name> {
                    #try_new_map
                }

                /// Compile-time checked constructor from whole seconds.
                ///
                /// Out-of-range constants fail with a post-monomorphization error
                /// during `cargo build` or `cargo test` when instantiated (with
                /// zero runtime overhead); `cargo check`, Clippy, rust-analyzer,
                /// and unreachable dead private code do not evaluate it.
                #[inline]
                #[must_use]
                #vis const fn const_from_secs<const SECS: ::core::primitive::u64>() -> Self {
                    Self(const {
                        match ::verin::Refined::<::core::time::Duration, #pred_ty>::const_try_new(
                            ::core::time::Duration::from_secs(SECS),
                        ) {
                            ::core::result::Result::Ok(#val_var) => #val_var,
                            ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                        }
                    })
                }

                /// Compile-time checked constructor from milliseconds.
                ///
                /// Out-of-range constants fail with a post-monomorphization error
                /// during `cargo build` or `cargo test` when instantiated (with
                /// zero runtime overhead); `cargo check`, Clippy, rust-analyzer,
                /// and unreachable dead private code do not evaluate it.
                #[inline]
                #[must_use]
                #vis const fn const_from_millis<const MS: ::core::primitive::u64>() -> Self {
                    Self(const {
                        match ::verin::Refined::<::core::time::Duration, #pred_ty>::const_try_new(
                            ::core::time::Duration::from_millis(MS),
                        ) {
                            ::core::result::Result::Ok(#val_var) => #val_var,
                            ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                        }
                    })
                }

                /// Compile-time checked constructor from nanoseconds.
                ///
                /// Out-of-range constants fail with a post-monomorphization error
                /// during `cargo build` or `cargo test` when instantiated (with
                /// zero runtime overhead); `cargo check`, Clippy, rust-analyzer,
                /// and unreachable dead private code do not evaluate it.
                #[inline]
                #[must_use]
                #vis const fn const_from_nanos<const NANOS: ::core::primitive::u64>() -> Self {
                    Self(const {
                        match ::verin::Refined::<::core::time::Duration, #pred_ty>::const_try_new(
                            ::core::time::Duration::from_nanos(NANOS),
                        ) {
                            ::core::result::Result::Ok(#val_var) => #val_var,
                            ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                        }
                    })
                }

                /// Zero-cost shared borrow of the underlying `Duration`.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &::core::time::Duration {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying `Duration`.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> ::core::time::Duration {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::verin::__private::ValueSeal for #name {}

            impl ::verin::Value for #name {
                #value_flags
                #value_json_unique
                #value_non_json_map_key
                const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                    ::core::option::Option::Some(#max_cardinality);
            }

            impl ::verin::DomainType for #name {
                type Raw = ::core::time::Duration;
                type Predicate = #pred_ty;
                type Error = #err_name;

                #[inline]
                fn try_new(#raw_var: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                    Self::try_new(#raw_var)
                }

                #[inline]
                fn as_inner(&self) -> &Self::Raw {
                    Self::as_inner(self)
                }

                #[inline]
                fn into_inner(self) -> Self::Raw {
                    Self::into_inner(self)
                }

                #[inline]
                fn as_refined(&self) -> &::verin::Refined<Self::Raw, Self::Predicate> {
                    &self.0
                }

                #[inline]
                fn into_refined(self) -> ::verin::Refined<Self::Raw, Self::Predicate> {
                    self.0
                }

                #[inline]
                fn from_refined(
                    #refined_var: ::verin::Refined<Self::Raw, Self::Predicate>,
                ) -> Self {
                    Self(#refined_var)
                }

                #[inline]
                fn schema() -> ::verin::Schema {
                    <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
                }
            }

            impl ::core::convert::AsRef<::core::time::Duration> for #name {
                #[inline]
                fn as_ref(&self) -> &::core::time::Duration {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            impl ::core::borrow::Borrow<::core::time::Duration> for #name {
                #[inline]
                fn borrow(&self) -> &::core::time::Duration {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            impl ::core::convert::TryFrom<::core::time::Duration> for #name {
                type Error = #err_name;

                #[inline]
                fn try_from(
                    #raw_var: ::core::time::Duration,
                ) -> ::core::result::Result<Self, Self::Error> {
                    Self::try_new(#raw_var)
                }
            }
        };

        #serde_impls
        #schema_impls
        #arb_impl
    }
}

#[cfg(test)]
const SCALED_UNITS: &[(&str, u128)] = &[
    ("us", 1_000),
    ("ms", 1_000_000),
    ("s", 1_000_000_000),
    ("m", 60_000_000_000),
    ("h", 3_600_000_000_000),
    ("d", 86_400_000_000_000),
];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod looks_like_duration_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_duration_range;

        #[test]
        fn detects_duration_suffixed_endpoints_and_rejects_plain_ranges() {
            for yes in [quote!(1s..=2s), quote!(10ms..), quote!(..=1d), quote!(0..=5s)] {
                let range: ExprRange = syn::parse2(yes).unwrap();
                assert!(looks_like_duration_range(&range));
            }
            for no in [
                quote!(0..=10),
                quote!(0u8..=100u8),
                quote!(1f64..=2.0),
                quote!(1f32..=2f32),
                quote!(1i32..),
                quote!(..=5usize),
                quote!(..=10),
                quote!(5..),
                quote!(..),
                quote!("a"..="b"),
            ] {
                let range: ExprRange = syn::parse2(no).unwrap();
                assert!(!looks_like_duration_range(&range));
            }
        }
    }

    mod parse_duration_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::{DurationConstraint, SCALED_UNITS, parse_duration_range};

        fn unwrap_constraint(c: DurationConstraint) -> (&'static str, u128, u128) {
            match c {
                DurationConstraint::InRange(range) => {
                    ("in_range", range.min().as_nanos(), range.max().as_nanos())
                }
                DurationConstraint::AtLeast(lo) => ("at_least", lo.as_nanos(), 0),
                DurationConstraint::AtMost(hi) => ("at_most", 0, hi.as_nanos()),
            }
        }

        #[test]
        fn parses_all_duration_units_and_range_forms() {
            let r1: ExprRange = syn::parse2(quote!(2ns..=3us)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r1).unwrap()),
                ("in_range", 2, 3_000)
            );

            let r2: ExprRange = syn::parse2(quote!(250ms..=30s)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r2).unwrap()),
                ("in_range", 250_000_000, 30_000_000_000)
            );

            let r3: ExprRange = syn::parse2(quote!(2m..=3h)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r3).unwrap()),
                ("in_range", 120_000_000_000, 10_800_000_000_000)
            );

            let r_eq: ExprRange = syn::parse2(quote!(5s..=5s)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r_eq).unwrap()),
                ("in_range", 5_000_000_000, 5_000_000_000)
            );

            let r4: ExprRange = syn::parse2(quote!(..=2d)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r4).unwrap()),
                ("at_most", 0, 172_800_000_000_000)
            );

            let r_max: ExprRange = syn::parse2(quote!(..=18446744073709551615999999999ns)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r_max).unwrap()),
                ("at_most", 0, 18_446_744_073_709_551_615_999_999_999)
            );

            let r5: ExprRange = syn::parse2(quote!(10ms..)).unwrap();
            assert_eq!(
                unwrap_constraint(parse_duration_range(&r5).unwrap()),
                ("at_least", 10_000_000, 0)
            );
        }

        #[test]
        fn rejects_a_seconds_product_that_would_wrap_to_zero() {
            // 10^9 has factor 2^9, so 2^119 seconds wraps to 0 mod 2^128.
            let seconds = 1_u128 << 119;
            let range = syn::parse_str(&format!("..={seconds}s")).unwrap();
            assert_eq!(
                parse_duration_range(&range).unwrap_err().to_string(),
                "duration literal exceeds Duration::MAX"
            );
        }

        #[test]
        fn checks_duration_and_product_limits_for_each_scaled_unit() {
            for &(unit, scale) in SCALED_UNITS {
                let limit = core::time::Duration::MAX.as_nanos() / scale;
                let last = syn::parse_str(&format!("..={limit}{unit}")).unwrap();
                assert_eq!(
                    unwrap_constraint(parse_duration_range(&last).unwrap()),
                    ("at_most", 0, limit * scale)
                );
                for count in [limit + 1, u128::MAX / scale + 1] {
                    let range = syn::parse_str(&format!("..={count}{unit}")).unwrap();
                    assert_eq!(
                        parse_duration_range(&range).unwrap_err().to_string(),
                        "duration literal exceeds Duration::MAX"
                    );
                }
            }
        }

        #[test]
        fn rejects_inverted_half_open_unknown_unit_and_overflowing_durations() {
            for bad in [
                quote!(30s..=250ms),
                quote!(1s..10s),
                quote!(..10s),
                quote!(..),
                quote!(1foo..=2s),
                quote!(..=1foo),
                quote!(1s..="bad"),
                quote!("bad"..=1s),
                quote!(99999999999999999999999999999999999999999s..=1d),
                quote!(18446744073709551616s..),
                quote!(..=18446744073709551616000000000ns),
            ] {
                let range: ExprRange = syn::parse2(bad).unwrap();
                assert!(parse_duration_range(&range).is_err());
            }
        }
    }

    mod expand_duration_domain {
        use quote::format_ident;

        use super::super::{DurationConstraint, expand_duration_domain};
        use crate::bounds::OrderedRange;

        #[test]
        fn expands_in_range_at_least_and_at_most_duration_domains() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("RetryBackoff");
            let dur_ty: syn::Type = syn::parse_quote!(::core::time::Duration);
            let attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone, Copy)])];

            let in_range = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::InRange(
                    OrderedRange::try_new(
                        core::time::Duration::from_nanos(1),
                        core::time::Duration::from_nanos(1000),
                    )
                    .unwrap(),
                ),
                false,
            )
            .to_string();
            assert!(in_range.contains(
                "const _ : fn (:: core :: time :: Duration) -> :: core :: time :: Duration = { fn __verin_val () { }"
            ));
            assert!(in_range.contains("DurationInRange"));
            assert!(in_range.contains("BelowMin"));
            assert!(in_range.contains("AboveMax"));
            assert!(in_range.contains("const_from_secs"));
            assert!(in_range.contains("const_from_millis"));
            assert!(in_range.contains("const_from_nanos"));
            assert_eq!(in_range.matches("post-monomorphization error").count(), 3);
            assert!(!in_range.contains("const_new"));

            let at_least = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::AtLeast(core::time::Duration::from_nanos(10)),
                false,
            )
            .to_string();
            assert!(at_least.contains("DurationAtLeast"));
            assert!(at_least.contains("BelowMin"));
            assert!(!at_least.contains("AboveMax"));

            let at_most = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::AtMost(core::time::Duration::from_nanos(100)),
                true,
            )
            .to_string();
            assert!(at_most.contains("DurationAtMost"));
            assert!(at_most.contains("AboveMax"));
            assert!(!at_most.contains("BelowMin"));
            assert!(!at_most.contains("Arbitrary"));
        }

        #[test]
        fn canonicalizes_carrier_pinned_duration_ranges() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("RetryBackoff");
            let dur_ty: syn::Type = syn::parse_quote!(::core::time::Duration);
            let attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone, Copy)])];

            let zero_to_max = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::InRange(
                    OrderedRange::try_new(
                        core::time::Duration::ZERO,
                        core::time::Duration::from_secs(5),
                    )
                    .unwrap(),
                ),
                false,
            )
            .to_string();
            assert!(zero_to_max.contains("DurationAtMost"));
            assert!(!zero_to_max.contains("BelowMin"));

            let min_to_dur_max = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::InRange(
                    OrderedRange::try_new(
                        core::time::Duration::from_nanos(1),
                        core::time::Duration::MAX,
                    )
                    .unwrap(),
                ),
                false,
            )
            .to_string();
            assert!(min_to_dur_max.contains("DurationAtLeast"));
            assert!(!min_to_dur_max.contains("AboveMax"));

            let full_dur = expand_duration_domain(
                &vis,
                &name,
                &attrs,
                &dur_ty,
                &DurationConstraint::InRange(
                    OrderedRange::try_new(core::time::Duration::ZERO, core::time::Duration::MAX)
                        .unwrap(),
                ),
                false,
            )
            .to_string();
            assert!(full_dur.contains("DurationInRange"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod looks_like_duration_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_duration_range;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn suffixed_bounds_are_detected_and_unsuffixed_are_not(
                a in 0u64..1000u64,
                b in 0u64..1000u64,
            ) {
                let dur_lo = syn::LitInt::new(&format!("{a}ms"), proc_macro2::Span::call_site());
                let dur_hi = syn::LitInt::new(&format!("{b}s"), proc_macro2::Span::call_site());
                let r_both: ExprRange = syn::parse2(quote!(#dur_lo..=#dur_hi)).unwrap();
                let r_start: ExprRange = syn::parse2(quote!(#dur_lo..)).unwrap();
                let r_end: ExprRange = syn::parse2(quote!(..=#dur_hi)).unwrap();
                let plain_a = proc_macro2::Literal::u64_unsuffixed(a);
                let plain_b = proc_macro2::Literal::u64_unsuffixed(b);
                let r_plain: ExprRange = syn::parse2(quote!(#plain_a..=#plain_b)).unwrap();
                let u8_a = syn::LitInt::new(&format!("{a}u64"), proc_macro2::Span::call_site());
                let u8_b = syn::LitInt::new(&format!("{b}u64"), proc_macro2::Span::call_site());
                let r_int_suffixed: ExprRange = syn::parse2(quote!(#u8_a..=#u8_b)).unwrap();
                let f64_a = syn::LitInt::new(&format!("{a}f64"), proc_macro2::Span::call_site());
                let f32_b = syn::LitInt::new(&format!("{b}f32"), proc_macro2::Span::call_site());
                let r_float_suffixed: ExprRange = syn::parse2(quote!(#f64_a..=#f32_b)).unwrap();
                let r_unbounded: ExprRange = syn::parse2(quote!(..)).unwrap();

                prop_assert!(looks_like_duration_range(&r_both));
                prop_assert!(looks_like_duration_range(&r_start));
                prop_assert!(looks_like_duration_range(&r_end));
                prop_assert!(!looks_like_duration_range(&r_plain));
                prop_assert!(!looks_like_duration_range(&r_int_suffixed));
                prop_assert!(!looks_like_duration_range(&r_float_suffixed));
                prop_assert!(!looks_like_duration_range(&r_unbounded));
            }
        }
    }

    mod parse_duration_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::{DurationConstraint, SCALED_UNITS, parse_duration_range};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                // Shrinking both the unit and a full u128 can exceed 4 * 32 steps.
                max_shrink_iters: 256,
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn checks_scaling_before_converting_to_seconds(
                (unit, scale) in prop::sample::select(SCALED_UNITS),
                raw in any::<u128>(),
            ) {
                let parse = |n: u128| {
                    parse_duration_range(&syn::parse_str(&format!("..={n}{unit}")).unwrap())
                };
                let limit = core::time::Duration::MAX.as_nanos() / scale;
                prop_assert_eq!(parse(raw).is_ok(), raw <= limit);

                // Reuse the same offset for an in-range duration and a wrapped overflow.
                let offset = raw % limit;
                prop_assert!(matches!(
                    parse(offset),
                    Ok(DurationConstraint::AtMost(d)) if d.as_nanos() == offset * scale
                ));
                let first_overflow = u128::MAX / scale + 1;
                prop_assert!(parse(first_overflow + offset).is_err());
            }
        }

        #[test]
        fn parses_valid_units_and_rejects_invalid_ranges() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(2u64..100u64, 2u64..100u64), |(a, b)| {
                let lo = a.min(b);
                let hi_gt = a.max(b) + 1;
                let ns_lo = syn::LitInt::new(&format!("{lo}ns"), proc_macro2::Span::call_site());
                let us_hi = syn::LitInt::new(&format!("{hi_gt}us"), proc_macro2::Span::call_site());
                let ms_lo = syn::LitInt::new(&format!("{lo}ms"), proc_macro2::Span::call_site());
                let s_lo = syn::LitInt::new(&format!("{lo}s"), proc_macro2::Span::call_site());
                let s_hi = syn::LitInt::new(&format!("{hi_gt}s"), proc_macro2::Span::call_site());
                let minutes = syn::LitInt::new(&format!("{lo}m"), proc_macro2::Span::call_site());
                let h_hi = syn::LitInt::new(&format!("{hi_gt}h"), proc_macro2::Span::call_site());
                let d_hi = syn::LitInt::new(&format!("{hi_gt}d"), proc_macro2::Span::call_site());

                let unwrap_constraint = |c: DurationConstraint| match c {
                    DurationConstraint::InRange(range) => {
                        ("in_range", range.min().as_nanos(), range.max().as_nanos())
                    }
                    DurationConstraint::AtLeast(min) => ("at_least", min.as_nanos(), 0),
                    DurationConstraint::AtMost(max) => ("at_most", 0, max.as_nanos()),
                };

                let r1: ExprRange = syn::parse2(quote!(#ns_lo..=#us_hi)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r1).unwrap()),
                    ("in_range", u128::from(lo), u128::from(hi_gt) * 1_000)
                );

                let r2: ExprRange = syn::parse2(quote!(#ms_lo..=#s_hi)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r2).unwrap()),
                    ("in_range", u128::from(lo) * 1_000_000, u128::from(hi_gt) * 1_000_000_000)
                );

                let r3: ExprRange = syn::parse2(quote!(#minutes..=#h_hi)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r3).unwrap()),
                    (
                        "in_range",
                        u128::from(lo) * 60_000_000_000,
                        u128::from(hi_gt) * 3_600_000_000_000,
                    )
                );

                let r_eq: ExprRange = syn::parse2(quote!(#s_lo..=#s_lo)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r_eq).unwrap()),
                    ("in_range", u128::from(lo) * 1_000_000_000, u128::from(lo) * 1_000_000_000)
                );

                let r4: ExprRange = syn::parse2(quote!(..=#d_hi)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r4).unwrap()),
                    ("at_most", 0, u128::from(hi_gt) * 86_400_000_000_000)
                );

                let r5: ExprRange = syn::parse2(quote!(#ms_lo..)).unwrap();
                prop_assert_eq!(
                    unwrap_constraint(parse_duration_range(&r5).unwrap()),
                    ("at_least", u128::from(lo) * 1_000_000, 0)
                );

                for bad in [
                    quote!(#s_hi..=#s_lo),
                    quote!(#s_lo..#s_hi),
                    quote!(..#s_hi),
                    quote!(#s_hi..=#ms_lo),
                ] {
                    let r: ExprRange = syn::parse2(bad).unwrap();
                    prop_assert!(parse_duration_range(&r).is_err());
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod expand_duration_domain {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::{DurationConstraint, expand_duration_domain};
        use crate::bounds::OrderedRange;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_exact_error_variants_for_all_duration_constraints(
                suffix in 1u32..500u32,
                any_constraint in any::<DurationConstraint>(),
                a in 0u64..1_000_000u64,
                span in 0u64..1_000_000u64,
            ) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Dur{suffix}");
                let dur_ty: syn::Type = syn::parse_quote!(::core::time::Duration);
                let d_a = core::time::Duration::from_nanos(a);
                let d_hi = core::time::Duration::from_nanos(a + span);

                let rendered_any =
                    expand_duration_domain(&vis, &name, &[], &dur_ty, &any_constraint, false)
                        .to_string();
                let check = "const _ : fn (:: core :: time :: Duration) -> :: core :: time :: Duration = { fn __verin_val () { }";
                prop_assert!(rendered_any.contains(check));
                prop_assert!(rendered_any.contains("DomainType"));
                prop_assert!(rendered_any.contains("const_from_secs"));
                prop_assert!(rendered_any.contains("const_from_millis"));
                prop_assert!(rendered_any.contains("const_from_nanos"));
                prop_assert!(!rendered_any.contains("const_new"));

                let r = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::InRange(OrderedRange::try_new(d_a, d_hi).unwrap()),
                    false,
                )
                .to_string();
                if a == 0 {
                    prop_assert!(r.contains("DurationAtMost"));
                    prop_assert!(!r.contains("BelowMin"));
                } else {
                    prop_assert!(r.contains("DurationInRange"));
                }

                let pinned_zero = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::InRange(
                        OrderedRange::try_new(core::time::Duration::ZERO, d_hi).unwrap(),
                    ),
                    false,
                )
                .to_string();
                prop_assert!(pinned_zero.contains("DurationAtMost"));

                let pinned_max = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::InRange(
                        OrderedRange::try_new(
                            core::time::Duration::from_nanos(a.saturating_add(1)),
                            core::time::Duration::MAX,
                        )
                        .unwrap(),
                    ),
                    false,
                )
                .to_string();
                prop_assert!(pinned_max.contains("DurationAtLeast"));

                let full_dur = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::InRange(
                        OrderedRange::try_new(
                            core::time::Duration::ZERO,
                            core::time::Duration::MAX,
                        )
                        .unwrap(),
                    ),
                    false,
                )
                .to_string();
                prop_assert!(full_dur.contains("DurationInRange"));
                let expected_full = format!(
                    "__VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some ({}u128)",
                    verin_core::DURATION_MAX_NANOS + 1
                );
                prop_assert!(full_dur.contains(&expected_full));

                let two_nanos = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::InRange(
                        OrderedRange::try_new(
                            core::time::Duration::from_nanos(1),
                            core::time::Duration::from_nanos(2),
                        )
                        .unwrap(),
                    ),
                    false,
                )
                .to_string();
                prop_assert!(two_nanos.contains(
                    "__VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some (2u128)"
                ));

                let al = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::AtLeast(d_a),
                    false,
                )
                .to_string();
                prop_assert!(al.contains("DurationAtLeast"));
                let expected_al = format!(
                    "Some ({}u128)",
                    verin_core::DURATION_MAX_NANOS - d_a.as_nanos() + 1
                );
                prop_assert!(al.contains(&expected_al));

                let am = expand_duration_domain(
                    &vis,
                    &name,
                    &[],
                    &dur_ty,
                    &DurationConstraint::AtMost(d_hi),
                    true,
                )
                .to_string();
                prop_assert!(am.contains("DurationAtMost"));
                prop_assert!(!am.contains("Arbitrary"));
                let expected_am = format!("Some ({}u128)", d_hi.as_nanos() + 1);
                prop_assert!(am.contains(&expected_am));
            }
        }
    }
}
