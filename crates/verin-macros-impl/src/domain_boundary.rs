//! Quarantined foreign-carrier clause parsing and codegen for `#[verin::domain]`:
//! binary floats (`f32`/`f64`), fixed-point decimals (`Decimal`), and hardened
//! HTTP/HTTPS URLs (`url::Url`).

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, ExprLit, ExprRange, ExprUnary, Ident, Lit, RangeLimits, Type, UnOp, Visibility,
};

use crate::schema_emit::{
    emit_decimal_arbitrary, emit_domain_json_schema, emit_float_finite_arbitrary,
    emit_float_range_arbitrary, emit_http_url_arbitrary, emit_http_url_json_schema,
    emit_uuid_arbitrary, emit_uuid_json_schema,
};
use crate::serde_emit::{emit_decimal_serde, emit_refined_serde, emit_url_serde, emit_uuid_serde};

/// Exact base-10 decimal literal `(mantissa, scale)` parsed from a float or
/// integer literal token.
#[derive(Clone, Copy)]
pub struct DecimalLit {
    pub mantissa: i128,
    pub scale: u32,
}

/// Float/decimal range, `http_url`, or RFC 9562 `uuid_v*` specification parsed
/// from `#[verin::domain]`.
pub enum BoundaryDomainArgs {
    DecimalRange { min: DecimalLit, max: DecimalLit, max_scale: Option<u32> },
    DecimalScaleOnly(u32),
    Finite,
    HttpUrl,
    UuidVersion(u8),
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
    crate::verus_emit::extract_primitive_ident(ty)
        .is_some_and(|id| matches!(id.to_string().as_str(), "f32" | "f64"))
}

fn is_f32_type(ty: &Type) -> bool {
    crate::verus_emit::extract_primitive_ident(ty).is_some_and(|id| id == "f32")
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
    no_proptest: bool,
) -> syn::Result<TokenStream> {
    let err_name = format_ident!("{name}Error");

    let (body, arb_impl) = match args {
        BoundaryDomainArgs::Finite => (
            expand_float_finite(vis, name, attrs, inner_ty, &err_name),
            emit_float_finite_arbitrary(name),
        ),
        BoundaryDomainArgs::HttpUrl => {
            (expand_http_url(vis, name, attrs, inner_ty, &err_name), emit_http_url_arbitrary(name))
        }
        BoundaryDomainArgs::UuidVersion(version) => (
            expand_uuid_version(vis, name, attrs, inner_ty, &err_name, *version),
            emit_uuid_arbitrary(name, *version),
        ),
        BoundaryDomainArgs::DecimalScaleOnly(ms) => {
            if is_binary_float_type(inner_ty) {
                return Err(syn::Error::new(
                    name.span(),
                    "`max_scale` is only valid for `Decimal` domain types, not binary floats",
                ));
            }
            (
                expand_decimal(vis, name, attrs, inner_ty, &err_name, DecimalSpec::ScaleOnly(*ms)),
                emit_decimal_arbitrary(name, -1_000_000, 0, 1_000_000, 0, *ms),
            )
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
                if i128::from(min_num) * i128::from(max_den)
                    > i128::from(max_num) * i128::from(min_den)
                {
                    return Err(syn::Error::new(
                        name.span(),
                        "float range minimum must be <= maximum",
                    ));
                }
                if is_f32_type(inner_ty) {
                    #[allow(clippy::cast_precision_loss)]
                    let (lo, hi) = verin_core::f32_inward_bounds(
                        (min_num as f64) / (min_den as f64),
                        (max_num as f64) / (max_den as f64),
                    );
                    if lo > hi {
                        return Err(syn::Error::new(
                            name.span(),
                            "float range contains no representable `f32` values",
                        ));
                    }
                }
                (
                    expand_float_range(
                        vis, name, attrs, inner_ty, &err_name, min_num, min_den, max_num, max_den,
                    ),
                    emit_float_range_arbitrary(name, min_num, min_den, max_num, max_den),
                )
            } else {
                if min.mantissa.unsigned_abs() > verin_core::DECIMAL_MAX_MANTISSA
                    || max.mantissa.unsigned_abs() > verin_core::DECIMAL_MAX_MANTISSA
                {
                    return Err(syn::Error::new(
                        name.span(),
                        "decimal bound mantissa exceeds 96-bit `Decimal` range",
                    ));
                }
                let (spec, allowed_scale) = match max_scale {
                    Some(ms) => (DecimalSpec::RangeAndScale(*min, *max, *ms), *ms),
                    None => (DecimalSpec::RangeOnly(*min, *max), verin_core::DECIMAL_MAX_SCALE),
                };
                (
                    expand_decimal(vis, name, attrs, inner_ty, &err_name, spec),
                    emit_decimal_arbitrary(
                        name,
                        min.mantissa,
                        min.scale,
                        max.mantissa,
                        max.scale,
                        allowed_scale,
                    ),
                )
            }
        }
    };

    if no_proptest {
        Ok(body)
    } else {
        Ok(quote! {
            #body
            #arb_impl
        })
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
    let schema_impls = emit_domain_json_schema(name);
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

            #[inline]
            fn schema() -> ::verin::Schema {
                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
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

        impl ::core::str::FromStr for #name {
            type Err = ::verin::ParseError<<#inner_ty as ::core::str::FromStr>::Err, #err_name>;

            #[inline]
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                let raw = s.parse::<#inner_ty>().map_err(::verin::ParseError::Parse)?;
                Self::try_new(raw).map_err(::verin::ParseError::Domain)
            }
        }

        #serde_impls
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_float_finite(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
) -> TokenStream {
    let pred_ty = quote! { ::verin::Finite };
    let serde_impls = emit_refined_serde(name, inner_ty, &pred_ty);
    let schema_impls = emit_domain_json_schema(name);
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

            #[inline]
            fn schema() -> ::verin::Schema {
                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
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

        impl ::core::str::FromStr for #name {
            type Err = ::verin::ParseError<<#inner_ty as ::core::str::FromStr>::Err, #err_name>;

            #[inline]
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                let raw = s.parse::<#inner_ty>().map_err(::verin::ParseError::Parse)?;
                Self::try_new(raw).map_err(::verin::ParseError::Domain)
            }
        }

        #serde_impls
        #schema_impls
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
            let min_m = min.mantissa;
            let min_s = min.scale;
            let max_m = max.mantissa;
            let max_s = max.scale;
            gates.push(quote! {
                const _: () = ::verin::__private::force_gate::<
                    ::verin::__private::DecimalRangeScaleGate<#min_m, #min_s, #max_m, #max_s, #ms>,
                >();
            });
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
    let schema_impls = emit_domain_json_schema(name);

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

            #[inline]
            fn schema() -> ::verin::Schema {
                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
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

        impl ::core::str::FromStr for #name {
            type Err = ::verin::ParseError<<#inner_ty as ::core::str::FromStr>::Err, #err_name>;

            #[inline]
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                let raw = s.parse::<#inner_ty>().map_err(::verin::ParseError::Parse)?;
                Self::try_new(raw).map_err(::verin::ParseError::Domain)
            }
        }

        #serde_impls
        #schema_impls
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
    let schema_impls = emit_http_url_json_schema(name);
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

            #[inline]
            fn schema() -> ::verin::Schema {
                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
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
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_uuid_version(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
    version: u8,
) -> TokenStream {
    let pred_ty = quote! { ::verin::UuidVersion<#version> };
    let gate_ty = quote! { ::verin::__private::UuidVersionGate<#version> };
    let serde_impls = emit_uuid_serde(name, inner_ty, &pred_ty);
    let schema_impls = emit_uuid_json_schema(name, version);
    quote! {
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when parsing or validating a versioned UUID.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Input string was not a canonical 36-byte hyphenated UUID.
            InvalidFormat,
            /// UUID variant bits were not RFC 4122 / RFC 9562 (`10xx`).
            InvalidVariant,
            /// UUID version nibble did not match the required RFC 9562 version.
            WrongVersion {
                /// Required RFC 9562 version (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
                expected: u8,
                /// Observed 4-bit version nibble (`0..=15`).
                actual: u8,
            },
        }

        impl #err_name {
            fn from_core(err: ::verin::UuidVersionError) -> Self {
                match err {
                    ::verin::UuidVersionError::InvalidFormat => Self::InvalidFormat,
                    ::verin::UuidVersionError::InvalidVariant => Self::InvalidVariant,
                    ::verin::UuidVersionError::WrongVersion { expected, actual } => {
                        Self::WrongVersion { expected, actual }
                    }
                }
            }
        }

        impl ::core::fmt::Display for #err_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    Self::InvalidFormat => {
                        f.write_str("input is not a canonical 36-byte hyphenated UUID")
                    }
                    Self::InvalidVariant => {
                        f.write_str("UUID variant must be RFC 4122 / RFC 9562")
                    }
                    Self::WrongVersion { expected, actual } => {
                        ::core::write!(f, "expected UUID version {expected}, found version {actual}")
                    }
                }
            }
        }

        impl ::core::error::Error for #err_name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Validate an already-constructed UUID against RFC 4122 / RFC 9562
            /// variant and exact version constraints.
            ///
            /// # Errors
            ///
            /// Returns an error variant when the UUID has a non-RFC-9562 variant
            /// (including nil/max) or a mismatched version nibble.
            #[inline]
            #vis fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                ::verin::Refined::<#inner_ty, #pred_ty>::try_new(raw)
                    .map(Self)
                    .map_err(#err_name::from_core)
            }

            /// Zero-cost shared borrow of the underlying UUID.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &#inner_ty {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying UUID.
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

            #[inline]
            fn schema() -> ::verin::Schema {
                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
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

        impl ::core::str::FromStr for #name {
            type Err = #err_name;

            #[inline]
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                ::verin::parse_uuid_version::<#version>(s).map(Self).map_err(#err_name::from_core)
            }
        }

        #serde_impls
        #schema_impls
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod looks_like_float_or_decimal_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_float_or_decimal_range;

        #[test]
        fn identifies_positive_and_negative_float_endpoints() {
            for yes in [
                quote!(0.0..=1.0),
                quote!(-1.5..=2),
                quote!(-2..=1.5),
                quote!(..=1.0),
                quote!(..=-1.5),
            ] {
                let range: ExprRange = syn::parse2(yes).unwrap();
                assert!(looks_like_float_or_decimal_range(&range));
            }
            for no in [quote!(0..=10), quote!(-5..=5), quote!(..), quote!("x"..="y")] {
                let range: ExprRange = syn::parse2(no).unwrap();
                assert!(!looks_like_float_or_decimal_range(&range));
            }
        }
    }

    mod parse_decimal_or_float_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::parse_decimal_or_float_range;

        #[test]
        fn parses_positive_negative_mixed_underscored_and_max_scale_bounds() {
            let r1: ExprRange = syn::parse2(quote!(0.01..=999_999.99)).unwrap();
            let (lo1, hi1) = parse_decimal_or_float_range(&r1).unwrap();
            assert_eq!((lo1.mantissa, lo1.scale), (1, 2));
            assert_eq!((hi1.mantissa, hi1.scale), (99_999_999, 2));

            let r2: ExprRange = syn::parse2(quote!(-1.5..=2)).unwrap();
            let (lo2, hi2) = parse_decimal_or_float_range(&r2).unwrap();
            assert_eq!((lo2.mantissa, lo2.scale), (-15, 1));
            assert_eq!((hi2.mantissa, hi2.scale), (2, 0));

            let r3: ExprRange = syn::parse2(quote!(-2..=1.5)).unwrap();
            let (lo3, hi3) = parse_decimal_or_float_range(&r3).unwrap();
            assert_eq!((lo3.mantissa, lo3.scale), (-2, 0));
            assert_eq!((hi3.mantissa, hi3.scale), (15, 1));

            let r28: ExprRange = syn::parse2(quote!(0.0000000000000000000000000001..=1.0)).unwrap();
            let (lo28, hi28) = parse_decimal_or_float_range(&r28).unwrap();
            assert_eq!((lo28.mantissa, lo28.scale), (1, 28));
            assert_eq!((hi28.mantissa, hi28.scale), (10, 1));
        }

        #[test]
        fn rejects_non_closed_scientific_excess_scale_overflow_and_non_numeric_bounds() {
            for (bad, expected_msg) in [
                (quote!(0.0..1.0), "closed inclusive range"),
                (quote!(..=1.0), "closed inclusive range"),
                (quote!(0.0..), "closed inclusive range"),
                (quote!(1e2..=2.0), "scientific notation"),
                (quote!(1E2..=2.0), "scientific notation"),
                (quote!(0.00000000000000000000000000001..=1.0), "at most 28 fractional digits"),
                (quote!(999999999999999999999999999999999999999999.0..=1.0), "invalid decimal"),
                (quote!(-"x"..=1.0), "expected a numeric bound literal"),
                (quote!("x"..=1.0), "expected a numeric bound literal"),
                (quote!(0.0..="x"), "expected a numeric bound literal"),
            ] {
                let range: ExprRange = syn::parse2(bad).unwrap();
                let err = parse_decimal_or_float_range(&range).err().unwrap().to_string();
                assert!(err.contains(expected_msg), "expected `{expected_msg}` in `{err}`");
            }
        }
    }

    mod expand_boundary_domain {
        use quote::format_ident;

        use super::super::{BoundaryDomainArgs, DecimalLit, expand_boundary_domain};

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_float_decimal_and_http_url_domains() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Bound");
            let f32_ty: syn::Type = syn::parse_quote!(f32);
            let f64_ty: syn::Type = syn::parse_quote!(f64);
            let dec_ty: syn::Type = syn::parse_quote!(Decimal);
            let tuple_ty: syn::Type = syn::parse_quote!((f64,));
            let url_ty: syn::Type = syn::parse_quote!(Url);

            let finite = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::Finite,
                false,
            )
            .unwrap()
            .to_string();
            assert!(finite.contains(":: verin :: Finite"));
            assert!(finite.contains("FiniteError"));
            assert!(finite.contains("struct Bound"));
            #[cfg(feature = "proptest")]
            assert!(finite.contains("float_finite_strategy"));

            let finite_no_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::Finite,
                true,
            )
            .unwrap()
            .to_string();
            assert!(finite_no_prop.contains(":: verin :: Finite"));
            assert!(!finite_no_prop.contains("Arbitrary"));

            let url_no_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &url_ty,
                &BoundaryDomainArgs::HttpUrl,
                true,
            )
            .unwrap()
            .to_string();
            assert!(url_no_prop.contains(":: verin :: HttpUrl"));
            assert!(url_no_prop.contains("parse_http_url"));
            assert!(url_no_prop.contains("fn host_str"));
            assert!(!url_no_prop.contains("Arbitrary"));

            let url_with_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &url_ty,
                &BoundaryDomainArgs::HttpUrl,
                false,
            )
            .unwrap()
            .to_string();
            assert!(url_with_prop.contains(":: verin :: HttpUrl"));
            #[cfg(feature = "proptest")]
            assert!(url_with_prop.contains("http_url_strategy"));

            let float_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: 0, scale: 2 },
                    max: DecimalLit { mantissa: 150, scale: 2 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_reducible
                    .contains(":: verin :: FloatInRange < 0i64 , 1u64 , 15i64 , 10u64 >")
            );
            assert!(float_reducible.contains("FloatRangeError"));
            #[cfg(feature = "proptest")]
            assert!(
                float_reducible
                    .contains("float_range_strategy :: < Self > (0i64 , 1u64 , 15i64 , 10u64)")
            );

            let float_irreducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: 25, scale: 2 },
                    max: DecimalLit { mantissa: 75, scale: 2 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_irreducible
                    .contains(":: verin :: FloatInRange < 25i64 , 100u64 , 75i64 , 100u64 >")
            );

            let float_small_and_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: 5, scale: 2 },
                    max: DecimalLit { mantissa: 120, scale: 2 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_small_and_reducible
                    .contains(":: verin :: FloatInRange < 5i64 , 100u64 , 12i64 , 10u64 >")
            );

            let float_int_tens = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: -20, scale: 0 },
                    max: DecimalLit { mantissa: 10, scale: 0 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_int_tens
                    .contains(":: verin :: FloatInRange < - 20i64 , 1u64 , 10i64 , 1u64 >")
            );

            let float_neg_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f32_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: -250, scale: 2 },
                    max: DecimalLit { mantissa: -10, scale: 2 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_neg_reducible
                    .contains(":: verin :: FloatInRange < - 25i64 , 10u64 , - 1i64 , 10u64 >")
            );

            let dec_scale = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &dec_ty,
                &BoundaryDomainArgs::DecimalScaleOnly(4),
                false,
            )
            .unwrap()
            .to_string();
            assert!(dec_scale.contains(":: verin :: DecimalMaxScale < 4u32 >"));
            assert!(dec_scale.contains("ScaleExceedsMax"));
            #[cfg(feature = "proptest")]
            assert!(
                dec_scale.contains(
                    "decimal_domain_strategy :: < Self > (- 1000000i128 , 0u32 , 1000000i128 , 0u32 , 4u32 ,)"
                )
            );

            let dec_range = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: 0, scale: 1 },
                    max: DecimalLit { mantissa: 1000, scale: 1 },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                dec_range.contains(":: verin :: DecimalInRange < 0i128 , 1u32 , 1000i128 , 1u32 >")
            );
            assert!(!dec_range.contains("DecimalMaxScale"));
            #[cfg(feature = "proptest")]
            assert!(dec_range.contains(
                "decimal_domain_strategy :: < Self > (0i128 , 1u32 , 1000i128 , 1u32 , 28u32 ,)"
            ));

            let dec_both = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &dec_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { mantissa: 1, scale: 2 },
                    max: DecimalLit { mantissa: 99_999_999, scale: 2 },
                    max_scale: Some(2),
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                dec_both.contains(
                    ":: verin :: And < :: verin :: DecimalInRange < 1i128 , 2u32 , 99999999i128 , 2u32 > , :: verin :: DecimalMaxScale < 2u32 > >"
                )
            );
            assert!(
                dec_both.contains(
                    "DecimalRangeScaleGate < 1i128 , 2u32 , 99999999i128 , 2u32 , 2u32 >"
                )
            );
            assert!(dec_both.contains("BelowMin"));
            assert!(dec_both.contains("AboveMax"));
            assert!(dec_both.contains("ScaleExceedsMax"));

            let uuid_ty: syn::Type = syn::parse_quote!(Uuid);
            let uuid_out = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &uuid_ty,
                &BoundaryDomainArgs::UuidVersion(7),
                false,
            )
            .unwrap()
            .to_string();
            assert!(uuid_out.contains("UuidVersion < 7u8 >"));
            assert!(uuid_out.contains("UuidVersionGate < 7u8 >"));
            assert!(uuid_out.contains("parse_uuid_version :: < 7u8 >"));
            assert!(uuid_out.contains("InvalidVariant"));
            assert!(uuid_out.contains("WrongVersion"));
        }

        #[test]
        fn rejects_scale_on_floats_and_unrepresentable_float_rationals() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("BadBound");
            let f64_ty: syn::Type = syn::parse_quote!(f64);
            let f32_ty: syn::Type = syn::parse_quote!(f32);

            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(2),
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 0, scale: 1 },
                        max: DecimalLit { mantissa: 10, scale: 1 },
                        max_scale: Some(2),
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: i128::from(i64::MAX) + 1, scale: 0 },
                        max: DecimalLit { mantissa: i128::from(i64::MAX) + 2, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 0, scale: 1 },
                        max: DecimalLit { mantissa: i128::from(i64::MAX) + 2, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 1, scale: 20 },
                        max: DecimalLit { mantissa: 10, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            let f32_ty: syn::Type = syn::parse_quote!(f32);
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 1, scale: 1 },
                        max: DecimalLit { mantissa: 1, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
        }

        #[test]
        fn rejects_decimal_mantissas_exceeding_96_bits() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("HugeDec");
            let dec_ty: syn::Type = syn::parse_quote!(Decimal);
            let over_96 = 1_i128 << 96;
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: -over_96, scale: 0 },
                        max: DecimalLit { mantissa: 1, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 0, scale: 0 },
                        max: DecimalLit { mantissa: over_96, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
        }

        #[test]
        fn rejects_inverted_float_ranges_and_accepts_equal_or_ordered_scales() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("FloatOrder");
            let f64_ty: syn::Type = syn::parse_quote!(f64);

            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 5, scale: 1 },
                        max: DecimalLit { mantissa: 50, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .is_ok()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 3, scale: 1 },
                        max: DecimalLit { mantissa: 25, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 25, scale: 2 },
                        max: DecimalLit { mantissa: 3, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .is_ok()
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod looks_like_float_or_decimal_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_float_or_decimal_range;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn detects_any_float_endpoint_and_rejects_int_ranges(
                a in 0u32..500u32,
                b in 0u32..500u32,
            ) {
                let fa = syn::LitFloat::new(&format!("{a}.5"), proc_macro2::Span::call_site());
                let fb = syn::LitFloat::new(&format!("{b}.5"), proc_macro2::Span::call_site());
                let r_pos: ExprRange = syn::parse2(quote!(#fa..=#fb)).unwrap();
                let r_neg: ExprRange = syn::parse2(quote!(-#fa..=#b)).unwrap();
                let r_end: ExprRange = syn::parse2(quote!(-#a..=#fb)).unwrap();
                let r_at_most: ExprRange = syn::parse2(quote!(..=-#fb)).unwrap();
                let r_int: ExprRange = syn::parse2(quote!(#a..=#b)).unwrap();
                let r_unbounded: ExprRange = syn::parse2(quote!(..)).unwrap();

                prop_assert!(looks_like_float_or_decimal_range(&r_pos));
                prop_assert!(looks_like_float_or_decimal_range(&r_neg));
                prop_assert!(looks_like_float_or_decimal_range(&r_end));
                prop_assert!(looks_like_float_or_decimal_range(&r_at_most));
                prop_assert!(!looks_like_float_or_decimal_range(&r_int));
                prop_assert!(!looks_like_float_or_decimal_range(&r_unbounded));
            }
        }
    }

    mod parse_decimal_or_float_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::parse_decimal_or_float_range;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_exact_mantissa_scale_and_rejects_malformed_ranges(
                a in 0i64..500i64,
                b in 0i64..500i64,
                frac in 0u32..99u32,
            ) {
                let fa = syn::LitFloat::new(&format!("{a}.{frac:02}"), proc_macro2::Span::call_site());
                let fb = syn::LitFloat::new(&format!("{b}.{frac:02}"), proc_macro2::Span::call_site());
                let r_pos: ExprRange = syn::parse2(quote!(#fa..=#fb)).unwrap();
                let (lo, hi) = parse_decimal_or_float_range(&r_pos).unwrap();
                prop_assert_eq!(lo.mantissa, i128::from(a) * 100 + i128::from(frac));
                prop_assert_eq!(lo.scale, 2);
                prop_assert_eq!(hi.mantissa, i128::from(b) * 100 + i128::from(frac));
                prop_assert_eq!(hi.scale, 2);

                let r_underscore: ExprRange = syn::parse2(quote!(0.01..=1_000.50)).unwrap();
                let (ulo, uhi) = parse_decimal_or_float_range(&r_underscore).unwrap();
                prop_assert_eq!((ulo.mantissa, ulo.scale), (1, 2));
                prop_assert_eq!((uhi.mantissa, uhi.scale), (100_050, 2));

                let r_neg: ExprRange = syn::parse2(quote!(-#fa..=#b)).unwrap();
                let (nlo, nhi) = parse_decimal_or_float_range(&r_neg).unwrap();
                prop_assert_eq!(nlo.mantissa, -(i128::from(a) * 100 + i128::from(frac)));
                prop_assert_eq!(nlo.scale, 2);
                prop_assert_eq!(nhi.mantissa, i128::from(b));
                prop_assert_eq!(nhi.scale, 0);

                let r_neg_int: ExprRange = syn::parse2(quote!(-#a..=#fb)).unwrap();
                let (ilo, ihi) = parse_decimal_or_float_range(&r_neg_int).unwrap();
                prop_assert_eq!(ilo.mantissa, -i128::from(a));
                prop_assert_eq!(ilo.scale, 0);
                prop_assert_eq!(ihi.mantissa, i128::from(b) * 100 + i128::from(frac));
                prop_assert_eq!(ihi.scale, 2);

                let r28: ExprRange =
                    syn::parse2(quote!(0.0000000000000000000000000001..=1.0)).unwrap();
                let (lo28, hi28) = parse_decimal_or_float_range(&r28).unwrap();
                prop_assert_eq!((lo28.mantissa, lo28.scale), (1, 28));
                prop_assert_eq!((hi28.mantissa, hi28.scale), (10, 1));

                for (bad, expected_msg) in [
                    (quote!(0.0..1.0), "closed inclusive range"),
                    (quote!(..=1.0), "closed inclusive range"),
                    (quote!(0.0..), "closed inclusive range"),
                    (quote!(1e2..=2.0), "scientific notation"),
                    (quote!(1E2..=2.0), "scientific notation"),
                    (quote!(0.00000000000000000000000000001..=1.0), "at most 28 fractional digits"),
                    (quote!(999999999999999999999999999999999999999999.0..=1.0), "invalid decimal"),
                    (quote!(-"x"..=1.0), "expected a numeric bound literal"),
                    (quote!("x"..=1.0), "expected a numeric bound literal"),
                    (quote!(0.0..="x"), "expected a numeric bound literal"),
                ] {
                    let r: ExprRange = syn::parse2(bad).unwrap();
                    let err = parse_decimal_or_float_range(&r).err().unwrap().to_string();
                    prop_assert!(err.contains(expected_msg));
                }
            }
        }
    }

    mod expand_boundary_domain {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{BoundaryDomainArgs, DecimalLit, expand_boundary_domain};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            #[allow(clippy::too_many_lines)]
            fn expands_all_boundary_variants_and_rejects_invalid_combinations(
                suffix in 1u32..500u32,
                scale in 0u32..=28u32,
                lo in -100i128..=100i128,
                span in 0i128..=100i128,
            ) {
                let hi = lo + span;
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Bound{suffix}");
                let f32_ty: syn::Type = syn::parse_quote!(f32);
                let f64_ty: syn::Type = syn::parse_quote!(f64);
                let dec_ty: syn::Type = syn::parse_quote!(Decimal);
                let tuple_ty: syn::Type = syn::parse_quote!((f64,));
                let url_ty: syn::Type = syn::parse_quote!(Url);

                let struct_sig = format!("struct {name}");

                let finite = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::Finite,
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(finite.contains(":: verin :: Finite"));
                prop_assert!(finite.contains("FiniteError"));
                prop_assert!(finite.contains(&struct_sig));
                #[cfg(feature = "proptest")]
                prop_assert!(finite.contains("float_finite_strategy"));

                let url_no_prop = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &url_ty,
                    &BoundaryDomainArgs::HttpUrl,
                    true,
                )
                .unwrap()
                .to_string();
                prop_assert!(url_no_prop.contains(":: verin :: HttpUrl"));
                prop_assert!(url_no_prop.contains("parse_http_url"));
                prop_assert!(url_no_prop.contains("fn host_str"));
                prop_assert!(!url_no_prop.contains("Arbitrary"));

                let url_with_prop = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &url_ty,
                    &BoundaryDomainArgs::HttpUrl,
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(url_with_prop.contains(":: verin :: HttpUrl"));
                #[cfg(feature = "proptest")]
                prop_assert!(url_with_prop.contains("http_url_strategy"));

                let float_dyn = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: lo * 10, scale: 1 },
                        max: DecimalLit { mantissa: hi * 10 + 5, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let lo_i64 = i64::try_from(lo).unwrap();
                let hi_i64 = i64::try_from(hi * 10 + 5).unwrap();
                let expected_dyn =
                    quote!(::verin::FloatInRange<#lo_i64, 1u64, #hi_i64, 10u64>).to_string();
                prop_assert!(float_dyn.contains(&expected_dyn));
                prop_assert!(float_dyn.contains("FloatRangeError"));
                #[cfg(feature = "proptest")]
                prop_assert!(float_dyn.contains("float_range_strategy"));

                let float_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 0, scale: 2 },
                        max: DecimalLit { mantissa: 150, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_reducible
                        .contains(":: verin :: FloatInRange < 0i64 , 1u64 , 15i64 , 10u64 >")
                );

                let float_small_and_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 5, scale: 2 },
                        max: DecimalLit { mantissa: 120, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_small_and_reducible
                        .contains(":: verin :: FloatInRange < 5i64 , 100u64 , 12i64 , 10u64 >")
                );

                let float_irreducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 25, scale: 2 },
                        max: DecimalLit { mantissa: 75, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_irreducible
                        .contains(":: verin :: FloatInRange < 25i64 , 100u64 , 75i64 , 100u64 >")
                );

                let float_int_tens = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: -20, scale: 0 },
                        max: DecimalLit { mantissa: 10, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_int_tens
                        .contains(":: verin :: FloatInRange < - 20i64 , 1u64 , 10i64 , 1u64 >")
                );

                let float_neg_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: -250, scale: 2 },
                        max: DecimalLit { mantissa: -10, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_neg_reducible
                        .contains(":: verin :: FloatInRange < - 25i64 , 10u64 , - 1i64 , 10u64 >")
                );

                let dec_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(scale),
                    false,
                )
                .unwrap()
                .to_string();
                let expected_scale_pred = quote!(::verin::DecimalMaxScale<#scale>).to_string();
                prop_assert!(dec_scale.contains(&expected_scale_pred));
                prop_assert!(dec_scale.contains("ScaleExceedsMax"));
                #[cfg(feature = "proptest")]
                {
                    let expected_scale_arb = format!(
                        "decimal_domain_strategy :: < Self > (- 1000000i128 , 0u32 , 1000000i128 , 0u32 , {scale}u32 ,)"
                    );
                    prop_assert!(dec_scale.contains(&expected_scale_arb));
                }

                let dec_both = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: lo, scale: 0 },
                        max: DecimalLit { mantissa: hi, scale: 0 },
                        max_scale: Some(scale),
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let rp = quote!(::verin::DecimalInRange<#lo, 0u32, #hi, 0u32>);
                let sp = quote!(::verin::DecimalMaxScale<#scale>);
                let expected_both_pred = quote!(::verin::And<#rp, #sp>).to_string();
                let expected_range_scale_gate =
                    quote!(DecimalRangeScaleGate<#lo, 0u32, #hi, 0u32, #scale>).to_string();
                prop_assert!(dec_both.contains(&expected_both_pred));
                prop_assert!(dec_both.contains(&expected_range_scale_gate));
                prop_assert!(dec_both.contains("BelowMin"));
                prop_assert!(dec_both.contains("AboveMax"));
                prop_assert!(dec_both.contains("ScaleExceedsMax"));

                let dec_tuple = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &tuple_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: lo, scale: 0 },
                        max: DecimalLit { mantissa: hi, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let expected_tuple_pred =
                    quote!(::verin::DecimalInRange<#lo, 0u32, #hi, 0u32>).to_string();
                prop_assert!(dec_tuple.contains(&expected_tuple_pred));
                prop_assert!(!dec_tuple.contains("DecimalMaxScale"));

                let err_float_scale_only = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(scale),
                    false,
                )
                .is_err();
                prop_assert!(err_float_scale_only);

                let err_float_with_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: lo, scale: 0 },
                        max: DecimalLit { mantissa: hi, scale: 0 },
                        max_scale: Some(scale),
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_float_with_scale);

                let err_min_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: i128::from(i64::MAX) + 1, scale: 0 },
                        max: DecimalLit { mantissa: i128::from(i64::MAX) + 2, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_min_overflow);

                let err_max_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 0, scale: 0 },
                        max: DecimalLit { mantissa: i128::from(i64::MAX) + 2, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_max_overflow);

                let err_den_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 1, scale: 20 },
                        max: DecimalLit { mantissa: 1, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_den_overflow);
                let err_uninhabited_f32 = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 1, scale: 1 },
                        max: DecimalLit { mantissa: 1, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_uninhabited_f32);

                let over_96 = 1_i128 << 96;
                let err_dec_min_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: -over_96, scale: 0 },
                        max: DecimalLit { mantissa: hi, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_dec_min_overflow);
                let err_dec_max_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: lo, scale: 0 },
                        max: DecimalLit { mantissa: over_96, scale: 0 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_dec_max_overflow);

                let ok_float_eq = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 5, scale: 1 },
                        max: DecimalLit { mantissa: 50, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .is_ok();
                prop_assert!(ok_float_eq);

                let ok_float_cross_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 25, scale: 2 },
                        max: DecimalLit { mantissa: 3, scale: 1 },
                        max_scale: None,
                    },
                    false,
                )
                .is_ok();
                prop_assert!(ok_float_cross_scale);

                let err_float_inverted = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: DecimalLit { mantissa: 3, scale: 1 },
                        max: DecimalLit { mantissa: 25, scale: 2 },
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_float_inverted);

                let uuid_ty: syn::Type = syn::parse_quote!(Uuid);
                let uuid_out = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &uuid_ty,
                    &BoundaryDomainArgs::UuidVersion(4),
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(uuid_out.contains("UuidVersion < 4u8 >"));
                prop_assert!(uuid_out.contains("parse_uuid_version :: < 4u8 >"));
            }
        }
    }
}
