//! Duration literal range parsing and codegen for `#[verin::domain(...)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, ExprRange, Ident, Lit, RangeLimits, Visibility};

use crate::serde_emit::emit_refined_serde;

const DURATION_MAX_NANOS: u128 = (u64::MAX as u128) * 1_000_000_000 + 999_999_999;

pub enum DurationConstraint {
    InRange(u128, u128),
    AtLeast(u128),
    AtMost(u128),
}

pub fn looks_like_duration_range(range: &ExprRange) -> bool {
    let is_dur = |expr: &Expr| {
        matches!(
            expr,
            Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) if !lit.suffix().is_empty()
        )
    };
    range.start.as_deref().is_some_and(is_dur) || range.end.as_deref().is_some_and(is_dur)
}

pub fn parse_duration_range(range: &ExprRange) -> syn::Result<DurationConstraint> {
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            let min = parse_duration_nanos(start)?;
            let max = parse_duration_nanos(end)?;
            if min > max {
                return Err(syn::Error::new(
                    range.span(),
                    "duration range minimum must be <= maximum",
                ));
            }
            Ok(DurationConstraint::InRange(min, max))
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

fn parse_duration_nanos(expr: &Expr) -> syn::Result<u128> {
    let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = expr else {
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
    let nanos = base
        .checked_mul(multiplier)
        .filter(|&n| n <= DURATION_MAX_NANOS)
        .ok_or_else(|| syn::Error::new(lit.span(), "duration literal exceeds Duration::MAX"))?;
    Ok(nanos)
}

#[allow(clippy::too_many_lines)]
pub fn expand_duration_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    constraint: &DurationConstraint,
) -> TokenStream {
    let err_name = format_ident!("{name}Error");
    let panic_msg = format!("constant duration violates domain invariant for `{name}`");

    let (pred_ty, gate_ty, err_def, try_new_map) = match *constraint {
        DurationConstraint::InRange(min, max) => (
            quote!(::verin::DurationInRange<#min, #max>),
            quote!(::verin::__private::DurationRangeGate<#min, #max>),
            quote! {
                /// Domain validation error returned when constructing this duration.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::BelowMin { value } => {
                                ::core::write!(f, "duration {value:?} is below the allowed minimum")
                            }
                            Self::AboveMax { value } => {
                                ::core::write!(f, "duration {value:?} exceeds the allowed maximum")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<::core::time::Duration, ::verin::DurationInRange<#min, #max>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::RangeError::BelowMin { value }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value })
                    }
                    ::core::result::Result::Err(::verin::RangeError::AboveMax { value }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value })
                    }
                }
            },
        ),
        DurationConstraint::AtLeast(min) => (
            quote!(::verin::DurationAtLeast<#min>),
            quote!(::verin::__private::DurationBoundGate<#min>),
            quote! {
                /// Domain validation error returned when constructing this duration.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Duration fell below the allowed minimum.
                    BelowMin {
                        /// Rejected duration.
                        value: ::core::time::Duration,
                    },
                }

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::BelowMin { value } => {
                                ::core::write!(f, "duration {value:?} is below the allowed minimum")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<::core::time::Duration, ::verin::DurationAtLeast<#min>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::BelowMin { value }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value })
                    }
                }
            },
        ),
        DurationConstraint::AtMost(max) => (
            quote!(::verin::DurationAtMost<#max>),
            quote!(::verin::__private::DurationBoundGate<#max>),
            quote! {
                /// Domain validation error returned when constructing this duration.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Duration exceeded the allowed maximum.
                    AboveMax {
                        /// Rejected duration.
                        value: ::core::time::Duration,
                    },
                }

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::AboveMax { value } => {
                                ::core::write!(f, "duration {value:?} exceeds the allowed maximum")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<::core::time::Duration, ::verin::DurationAtMost<#max>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::AboveMax { value }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value })
                    }
                }
            },
        ),
    };

    let dur_ty: syn::Type = syn::parse_quote!(::core::time::Duration);
    let serde_impls = emit_refined_serde(name, &dur_ty, &pred_ty);

    quote! {
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<::core::time::Duration, #pred_ty>);

        #err_def

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate `raw` against the duration invariant and construct `Self`.
            ///
            /// # Errors
            ///
            /// Returns an error variant when `raw` violates the duration bounds.
            #[inline]
            #vis const fn try_new(raw: ::core::time::Duration) -> ::core::result::Result<Self, #err_name> {
                #try_new_map
            }

            /// Const-checked constructor for compile-time `Duration` constants.
            #[inline]
            #[must_use]
            #[allow(clippy::panic)]
            #vis const fn const_new(raw: ::core::time::Duration) -> Self {
                match Self::try_new(raw) {
                    ::core::result::Result::Ok(value) => value,
                    ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                }
            }

            /// Zero-cost shared borrow of the underlying `Duration`.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &::core::time::Duration {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying `Duration`.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> ::core::time::Duration {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = ::core::time::Duration;
            type Predicate = #pred_ty;
            type Error = #err_name;

            #[inline]
            fn try_new(raw: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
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
            fn from_refined(refined: ::verin::Refined<Self::Raw, Self::Predicate>) -> Self {
                Self(refined)
            }
        }

        impl ::core::convert::AsRef<::core::time::Duration> for #name {
            #[inline]
            fn as_ref(&self) -> &::core::time::Duration {
                self.0.as_ref()
            }
        }

        impl ::core::borrow::Borrow<::core::time::Duration> for #name {
            #[inline]
            fn borrow(&self) -> &::core::time::Duration {
                self.0.borrow()
            }
        }

        impl ::core::convert::TryFrom<::core::time::Duration> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: ::core::time::Duration) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
            }
        }

        #serde_impls
    }
}
