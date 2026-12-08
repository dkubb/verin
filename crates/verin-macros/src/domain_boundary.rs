//! Quarantined foreign-carrier clause parsing and codegen for `#[verin::domain]`:
//! binary floats (`f32`/`f64`), fixed-point decimals (`Decimal`), and hardened
//! HTTP/HTTPS URLs (`url::Url`).

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, ExprLit, ExprRange, ExprUnary, Ident, Lit, RangeLimits, Type, UnOp, Visibility,
};

use crate::serde_emit::{emit_decimal_serde, emit_refined_serde, emit_url_serde};

/// Exact base-10 decimal literal `(mantissa, scale)` parsed from a float or
/// integer literal token.
#[derive(Clone, Copy)]
pub struct DecimalLit {
    pub mantissa: i128,
    pub scale: u32,
}

/// Float/decimal range or `http_url` specification parsed from `#[verin::domain]`.
pub enum BoundaryDomainArgs {
    DecimalRange { min: DecimalLit, max: DecimalLit, max_scale: Option<u32> },
    DecimalScaleOnly(u32),
    Finite,
    HttpUrl,
}

fn is_float_lit_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Float(_), .. }) => true,
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => {
            matches!(inner.as_ref(), Expr::Lit(ExprLit { lit: Lit::Float(_), .. }))
        }
        _ => false,
    }
}

/// Returns `true` when either endpoint of a range expression is a float literal
/// (e.g. `0.0..=1.0` or `0.01..=999_999.99`).
pub fn looks_like_float_or_decimal_range(range: &ExprRange) -> bool {
    range.start.as_deref().is_some_and(is_float_lit_expr)
        || range.end.as_deref().is_some_and(is_float_lit_expr)
}

fn parse_decimal_lit_str(
    raw: &str,
    negative: bool,
    span: proc_macro2::Span,
) -> syn::Result<DecimalLit> {
    let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
    if cleaned.contains(['e', 'E']) {
        return Err(syn::Error::new(
            span,
            "scientific notation is not supported in `#[verin::domain]` bounds; use decimal digits",
        ));
    }
    let (int_part, frac_part) = match cleaned.split_once('.') {
        Some((i, f)) => (i, f),
        None => (cleaned.as_str(), ""),
    };
    if frac_part.len() > 28 {
        return Err(syn::Error::new(span, "decimal bound supports at most 28 fractional digits"));
    }
    #[allow(clippy::cast_possible_truncation)]
    let scale = frac_part.len() as u32;
    let combined =
        if negative { format!("-{int_part}{frac_part}") } else { format!("{int_part}{frac_part}") };
    let mantissa = combined
        .parse::<i128>()
        .map_err(|err| syn::Error::new(span, format!("invalid decimal literal bound: {err}")))?;
    Ok(DecimalLit { mantissa, scale })
}

fn parse_decimal_expr(expr: &Expr) -> syn::Result<DecimalLit> {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Float(lit), .. }) => {
            parse_decimal_lit_str(lit.base10_digits(), false, lit.span())
        }
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
            parse_decimal_lit_str(lit.base10_digits(), false, lit.span())
        }
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => match inner.as_ref() {
            Expr::Lit(ExprLit { lit: Lit::Float(lit), .. }) => {
                parse_decimal_lit_str(lit.base10_digits(), true, lit.span())
            }
            Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
                parse_decimal_lit_str(lit.base10_digits(), true, lit.span())
            }
            _ => Err(syn::Error::new(expr.span(), "expected a numeric bound literal")),
        },
        _ => Err(syn::Error::new(expr.span(), "expected a numeric bound literal")),
    }
}

/// Parse an inclusive float/decimal range (`MIN..=MAX`).
pub fn parse_decimal_or_float_range(range: &ExprRange) -> syn::Result<(DecimalLit, DecimalLit)> {
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            Ok((parse_decimal_expr(start)?, parse_decimal_expr(end)?))
        }
        _ => Err(syn::Error::new(
            range.span(),
            "float/decimal `#[verin::domain]` bounds require a closed inclusive range `MIN..=MAX`",
        )),
    }
}

fn is_binary_float_type(ty: &Type) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    tp.path.get_ident().is_some_and(|id| matches!(id.to_string().as_str(), "f32" | "f64"))
}

fn decimal_to_rational(lit: DecimalLit, span: proc_macro2::Span) -> syn::Result<(i64, u64)> {
    let mut num = lit.mantissa;
    let mut den: u128 = 10_u128.pow(lit.scale);
    while den > 1 && num % 10 == 0 {
        num /= 10;
        den /= 10;
    }
    let num_i64 = i64::try_from(num)
        .map_err(|_| syn::Error::new(span, "float bound numerator exceeds `i64`"))?;
    let den_u64 = u64::try_from(den)
        .map_err(|_| syn::Error::new(span, "float bound denominator exceeds `u64`"))?;
    Ok((num_i64, den_u64))
}

#[allow(clippy::too_many_lines)]
pub fn expand_boundary_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    args: &BoundaryDomainArgs,
) -> syn::Result<TokenStream> {
    let err_name = format_ident!("{name}Error");

    match args {
        BoundaryDomainArgs::Finite => {
            Ok(expand_float_finite(vis, name, attrs, inner_ty, &err_name))
        }
        BoundaryDomainArgs::HttpUrl => Ok(expand_http_url(vis, name, attrs, inner_ty, &err_name)),
        BoundaryDomainArgs::DecimalScaleOnly(ms) => {
            if is_binary_float_type(inner_ty) {
                return Err(syn::Error::new(
                    name.span(),
                    "`max_scale` is only valid for `Decimal` domain types, not binary floats",
                ));
            }
            Ok(expand_decimal(vis, name, attrs, inner_ty, &err_name, DecimalSpec::ScaleOnly(*ms)))
        }
        BoundaryDomainArgs::DecimalRange { min, max, max_scale } => {
            if is_binary_float_type(inner_ty) {
                if max_scale.is_some() {
                    return Err(syn::Error::new(
                        name.span(),
                        "`max_scale` is only valid for `Decimal` domain types, not binary floats",
                    ));
                }
                let (min_num, min_den) = decimal_to_rational(*min, name.span())?;
                let (max_num, max_den) = decimal_to_rational(*max, name.span())?;
                Ok(expand_float_range(
                    vis, name, attrs, inner_ty, &err_name, min_num, min_den, max_num, max_den,
                ))
            } else {
                let spec = match max_scale {
                    Some(ms) => DecimalSpec::RangeAndScale(*min, *max, *ms),
                    None => DecimalSpec::RangeOnly(*min, *max),
                };
                Ok(expand_decimal(vis, name, attrs, inner_ty, &err_name, spec))
            }
        }
    }
}

#[derive(Clone, Copy)]
enum DecimalSpec {
    RangeOnly(DecimalLit, DecimalLit),
    ScaleOnly(u32),
    RangeAndScale(DecimalLit, DecimalLit, u32),
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn expand_float_range(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
    min_num: i64,
    min_den: u64,
    max_num: i64,
    max_den: u64,
) -> TokenStream {
    let pred_ty = quote! { ::verin::FloatInRange<#min_num, #min_den, #max_num, #max_den> };
    let gate_ty =
        quote! { ::verin::__private::FloatRangeGate<#min_num, #min_den, #max_num, #max_den> };
    let serde_impls = emit_refined_serde(name, inner_ty, &pred_ty);
    quote! {
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this float domain type.
        #[derive(Debug, Clone, Copy, PartialEq)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Value was IEEE-754 `NaN`.
            IsNan,
            /// Value was positive or negative infinity.
            IsInfinite,
            /// Value fell below the allowed inclusive minimum.
            BelowMin {
                /// Rejected value.
                value: #inner_ty,
            },
            /// Value exceeded the allowed inclusive maximum.
            AboveMax {
                /// Rejected value.
                value: #inner_ty,
            },
        }

        impl ::core::fmt::Display for #err_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    Self::IsNan => f.write_str("floating-point value must not be NaN"),
                    Self::IsInfinite => f.write_str("floating-point value must be finite"),
                    Self::BelowMin { value } => {
                        ::core::write!(f, "value {value} is below the allowed minimum")
                    }
                    Self::AboveMax { value } => {
                        ::core::write!(f, "value {value} exceeds the allowed maximum")
                    }
                }
            }
        }

        impl ::core::error::Error for #err_name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate `raw` (rejecting `NaN`, `±inf`, and out-of-range values).
            ///
            /// # Errors
            ///
            /// Returns an error variant when `raw` violates the float invariant.
            #[inline]
            #vis fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                match ::verin::Refined::<#inner_ty, #pred_ty>::try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::FloatRangeError::IsNan) => {
                        ::core::result::Result::Err(#err_name::IsNan)
                    }
                    ::core::result::Result::Err(::verin::FloatRangeError::IsInfinite) => {
                        ::core::result::Result::Err(#err_name::IsInfinite)
                    }
                    ::core::result::Result::Err(::verin::FloatRangeError::BelowMin { value }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value })
                    }
                    ::core::result::Result::Err(::verin::FloatRangeError::AboveMax { value }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value })
                    }
                }
            }

            /// Zero-cost shared borrow of the underlying float.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &#inner_ty {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying float.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> #inner_ty {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = #inner_ty;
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

        impl ::core::convert::AsRef<#inner_ty> for #name {
            #[inline]
            fn as_ref(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::borrow::Borrow<#inner_ty> for #name {
            #[inline]
            fn borrow(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::fmt::Display for #name {
            #[inline]
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::fmt::Display::fmt(&self.0, f)
            }
        }

        impl ::core::convert::TryFrom<#inner_ty> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: #inner_ty) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
            }
        }

        #serde_impls
    }
}

fn expand_float_finite(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
) -> TokenStream {
    let pred_ty = quote! { ::verin::Finite };
    let serde_impls = emit_refined_serde(name, inner_ty, &pred_ty);
    quote! {
        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this finite float type.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Value was IEEE-754 `NaN`.
            IsNan,
            /// Value was positive or negative infinity.
            IsInfinite,
        }

        impl ::core::fmt::Display for #err_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    Self::IsNan => f.write_str("floating-point value must not be NaN"),
                    Self::IsInfinite => f.write_str("floating-point value must be finite"),
                }
            }
        }

        impl ::core::error::Error for #err_name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate `raw` is neither `NaN` nor infinite.
            ///
            /// # Errors
            ///
            /// Returns `IsNan` or `IsInfinite` when `raw` is non-finite.
            #[inline]
            #vis fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                match ::verin::Refined::<#inner_ty, #pred_ty>::try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::FiniteError::IsNan) => {
                        ::core::result::Result::Err(#err_name::IsNan)
                    }
                    ::core::result::Result::Err(::verin::FiniteError::IsInfinite) => {
                        ::core::result::Result::Err(#err_name::IsInfinite)
                    }
                }
            }

            /// Zero-cost shared borrow of the underlying float.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &#inner_ty {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying float.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> #inner_ty {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = #inner_ty;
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

        #serde_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_decimal(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
    spec: DecimalSpec,
) -> TokenStream {
    let mut gates = Vec::new();
    let mut err_variants = Vec::new();
    let mut display_arms = Vec::new();

    let push_range = |min: DecimalLit,
                      max: DecimalLit,
                      gates: &mut Vec<TokenStream>,
                      err_variants: &mut Vec<TokenStream>,
                      display_arms: &mut Vec<TokenStream>| {
        let min_m = min.mantissa;
        let min_s = min.scale;
        let max_m = max.mantissa;
        let max_s = max.scale;
        gates.push(quote! {
            const _: () = ::verin::__private::force_gate::<
                ::verin::__private::DecimalRangeGate<#min_m, #min_s, #max_m, #max_s>,
            >();
        });
        err_variants.push(quote! {
            /// Value fell below the allowed inclusive minimum.
            BelowMin {
                /// Rejected value.
                value: #inner_ty,
            },
            /// Value exceeded the allowed inclusive maximum.
            AboveMax {
                /// Rejected value.
                value: #inner_ty,
            },
        });
        display_arms.push(quote! {
            Self::BelowMin { value } => {
                ::core::write!(f, "value {value} is below the allowed minimum")
            }
            Self::AboveMax { value } => {
                ::core::write!(f, "value {value} exceeds the allowed maximum")
            }
        });
        quote! { ::verin::DecimalInRange<#min_m, #min_s, #max_m, #max_s> }
    };

    let push_scale = |ms: u32,
                      gates: &mut Vec<TokenStream>,
                      err_variants: &mut Vec<TokenStream>,
                      display_arms: &mut Vec<TokenStream>| {
        gates.push(quote! {
            const _: () = ::verin::__private::force_gate::<
                ::verin::__private::DecimalScaleGate<#ms>,
            >();
        });
        err_variants.push(quote! {
            /// Value had more fractional decimal digits than allowed.
            ScaleExceedsMax {
                /// Observed fractional scale.
                actual: u32,
            },
        });
        display_arms.push(quote! {
            Self::ScaleExceedsMax { actual } => {
                ::core::write!(f, "decimal scale {actual} exceeds allowed maximum")
            }
        });
        quote! { ::verin::DecimalMaxScale<#ms> }
    };

    let (pred_ty, map_err) = match spec {
        DecimalSpec::RangeAndScale(min, max, ms) => {
            let rp = push_range(min, max, &mut gates, &mut err_variants, &mut display_arms);
            let sp = push_scale(ms, &mut gates, &mut err_variants, &mut display_arms);
            (
                quote! { ::verin::And<#rp, #sp> },
                quote! {
                    match err {
                        ::verin::Either::Left(::verin::RangeError::BelowMin { value }) => {
                            #err_name::BelowMin { value }
                        }
                        ::verin::Either::Left(::verin::RangeError::AboveMax { value }) => {
                            #err_name::AboveMax { value }
                        }
                        ::verin::Either::Right(::verin::DecimalScaleError { actual }) => {
                            #err_name::ScaleExceedsMax { actual }
                        }
                    }
                },
            )
        }
        DecimalSpec::RangeOnly(min, max) => {
            let rp = push_range(min, max, &mut gates, &mut err_variants, &mut display_arms);
            (
                rp,
                quote! {
                    match err {
                        ::verin::RangeError::BelowMin { value } => #err_name::BelowMin { value },
                        ::verin::RangeError::AboveMax { value } => #err_name::AboveMax { value },
                    }
                },
            )
        }
        DecimalSpec::ScaleOnly(ms) => {
            let sp = push_scale(ms, &mut gates, &mut err_variants, &mut display_arms);
            (
                sp,
                quote! {
                    match err {
                        ::verin::DecimalScaleError { actual } => #err_name::ScaleExceedsMax { actual },
                    }
                },
            )
        }
    };

    let serde_impls = emit_decimal_serde(name, inner_ty, &pred_ty);

    quote! {
        #(#gates)*

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this decimal type.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #(#err_variants)*
        }

        impl ::core::fmt::Display for #err_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    #(#display_arms)*
                }
            }
        }

        impl ::core::error::Error for #err_name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate `raw` against the decimal domain invariant.
            ///
            /// # Errors
            ///
            /// Returns an error variant when `raw` violates range or scale bounds.
            #[inline]
            #vis fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                match ::verin::Refined::<#inner_ty, #pred_ty>::try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(err) => ::core::result::Result::Err(#map_err),
                }
            }

            /// Zero-cost shared borrow of the underlying decimal.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &#inner_ty {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying decimal.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> #inner_ty {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = #inner_ty;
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

        impl ::core::convert::AsRef<#inner_ty> for #name {
            #[inline]
            fn as_ref(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::borrow::Borrow<#inner_ty> for #name {
            #[inline]
            fn borrow(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::fmt::Display for #name {
            #[inline]
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::fmt::Display::fmt(&self.0, f)
            }
        }

        impl ::core::convert::TryFrom<#inner_ty> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: #inner_ty) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
            }
        }

        #serde_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_http_url(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
) -> TokenStream {
    let pred_ty = quote! { ::verin::HttpUrl };
    let serde_impls = emit_url_serde(name);
    quote! {
        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when parsing or validating an HTTP/HTTPS URL.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Raw or canonical URL exceeded 2,048 bytes.
            TooLong {
                /// Observed byte length.
                actual: usize,
            },
            /// Input could not be parsed as a valid URL.
            InvalidUrl,
            /// Scheme was neither `http` nor `https`.
            UnsupportedScheme,
            /// URL contained embedded credentials (`user:pass@`).
            HasUserinfo,
            /// URL contained a `#fragment`.
            HasFragment,
        }

        impl #err_name {
            fn from_core(err: ::verin::HttpUrlError) -> Self {
                match err {
                    ::verin::HttpUrlError::TooLong { actual } => Self::TooLong { actual },
                    ::verin::HttpUrlError::InvalidUrl => Self::InvalidUrl,
                    ::verin::HttpUrlError::UnsupportedScheme => Self::UnsupportedScheme,
                    ::verin::HttpUrlError::HasUserinfo => Self::HasUserinfo,
                    ::verin::HttpUrlError::HasFragment => Self::HasFragment,
                }
            }
        }

        impl ::core::fmt::Display for #err_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    Self::TooLong { actual } => {
                        ::core::write!(f, "URL byte length {actual} exceeds 2048-byte limit")
                    }
                    Self::InvalidUrl => f.write_str("input is not a valid URL"),
                    Self::UnsupportedScheme => f.write_str("URL scheme must be `http` or `https`"),
                    Self::HasUserinfo => f.write_str("URL must not contain embedded credentials"),
                    Self::HasFragment => f.write_str("URL must not contain a `#fragment`"),
                }
            }
        }

        impl ::core::error::Error for #err_name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate an already-parsed URL against the hardened `http_url` policy.
            ///
            /// # Errors
            ///
            /// Returns an error variant when the URL exceeds 2,048 bytes or violates
            /// scheme, userinfo, or fragment restrictions.
            #[inline]
            #vis fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                ::verin::Refined::<#inner_ty, #pred_ty>::try_new(raw)
                    .map(Self)
                    .map_err(#err_name::from_core)
            }

            /// Return the verified host string of this HTTP/HTTPS URL.
            #[inline]
            #[must_use]
            #vis fn host_str(&self) -> &str {
                self.0.as_inner().host_str().unwrap_or("")
            }

            /// Zero-cost shared borrow of the underlying URL.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &#inner_ty {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying URL.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> #inner_ty {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = #inner_ty;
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

        impl ::core::convert::AsRef<#inner_ty> for #name {
            #[inline]
            fn as_ref(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::convert::AsRef<str> for #name {
            #[inline]
            fn as_ref(&self) -> &str {
                self.0.as_inner().as_str()
            }
        }

        impl ::core::borrow::Borrow<#inner_ty> for #name {
            #[inline]
            fn borrow(&self) -> &#inner_ty {
                self.0.as_inner()
            }
        }

        impl ::core::fmt::Display for #name {
            #[inline]
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::fmt::Display::fmt(&self.0, f)
            }
        }

        impl ::core::convert::TryFrom<#inner_ty> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: #inner_ty) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
            }
        }

        impl ::core::str::FromStr for #name {
            type Err = #err_name;

            #[inline]
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                ::verin::parse_http_url(s).map(Self).map_err(#err_name::from_core)
            }
        }

        #serde_impls
    }
}
