//! Implementation of `#[verin::model]` with field constraints and
//! `#[verin::check(Variant, "message", Self::method)]` cross-field invariants.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Expr, Fields, Ident, ItemStruct, LitInt, LitStr, Token, Type, Visibility};

use crate::domain_collection::{extract_map_kv_types_opt, extract_vec_elem_type_opt};
use crate::domain_str::parse_usize_range;
use crate::schema_emit::{ModelArbField, emit_model_arbitrary};
use crate::serde_emit::{ModelSerdeField, emit_model_serde};
use crate::verus_emit::{ModelVerusCheck, emit_model_verus};

enum CheckMode {
    SelfRef(Box<Expr>),
    FieldsWithSpec { exec_expr: Box<Expr>, spec_expr: Box<Expr> },
}

struct CheckSpec {
    variant: Ident,
    message: LitStr,
    mode: CheckMode,
}

impl Parse for CheckSpec {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let variant: Ident = input.parse()?;
        let _: Token![,] = input.parse()?;
        let message: LitStr = input.parse()?;
        let _: Token![,] = input.parse()?;
        let mode = if input.peek2(Token![=]) {
            let exec_key: Ident = input.parse()?;
            if exec_key != "exec" {
                return Err(syn::Error::new(
                    exec_key.span(),
                    "expected `exec = ...` in Verus-verified `#[verin::check(...)]`",
                ));
            }
            drop(input.parse::<Token![=]>());
            let exec_expr: Expr = input.parse()?;
            let _: Token![,] = input.parse()?;
            let spec_key: Ident = input.parse()?;
            if spec_key != "spec" {
                return Err(syn::Error::new(
                    spec_key.span(),
                    "expected `spec = ...` after `exec = ...` in `#[verin::check(...)]`",
                ));
            }
            let _: Token![=] = input.parse()?;
            let spec_expr: Expr = input.parse()?;
            CheckMode::FieldsWithSpec {
                exec_expr: Box::new(exec_expr),
                spec_expr: Box::new(spec_expr),
            }
        } else {
            let check_expr: Expr = input.parse()?;
            CheckMode::SelfRef(Box::new(check_expr))
        };
        if !input.is_empty() {
            return Err(input.error("unexpected extra tokens in `#[verin::check(...)]`"));
        }
        Ok(Self { variant, message, mode })
    }
}

enum FieldConstraint {
    DateRange(i32, i32),
    DateAtLeast(i32),
    DateAtMost(i32),
    LenItems(usize, usize),
    LenEntries(usize, usize),
    Bytes(usize, usize),
    Chars(usize, usize),
    NonEmpty,
    NumWithin(i128, i128),
    NumAtLeast(i128),
    NumAtMost(i128),
}

fn ymd_to_ce_days_macro(year: i32, month: u32, day: u32) -> Option<i32> {
    if day < 1 {
        return None;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468 + 719_163;
    i32::try_from(days).ok()
}

fn looks_like_date_literal(input: ParseStream<'_>) -> bool {
    input.peek(LitInt) && input.peek2(Token![-]) && input.peek3(LitInt)
}

fn parse_date_literal(input: ParseStream<'_>) -> syn::Result<(i32, Span)> {
    let year_lit: LitInt = input.parse()?;
    let span = year_lit.span();
    let year: i32 = year_lit.base10_parse()?;
    let _: Token![-] = input.parse()?;
    let month_lit: LitInt = input.parse()?;
    let month: u32 = month_lit.base10_parse()?;
    let _: Token![-] = input.parse()?;
    let day_lit: LitInt = input.parse()?;
    let day: u32 = day_lit.base10_parse()?;
    let days = ymd_to_ce_days_macro(year, month, day).ok_or_else(|| {
        syn::Error::new(span, format!("invalid Gregorian date `{year:04}-{month:02}-{day:02}`"))
    })?;
    Ok((days, span))
}

fn parse_signed_i128(input: ParseStream<'_>) -> syn::Result<i128> {
    if input.parse::<Token![-]>().is_ok() {
        let lit: LitInt = input.parse()?;
        let neg = format!("-{}", lit.base10_digits());
        neg.parse::<i128>()
            .map_err(|err| syn::Error::new(lit.span(), format!("invalid integer bound: {err}")))
    } else {
        let lit: LitInt = input.parse()?;
        lit.base10_parse::<i128>()
    }
}

impl Parse for FieldConstraint {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let constraint = if let Ok(ident) = input.parse::<Ident>() {
            match ident.to_string().as_str() {
                "len" => {
                    let (min, max) = parse_usize_range(input)?;
                    Self::LenItems(min, max)
                }
                "len_entries" => {
                    let (min, max) = parse_usize_range(input)?;
                    Self::LenEntries(min, max)
                }
                "bytes" => {
                    let (min, max) = parse_usize_range(input)?;
                    Self::Bytes(min, max)
                }
                "chars" => {
                    let (min, max) = parse_usize_range(input)?;
                    Self::Chars(min, max)
                }
                "non_empty" => Self::NonEmpty,
                other => {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!("unrecognized `#[verin(...)]` field constraint `{other}`"),
                    ));
                }
            }
        } else if input.parse::<Token![..=]>().is_ok() {
            if looks_like_date_literal(input) {
                let (max_days, _) = parse_date_literal(input)?;
                Self::DateAtMost(max_days)
            } else {
                let max = parse_signed_i128(input)?;
                Self::NumAtMost(max)
            }
        } else if looks_like_date_literal(input) {
            let (min_days, span) = parse_date_literal(input)?;
            if input.parse::<Token![..=]>().is_ok() {
                let (max_days, _) = parse_date_literal(input)?;
                if min_days > max_days {
                    return Err(syn::Error::new(
                        span,
                        "date range minimum must be less than or equal to maximum",
                    ));
                }
                Self::DateRange(min_days, max_days)
            } else if input.parse::<Token![..]>().is_ok() {
                if !input.is_empty() {
                    return Err(input
                        .error("use inclusive `..=` date ranges like `2025-01-01..=2035-12-31`"));
                }
                Self::DateAtLeast(min_days)
            } else {
                return Err(input.error("expected `..=` or `..` after date literal"));
            }
        } else {
            let min = parse_signed_i128(input)?;
            if input.parse::<Token![..=]>().is_ok() {
                let max = parse_signed_i128(input)?;
                Self::NumWithin(min, max)
            } else if input.parse::<Token![..]>().is_ok() {
                if !input.is_empty() {
                    return Err(input.error("use inclusive `..=` numeric ranges like `0..=100`"));
                }
                Self::NumAtLeast(min)
            } else {
                return Err(input.error("expected `..=` or `..` after numeric bound"));
            }
        };

        if !input.is_empty() {
            return Err(
                input.error("unexpected trailing tokens in `#[verin(...)]` field constraint")
            );
        }
        Ok(constraint)
    }
}

fn is_verin_check_attr(attr: &Attribute) -> bool {
    let segs: Vec<String> = attr.path().segments.iter().map(|s| s.ident.to_string()).collect();
    matches!(segs.as_slice(), [a, b] if a == "verin" && b == "check")
}

fn snake_to_pascal(ident: &Ident) -> Ident {
    let mut out = String::new();
    for part in ident.to_string().split('_').filter(|s| !s.is_empty()) {
        for (idx, ch) in part.chars().enumerate() {
            if idx == 0 {
                out.extend(ch.to_uppercase());
            } else {
                out.push(ch);
            }
        }
    }
    format_ident!("{out}", span = ident.span())
}

fn constraint_tokens(
    constraint: &FieldConstraint,
    field_ty: &Type,
) -> (TokenStream, TokenStream, TokenStream) {
    match constraint {
        FieldConstraint::DateRange(min, max) => (
            quote! { ::verin::DateInRange<#min, #max> },
            quote! { ::verin::RangeError<#field_ty> },
            quote! { ::verin::__private::force_gate::<::verin::__private::DateRangeGate<#min, #max>>(); },
        ),
        FieldConstraint::DateAtLeast(min) => (
            quote! { ::verin::DateAtLeast<#min> },
            quote! { ::verin::BelowMin<#field_ty> },
            quote! {},
        ),
        FieldConstraint::DateAtMost(max) => (
            quote! { ::verin::DateAtMost<#max> },
            quote! { ::verin::AboveMax<#field_ty> },
            quote! {},
        ),
        FieldConstraint::LenItems(min, max) => (
            quote! { ::verin::LenItems<#min, #max> },
            quote! { ::verin::LenError },
            quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
        ),
        FieldConstraint::LenEntries(min, max) => (
            quote! { ::verin::LenEntries<#min, #max> },
            quote! { ::verin::LenError },
            quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
        ),
        FieldConstraint::Bytes(min, max) => (
            quote! { ::verin::StrRule<::verin::LenBytes<#min, #max>> },
            quote! { ::verin::ByteLenError },
            quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
        ),
        FieldConstraint::Chars(min, max) => (
            quote! { ::verin::StrRule<::verin::LenChars<#min, #max>> },
            quote! { ::verin::CharLenError },
            quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
        ),
        FieldConstraint::NonEmpty => (
            quote! { ::verin::StrRule<::verin::NonEmpty> },
            quote! { ::verin::EmptyError },
            quote! {},
        ),
        FieldConstraint::NumWithin(min, max) => (
            quote! { ::verin::Within<#min, #max> },
            quote! { ::verin::RangeError<#field_ty> },
            quote! { ::verin::__private::force_gate::<::verin::__private::WithinGate<#field_ty, #min, #max>>(); },
        ),
        FieldConstraint::NumAtLeast(min) => (
            quote! { ::verin::AtLeast<#min> },
            quote! { ::verin::BelowMin<#field_ty> },
            quote! { ::verin::__private::force_gate::<::verin::__private::AtLeastGate<#field_ty, #min>>(); },
        ),
        FieldConstraint::NumAtMost(max) => (
            quote! { ::verin::AtMost<#max> },
            quote! { ::verin::AboveMax<#field_ty> },
            quote! { ::verin::__private::force_gate::<::verin::__private::AtMostGate<#field_ty, #max>>(); },
        ),
    }
}

fn field_arb_spec<'a>(
    ident: &'a Ident,
    field_ty: &Type,
    constraint: Option<&FieldConstraint>,
) -> ModelArbField<'a> {
    let fallback_any = || ModelArbField {
        ident,
        strat_expr: quote! { ::verin::__private::proptest::arbitrary::any::<#field_ty>() },
    };
    let Some(c) = constraint else {
        return fallback_any();
    };
    let strat_expr = match c {
        FieldConstraint::DateRange(min, max) => {
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::DateAtLeast(min) => {
            let max = min.saturating_add(36_500);
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::DateAtMost(max) => {
            let min = max.saturating_sub(36_500);
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::LenItems(min, max) => {
            if let Some(elem_ty) = extract_vec_elem_type_opt(field_ty) {
                quote! { ::verin::__private::bounded_vec_strategy::<#elem_ty>(#min, #max) }
            } else {
                return fallback_any();
            }
        }
        FieldConstraint::LenEntries(min, max) => {
            if let Some((k, v)) = extract_map_kv_types_opt(field_ty) {
                quote! { ::verin::__private::bounded_map_strategy::<#k, #v>(#min, #max) }
            } else {
                return fallback_any();
            }
        }
        FieldConstraint::Bytes(min, max) => quote! {
            ::verin::__private::bounded_str_strategy(
                0,
                ::core::option::Option::None,
                #min,
                ::core::option::Option::Some(#max),
            )
        },
        FieldConstraint::Chars(min, max) => quote! {
            ::verin::__private::bounded_str_strategy(
                #min,
                ::core::option::Option::Some(#max),
                0,
                ::core::option::Option::None,
            )
        },
        FieldConstraint::NonEmpty => quote! {
            ::verin::__private::bounded_str_strategy(
                1,
                ::core::option::Option::None,
                1,
                ::core::option::Option::None,
            )
        },
        FieldConstraint::NumWithin(min, max) => {
            quote! { ::verin::__private::bounded_int_strategy::<#field_ty>(#min, #max) }
        }
        FieldConstraint::NumAtLeast(min) => quote! {
            ::verin::__private::bounded_int_strategy::<#field_ty>(
                #min,
                <#field_ty as ::verin::Numeric>::MAX_I128,
            )
        },
        FieldConstraint::NumAtMost(max) => quote! {
            ::verin::__private::bounded_int_strategy::<#field_ty>(
                <#field_ty as ::verin::Numeric>::MIN_I128,
                #max,
            )
        },
    };
    ModelArbField { ident, strat_expr }
}

fn parse_model_attr(attr: &TokenStream) -> syn::Result<bool> {
    if attr.is_empty() {
        return Ok(false);
    }
    let ident: Ident = syn::parse2(attr.clone()).map_err(|_| {
        syn::Error::new(Span::call_site(), "`#[verin::model]` only accepts optional `no_proptest`")
    })?;
    if ident == "no_proptest" {
        Ok(true)
    } else {
        Err(syn::Error::new(
            ident.span(),
            format!("unrecognized `#[verin::model]` argument `{ident}`; expected `no_proptest`"),
        ))
    }
}

/// Expand `#[verin::model]` on a named-field struct.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the model attributes, struct shape, field
/// constraints, or `#[verin::check(...)]` invariants are invalid.
#[allow(clippy::too_many_lines)]
pub fn expand(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let no_proptest = parse_model_attr(attr)?;

    let item_struct: ItemStruct = syn::parse2(item)?;
    if !item_struct.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_struct.generics.span(),
            "`#[verin::model]` does not support generic type parameters yet",
        ));
    }

    let Fields::Named(ref named) = item_struct.fields else {
        return Err(syn::Error::new(
            item_struct.fields.span(),
            "`#[verin::model]` requires a struct with named fields",
        ));
    };

    if named.named.is_empty() {
        return Err(syn::Error::new(named.span(), "`#[verin::model]` requires at least one field"));
    }

    let mut struct_attrs = Vec::new();
    let mut checks = Vec::new();
    for attr in &item_struct.attrs {
        if is_verin_check_attr(attr) {
            checks.push(attr.parse_args::<CheckSpec>()?);
        } else {
            struct_attrs.push(attr.clone());
        }
    }

    let vis = &item_struct.vis;
    let name = &item_struct.ident;
    let err_name = format_ident!("{name}Error");

    let mut clean_fields = Vec::new();
    let mut field_idents = Vec::new();
    let mut field_tys = Vec::new();
    let mut field_preds: Vec<Option<TokenStream>> = Vec::new();
    let mut field_constraints: Vec<Option<FieldConstraint>> = Vec::new();
    let mut has_date_fields = false;
    let mut gates = Vec::new();
    let mut err_variants = Vec::new();
    let mut display_arms = Vec::new();
    let mut fast_checks = Vec::new();
    let mut all_checks = Vec::new();
    let mut getters = Vec::new();

    for (ident, field) in named.named.iter().filter_map(|f| f.ident.as_ref().map(|id| (id, f))) {
        if !matches!(field.vis, Visibility::Inherited) {
            return Err(syn::Error::new(
                field.vis.span(),
                "fields of `#[verin::model]` must be private to protect the construction boundary",
            ));
        }

        let ty = &field.ty;
        let mut kept_attrs = Vec::new();
        let mut field_constraint: Option<FieldConstraint> = None;

        for attr in &field.attrs {
            if attr.path().is_ident("verin") {
                if field_constraint.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "duplicate `#[verin(...)]` constraint on field",
                    ));
                }
                field_constraint = Some(attr.parse_args::<FieldConstraint>()?);
            } else {
                kept_attrs.push(attr.clone());
            }
        }

        clean_fields.push(quote! {
            #(#kept_attrs)*
            #ident: #ty
        });
        field_idents.push(ident.clone());
        field_tys.push(ty.clone());

        let getter_doc = format!("Borrow the validated `{ident}` field.");
        getters.push(quote! {
            #[doc = #getter_doc]
            #[inline]
            #[must_use]
            #vis const fn #ident(&self) -> &#ty {
                &self.#ident
            }
        });

        if let Some(ref constraint) = field_constraint {
            if matches!(
                constraint,
                FieldConstraint::DateRange(..)
                    | FieldConstraint::DateAtLeast(_)
                    | FieldConstraint::DateAtMost(_)
            ) {
                has_date_fields = true;
            }
            let (pred_ty, field_err_ty, gate_stmt) = constraint_tokens(constraint, ty);
            field_preds.push(Some(pred_ty.clone()));
            if !gate_stmt.is_empty() {
                gates.push(quote! { const _: () = { #gate_stmt }; });
            }
            let variant = snake_to_pascal(ident);
            let field_label = ident.to_string();
            let variant_doc = format!("Field `{ident}` violated its domain constraint.");
            err_variants.push(quote! {
                #[doc = #variant_doc]
                #variant(#field_err_ty),
            });
            display_arms.push(quote! {
                Self::#variant(inner) => ::core::write!(f, "field `{}`: {inner}", #field_label),
            });
            fast_checks.push(quote! {
                if let ::core::result::Result::Err(err) = <#pred_ty as ::verin::Predicate<#ty>>::check(&#ident) {
                    return ::core::result::Result::Err(#err_name::#variant(err));
                }
            });
            all_checks.push(quote! {
                if let ::core::result::Result::Err(err) = <#pred_ty as ::verin::Predicate<#ty>>::check(&#ident) {
                    __collector.push(#err_name::#variant(err));
                }
            });
        } else {
            field_preds.push(None);
        }
        field_constraints.push(field_constraint);
    }

    let has_field_constraints = field_preds.iter().any(Option::is_some);
    let any_verus_spec = checks.iter().any(|c| matches!(c.mode, CheckMode::FieldsWithSpec { .. }));
    if any_verus_spec
        && (has_field_constraints || checks.iter().any(|c| matches!(c.mode, CheckMode::SelfRef(_))))
    {
        return Err(syn::Error::new(
            name.span(),
            "`#[verin::model]` with `exec = ..., spec = ...` checks cannot mix plain `#[verin::check]` or field-level `#[verin(...)]` predicates",
        ));
    }

    let mut inv_fast_checks = Vec::new();
    let mut inv_all_checks = Vec::new();
    let mut verus_checks = Vec::new();
    for check in &checks {
        let variant = &check.variant;
        let msg = &check.message;
        let variant_doc = format!("Cross-field invariant violated: {}", msg.value());
        err_variants.push(quote! {
            #[doc = #variant_doc]
            #variant,
        });
        display_arms.push(quote! {
            Self::#variant => f.write_str(#msg),
        });
        match &check.mode {
            CheckMode::SelfRef(expr) => {
                inv_fast_checks.push(quote! {
                    if !(#expr)(&__candidate) {
                        return ::core::result::Result::Err(#err_name::#variant);
                    }
                });
                inv_all_checks.push(quote! {
                    if !(#expr)(&__candidate) {
                        __collector.push(#err_name::#variant);
                    }
                });
            }
            CheckMode::FieldsWithSpec { exec_expr, spec_expr } => {
                inv_fast_checks.push(quote! {
                    if !(#exec_expr)(#(&#field_idents),*) {
                        return ::core::result::Result::Err(#err_name::#variant);
                    }
                });
                inv_all_checks.push(quote! {
                    if !(#exec_expr)(#(&#field_idents),*) {
                        __collector.push(#err_name::#variant);
                    }
                });
                verus_checks.push(ModelVerusCheck {
                    variant,
                    exec_expr: exec_expr.as_ref(),
                    spec_expr: spec_expr.as_ref(),
                });
            }
        }
    }

    if err_variants.is_empty() {
        return Err(syn::Error::new(
            name.span(),
            "`#[verin::model]` requires at least one field constraint or `#[verin::check(...)]`",
        ));
    }

    let into_parts_ret = if field_tys.len() == 1 {
        let ty = &field_tys[0];
        quote! { #ty }
    } else {
        quote! { (#(#field_tys),*) }
    };
    let into_parts_body = if field_idents.len() == 1 {
        let id = &field_idents[0];
        quote! { self.#id }
    } else {
        quote! { (#(self.#field_idents),*) }
    };

    let serde_fields: Vec<ModelSerdeField<'_>> = field_idents
        .iter()
        .zip(field_tys.iter())
        .zip(field_preds)
        .map(|((ident, ty), pred_ty)| ModelSerdeField { ident, ty, pred_ty })
        .collect();
    let serde_impls = emit_model_serde(name, &serde_fields, has_date_fields);
    let arb_impls = if no_proptest {
        TokenStream::new()
    } else {
        let arb_fields: Vec<ModelArbField<'_>> = field_idents
            .iter()
            .zip(field_tys.iter())
            .zip(field_constraints.iter())
            .map(|((ident, ty), constraint)| field_arb_spec(ident, ty, constraint.as_ref()))
            .collect();
        emit_model_arbitrary(name, &arb_fields)
    };

    let (struct_and_core_impl, try_new_all_body) = if any_verus_spec {
        let verus_impl = emit_model_verus(
            vis,
            name,
            &struct_attrs,
            &clean_fields,
            &field_idents,
            &field_tys,
            &err_name,
            &verus_checks,
            &into_parts_ret,
            &into_parts_body,
        );
        let core = quote! {
            ::verin::__verin_if_not_verus! {
                #(#struct_attrs)*
                #vis struct #name {
                    #(#clean_fields,)*
                }

                impl #name {
                    /// Fail-fast constructor enforcing every cross-field invariant
                    /// before constructing `Self`.
                    ///
                    /// # Errors
                    ///
                    /// Returns the first invariant error encountered.
                    #[inline]
                    #vis fn try_new(#(#field_idents: #field_tys),*) -> ::core::result::Result<Self, #err_name> {
                        #(#inv_fast_checks)*
                        ::core::result::Result::Ok(Self { #(#field_idents),* })
                    }

                    #(#getters)*

                    /// Consume the model and return its validated fields in declaration order.
                    #[inline]
                    #[must_use]
                    #vis fn into_parts(self) -> #into_parts_ret {
                        #into_parts_body
                    }
                }
            }

            #verus_impl
        };
        let all_body = quote! {
            #(#inv_all_checks)*
            match __collector.into_report() {
                ::core::option::Option::Some(report) => ::core::result::Result::Err(report),
                ::core::option::Option::None => {
                    ::core::result::Result::Ok(Self { #(#field_idents),* })
                }
            }
        };
        (core, all_body)
    } else {
        let inv_all_block = if inv_all_checks.is_empty() {
            quote! {}
        } else {
            quote! {
                if __collector.is_empty() {
                    #(#inv_all_checks)*
                }
            }
        };
        let core = quote! {
            #(#struct_attrs)*
            #vis struct #name {
                #(#clean_fields,)*
            }

            impl #name {
                /// Fail-fast constructor enforcing every field constraint and
                /// cross-field invariant in declaration order.
                ///
                /// # Errors
                ///
                /// Returns the first field or invariant error encountered.
                #[inline]
                #vis fn try_new(#(#field_idents: #field_tys),*) -> ::core::result::Result<Self, #err_name> {
                    #(#fast_checks)*
                    let __candidate = Self { #(#field_idents),* };
                    #(#inv_fast_checks)*
                    ::core::result::Result::Ok(__candidate)
                }

                #(#getters)*

                /// Consume the model and return its validated fields in declaration order.
                #[inline]
                #[must_use]
                #vis fn into_parts(self) -> #into_parts_ret {
                    #into_parts_body
                }
            }
        };
        let all_body = quote! {
            #(#all_checks)*
            let __candidate = Self { #(#field_idents),* };
            #inv_all_block
            match __collector.into_report() {
                ::core::option::Option::Some(report) => ::core::result::Result::Err(report),
                ::core::option::Option::None => ::core::result::Result::Ok(__candidate),
            }
        };
        (core, all_body)
    };

    Ok(quote! {
        #(#gates)*

        const _: () = {
            fn assert_value<T: ::verin::Value>() {}
            fn assert_model_fields() {
                #( assert_value::<#field_tys>(); )*
            }
            let _ = assert_model_fields;
        };

        /// Domain validation error returned when constructing this model.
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

        #struct_and_core_impl

        impl ::verin::Value for #name {}

        impl #name {
            /// Bounded multi-error constructor collecting up to
            /// [`verin::DEFAULT_MAX_REPORT_ERRORS`] failures for user-facing
            /// validation responses.
            ///
            /// # Errors
            ///
            /// Returns a [`verin::ValidationReport`] listing failing fields or
            /// violated cross-field invariants.
            #[inline]
            #vis fn try_new_all(
                #(#field_idents: #field_tys),*
            ) -> ::core::result::Result<Self, ::verin::ValidationReport<#err_name>> {
                Self::try_new_all_capped(::verin::DEFAULT_MAX_REPORT_ERRORS, #(#field_idents),*)
            }

            /// Bounded multi-error constructor with an explicit error cap.
            ///
            /// # Errors
            ///
            /// Returns a [`verin::ValidationReport`] capped at `max_errors.max(1)`.
            #[inline]
            #vis fn try_new_all_capped(
                max_errors: usize,
                #(#field_idents: #field_tys),*
            ) -> ::core::result::Result<Self, ::verin::ValidationReport<#err_name>> {
                let mut __collector = ::verin::ValidationCollector::with_limit(max_errors);
                #try_new_all_body
            }
        }

        #serde_impls
        #arb_impls
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod check_spec {
        mod parse {
            use quote::quote;

            use super::super::super::{CheckMode, CheckSpec};

            #[test]
            fn parses_self_ref_and_fields_with_spec_checks() {
                let is_verus_mode = |mode: &CheckMode| match mode {
                    CheckMode::SelfRef(_) => false,
                    CheckMode::FieldsWithSpec { .. } => true,
                };

                let self_ref: CheckSpec =
                    syn::parse2(quote!(BadOrder, "end before start", Self::valid)).unwrap();
                assert_eq!(self_ref.variant, "BadOrder");
                assert!(!is_verus_mode(&self_ref.mode));

                let verus_spec: CheckSpec = syn::parse2(quote!(
                    Empty,
                    "start < end",
                    exec = Self::check_span,
                    spec = Self::spec_span
                ))
                .unwrap();
                assert_eq!(verus_spec.variant, "Empty");
                assert!(is_verus_mode(&verus_spec.mode));
            }

            #[test]
            fn rejects_malformed_check_specs() {
                for bad in [
                    quote!(123, "msg", Self::ok),
                    quote!(V "msg", Self::ok),
                    quote!(V, 123, Self::ok),
                    quote!(V, "msg" Self::ok),
                    quote!(V, "msg", @),
                    quote!(V, "msg", Self::ok extra),
                    quote!(Bad, "bad", wrong = Self::a, spec = Self::b),
                    quote!(Bad, "bad", exec = Self::a, wrong = Self::b),
                    quote!(Bad, "bad", 123 = Self::a, spec = Self::b),
                    quote!(Bad, "bad", exec = , spec = Self::b),
                    quote!(Bad, "bad", exec = Self::a spec = Self::b),
                    quote!(Bad, "bad", exec = Self::a, 123 = Self::b),
                    quote!(Bad, "bad", exec = Self::a, spec Self::b),
                    quote!(Bad, "bad", exec = Self::a, spec = ),
                    quote!(Bad, "bad", exec = Self::a, spec = Self::b extra),
                ] {
                    assert!(syn::parse2::<CheckSpec>(bad).is_err());
                }
            }
        }
    }

    mod field_constraint {
        mod parse {
            use quote::quote;

            use super::super::super::FieldConstraint;

            #[test]
            fn parses_all_valid_field_constraints() {
                for ok in [
                    quote!(2024 - 02 - 29..=2035 - 04 - 30),
                    quote!(0000 - 01 - 01..=2026 - 01 - 01),
                    quote!(2000 - 02 - 29..=2025 - 11 - 30),
                    quote!(2025 - 02 - 28..=2025 - 03 - 31),
                    quote!(2025 - 01 - 01..),
                    quote!(..=2035 - 12 - 31),
                    quote!(len(1..=3)),
                    quote!(len_entries(0..=8)),
                    quote!(bytes(1..=16)),
                    quote!(chars(1..=16)),
                    quote!(non_empty),
                    quote!(-5..=5),
                    quote!(1..),
                    quote!(..=10),
                    quote!(..=-5),
                ] {
                    assert!(syn::parse2::<FieldConstraint>(ok).is_ok());
                }
            }

            #[test]
            fn rejects_all_invalid_field_constraints() {
                for bad in [
                    quote!(bogus),
                    quote!(len("x")),
                    quote!(len_entries("x")),
                    quote!(bytes("x")),
                    quote!(chars("x")),
                    quote!(non_empty extra),
                    quote!(2025 - 01 - 00..=2025 - 01 - 02),
                    quote!(2025 - 13 - 01..=2026 - 01 - 01),
                    quote!(2025 - 02 - 29..=2026 - 01 - 01),
                    quote!(2025 - 01 - 01..=2025 - 01 - 99),
                    quote!(999999999 - 01 - 01..=999999999 - 01 - 02),
                    quote!(2026 - 01 - 01..=2025 - 01 - 01),
                    quote!(2025 - 01 - 01..2026 - 01 - 01),
                    quote!(2025 - 01 - 01),
                    quote!(..=2025 - 02 - 29),
                    quote!(2025 - 02 - 29..),
                    quote!(2025 - 01 - 01..="x"),
                    quote!(2025 - 01 - 01..=2025 - 99 - 01),
                    quote!(9999999999999999999999999999999 - 01 - 01..=2026 - 01 - 01),
                    quote!(2025 - 01 - 01..=2026 + 01 - 01),
                    quote!(2025 - 01 - 01..=2026 - x - 01),
                    quote!(2025 - 9999999999999999999999999 - 01..=2026 - 01 - 01),
                    quote!(2025 - 01 + 01..=2026 - 01 - 01),
                    quote!(2025 - 01 - x..=2026 - 01 - 01),
                    quote!(2025 - 01 - 9999999999999999999999999..=2026 - 01 - 01),
                    quote!(1..10),
                    quote!(1),
                    quote!(-999999999999999999999999999999999999999999..=0),
                    quote!("x"..=1),
                    quote!(-"x"..=1),
                    quote!(1..="x"),
                    quote!(..="x"),
                ] {
                    assert!(syn::parse2::<FieldConstraint>(bad).is_err());
                }
            }
        }
    }

    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn expands_plain_single_multi_and_verus_verified_models() {
            let multi = expand(
                &quote!(),
                quote!(
                    /// Doc comment kept on model.
                    #[foo::check]
                    #[verin::other]
                    #[verin::check(BadOrder, "end before start", Self::valid)]
                    pub struct Multi {
                        #[verin(2024-02-29..=2035-04-30)]
                        start_date: NaiveDate,
                        #[verin(2025-01-01..)]
                        b: NaiveDate,
                        #[verin(..=2035-12-31)]
                        c: NaiveDate,
                        #[verin(len(1..=3))]
                        d: Vec<u8>,
                        #[verin(len_entries(0..=8))]
                        e: BTreeMap<u8, u8>,
                        #[verin(bytes(1..=16))]
                        f: String,
                        #[verin(chars(1..=16))]
                        g: String,
                        #[verin(non_empty)]
                        h: String,
                        #[verin(-5..=5)]
                        i: i8,
                        #[verin(1..)]
                        j: u8,
                        #[verin(..=10)]
                        k: u8,
                        /// Plain field without inline attr.
                        plain: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(multi.contains("StartDate"));
            assert!(multi.contains("BadOrder"));

            assert!(
                expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct Single {
                            #[verin(0000-01-01..=2026-01-01)]
                            only: NaiveDate,
                        }
                    ),
                )
                .is_ok()
            );

            assert!(
                expand(
                    &quote!(),
                    quote!(
                        pub struct AliasFields {
                            #[verin(len(1..=3))]
                            v: MyVecAlias,
                            #[verin(len_entries(0..=4))]
                            m: MyMapAlias,
                        }
                    ),
                )
                .is_ok()
            );

            for ok in [
                quote!(
                    #[derive(Clone)]
                    #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                    pub struct VerifiedOne {
                        value: usize,
                    }
                ),
                quote!(
                    #[derive(Debug, Clone)]
                    #[verin::check(Empty, "start < end", exec = Self::check_span, spec = Self::spec_span)]
                    pub struct VerifiedTwo {
                        start: usize,
                        end: usize,
                    }
                ),
            ] {
                assert!(expand(&quote!(), ok).is_ok());
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rejects_invalid_model_definitions_and_mixed_verus_checks() {
            for (attr, item) in [
                (
                    quote!(extra),
                    quote!(
                        pub struct A {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(123),
                    quote!(
                        pub struct A2 {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        fn not_struct() {}
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct Gen<T> {
                            #[verin(1..=2)]
                            x: T,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct Tuple(u8);
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct Empty {}
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct PubField {
                            #[verin(1..=2)]
                            pub x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct NoChecks {
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct DupFieldAttr {
                            #[verin(1..=2)]
                            #[verin(1..=3)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct BadFieldClause {
                            #[verin(bogus)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[verin::check(V, "msg", Self::ok extra)]
                        pub struct BadCheck {
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                        #[verin::check(B, "b", Self::b)]
                        pub struct MixedCheckModes {
                            a: usize,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                        pub struct MixedFieldConstraint {
                            #[verin(1..=10)]
                            a: u8,
                        }
                    ),
                ),
            ] {
                assert!(expand(&attr, item).is_err());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod check_spec {
        mod parse {
            use proptest::prelude::*;
            use quote::{format_ident, quote};

            use super::super::super::{CheckMode, CheckSpec};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn parses_both_modes_and_rejects_malformed_specs(
                    suffix in 1u32..500u32,
                    msg in "[a-z ]{1,16}",
                ) {
                    let is_verus_mode = |mode: &CheckMode| match mode {
                        CheckMode::SelfRef(_) => false,
                        CheckMode::FieldsWithSpec { .. } => true,
                    };
                    let var = format_ident!("Err{suffix}");
                    let s: CheckSpec = syn::parse2(quote!(#var, #msg, Self::valid)).unwrap();
                    prop_assert!(!is_verus_mode(&s.mode));

                    let v: CheckSpec = syn::parse2(quote!(
                        #var,
                        #msg,
                        exec = Self::exec_fn,
                        spec = Self::spec_fn
                    ))
                    .unwrap();
                    prop_assert!(is_verus_mode(&v.mode));

                    for bad in [
                        quote!(123, #msg, Self::ok),
                        quote!(#var #msg, Self::ok),
                        quote!(#var, 123, Self::ok),
                        quote!(#var, #msg Self::ok),
                        quote!(#var, #msg, @),
                        quote!(#var, #msg, Self::ok extra),
                        quote!(#var, #msg, wrong = Self::a, spec = Self::b),
                        quote!(#var, #msg, exec = Self::a, wrong = Self::b),
                        quote!(#var, #msg, 123 = Self::a, spec = Self::b),
                        quote!(#var, #msg, exec = , spec = Self::b),
                        quote!(#var, #msg, exec = Self::a spec = Self::b),
                        quote!(#var, #msg, exec = Self::a, 123 = Self::b),
                        quote!(#var, #msg, exec = Self::a, spec Self::b),
                        quote!(#var, #msg, exec = Self::a, spec = ),
                        quote!(#var, #msg, exec = Self::a, spec = Self::b extra),
                    ] {
                        prop_assert!(syn::parse2::<CheckSpec>(bad).is_err());
                    }
                }
            }
        }
    }

    mod field_constraint {
        mod parse {
            use proptest::prelude::*;
            use quote::{format_ident, quote};

            use super::super::super::FieldConstraint;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn parses_valid_constraints_and_rejects_invalid_ones(
                    lo in -50i128..=50i128,
                    span in 0i128..=50i128,
                    min_len in 0usize..=10usize,
                    extra_len in 0usize..=10usize,
                    suffix in 1u32..500u32,
                ) {
                    let hi = lo + span;
                    let max_len = min_len + extra_len;
                    let unknown = format_ident!("bad_{suffix}");

                    for ok in [
                        quote!(2024-02-29..=2035-04-30),
                        quote!(0000-01-01..=2026-01-01),
                        quote!(2000-02-29..=2025-11-30),
                        quote!(2025-02-28..=2025-03-31),
                        quote!(2025-01-01..),
                        quote!(..=2035-12-31),
                        quote!(len(#min_len..=#max_len)),
                        quote!(len_entries(#min_len..=#max_len)),
                        quote!(bytes(#min_len..=#max_len)),
                        quote!(chars(#min_len..=#max_len)),
                        quote!(non_empty),
                        quote!(#lo..=#hi),
                        quote!(#lo..),
                        quote!(..=#hi),
                    ] {
                        prop_assert!(syn::parse2::<FieldConstraint>(ok).is_ok());
                    }

                    for bad in [
                        quote!(#unknown),
                        quote!(len("x")),
                        quote!(len_entries("x")),
                        quote!(bytes("x")),
                        quote!(chars("x")),
                        quote!(non_empty extra),
                        quote!(2025-01-00..=2025-01-02),
                        quote!(2025-13-01..=2026-01-01),
                        quote!(2025-02-29..=2026-01-01),
                        quote!(2025-01-01..=2025-01-99),
                        quote!(999999999-01-01..=999999999-01-02),
                        quote!(2026-01-01..=2025-01-01),
                        quote!(2025-01-01..2026-01-01),
                        quote!(2025-01-01),
                        quote!(..=2025-02-29),
                        quote!(2025-02-29..),
                        quote!(2025-01-01..="x"),
                        quote!(2025-01-01..=2025-99-01),
                        quote!(9999999999999999999999999999999-01-01..=2026-01-01),
                        quote!(2025-01-01..=2026+01-01),
                        quote!(2025-01-01..=2026-x-01),
                        quote!(2025-9999999999999999999999999-01..=2026-01-01),
                        quote!(2025-01+01..=2026-01-01),
                        quote!(2025-01-x..=2026-01-01),
                        quote!(2025-01-9999999999999999999999999..=2026-01-01),
                        quote!(1..10),
                        quote!(1),
                        quote!(-999999999999999999999999999999999999999999..=0),
                        quote!("x"..=1),
                        quote!(-"x"..=1),
                        quote!(1..="x"),
                        quote!(..="x"),
                    ] {
                        prop_assert!(syn::parse2::<FieldConstraint>(bad).is_err());
                    }
                }
            }
        }
    }

    mod expand {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::expand;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn expands_valid_models_and_rejects_invalid_ones_for_any_name(
                suffix in 1u32..500u32,
            ) {
                let name = format_ident!("Model{suffix}");
                let field_a = format_ident!("first_field_{suffix}");

                let ok_multi = expand(
                    &quote!(),
                    quote!(
                        /// Doc comment.
                        #[foo::check]
                        #[verin::other]
                        #[verin::check(BadOrder, "end before start", Self::valid)]
                        pub struct #name {
                            #[verin(2024-02-29..=2035-04-30)]
                            #field_a: NaiveDate,
                            #[verin(2025-01-01..)]
                            b: NaiveDate,
                            #[verin(..=2035-12-31)]
                            c: NaiveDate,
                            #[verin(len(1..=3))]
                            d: Vec<u8>,
                            #[verin(len_entries(0..=8))]
                            e: BTreeMap<u8, u8>,
                            #[verin(bytes(1..=16))]
                            f: String,
                            #[verin(chars(1..=16))]
                            g: String,
                            #[verin(non_empty)]
                            h: String,
                            #[verin(-5..=5)]
                            i: i8,
                            #[verin(1..)]
                            j: u8,
                            #[verin(..=10)]
                            k: u8,
                            /// Plain field.
                            plain: u8,
                        }
                    ),
                )
                .is_ok();
                prop_assert!(ok_multi);

                let ok_single = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            #[verin(1..=10)]
                            only: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(!ok_single.contains("Arbitrary"));

                let ok_aliases = expand(
                    &quote!(),
                    quote!(
                        pub struct #name {
                            #[verin(len(1..=3))]
                            v: MyVecAlias,
                            #[verin(len_entries(0..=4))]
                            m: MyMapAlias,
                        }
                    ),
                )
                .is_ok();
                prop_assert!(ok_aliases);

                let ok_verus_one = expand(
                    &quote!(),
                    quote!(
                        #[derive(Clone)]
                        #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                        pub struct #name {
                            value: usize,
                        }
                    ),
                )
                .is_ok();
                prop_assert!(ok_verus_one);

                let ok_verus_two = expand(
                    &quote!(),
                    quote!(
                        #[derive(Debug, Clone)]
                        #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                        pub struct #name {
                            start: usize,
                            end: usize,
                        }
                    ),
                )
                .is_ok();
                prop_assert!(ok_verus_two);

                for (attr, item) in [
                    (quote!(extra), quote!(pub struct #name { #[verin(1..=2)] x: u8 })),
                    (quote!(123), quote!(pub struct #name { #[verin(1..=2)] x: u8 })),
                    (quote!(), quote!(fn #name() {})),
                    (quote!(), quote!(pub struct #name<T> { #[verin(1..=2)] x: T })),
                    (quote!(), quote!(pub struct #name(u8);)),
                    (quote!(), quote!(pub struct #name {})),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] pub x: u8 })),
                    (quote!(), quote!(pub struct #name { x: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] #[verin(1..=3)] x: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(bogus)] x: u8 })),
                    (
                        quote!(),
                        quote!(#[verin::check(V, "msg", Self::ok extra)] pub struct #name { x: u8 }),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                            #[verin::check(B, "b", Self::b)]
                            pub struct #name { a: usize }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                            pub struct #name { #[verin(1..=10)] a: u8 }
                        ),
                    ),
                ] {
                    prop_assert!(expand(&attr, item).is_err());
                }
            }
        }
    }
}
