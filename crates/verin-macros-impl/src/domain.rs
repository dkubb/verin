//! Implementation of `#[verin::domain(...)]`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{
    Expr, ExprLit, ExprRange, ExprUnary, Fields, Ident, ItemStruct, Lit, RangeLimits, Token, Type,
    UnOp, Visibility, parenthesized,
};

use crate::bounds::{IntBound, UsizeBound, UsizeRange};
use crate::domain_boundary::{
    BoundaryDomainArgs, DECIMAL_SCALE_ZERO, DateRangeConstraint, DecimalLit, DecimalScale,
    Rfc9562Version, expand_boundary_domain_with_emit, expand_int_or_decimal_range_with_emit,
    is_bare_decimal_type, is_binary_float_type, is_qualified_decimal_type, looks_like_date_range,
    looks_like_float_or_decimal_range, parse_date_range, parse_decimal_or_float_range,
};
use crate::domain_collection::{
    CollectionDomainArgs, CollectionKind, VecDistinct, expand_collection_domain_with_emit,
};
use crate::domain_duration::{
    DurationConstraint, expand_duration_domain_with_emit, looks_like_duration_range,
    parse_duration_range,
};
use crate::domain_str::{
    StrDomainArgs, StrPredSpec, expand_string_domain_with_emit, parse_bytes_spec, parse_chars_spec,
    parse_custom_predicate, parse_each_char, parse_normalizers, parse_usize_bound_expr,
    parse_usize_bound_range,
};
use crate::schema_emit::{emit_domain_json_schema, emit_int_arbitrary};
use crate::serde_emit::{emit_refined_serde, emit_wire_injective};
use crate::verus_emit::{IntSignedness, emit_numeric_verus, plan_widen_helper_names};

enum DomainKind {
    Numeric {
        constraint: NumericConstraint,
        widens_to: Vec<Type>,
        suffixes: crate::RangeIntSuffixes,
    },
    Duration {
        constraint: DurationConstraint,
    },
    String(StrDomainArgs),
    Collection(CollectionDomainArgs),
    Boundary {
        args: BoundaryDomainArgs,
    },
}

pub(crate) enum NumericConstraint {
    Within { min: IntBound, max: IntBound },
    AtLeast(IntBound),
    AtMost(IntBound),
    IndexBelow(UsizeBound<u64>),
}

impl NumericConstraint {
    pub(crate) fn check_owner(&self, owner: &Ident) -> syn::Result<()> {
        match self {
            Self::Within { min, max } => {
                min.check_owner(owner)?;
                max.check_owner(owner)
            }
            Self::AtLeast(bound) | Self::AtMost(bound) => bound.check_owner(owner),
            Self::IndexBelow(bound) => bound.check_owner(owner).map(|_| ()),
        }
    }
}

struct DomainArgs {
    const_param: Option<&'static str>,
    kind: DomainKind,
    emit: crate::EmitControls,
}

impl Parse for DomainArgs {
    #[allow(clippy::too_many_lines)]
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut const_param = None;
        let mut num_constraint: Option<NumericConstraint> = None;
        let mut num_suffixes = crate::RangeIntSuffixes::default();
        let mut dur_constraint: Option<DurationConstraint> = None;
        let mut widens_to: Vec<Type> = Vec::new();
        let mut widens_to_keys = std::collections::BTreeSet::<String>::new();
        let mut str_norms = Vec::new();
        let mut str_preds = Vec::new();
        let mut borrowed: Option<Ident> = None;
        let mut error_copy = false;
        let mut emit = crate::EmitControls::default();
        let mut vec_len: Option<UsizeRange> = None;
        let mut vec_distinct: Option<VecDistinct> = None;
        let mut map_len: Option<UsizeRange> = None;
        let mut dec_range: Option<(DecimalLit, DecimalLit)> = None;
        let mut date_range: Option<DateRangeConstraint> = None;
        let mut max_scale: Option<DecimalScale> = None;
        let mut finite = false;
        let mut http_url = false;
        let mut uuid_version: Option<Rfc9562Version> = None;

        while !input.is_empty() {
            let clause_ident = if input.peek2(Token![..]) || input.peek2(Token![::]) {
                None
            } else {
                input.parse::<Ident>().ok()
            };
            if let Some(ident) = clause_ident {
                if !emit.parse_clause(&ident, input, "#[verin::domain]")? {
                    match ident.to_string().as_str() {
                        "const_param" => {
                            if const_param.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `const_param`",
                                ));
                            }
                            let content;
                            parenthesized!(content in input);
                            let prim: Ident = content.parse()?;
                            const_param = KNOWN_NUMERIC_PRIMS.iter().copied().find(|p| prim == *p);
                            if const_param.is_none() {
                                return Err(syn::Error::new(
                                    prim.span(),
                                    "expected a supported integer primitive",
                                ));
                            }
                        }
                        "index_below" => {
                            if num_constraint.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate primary constraint in `#[verin::domain]`",
                                ));
                            }
                            let content;
                            parenthesized!(content in input);
                            let bound_expr: Expr = content.parse()?;
                            if !content.is_empty() {
                                return Err(content
                                    .error("unexpected extra tokens inside `index_below(...)`"));
                            }
                            let bound = parse_usize_bound_expr(&bound_expr, "`index_below(...)`")?;
                            if bound.lit_value() == Some(0) {
                                return Err(syn::Error::new(
                                    bound_expr.span(),
                                    "`index_below(0)` leaves no valid index; bound must be > 0",
                                ));
                            }
                            num_constraint = Some(NumericConstraint::IndexBelow(bound));
                        }
                        "widens_to" => {
                            let content;
                            parenthesized!(content in input);
                            let raw_targets = crate::drain_tokens(&content);
                            let targets: Punctuated<Type, Token![,]> = syn::parse::Parser::parse2(
                                Punctuated::parse_separated_nonempty,
                                crate::preserve_expr_none_groups(raw_targets),
                            )?;
                            for target in targets {
                                let normalized = crate::peel_type_wrappers(&target).clone();
                                let key = crate::canonical_type_key(&normalized);
                                if !widens_to_keys.insert(key) {
                                    let display = quote!(#normalized).to_string();
                                    return Err(syn::Error::new(
                                        target.span(),
                                        format!("duplicate `widens_to` target `{display}`"),
                                    ));
                                }
                                widens_to.push(normalized);
                            }
                        }
                        "normalize" => {
                            if !str_norms.is_empty() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `normalize(...)` clause in `#[verin::domain]`; list normalizers in one `normalize(...)` clause",
                                ));
                            }
                            let (first, rest) = parse_normalizers(input)?;
                            str_norms.push(first);
                            str_norms.extend(rest);
                        }
                        "chars" => {
                            str_preds.push(parse_chars_spec(input)?);
                        }
                        "bytes" => {
                            str_preds.push(parse_bytes_spec(input)?);
                        }
                        "non_empty" => {
                            str_preds.push(StrPredSpec::NonEmpty);
                        }
                        "each_char" => {
                            let (first, rest) = parse_each_char(input)?;
                            str_preds.push(StrPredSpec::EachChar(first, rest));
                        }
                        "printable_line" => {
                            str_preds.push(StrPredSpec::PrintableLine);
                        }
                        "normal_relative_path" => {
                            str_preds.push(StrPredSpec::NormalRelativePath);
                        }
                        "predicate" => {
                            str_preds.push(parse_custom_predicate(input)?);
                        }
                        "borrowed" => {
                            if borrowed.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `borrowed = ...` clause in `#[verin::domain]`",
                                ));
                            }
                            let _: Token![=] = input.parse()?;
                            borrowed = Some(input.parse::<Ident>()?);
                        }
                        "error_copy" => {
                            if error_copy {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `error_copy` clause in `#[verin::domain]`",
                                ));
                            }
                            error_copy = true;
                        }
                        "len" => {
                            if vec_len.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `len(...)` clause in `#[verin::domain]`",
                                ));
                            }
                            vec_len = Some(parse_usize_bound_range(input)?);
                        }
                        "len_entries" => {
                            if map_len.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `len_entries(...)` clause in `#[verin::domain]`",
                                ));
                            }
                            map_len = Some(parse_usize_bound_range(input)?);
                        }
                        "distinct" => {
                            reject_second_distinct(vec_distinct.as_ref(), &ident)?;
                            vec_distinct = Some(VecDistinct::Ord);
                        }
                        "distinct_by" => {
                            reject_second_distinct(vec_distinct.as_ref(), &ident)?;
                            let content;
                            parenthesized!(content in input);
                            let inner_tokens = crate::drain_tokens(&content);
                            let preserved = crate::preserve_expr_none_groups(
                                crate::peel_outer_none_groups(inner_tokens),
                            );
                            let (key_fn, wire_key_preserving): (syn::ExprPath, bool) =
                                syn::parse::Parser::parse2(
                                    |inner: ParseStream<'_>| -> syn::Result<(syn::ExprPath, bool)> {
                                        let path: syn::ExprPath = inner.parse()?;
                                        let mut wire_preserving = false;
                                        if inner.parse::<Token![,]>().is_ok() {
                                            let flag: Ident = inner.parse()?;
                                            if flag != "wire_key_preserving" {
                                                return Err(syn::Error::new(
                                                    flag.span(),
                                                    "unknown `distinct_by` option; expected `wire_key_preserving`",
                                                ));
                                            }
                                            wire_preserving = true;
                                        }
                                        if !inner.is_empty() {
                                            return Err(inner.error(
                                                "unexpected extra tokens inside `distinct_by(...)`",
                                            ));
                                        }
                                        Ok((path, wire_preserving))
                                    },
                                    preserved,
                                )?;
                            vec_distinct = Some(VecDistinct::By { key_fn, wire_key_preserving });
                        }
                        "max_scale" => {
                            if max_scale.is_some() {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `max_scale` clause in `#[verin::domain]`",
                                ));
                            }
                            let _: Token![=] = input.parse()?;
                            let lit: syn::LitInt = input.parse()?;
                            crate::validate_exact_int_suffix(
                                lit.suffix(),
                                crate::IntSuffix::U32,
                                lit.span(),
                                "`max_scale`",
                            )?;
                            let scale: u32 = lit.base10_parse()?;
                            let refined_scale =
                                DecimalScale::const_try_new(scale).map_err(|_| {
                                    syn::Error::new(
                                        lit.span(),
                                        "`max_scale` must be <= 28 for `Decimal`",
                                    )
                                })?;
                            max_scale = Some(refined_scale);
                        }
                        "finite" => {
                            if finite {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `finite` clause in `#[verin::domain]`",
                                ));
                            }
                            finite = true;
                        }
                        "http_url" => {
                            if http_url {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    "duplicate `http_url` clause in `#[verin::domain]`",
                                ));
                            }
                            http_url = true;
                        }
                        other => {
                            if let Some(v) = Rfc9562Version::from_clause(other) {
                                if uuid_version.is_some() {
                                    return Err(syn::Error::new(
                                        ident.span(),
                                        "duplicate UUID version clause in `#[verin::domain]`",
                                    ));
                                }
                                uuid_version = Some(v);
                            } else {
                                return Err(syn::Error::new(
                                    ident.span(),
                                    format!("unrecognized `#[verin::domain]` clause `{ident}`"),
                                ));
                            }
                        }
                    }
                }
            } else {
                if num_constraint.is_some()
                    || dur_constraint.is_some()
                    || dec_range.is_some()
                    || date_range.is_some()
                {
                    return Err(input.error("duplicate range constraint in `#[verin::domain]`"));
                }
                if looks_like_date_range(input) {
                    date_range = Some(parse_date_range(input)?);
                } else {
                    let range_expr: ExprRange = input.parse()?;
                    crate::reject_range_attrs(&range_expr)?;
                    if looks_like_duration_range(&range_expr) {
                        dur_constraint = Some(parse_duration_range(&range_expr)?);
                    } else if looks_like_float_or_decimal_range(&range_expr) {
                        dec_range = Some(parse_decimal_or_float_range(&range_expr)?);
                    } else {
                        let (constraint, suffixes) = parse_numeric_range(&range_expr)?;
                        num_constraint = Some(constraint);
                        num_suffixes = suffixes;
                    }
                }
            }

            if !input.is_empty() {
                let _: Token![,] = input.parse()?;
            }
        }

        let has_str = !str_norms.is_empty() || !str_preds.is_empty() || borrowed.is_some();
        let vec_kind = match (vec_len, vec_distinct) {
            (Some(len), distinct) => Some(CollectionKind::VecLen { len, distinct }),
            (None, Some(distinct)) => Some(CollectionKind::VecDistinctOnly(distinct)),
            (None, None) => None,
        };
        let boundary_kind = match (dec_range, max_scale, finite, http_url, uuid_version, date_range)
        {
            (Some((min, max)), ms, false, false, None, None) => {
                Some(BoundaryDomainArgs::DecimalRange { min, max, max_scale: ms })
            }
            (None, Some(ms), false, false, None, None) => {
                Some(BoundaryDomainArgs::DecimalScaleOnly(ms))
            }
            (None, None, true, false, None, None) => Some(BoundaryDomainArgs::Finite),
            (None, None, false, true, None, None) => Some(BoundaryDomainArgs::HttpUrl),
            (None, None, false, false, Some(v), None) => Some(BoundaryDomainArgs::UuidVersion(v)),
            (None, None, false, false, None, Some(dr)) => Some(BoundaryDomainArgs::DateRange(dr)),
            (None, None, false, false, None, None) => None,
            _ => {
                return Err(syn::Error::new(
                    Span::call_site(),
                    "cannot mix incompatible boundary clauses in one `#[verin::domain]`",
                ));
            }
        };
        let (num_constraint, boundary_kind) = match (num_constraint, boundary_kind) {
            (
                Some(NumericConstraint::Within { min, max }),
                Some(BoundaryDomainArgs::DecimalScaleOnly(ms)),
            ) => (None, Some(decimal_range(&min, &max, num_suffixes, Some(ms))?)),
            other => other,
        };
        let kind = match (num_constraint, dur_constraint, has_str, vec_kind, map_len, boundary_kind)
        {
            (Some(constraint), None, false, None, None, None) => {
                if error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "`error_copy` is only valid on string `#[verin::domain]` types",
                    ));
                }
                DomainKind::Numeric { constraint, widens_to, suffixes: num_suffixes }
            }
            (None, Some(constraint), false, None, None, None) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on duration `#[verin::domain]`",
                    ));
                }
                DomainKind::Duration { constraint }
            }
            (None, None, true, None, None, None) => {
                if !widens_to.is_empty() {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "`widens_to(...)` is only supported on numeric `#[verin::domain]` types",
                    ));
                }
                let mut pred_iter = str_preds.into_iter();
                let Some(first_pred) = pred_iter.next() else {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "string `#[verin::domain]` requires at least one predicate clause",
                    ));
                };
                let rest_preds: Vec<_> = pred_iter.collect();
                validate_str_pred_variants(&first_pred, &rest_preds)?;
                DomainKind::String(StrDomainArgs {
                    normalizers: str_norms,
                    first_pred,
                    rest_preds,
                    borrowed,
                    error_copy,
                })
            }
            (None, None, false, Some(kind), None, None) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on collection `#[verin::domain]`",
                    ));
                }
                DomainKind::Collection(CollectionDomainArgs { kind })
            }
            (None, None, false, None, Some(len_entries), None) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on map `#[verin::domain]`",
                    ));
                }
                DomainKind::Collection(CollectionDomainArgs {
                    kind: CollectionKind::Map { len_entries },
                })
            }
            (None, None, false, None, None, Some(boundary)) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on boundary `#[verin::domain]`",
                    ));
                }
                DomainKind::Boundary { args: boundary }
            }
            (None, None, false, None, None, None) => {
                return Err(syn::Error::new(
                    Span::call_site(),
                    "`#[verin::domain(...)]` requires at least one constraint",
                ));
            }
            _ => {
                return Err(syn::Error::new(
                    Span::call_site(),
                    "cannot mix incompatible constraint families in one `#[verin::domain]`",
                ));
            }
        };

        if const_param.is_some() && !matches!(kind, DomainKind::Numeric { .. }) {
            return Err(syn::Error::new(
                Span::call_site(),
                "`const_param` requires a numeric domain",
            ));
        }
        Ok(Self { const_param, kind, emit })
    }
}

/// Reject a second `distinct` or `distinct_by` clause, distinguishing exact
/// duplication from combining the two mutually exclusive forms.
fn reject_second_distinct(first: Option<&VecDistinct>, ident: &Ident) -> syn::Result<()> {
    let Some(first) = first else { return Ok(()) };
    let first_name = match first {
        VecDistinct::Ord => "distinct",
        VecDistinct::By { .. } => "distinct_by",
    };
    let message = if ident == first_name {
        format!("duplicate `{first_name}` clause in `#[verin::domain]`")
    } else {
        "cannot combine `distinct` and `distinct_by` in one `#[verin::domain]`".to_owned()
    };
    Err(syn::Error::new(ident.span(), message))
}

fn decimal_range(
    min: &IntBound,
    max: &IntBound,
    suffixes: crate::RangeIntSuffixes,
    max_scale: Option<DecimalScale>,
) -> syn::Result<BoundaryDomainArgs> {
    if let Some(entry) = suffixes.first() {
        return Err(syn::Error::new(
            entry.span,
            format!(
                "integer bound suffix `{}` cannot be used with decimal or float carrier",
                entry.suffix.as_str(),
            ),
        ));
    }
    let (Some(lo), Some(hi)) = (min.lit_value(), max.lit_value()) else {
        return Err(syn::Error::new(
            Span::call_site(),
            "decimal range bounds require numeric literals",
        ));
    };
    // Integer bounds do not carry a per-literal span here.
    let bound = |mantissa| DecimalLit {
        mantissa,
        scale: DECIMAL_SCALE_ZERO,
        suffix: None,
        span: Span::call_site(),
    };
    Ok(BoundaryDomainArgs::DecimalRange { min: bound(lo), max: bound(hi), max_scale })
}

/// Reinterpret integer-literal ranges on qualified `rust_decimal::Decimal` or
/// binary float (`f32`/`f64`) fields as boundary ranges with scale zero.
fn resolve_boundary_literal_range(
    kind: DomainKind,
    const_param: Option<&str>,
    inner_ty: &Type,
) -> syn::Result<DomainKind> {
    let DomainKind::Numeric { constraint, widens_to, suffixes } = &kind else {
        return Ok(kind);
    };
    let label = if is_qualified_decimal_type(inner_ty) {
        "`Decimal`"
    } else if is_binary_float_type(inner_ty) {
        "binary float"
    } else {
        return Ok(kind);
    };
    if matches!(constraint, NumericConstraint::IndexBelow(_)) {
        return Ok(kind);
    }
    if !widens_to.is_empty() || const_param.is_some() {
        return Err(syn::Error::new(
            inner_ty.span(),
            format!("`widens_to(...)` and `const_param(...)` do not support {label}"),
        ));
    }
    let NumericConstraint::Within { min, max } = constraint else {
        return Err(syn::Error::new(
            inner_ty.span(),
            format!("{label} domains require a closed inclusive range `MIN..=MAX`"),
        ));
    };
    Ok(DomainKind::Boundary { args: decimal_range(min, max, *suffixes, None)? })
}

fn validate_str_pred_variants(first: &StrPredSpec, rest: &[StrPredSpec]) -> syn::Result<()> {
    let plan = crate::domain_str::StrPlan::new(first, rest, false);
    let active = core::iter::once(first).chain(&plan.rest);
    let mut builtin_names = std::collections::BTreeSet::<&'static str>::new();
    for spec in active.clone() {
        for &key in spec.builtin_variant_keys() {
            if key != crate::domain_str::BuiltinVariantKey::Empty || plan.emits_empty() {
                builtin_names.insert(key.as_str());
            }
        }
    }
    let mut seen_custom = std::collections::BTreeSet::<String>::new();
    for spec in active {
        if let StrPredSpec::Custom(ident, _) = spec {
            let name = crate::unraw_ident(ident);
            if builtin_names.contains(name.as_str()) || !seen_custom.insert(name) {
                return Err(syn::Error::new(
                    ident.span(),
                    format!(
                        "duplicate error variant `{ident}` in `#[verin::domain]`; rename or wrap the custom predicate"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn parse_numeric_range(
    range: &ExprRange,
) -> syn::Result<(NumericConstraint, crate::RangeIntSuffixes)> {
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            let (min, min_suffix) = parse_int_bound(start)?;
            let (max, max_suffix) = parse_int_bound(end)?;
            if let (Some(lo), Some(hi)) = (min.lit_value(), max.lit_value())
                && lo > hi
            {
                return Err(syn::Error::new(
                    range.span(),
                    "numeric range minimum must be <= maximum",
                ));
            }
            Ok((
                NumericConstraint::Within { min, max },
                crate::RangeIntSuffixes::new(min_suffix, max_suffix),
            ))
        }
        (None, RangeLimits::Closed(_), Some(end)) => {
            let (max, max_suffix) = parse_int_bound(end)?;
            Ok((NumericConstraint::AtMost(max), crate::RangeIntSuffixes::new(None, max_suffix)))
        }
        (Some(start), RangeLimits::HalfOpen(_), None) => {
            let (min, min_suffix) = parse_int_bound(start)?;
            Ok((NumericConstraint::AtLeast(min), crate::RangeIntSuffixes::new(min_suffix, None)))
        }
        (_, RangeLimits::HalfOpen(_), Some(_)) => Err(syn::Error::new(
            range.span(),
            "use inclusive `..=` ranges in `#[verin::domain]` (e.g. `0..=100` or `..=100`)",
        )),
        _ => {
            Err(syn::Error::new(range.span(), "unsupported unbounded range in `#[verin::domain]`"))
        }
    }
}

fn parse_int_bound(expr: &Expr) -> syn::Result<(IntBound, Option<crate::IntSuffixSpan>)> {
    match crate::peel_expr_group(expr) {
        // Positive `Lit::Int` endpoints with non-Rust suffixes are already
        // routed to `parse_duration_range` by `looks_like_duration_range`.
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
            let val = lit.base10_digits().parse::<i128>().map_err(|err| {
                syn::Error::new(lit.span(), format!("invalid integer bound: {err}"))
            })?;
            let suffix = crate::validate_int_lit_suffix(
                val,
                false,
                lit.suffix(),
                lit.span(),
                "numeric bound",
            )?;
            Ok((
                IntBound::Lit(val),
                suffix.map(|suffix| crate::IntSuffixSpan { suffix, span: lit.span() }),
            ))
        }
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => {
            if let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = crate::peel_expr_group(inner) {
                let neg = format!("-{}", lit.base10_digits());
                let val = neg.parse::<i128>().map_err(|err| {
                    syn::Error::new(lit.span(), format!("invalid integer bound: {err}"))
                })?;
                let suffix = crate::validate_int_lit_suffix(
                    val,
                    true,
                    lit.suffix(),
                    lit.span(),
                    "numeric bound",
                )?;
                Ok((
                    IntBound::Lit(val),
                    suffix.map(|suffix| crate::IntSuffixSpan { suffix, span: lit.span() }),
                ))
            } else {
                Err(syn::Error::new(
                    expr.span(),
                    "expected an integer literal or `const` path bound",
                ))
            }
        }
        Expr::Path(path) if path.qself.is_none() && path.attrs.is_empty() => {
            Ok((IntBound::Const(Box::new(path.clone())), None))
        }
        _ => Err(syn::Error::new(expr.span(), "expected an integer literal or `const` path bound")),
    }
}

pub(crate) fn known_int_bounds(ty: &Type) -> (Option<i128>, Option<i128>) {
    if let Some(prim) = crate::verus_emit::extract_nonzero_primitive(ty) {
        return match prim {
            "u8" => (Some(1), Some(i128::from(u8::MAX))),
            "u16" => (Some(1), Some(i128::from(u16::MAX))),
            "u32" => (Some(1), Some(i128::from(u32::MAX))),
            "u64" => (Some(1), Some(i128::from(u64::MAX))),
            "usize" => (Some(1), None),
            "i8" => (Some(i128::from(i8::MIN)), Some(i128::from(i8::MAX))),
            "i16" => (Some(i128::from(i16::MIN)), Some(i128::from(i16::MAX))),
            "i32" => (Some(i128::from(i32::MIN)), Some(i128::from(i32::MAX))),
            "i64" => (Some(i128::from(i64::MIN)), Some(i128::from(i64::MAX))),
            "i128" => (Some(i128::MIN), Some(i128::MAX)),
            _ => (None, None),
        };
    }
    match crate::verus_emit::extract_primitive_ident(ty).map(crate::unraw_ident).as_deref() {
        Some("u8") => (Some(i128::from(u8::MIN)), Some(i128::from(u8::MAX))),
        Some("u16") => (Some(i128::from(u16::MIN)), Some(i128::from(u16::MAX))),
        Some("u32") => (Some(i128::from(u32::MIN)), Some(i128::from(u32::MAX))),
        Some("u64") => (Some(i128::from(u64::MIN)), Some(i128::from(u64::MAX))),
        Some("usize") => (Some(0), None),
        Some("i8") => (Some(i128::from(i8::MIN)), Some(i128::from(i8::MAX))),
        Some("i16") => (Some(i128::from(i16::MIN)), Some(i128::from(i16::MAX))),
        Some("i32") => (Some(i128::from(i32::MIN)), Some(i128::from(i32::MAX))),
        Some("i64") => (Some(i128::from(i64::MIN)), Some(i128::from(i64::MAX))),
        Some("i128") => (Some(i128::MIN), Some(i128::MAX)),
        _ => (None, None),
    }
}

fn type_path_last_ident(ty: &Type) -> Option<String> {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    tp.path.segments.last().map(|seg| crate::unraw_ident(&seg.ident))
}

fn is_nonzero_ident(name: &str) -> bool {
    matches!(
        name,
        "NonZero"
            | "NonZeroU8"
            | "NonZeroU16"
            | "NonZeroU32"
            | "NonZeroU64"
            | "NonZeroU128"
            | "NonZeroUsize"
            | "NonZeroI8"
            | "NonZeroI16"
            | "NonZeroI32"
            | "NonZeroI64"
            | "NonZeroI128"
            | "NonZeroIsize"
    )
}

pub(crate) fn reject_non_numeric_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    if is_qualified_decimal_type(ty) {
        return Err(syn::Error::new(
            span,
            "integer range constraints require a supported integer carrier (`i8..=i128`, `isize`, `u8..=u64`, `usize`, or `NonZero*`); define a `#[verin::domain(...)]` newtype for `Decimal` ranges",
        ));
    }
    match type_path_last_ident(ty).as_deref() {
        Some("String" | "str") => Err(syn::Error::new(
            span,
            "integer range constraints are not supported on `String`; use `chars(...)`, `bytes(...)`, or `non_empty` instead",
        )),
        Some("Vec") => Err(syn::Error::new(
            span,
            "integer range constraints are not supported on `Vec`; use `len(...)` instead",
        )),
        Some("BTreeMap") => Err(syn::Error::new(
            span,
            "integer range constraints are not supported on `BTreeMap`; use `len_entries(...)` instead",
        )),
        Some(
            "BTreeSet" | "HashMap" | "HashSet" | "VecDeque" | "Box" | "Cow" | "bool" | "char"
            | "Duration" | "Url" | "Uuid" | "NaiveDate" | "Option" | "Result",
        ) => Err(syn::Error::new(
            span,
            "integer range constraints require a supported integer carrier (`i8..=i128`, `isize`, `u8..=u64`, `usize`, or `NonZero*`)",
        )),
        _ => Ok(()),
    }
}

pub(crate) fn reject_non_numeric_model_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    if is_binary_float_type(ty) {
        return Err(syn::Error::new(
            span,
            "integer range constraints are not supported on floating-point model fields; define a `#[verin::domain(...)]` newtype instead",
        ));
    }
    reject_non_numeric_carrier(ty, span)
}

pub(crate) fn reject_non_vec_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    let peeled = crate::peel_type_wrappers(ty);
    if matches!(peeled, Type::Array(..) | Type::Slice(..) | Type::Tuple(..) | Type::Reference(..))
        || is_qualified_decimal_type(peeled)
    {
        return Err(syn::Error::new(
            span,
            "`len(...)`, `distinct`, and `distinct_by(...)` require a `Vec<T>` carrier",
        ));
    }
    match type_path_last_ident(peeled).as_deref() {
        Some("BTreeMap") => Err(syn::Error::new(
            span,
            "`len(...)`, `distinct`, and `distinct_by(...)` require a `Vec<T>` carrier; use `len_entries(...)` for `BTreeMap<K, V>`",
        )),
        Some("String" | "str") => Err(syn::Error::new(
            span,
            "`len(...)`, `distinct`, and `distinct_by(...)` require a `Vec<T>` carrier; use `chars(...)`, `bytes(...)`, or `non_empty` for `String`",
        )),
        Some(other)
            if is_nonzero_ident(other)
                || matches!(
                    other,
                    "BTreeSet"
                        | "HashMap"
                        | "HashSet"
                        | "VecDeque"
                        | "Box"
                        | "Cow"
                        | "Option"
                        | "Result"
                        | "Duration"
                        | "Url"
                        | "Uuid"
                        | "NaiveDate"
                        | "bool"
                        | "char"
                        | "f32"
                        | "f64"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                ) =>
        {
            Err(syn::Error::new(
                span,
                "`len(...)`, `distinct`, and `distinct_by(...)` require a `Vec<T>` carrier",
            ))
        }
        _ => Ok(()),
    }
}

pub(crate) fn reject_non_map_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    let peeled = crate::peel_type_wrappers(ty);
    if matches!(peeled, Type::Array(..) | Type::Slice(..) | Type::Tuple(..) | Type::Reference(..))
        || is_qualified_decimal_type(peeled)
    {
        return Err(syn::Error::new(
            span,
            "`len_entries(...)` requires a `BTreeMap<K, V>` carrier",
        ));
    }
    match type_path_last_ident(peeled).as_deref() {
        Some("Vec") => Err(syn::Error::new(
            span,
            "`len_entries(...)` requires a `BTreeMap<K, V>` carrier; use `len(...)` for `Vec<T>`",
        )),
        Some("String" | "str") => Err(syn::Error::new(
            span,
            "`len_entries(...)` requires a `BTreeMap<K, V>` carrier; use `chars(...)`, `bytes(...)`, or `non_empty` for `String`",
        )),
        Some(other)
            if is_nonzero_ident(other)
                || matches!(
                    other,
                    "BTreeSet"
                        | "HashMap"
                        | "HashSet"
                        | "VecDeque"
                        | "Box"
                        | "Cow"
                        | "Option"
                        | "Result"
                        | "Duration"
                        | "Url"
                        | "Uuid"
                        | "NaiveDate"
                        | "bool"
                        | "char"
                        | "f32"
                        | "f64"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                ) =>
        {
            Err(syn::Error::new(span, "`len_entries(...)` requires a `BTreeMap<K, V>` carrier"))
        }
        _ => Ok(()),
    }
}

pub(crate) fn reject_non_str_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    let peeled = crate::peel_type_wrappers(ty);
    if matches!(peeled, Type::Array(..) | Type::Tuple(..)) || is_qualified_decimal_type(peeled) {
        return Err(syn::Error::new(
            span,
            "`chars(...)`, `bytes(...)`, and `non_empty` require a string carrier (`String`, `&str`, `Box<str>`, or `Cow<'_, str>`)",
        ));
    }
    match type_path_last_ident(peeled).as_deref() {
        Some("Vec") => Err(syn::Error::new(
            span,
            "`chars(...)`, `bytes(...)`, and `non_empty` require a string carrier (`String`, `&str`, `Box<str>`, or `Cow<'_, str>`); use `len(...)` for `Vec<T>`",
        )),
        Some("BTreeMap") => Err(syn::Error::new(
            span,
            "`chars(...)`, `bytes(...)`, and `non_empty` require a string carrier (`String`, `&str`, `Box<str>`, or `Cow<'_, str>`); use `len_entries(...)` for `BTreeMap<K, V>`",
        )),
        Some(other)
            if is_nonzero_ident(other)
                || matches!(
                    other,
                    "BTreeSet"
                        | "HashMap"
                        | "HashSet"
                        | "VecDeque"
                        | "Duration"
                        | "Url"
                        | "Uuid"
                        | "NaiveDate"
                        | "bool"
                        | "char"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "f32"
                        | "f64"
                ) =>
        {
            Err(syn::Error::new(
                span,
                "`chars(...)`, `bytes(...)`, and `non_empty` require a string carrier (`String`, `&str`, `Box<str>`, or `Cow<'_, str>`)",
            ))
        }
        _ => Ok(()),
    }
}

pub(crate) fn reject_non_date_carrier(ty: &Type, span: Span) -> syn::Result<()> {
    let peeled = crate::peel_type_wrappers(ty);
    if matches!(peeled, Type::Array(..) | Type::Slice(..) | Type::Tuple(..) | Type::Reference(..))
        || is_qualified_decimal_type(peeled)
    {
        return Err(syn::Error::new(
            span,
            "date range constraints require a `chrono::NaiveDate` carrier",
        ));
    }
    match type_path_last_ident(peeled).as_deref() {
        Some(other)
            if is_nonzero_ident(other)
                || matches!(
                    other,
                    "String"
                        | "str"
                        | "Vec"
                        | "BTreeMap"
                        | "BTreeSet"
                        | "HashMap"
                        | "HashSet"
                        | "VecDeque"
                        | "Box"
                        | "Cow"
                        | "Option"
                        | "Result"
                        | "Duration"
                        | "Url"
                        | "Uuid"
                        | "bool"
                        | "char"
                        | "f32"
                        | "f64"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                ) =>
        {
            Err(syn::Error::new(
                span,
                "date range constraints require a `chrono::NaiveDate` carrier",
            ))
        }
        _ => Ok(()),
    }
}

pub(crate) fn validate_known_int_range(
    ty: &Type,
    min: Option<i128>,
    max: Option<i128>,
    span: Span,
) -> syn::Result<()> {
    let (known_min, known_max) = known_int_bounds(ty);
    for (bound, label) in [(min, "numeric range minimum"), (max, "numeric range maximum")] {
        let Some(value) = bound else {
            continue;
        };
        if let Some(carrier_min) = known_min
            && value < carrier_min
        {
            return Err(syn::Error::new(
                span,
                format!("{label} {value} is below carrier minimum {carrier_min}"),
            ));
        }
        if let Some(carrier_max) = known_max
            && value > carrier_max
        {
            return Err(syn::Error::new(
                span,
                format!("{label} {value} exceeds carrier maximum {carrier_max}"),
            ));
        }
    }
    if min == Some(0)
        && max == Some(0)
        && crate::verus_emit::extract_nonzero_primitive(ty).is_some()
    {
        return Err(syn::Error::new(
            span,
            "numeric range `0..=0` has no valid value for non-zero carrier",
        ));
    }
    Ok(())
}

const KNOWN_NUMERIC_PRIMS: [&str; 11] =
    ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "i128", "isize"];

pub(crate) fn extract_numeric_const_param_prim(ty: &Type) -> Option<&'static str> {
    if let Some(prim) = crate::verus_emit::extract_nonzero_primitive(ty) {
        return Some(prim);
    }
    let name = crate::verus_emit::extract_primitive_ident(ty).map(crate::unraw_ident)?;
    KNOWN_NUMERIC_PRIMS.iter().copied().find(|&p| p == name.as_str())
}

pub(crate) fn const_param_ident(inner_ty: &Type, hint: Option<&str>) -> syn::Ident {
    let prim = hint.or(extract_numeric_const_param_prim(inner_ty)).unwrap_or("i128");
    format_ident!("{prim}")
}

/// Expand `#[verin::domain(...)]` on a single-field tuple struct.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the attribute syntax, target struct shape, or
/// domain constraint specification is invalid.
#[allow(clippy::too_many_lines)]
pub fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let args: DomainArgs = syn::parse2(attr)?;
    let mut item_struct: ItemStruct = syn::parse2(item)?;
    crate::ForwardedOperands.visit_item_struct_mut(&mut item_struct);
    item_struct.attrs.retain(|attr| !crate::is_transparent_repr(attr));

    if matches!(args.kind, DomainKind::Collection(_)) {
        for param in &item_struct.generics.params {
            let syn::GenericParam::Type(ty) = param else {
                return Err(syn::Error::new(
                    param.span(),
                    "generic collection domains only support type parameters",
                ));
            };
            for attr in &ty.attrs {
                crate::reject_conditional_member_attr(attr, "collection type parameters")?;
            }
        }
    } else {
        if !item_struct.generics.params.is_empty() {
            return Err(syn::Error::new(
                item_struct.generics.span(),
                "`#[verin::domain]` only supports generic type parameters on collection domains",
            ));
        }
        crate::reject_where_clause(&item_struct.generics, "#[verin::domain]")?;
    }
    let skips_serde_emit = !matches!(args.emit.serde, crate::EmitControl::Default)
        || matches!(
            args.kind,
            DomainKind::Collection(crate::domain_collection::CollectionDomainArgs {
                kind: crate::domain_collection::CollectionKind::VecLen {
                    distinct: Some(crate::domain_collection::VecDistinct::By {
                        wire_key_preserving: false,
                        ..
                    }),
                    ..
                } | crate::domain_collection::CollectionKind::VecDistinctOnly(
                    crate::domain_collection::VecDistinct::By { wire_key_preserving: false, .. },
                ),
            })
        );
    let serialize_policy = if skips_serde_emit {
        crate::model::SerializeDerivePolicy::Allow
    } else {
        crate::model::SerializeDerivePolicy::Forbid
    };
    for attr in &item_struct.attrs {
        crate::model::reject_forbidden_derive(
            attr,
            crate::model::DefaultDerivePolicy::ForbidDomain,
            serialize_policy,
            "#[verin::domain]",
        )?;
    }

    let Fields::Unnamed(ref unnamed) = item_struct.fields else {
        return Err(syn::Error::new(
            item_struct.fields.span(),
            "`#[verin::domain]` requires a single-field tuple struct like `pub struct Percent(u8);`",
        ));
    };

    let mut iter = unnamed.unnamed.iter();
    let (Some(field), None) = (iter.next(), iter.next()) else {
        return Err(syn::Error::new(
            unnamed.span(),
            "`#[verin::domain]` requires a single-field tuple struct",
        ));
    };

    if !matches!(field.vis, Visibility::Inherited) {
        return Err(syn::Error::new(
            field.vis.span(),
            "inner field of `#[verin::domain]` must be private to protect the construction boundary",
        ));
    }
    if let Some(field_attr) = field.attrs.first() {
        return Err(syn::Error::new(
            field_attr.span(),
            "attributes on the inner field of `#[verin::domain]` are unsupported; place attributes on the struct instead",
        ));
    }

    let vis = &item_struct.vis;
    let name = &item_struct.ident;
    let attrs = &item_struct.attrs;
    let inner_ty = crate::peel_type_group(&field.ty);
    if is_bare_decimal_type(inner_ty)
        && args.const_param.is_none()
        && let DomainKind::Numeric {
            constraint: NumericConstraint::Within { min, max },
            widens_to,
            suffixes,
        } = &args.kind
        && widens_to.is_empty()
        && let (Some(lo), Some(hi)) = (min.lit_value(), max.lit_value())
    {
        let carrier_tokens = quote!(#inner_ty);
        let allow_dep = crate::domain_allow(attrs);
        let suffix_guards: Vec<TokenStream> = suffixes
            .iter()
            .map(|entry| crate::emit_int_suffix_guard(entry, &carrier_tokens))
            .collect();
        let suffix_guards = crate::wrap_with_attrs(&allow_dep, quote! { #(#suffix_guards)* });
        let body =
            expand_int_or_decimal_range_with_emit(vis, name, attrs, inner_ty, lo, hi, &args.emit);
        return Ok(quote! { #suffix_guards #body });
    }
    let kind = resolve_boundary_literal_range(args.kind, args.const_param, inner_ty)?;

    let (raw_constraint, widens_to, suffixes) = match kind {
        DomainKind::String(mut str_args) => {
            str_args.resolve_owner(name)?;
            return Ok(expand_string_domain_with_emit(
                vis, name, attrs, inner_ty, &str_args, &args.emit,
            ));
        }
        DomainKind::Duration { constraint: dur } => {
            return Ok(expand_duration_domain_with_emit(
                vis, name, attrs, inner_ty, &dur, &args.emit,
            ));
        }
        DomainKind::Collection(coll) => {
            return Ok(expand_collection_domain_with_emit(
                vis,
                name,
                &item_struct.generics,
                attrs,
                inner_ty,
                &coll,
                &args.emit,
            ));
        }
        DomainKind::Boundary { args: boundary } => {
            return expand_boundary_domain_with_emit(
                vis, name, attrs, inner_ty, &boundary, &args.emit,
            );
        }
        DomainKind::Numeric { constraint, widens_to, suffixes } => {
            constraint.check_owner(name)?;
            (constraint, widens_to, suffixes)
        }
    };

    let carrier_tokens = quote!(#inner_ty);
    let suffix_guards: Vec<TokenStream> =
        suffixes.iter().map(|entry| crate::emit_int_suffix_guard(entry, &carrier_tokens)).collect();

    let err_name = format_ident!("{}Error", crate::unraw_ident(name));

    match &raw_constraint {
        NumericConstraint::Within { min, max } => {
            reject_non_numeric_carrier(inner_ty, inner_ty.span())?;
            validate_known_int_range(inner_ty, min.lit_value(), max.lit_value(), name.span())?;
        }
        NumericConstraint::AtLeast(bound) => {
            reject_non_numeric_carrier(inner_ty, inner_ty.span())?;
            validate_known_int_range(inner_ty, bound.lit_value(), None, name.span())?;
        }
        NumericConstraint::AtMost(bound) => {
            reject_non_numeric_carrier(inner_ty, inner_ty.span())?;
            validate_known_int_range(inner_ty, None, bound.lit_value(), name.span())?;
        }
        NumericConstraint::IndexBelow(_) => {}
    }

    // Auto-canonicalize ranges pinned to a known primitive carrier floor or
    // ceiling (e.g. `0..=100` or `1..=255` on `u8`, `-128..=0` on `i8`) into
    // one-sided `AtMost` / `AtLeast` so no unreachable `BelowMin` or `AboveMax`
    // error variant is generated. Every discarded bound is verified at compile
    // time against `<#inner_ty as ::verin::Numeric>` so shadowed primitive
    // aliases (e.g. `use core::primitive::i64 as i32`) can never widen a range.
    let (known_min, known_max) = known_int_bounds(inner_ty);
    let (constraint, canon_guard) = match raw_constraint {
        NumericConstraint::Within { min, max }
            if min.lit_value().is_some()
                && known_min == min.lit_value()
                && known_max != max.lit_value() =>
        {
            let expected_min = min.lit_value().unwrap_or(0);
            (
                NumericConstraint::AtMost(max),
                quote! {
                    const _: () = ::core::assert!(
                        <#inner_ty as ::verin::Numeric>::MIN_I128 == #expected_min,
                        "carrier minimum does not match canonicalized lower bound; shadowed primitive alias is not allowed"
                    );
                },
            )
        }
        NumericConstraint::Within { min, max }
            if max.lit_value().is_some()
                && known_max == max.lit_value()
                && known_min != min.lit_value() =>
        {
            let expected_max = max.lit_value().unwrap_or(0);
            (
                NumericConstraint::AtLeast(min),
                quote! {
                    const _: () = ::core::assert!(
                        <#inner_ty as ::verin::Numeric>::MAX_I128 == #expected_max,
                        "carrier maximum does not match canonicalized upper bound; shadowed primitive alias is not allowed"
                    );
                },
            )
        }
        other => (other, TokenStream::new()),
    };

    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    for target in &widens_to {
        crate::verus_emit::collect_token_idents(quote!(#target), &mut reserved);
    }
    let bound_guards = match &constraint {
        NumericConstraint::Within { min, max } => {
            min.collect_idents(&mut reserved);
            max.collect_idents(&mut reserved);
            let lo_guard = min.bound_guard(name);
            let hi_guard = max.bound_guard(name);
            quote! { #lo_guard #hi_guard }
        }
        NumericConstraint::AtLeast(bound) | NumericConstraint::AtMost(bound) => {
            bound.collect_idents(&mut reserved);
            bound.bound_guard(name)
        }
        NumericConstraint::IndexBelow(bound) => {
            bound.collect_idents(&mut reserved);
            // Macro-emitted `usize` literals bypass rustc's overflowing_literals
            // lint, so assert explicitly that the literal fits on the target.
            bound.lit_value().map_or_default(|n| {
                quote! {
                    const _: () = ::core::assert!(
                        #n <= ::core::primitive::usize::MAX as ::core::primitive::u64,
                        "`index_below(...)` exceeds `usize::MAX` on this target"
                    );
                }
            })
        }
    };
    let const_param = crate::fresh_hygienic_ident("__VERIN_VALUE", &reserved);
    // Only the `DomainType` impl repeats the caller's tokens; other blocks read
    // them via associated-type projections so masks cannot hide caller macros.
    let raw_alias = quote!(<#name as ::verin::DomainType>::Raw);
    let pred_alias = quote!(<#name as ::verin::DomainType>::Predicate);
    let owner = crate::owner_binding(name, Span::mixed_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let arr_var = crate::fresh_hygienic_ident("__verin_array", &reserved);
    let rhs_var = crate::fresh_hygienic_ident("__verin_rhs", &reserved);
    let idx_var = crate::fresh_hygienic_ident("__verin_idx", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let elem_ty_param = crate::fresh_hygienic_ident("__VerinT", &reserved);
    let local_masks = crate::emit_local_masks(&[
        &raw_var,
        &refined_var,
        &val_var,
        &fmt_var,
        &arr_var,
        &rhs_var,
        &idx_var,
        &str_var,
    ]);

    let allow_dep = crate::domain_allow(attrs);
    let is_index_below = matches!(&constraint, NumericConstraint::IndexBelow(_));
    let relaxed_attrs;
    let struct_attrs: &[syn::Attribute] = if is_index_below {
        relaxed_attrs = crate::relax_deprecated_expect(attrs);
        &relaxed_attrs
    } else {
        attrs
    };
    let index_carrier_check = if is_index_below {
        crate::domain_boundary::emit_exact_carrier_check(
            &quote!(::core::primitive::usize),
            inner_ty,
            &allow_dep,
        )
    } else {
        TokenStream::new()
    };
    let effective_carrier: Type =
        if is_index_below { syn::parse_quote!(::core::primitive::usize) } else { inner_ty.clone() };
    let raw_alias_ty: Type = syn::parse_quote!(<#name as ::verin::DomainType>::Raw);
    let (pred_ty, gate_ty, err_def, try_new_map, extra_methods) = match &constraint {
        NumericConstraint::Within { min, max } => {
            let min_arg = min.const_i128_arg(name);
            let max_arg = max.const_i128_arg(name);
            (
                quote! { ::verin::Within<#min_arg, #max_arg> },
                quote! { ::verin::__private::WithinGate<#raw_alias, #min_arg, #max_arg> },
                quote! {
                    /// Domain validation error returned when constructing this type.
                    #[::core::derive(::core::fmt::Debug, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #allow_dep
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Value fell below the allowed inclusive minimum.
                        BelowMin {
                            /// Rejected value.
                            value: #raw_alias,
                        },
                        /// Value exceeded the allowed inclusive maximum.
                        AboveMax {
                            /// Rejected value.
                            value: #raw_alias,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::BelowMin { value: #val_var } => {
                                        ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
                                    }
                                    Self::AboveMax { value: #val_var } => {
                                        ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<#raw_alias, #pred_alias>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::RangeError::BelowMin { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                        ::core::result::Result::Err(::verin::RangeError::AboveMax { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                },
                quote! {},
            )
        }
        NumericConstraint::AtLeast(min) => {
            let min_arg = min.const_i128_arg(name);
            (
                quote! { ::verin::AtLeast<#min_arg> },
                quote! { ::verin::__private::AtLeastGate<#raw_alias, #min_arg> },
                quote! {
                    /// Domain validation error returned when constructing this type.
                    #[::core::derive(::core::fmt::Debug, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #allow_dep
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Value fell below the allowed inclusive minimum.
                        BelowMin {
                            /// Rejected value.
                            value: #raw_alias,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::BelowMin { value: #val_var } => {
                                        ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<#raw_alias, #pred_alias>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::BelowMin { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                    }
                },
                quote! {},
            )
        }
        NumericConstraint::AtMost(max) => {
            let max_arg = max.const_i128_arg(name);
            (
                quote! { ::verin::AtMost<#max_arg> },
                quote! { ::verin::__private::AtMostGate<#raw_alias, #max_arg> },
                quote! {
                    /// Domain validation error returned when constructing this type.
                    #[::core::derive(::core::fmt::Debug, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #allow_dep
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Value exceeded the allowed inclusive maximum.
                        AboveMax {
                            /// Rejected value.
                            value: #raw_alias,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::AboveMax { value: #val_var } => {
                                        ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<#raw_alias, #pred_alias>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::AboveMax { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                },
                quote! {},
            )
        }
        NumericConstraint::IndexBelow(bound) => {
            let n = bound.const_usize_arg(name);
            (
                quote! { ::verin::IndexBelow<#n> },
                quote! { ::verin::__private::IndexGate<#n> },
                quote! {
                    /// Domain validation error returned when constructing this index.
                    #[::core::derive(::core::fmt::Debug, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                    #[allow(clippy::exhaustive_enums)]
                    #vis enum #err_name {
                        /// Index was greater than or equal to the upper bound.
                        OutOfRange {
                            /// Rejected index value.
                            value: ::core::primitive::usize,
                        },
                    }

                    const _: () = {
                        #local_masks

                        impl ::core::fmt::Display for #err_name {
                            fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                                match self {
                                    Self::OutOfRange { value: #val_var } => {
                                        ::core::write!(#fmt_var, "index {} is out of range", #val_var)
                                    }
                                }
                            }
                        }

                        impl ::core::error::Error for #err_name {}
                    };
                },
                quote! {
                    match ::verin::Refined::<#raw_alias, #pred_alias>::const_try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::IndexOutOfRange { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::OutOfRange { value: #val_var })
                        }
                    }
                },
                quote! {
                    /// Panic-free shared indexing into a fixed-size `[T; N]` array.
                    #[inline]
                    #[must_use]
                    #vis const fn get_from<'a, #elem_ty_param>(
                        &self,
                        #arr_var: &'a [#elem_ty_param; #owner],
                    ) -> &'a #elem_ty_param {
                        ::verin::Refined::get_from(&self.0, #arr_var)
                    }

                    /// Panic-free mutable indexing into a fixed-size `[T; N]` array.
                    #[inline]
                    #[must_use]
                    #vis const fn get_mut_from<'a, #elem_ty_param>(
                        &self,
                        #arr_var: &'a mut [#elem_ty_param; #owner],
                    ) -> &'a mut #elem_ty_param {
                        ::verin::Refined::get_mut_from(&self.0, #arr_var)
                    }

                    /// Panic-free in-place element update in a fixed-size `[T; N]` array.
                    #[inline]
                    #vis fn set_in<#elem_ty_param>(
                        &self,
                        #arr_var: &mut [#elem_ty_param; #owner],
                        #val_var: #elem_ty_param,
                    ) {
                        ::verin::Refined::set_in(&self.0, #arr_var, #val_var);
                    }

                    /// Checked addition preserving the `0..N` bound.
                    #[inline]
                    #[must_use]
                    #vis const fn checked_add(
                        &self,
                        #rhs_var: ::core::primitive::usize,
                    ) -> ::core::option::Option<Self> {
                        match ::verin::Refined::checked_add(self.0, #rhs_var) {
                            ::core::option::Option::Some(#idx_var) => ::core::option::Option::Some(Self(#idx_var)),
                            ::core::option::Option::None => ::core::option::Option::None,
                        }
                    }

                    /// Checked subtraction preserving the `0..N` bound.
                    #[inline]
                    #[must_use]
                    #vis const fn checked_sub(
                        &self,
                        #rhs_var: ::core::primitive::usize,
                    ) -> ::core::option::Option<Self> {
                        match ::verin::Refined::checked_sub(self.0, #rhs_var) {
                            ::core::option::Option::Some(#idx_var) => ::core::option::Option::Some(Self(#idx_var)),
                            ::core::option::Option::None => ::core::option::Option::None,
                        }
                    }
                },
            )
        }
    };

    let widen_impls: Vec<TokenStream> = widens_to
        .iter()
        .map(|target| {
            quote! {
                const _: () = ::verin::__private::force_gate::<
                    <#pred_ty as ::verin::__private::Implies<
                        #raw_alias,
                        <#target as ::verin::DomainType>::Predicate,
                    >>::EdgeGate,
                >();

                impl ::core::convert::From<#name> for #target {
                    #[inline]
                    fn from(#val_var: #name) -> Self {
                        <#target as ::verin::DomainType>::from_refined(
                            <#name as ::verin::__private::SameWidenCarrier<
                                #target,
                                #raw_alias,
                                <#target as ::verin::DomainType>::Raw,
                            >>::widen_refined(#val_var.0),
                        )
                    }
                }
            }
        })
        .collect();

    // Keep the widening seal trait and generic `widen` inside an anonymous const so
    // it occupies no module-level name, needs no `allow(unreachable_pub)`, and cannot
    // be implemented by caller code even in the same module.
    let widen_seal_items = if widens_to.len() > 1 {
        let widen_trait = crate::fresh_hygienic_ident(
            &format!("__VerinWidenTargetFor{}", crate::unraw_ident(name)),
            &reserved,
        );
        quote! {
            #allow_dep
            const _: () = {
                #vis trait #widen_trait: ::core::convert::From<#name> {}

                #(impl #widen_trait for #widens_to {})*

                impl #name {
                    /// Zero-cost proof-preserving widening into a declared target domain type.
                    #[inline]
                    #[must_use]
                    #vis fn widen<#elem_ty_param: #widen_trait>(self) -> #elem_ty_param {
                        <#elem_ty_param as ::core::convert::From<Self>>::from(self)
                    }
                }
            };
        }
    } else {
        TokenStream::new()
    };

    let widen_method = match widens_to.as_slice() {
        [] => quote! {},
        [single] => quote! {
            /// Zero-cost proof-preserving widening into the target domain type.
            #[inline]
            #[must_use]
            #vis fn widen(self) -> #single {
                <#single as ::core::convert::From<Self>>::from(self)
            }
        },
        many => {
            let mut target_methods = Vec::new();
            for (target, fn_name) in many.iter().zip(plan_widen_helper_names(many)) {
                if let Some(fn_name) = fn_name {
                    target_methods.push(quote! {
                        /// Zero-cost proof-preserving widening into a declared target domain type.
                        #[inline]
                        #[must_use]
                        #vis fn #fn_name(self) -> #target {
                            <#target as ::core::convert::From<Self>>::from(self)
                        }
                    });
                }
            }
            quote! { #(#target_methods)* }
        }
    };

    let panic_msg = format!("constant value violates domain invariant for `{name}`");
    let wire_impls = args.emit.apply_wire_injective(emit_wire_injective(name));
    let serde_impls = args.emit.apply_serde(emit_refined_serde(name, &raw_alias_ty, &pred_ty));
    let manual_serde = args.emit.apply_manual_serde_check(name);
    let serde_impls = quote! { #wire_impls #serde_impls #manual_serde };
    let schema_impls = args.emit.apply_schemars(emit_domain_json_schema(name));
    let manual_schemars = args.emit.apply_manual_schemars_check(name);
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let arb_impls = args.emit.proptest.apply(name, emit_int_arbitrary(name));
    let value_flags = args.emit.value_flags_body(false, None);
    let value_json_unique = args.emit.value_json_unique_body(crate::ValueJsonUnique::Key);
    let value_max_cardinality = match &constraint {
        NumericConstraint::Within { min, max } => {
            let min_arg = min.const_i128_arg(name);
            let max_arg = max.const_i128_arg(name);
            quote! {
                const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                    ::verin::__private::numeric_range_cardinality::<#raw_alias>(#min_arg, #max_arg);
            }
        }
        NumericConstraint::AtLeast(min) => {
            let min_arg = min.const_i128_arg(name);
            quote! {
                const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                    ::verin::__private::numeric_range_cardinality::<#raw_alias>(
                        #min_arg,
                        <#raw_alias as ::verin::Numeric>::MAX_I128,
                    );
            }
        }
        NumericConstraint::AtMost(max) => {
            let max_arg = max.const_i128_arg(name);
            quote! {
                const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                    ::verin::__private::numeric_range_cardinality::<#raw_alias>(
                        <#raw_alias as ::verin::Numeric>::MIN_I128,
                        #max_arg,
                    );
            }
        }
        NumericConstraint::IndexBelow(bound) => {
            let n = bound.runtime_usize_expr(name);
            quote! {
                const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                    ::verin::__private::usize_cardinality(#n);
            }
        }
    };
    let (signedness, unsigned_guard) = if is_index_below {
        (IntSignedness::Unsigned, TokenStream::new())
    } else {
        match known_int_bounds(inner_ty).0 {
            Some(0 | 1) => (
                IntSignedness::Unsigned,
                quote! {
                    const _: () = ::core::assert!(
                        <#inner_ty as ::verin::Numeric>::MIN_I128 >= 0,
                        "unsigned integer carrier expected; shadowed signed type alias is not allowed"
                    );
                },
            ),
            _ => (IntSignedness::Signed, TokenStream::new()),
        }
    };
    let index_n_const_def = if let NumericConstraint::IndexBelow(bound) = &constraint {
        let n = bound.const_usize_arg(name);
        quote! { const #owner: ::core::primitive::usize = #n; }
    } else {
        TokenStream::new()
    };
    let prim_ident = if is_index_below {
        format_ident!("usize")
    } else {
        const_param_ident(inner_ty, args.const_param)
    };
    let const_new_method = quote! {
        /// Compile-time checked constant constructor.
        ///
        /// Out-of-range constants fail with a post-monomorphization error
        /// during `cargo build` or `cargo test` when the call is instantiated
        /// (with zero runtime overhead). `cargo check`, Clippy, rust-analyzer,
        /// and unreachable dead private code do not evaluate the const check.
        #[inline]
        #[must_use]
        #vis const fn const_new<const #const_param: ::core::primitive::#prim_ident>() -> Self {
            Self(const {
                let #raw_var: #raw_alias = match ::verin::__private::ConstCtor::<#raw_alias>::try_from_i128(
                    #const_param as ::core::primitive::i128,
                ) {
                    ::core::option::Option::Some(#val_var) => #val_var,
                    ::core::option::Option::None => ::core::panic!(#panic_msg),
                };
                match ::verin::Refined::<#raw_alias, #pred_alias>::const_try_new(#raw_var) {
                    ::core::result::Result::Ok(#val_var) => #val_var,
                    ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                }
            })
        }
    };
    let err_clone = crate::verus_emit::emit_error_clone(&err_name);
    let verus_impls = emit_numeric_verus(
        vis,
        name,
        attrs,
        inner_ty,
        &pred_ty,
        &err_name,
        &constraint,
        signedness,
        &prim_ident,
        &widens_to,
    );

    let gate_block = crate::wrap_with_attrs(
        &allow_dep,
        quote! {
            #index_carrier_check
            #bound_guards
            #(#suffix_guards)*
            const _: () = ::verin::__private::force_gate::<#gate_ty>();
            #unsigned_guard
            #canon_guard
        },
    );
    let serde_impls = crate::wrap_with_attrs(&allow_dep, serde_impls);
    let schema_impls = crate::wrap_with_attrs(&allow_dep, schema_impls);
    let arb_impls = crate::wrap_with_attrs(&allow_dep, arb_impls);
    Ok(quote! {
        #gate_block

        ::verin::__verin_if_not_verus! {
            #allow_dep
            #(#struct_attrs)*
            #[repr(transparent)]
            #vis struct #name(::verin::Refined<#effective_carrier, #pred_ty>);
        }

        #err_def
        #err_clone

        ::verin::__verin_if_not_verus! {
            #allow_dep
            const _: () = {
                #index_n_const_def

                const _: () = {
                    #local_masks

                    #[allow(clippy::same_name_method)]
                    impl #name {
                        /// Validate `raw` against the domain invariant and construct `Self`.
                        ///
                        /// # Errors
                        ///
                        /// Returns an error variant when `raw` violates the domain invariant.
                        #[inline]
                        #vis const fn try_new(#raw_var: #raw_alias) -> ::core::result::Result<Self, #err_name> {
                            #try_new_map
                        }

                        #const_new_method

                        /// Zero-cost shared borrow of the underlying value.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> &#raw_alias {
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying carrier.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> #raw_alias {
                            ::verin::Refined::into_inner(self.0)
                        }

                        #widen_method
                        #extra_methods
                    }
                };
            };
        }

        #verus_impls

        #allow_dep
        const _: () = {
            const _: () = {
                #owner_mask

                impl ::verin::DomainType for #name {
                    type Raw = #effective_carrier;
                    type Predicate = #pred_ty;
                    type Error = #err_name;

                    #[inline]
                    fn try_new(#owner: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                        Self::try_new(#owner)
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
                        #owner: ::verin::Refined<Self::Raw, Self::Predicate>,
                    ) -> Self {
                        Self(#owner)
                    }

                    #[inline]
                    fn schema() -> ::verin::Schema {
                        <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
                    }
                }
            };

            impl ::verin::__private::ValueSeal for #name {}

            impl ::verin::Value for #name {
                #value_flags
                #value_json_unique
                #value_max_cardinality
            }

            const _: () = {
                #local_masks

                impl ::core::convert::AsRef<#raw_alias> for #name {
                    #[inline]
                    fn as_ref(&self) -> &#raw_alias {
                        ::verin::Refined::as_inner(&self.0)
                    }
                }

                impl ::core::borrow::Borrow<#raw_alias> for #name {
                    #[inline]
                    fn borrow(&self) -> &#raw_alias {
                        ::verin::Refined::as_inner(&self.0)
                    }
                }

                impl ::core::fmt::Display for #name {
                    #[inline]
                    fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        ::core::fmt::Display::fmt(&self.0, #fmt_var)
                    }
                }

                impl ::core::convert::TryFrom<#raw_alias> for #name {
                    type Error = #err_name;

                    #[inline]
                    fn try_from(#raw_var: #raw_alias) -> ::core::result::Result<Self, Self::Error> {
                        Self::try_new(#raw_var)
                    }
                }

                impl ::core::str::FromStr for #name {
                    type Err = ::verin::ParseError<<#raw_alias as ::core::str::FromStr>::Err, #err_name>;

                    #[inline]
                    fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                        let #raw_var = ::core::result::Result::map_err(
                            <#raw_alias as ::verin::__private::CanonicalFromStr>::canonical_from_str(#str_var),
                            ::verin::ParseError::Parse,
                        )?;
                        ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                    }
                }

                #(#widen_impls)*
            };
        };
        #widen_seal_items
        #serde_impls
        #schema_impls
        #arb_impls
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test_support {
    use std::collections::BTreeSet;

    use proc_macro2::{Delimiter, TokenStream, TokenTree};
    use quote::quote;

    use super::{DomainArgs, DomainKind, NumericConstraint};
    use crate::bounds::{IntBound, UsizeBound};
    use crate::domain_boundary::BoundaryDomainArgs;
    use crate::domain_collection::{CollectionKind, VecDistinct};
    use crate::domain_duration::DurationConstraint;

    pub(super) fn check_const_param(prim: &str) {
        let ty = quote::format_ident!("{prim}");
        let item = quote!(
            struct Band(Alias);
        );
        let tokens =
            super::expand(quote!(1..=4, const_param(#ty)), item.clone()).unwrap().to_string();
        assert_eq!(
            tokens
                .matches(&format!(
                    "const_new < const __VERIN_VALUE : :: core :: primitive :: {prim} >"
                ))
                .count(),
            2
        );
        let ctor = quote!(::verin::__private::ConstCtor::<Alias>);
        let domain = quote!(const_value_gate::#ty<{ __VERIN_VALUE }, 1i128, 4i128>);
        let carrier = quote!(
            const_value_gate::#ty<{ __VERIN_VALUE }, {#ctor::MIN}, {#ctor::MAX}, {#ctor::ALLOWS_ZERO}>
        );
        assert!(tokens.contains(&domain.to_string()));
        assert!(tokens.contains(&carrier.to_string()));
        let error = super::expand(
            quote!(bytes(1..=4), const_param(#ty)),
            quote!(
                struct Label(String);
            ),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "`const_param` requires a numeric domain");
        for bad in [
            quote!(1..=4, const_param()),
            quote!(1..=4, const_param(u128)),
            quote!(1..=4, const_param(#ty), const_param(#ty)),
            quote!(1..=4, const_param(#ty, u8)),
        ] {
            assert!(super::expand(bad, item.clone()).is_err());
        }
    }

    /// Collect generated names visible to each caller macro in `code`.
    fn captures(code: &TokenStream) -> Vec<BTreeSet<String>> {
        let mut scopes = Vec::new();
        let none = BTreeSet::new();
        crate::model::scope_support::captures(code.clone(), &none, false, &mut scopes);
        scopes
    }

    /// Collect `__verin_` bindings and lifetimes inside any impl containing a
    /// caller macro, since a caller constant with such a name would collide.
    fn bound_names(code: &TokenStream) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let trees: Vec<TokenTree> = code.clone().into_iter().collect();
        let mut item = Vec::new();
        for (idx, tree) in trees.iter().enumerate() {
            item.push(tree.to_string());
            let TokenTree::Group(group) = tree else { continue };
            let verus = idx >= 2 && trees[idx - 2].to_string() == "__verin_if_verus";
            if verus || group.delimiter() != Delimiter::Brace {
                continue;
            }
            let item = std::mem::take(&mut item);
            let text = item.join(" ").replace("' ", "'");
            if item.iter().any(|token| token == "impl") {
                if text.contains("hidden ! ") {
                    let words = text.split(|c: char| !c.is_alphanumeric() && !"_\'".contains(c));
                    names.extend(
                        words
                            .filter(|word| word.trim_start_matches('\'').starts_with("__verin_"))
                            .map(String::from),
                    );
                }
            } else {
                names.extend(bound_names(&group.stream()));
            }
        }
        names
    }

    /// Generated names encountered by caller macros in an expansion.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Met {
        pub(super) macros: usize,
        pub(super) items: BTreeSet<String>,
        pub(super) bindings: BTreeSet<String>,
    }

    /// The deserializer lifetime, the trait method name (only reachable via path),
    /// and the feature-gating macro path `::verin::__verin_if_proptest!`.
    pub(super) const EXPECTED: [&str; 3] =
        ["'__verin_de", "__verin_check_fields", "__verin_if_proptest"];

    fn meet(attr: TokenStream, item: TokenStream) -> Met {
        let code = super::expand(attr, item).unwrap();
        let scopes = captures(&code);
        Met {
            macros: scopes.len(),
            items: scopes.into_iter().flatten().collect(),
            bindings: bound_names(&code),
        }
    }

    /// Expand a generic `Vec` domain whose parameter may shadow the domain or error.
    pub(super) fn meet_parameter(width: u8, inline: bool, shadow: u8, distinct: u8) -> Met {
        let param = match shadow {
            0 => quote!(T),
            1 => quote!(Row),
            2 => quote!(r#Row),
            3 => quote!(RowError),
            _ => quote!(r#RowError),
        };
        let (bound, condition) = if inline {
            (quote!(: Bound<hidden!()>), quote!())
        } else {
            (quote!(), quote!(where #param: Bound<hidden!()>))
        };
        let option = match distinct {
            0 => quote!(),
            1 => quote!(, distinct),
            _ => quote!(, distinct_by(key)),
        };
        let width = proc_macro2::Literal::u8_unsuffixed(width);
        let item = quote! { struct Row<#param #bound>(Vec<#param>) #condition; };
        meet(quote!(len(0..=#width) #option), item)
    }

    /// Number of distinct domain shapes tested by `meet_shape`.
    pub(super) const SHAPES: u8 = 17;

    /// Expand one domain of each kind with a caller macro in each user-written slot.
    pub(super) fn meet_shape(shape: u8, width: u8) -> Met {
        let width = proc_macro2::Literal::u8_unsuffixed(width);
        let scalar = quote! { struct Row(hidden!()); };
        let (attr, item) = match shape {
            0 => (quote!(1..=2), scalar),
            1 => (quote!(non_empty), scalar),
            2 => (quote!(1ms..=2ms), scalar),
            3 => (quote!(finite), scalar),
            4 => (quote!(http_url), scalar),
            5 => (quote!(uuid_v4), scalar),
            6 => (quote!(max_scale = 2), scalar),
            7 => (
                quote!(len(0..=#width)),
                quote! { struct Row<T: Bound<hidden!()>>(Vec<(T, hidden!())>); },
            ),
            8 => (
                quote!(len_entries(0..=#width)),
                quote! { struct Row<T>(BTreeMap<T, [u8; hidden!()]>) where T: Bound<hidden!()>; },
            ),
            9 => (
                quote!(len(0..=1), distinct_by(key::<{ hidden!() }>)),
                quote! { struct Row(Vec<u8>); },
            ),
            10 => (quote!(len(0..=#width)), quote! { struct Row<T>(Vec<(T, hidden!())>); }),
            11 => (quote!(distinct), quote! { struct Row<T>(Vec<T>) where T: Bound<hidden!()>; }),
            12 => (quote!(bytes(1..=Hold::<{ hidden!() }>::MAX)), quote! { struct Row(String); }),
            13 => (quote!(len(1..=Hold::<{ hidden!() }>::MAX)), quote! { struct Row(Vec<u8>); }),
            14 => (quote!(len(0..=1), distinct), quote! { struct Row(Vec<hidden!()>); }),
            15 => (quote!(index_below(Hold::<{ hidden!() }>::MAX)), quote! { struct Row(usize); }),
            _ => (quote!(0.0..=1.0), scalar),
        };
        meet(attr, item)
    }

    pub(super) fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().copied().map(String::from).collect()
    }

    fn fmt_int(b: &IntBound) -> String {
        match b {
            IntBound::Lit(v) => v.to_string(),
            IntBound::Const(p) => quote!(#p).to_string(),
        }
    }

    fn fmt_usize<T: ToString>(b: &UsizeBound<T>) -> String {
        match b {
            UsizeBound::Lit(v) => v.to_string(),
            UsizeBound::Const(p) => quote!(#p).to_string(),
        }
    }

    pub(super) fn summarize(args: &DomainArgs) -> String {
        let no_proptest = args.emit.proptest.skips_emit();
        match &args.kind {
            DomainKind::Numeric { constraint, widens_to, .. } => {
                let c = match constraint {
                    NumericConstraint::AtMost(hi) => format!("AtMost({})", fmt_int(hi)),
                    NumericConstraint::AtLeast(lo) => format!("AtLeast({})", fmt_int(lo)),
                    NumericConstraint::Within { min, max } => {
                        format!("Within({},{})", fmt_int(min), fmt_int(max))
                    }
                    NumericConstraint::IndexBelow(n) => format!("IndexBelow({})", fmt_usize(n)),
                };
                format!("Num:{c}:w={}:np={no_proptest}", widens_to.len())
            }
            DomainKind::Duration { constraint } => {
                let c = match constraint {
                    DurationConstraint::AtMost(hi) => format!("AtMost({})", hi.as_nanos()),
                    DurationConstraint::AtLeast(lo) => format!("AtLeast({})", lo.as_nanos()),
                    DurationConstraint::InRange(range) => {
                        format!("InRange({},{})", range.min().as_nanos(), range.max().as_nanos())
                    }
                };
                format!("Dur:{c}:np={no_proptest}")
            }
            DomainKind::String(s) => {
                let bor = s.borrowed.as_ref().map_or_else(String::new, ToString::to_string);
                format!(
                    "Str:n={}:p={}:b={bor}:ec={}:np={no_proptest}",
                    s.normalizers.len(),
                    1 + s.rest_preds.len(),
                    s.error_copy,
                )
            }
            DomainKind::Collection(c) => {
                let k = match &c.kind {
                    CollectionKind::VecLen { len, distinct } => {
                        let d = match distinct {
                            None => "None",
                            Some(VecDistinct::Ord) => "Ord",
                            Some(VecDistinct::By { wire_key_preserving: false, .. }) => "By",
                            Some(VecDistinct::By { wire_key_preserving: true, .. }) => "ByWire",
                        };
                        format!("VecLen({},{},{d})", fmt_usize(len.min()), fmt_usize(len.max()))
                    }
                    CollectionKind::VecDistinctOnly(d) => match d {
                        VecDistinct::Ord => "VecDist(Ord)".to_owned(),
                        VecDistinct::By { wire_key_preserving: false, .. } => {
                            "VecDist(By)".to_owned()
                        }
                        VecDistinct::By { wire_key_preserving: true, .. } => {
                            "VecDist(ByWire)".to_owned()
                        }
                    },
                    CollectionKind::Map { len_entries } => {
                        format!(
                            "Map({},{})",
                            fmt_usize(len_entries.min()),
                            fmt_usize(len_entries.max())
                        )
                    }
                };
                format!("Col:{k}:np={no_proptest}")
            }
            DomainKind::Boundary { args } => {
                let a = match args {
                    BoundaryDomainArgs::DecimalRange { min, max, max_scale } => format!(
                        "DecRange({},{}:{},{}:ms={:?})",
                        min.mantissa,
                        min.scale.as_inner(),
                        max.mantissa,
                        max.scale.as_inner(),
                        max_scale.map(|s| *s.as_inner())
                    ),
                    BoundaryDomainArgs::DecimalScaleOnly(s) => {
                        format!("DecScale({})", s.as_inner())
                    }
                    BoundaryDomainArgs::Finite => "Finite".to_owned(),
                    BoundaryDomainArgs::HttpUrl => "HttpUrl".to_owned(),
                    BoundaryDomainArgs::UuidVersion(v) => format!("UuidV{}", v.as_u8()),
                    BoundaryDomainArgs::DateRange(constraint) => {
                        let (lo, hi) = constraint.bounds_ce_days();
                        format!("DateRange({lo}..={hi})")
                    }
                };
                format!("Bnd:{a}:np={no_proptest}")
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod domain_args {
        mod parse {
            use quote::quote;

            use super::super::super::DomainArgs;
            use super::super::super::test_support::summarize;

            #[test]
            fn summarizes_date_range_domain_args() {
                let args =
                    syn::parse2::<DomainArgs>(quote!(2025 - 01 - 01..=2025 - 12 - 31)).unwrap();
                assert_eq!(summarize(&args), "Bnd:DateRange(739252..=739616):np=false");
            }

            #[test]
            fn preserves_emission_controls_and_reports_conflicts() {
                let args = syn::parse2::<DomainArgs>(quote!(
                    1..=5,
                    no_serde,
                    schemars_cfg(feature = "schema")
                ))
                .unwrap();
                assert!(args.emit.apply_serde(quote!(())).is_empty());
                let expected = quote! { #[cfg(feature = "schema")] const _: () = { ::verin::__verin_if_schemars! { () } }; };
                assert_eq!(args.emit.apply_schemars(quote!(())).to_string(), expected.to_string());
                let err = syn::parse2::<DomainArgs>(quote!(1..=5, no_serde, serde_cfg(true)))
                    .err()
                    .unwrap();
                assert_eq!(
                    err.to_string(),
                    concat!(
                        "duplicate or conflicting `no_serde` / `manual_serde` / `serde_cfg(...)` ",
                        "clause in `#[verin::domain]`"
                    )
                );
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn parses_all_valid_domain_argument_families() {
                let parse = |ts| summarize(&syn::parse2::<DomainArgs>(ts).unwrap());
                assert_eq!(parse(quote!(..=100)), "Num:AtMost(100):w=0:np=false");
                assert_eq!(parse(quote!(..=-5)), "Num:AtMost(-5):w=0:np=false");
                assert_eq!(parse(quote!(0..=100)), "Num:Within(0,100):w=0:np=false");
                assert_eq!(parse(quote!(5..=5)), "Num:Within(5,5):w=0:np=false");
                assert_eq!(parse(quote!(-10..=10)), "Num:Within(-10,10):w=0:np=false");
                assert_eq!(parse(quote!(5..)), "Num:AtLeast(5):w=0:np=false");
                assert_eq!(parse(quote!(-5..)), "Num:AtLeast(-5):w=0:np=false");
                assert_eq!(parse(quote!(index_below(4))), "Num:IndexBelow(4):w=0:np=false");
                assert_eq!(parse(quote!(0..=MAX_PLACES)), "Num:Within(0,MAX_PLACES):w=0:np=false");
                assert_eq!(
                    parse(quote!(MIN_PLACES..=MAX_PLACES)),
                    "Num:Within(MIN_PLACES,MAX_PLACES):w=0:np=false"
                );
                assert_eq!(parse(quote!(..=MAX_PLACES)), "Num:AtMost(MAX_PLACES):w=0:np=false");
                assert_eq!(parse(quote!(MIN_PLACES..)), "Num:AtLeast(MIN_PLACES):w=0:np=false");
                assert_eq!(
                    parse(quote!(crate::limits::MIN_PLACES..=crate::limits::MAX_PLACES)),
                    "Num:Within(crate :: limits :: MIN_PLACES,crate :: limits :: MAX_PLACES):w=0:np=false"
                );
                assert_eq!(
                    parse(quote!(index_below(MAX_SLOTS))),
                    "Num:IndexBelow(MAX_SLOTS):w=0:np=false"
                );
                assert_eq!(
                    parse(quote!(1..=5, widens_to(A, B), no_proptest)),
                    "Num:Within(1,5):w=2:np=true"
                );

                assert_eq!(
                    parse(quote!(250ms..=30s)),
                    "Dur:InRange(250000000,30000000000):np=false"
                );
                assert_eq!(parse(quote!(..=1d)), "Dur:AtMost(86400000000000):np=false");
                assert_eq!(parse(quote!(10ms..)), "Dur:AtLeast(10000000):np=false");
                assert_eq!(
                    parse(quote!(1s..=5s, no_proptest)),
                    "Dur:InRange(1000000000,5000000000):np=true"
                );

                assert_eq!(parse(quote!(non_empty)), "Str:n=0:p=1:b=:ec=false:np=false");
                assert_eq!(
                    parse(quote!(normalize(trim), non_empty)),
                    "Str:n=1:p=1:b=:ec=false:np=false"
                );
                assert_eq!(
                    parse(quote!(non_empty, borrowed = CodeRef)),
                    "Str:n=0:p=1:b=CodeRef:ec=false:np=false"
                );
                assert_eq!(
                    parse(quote!(
                        normalize(trim, ascii_uppercase, ascii_lowercase),
                        chars(3..=8),
                        bytes(1..=16),
                        non_empty,
                        each_char(ascii_digit | '-'),
                        printable_line,
                        normal_relative_path,
                        predicate(MyCheck),
                        borrowed = CodeRef,
                        error_copy,
                        no_proptest,
                    )),
                    "Str:n=3:p=7:b=CodeRef:ec=true:np=true"
                );

                assert_eq!(
                    parse(quote!(len(1..=64), distinct_by(Item::id))),
                    "Col:VecLen(1,64,By):np=false"
                );
                assert_eq!(
                    parse(quote!(len(1..=64), distinct_by(Item::id, wire_key_preserving))),
                    "Col:VecLen(1,64,ByWire):np=false"
                );
                assert_eq!(parse(quote!(len(0..=10))), "Col:VecLen(0,10,None):np=false");
                assert_eq!(parse(quote!(len(1..=5), distinct)), "Col:VecLen(1,5,Ord):np=false");
                assert_eq!(parse(quote!(len(1..=4), no_proptest)), "Col:VecLen(1,4,None):np=true");
                assert_eq!(parse(quote!(distinct)), "Col:VecDist(Ord):np=false");
                assert_eq!(parse(quote!(distinct_by(Item::id))), "Col:VecDist(By):np=false");
                assert_eq!(
                    parse(quote!(distinct_by(Item::id, wire_key_preserving))),
                    "Col:VecDist(ByWire):np=false"
                );
                assert_eq!(parse(quote!(len_entries(0..=8))), "Col:Map(0,8):np=false");
                assert_eq!(parse(quote!(len_entries(1..=4), no_proptest)), "Col:Map(1,4):np=true");

                assert_eq!(
                    parse(quote!(0.01..=999_999.99, max_scale = 2)),
                    "Bnd:DecRange(1,2:99999999,2:ms=Some(2)):np=false"
                );
                assert_eq!(
                    parse(quote!(0..=100, max_scale = 2)),
                    "Bnd:DecRange(0,0:100,0:ms=Some(2)):np=false"
                );
                assert_eq!(parse(quote!(0.0..=1.0)), "Bnd:DecRange(0,1:10,1:ms=None):np=false");
                assert_eq!(parse(quote!(max_scale = 0)), "Bnd:DecScale(0):np=false");
                assert_eq!(parse(quote!(max_scale = 28)), "Bnd:DecScale(28):np=false");
                assert_eq!(parse(quote!(finite)), "Bnd:Finite:np=false");
                assert_eq!(parse(quote!(finite, no_proptest)), "Bnd:Finite:np=true");
                assert_eq!(parse(quote!(http_url)), "Bnd:HttpUrl:np=false");
                assert_eq!(parse(quote!(http_url, no_proptest)), "Bnd:HttpUrl:np=true");
                assert_eq!(parse(quote!(uuid_v1)), "Bnd:UuidV1:np=false");
                assert_eq!(parse(quote!(uuid_v3)), "Bnd:UuidV3:np=false");
                assert_eq!(parse(quote!(uuid_v4)), "Bnd:UuidV4:np=false");
                assert_eq!(parse(quote!(uuid_v5)), "Bnd:UuidV5:np=false");
                assert_eq!(parse(quote!(uuid_v6)), "Bnd:UuidV6:np=false");
                assert_eq!(parse(quote!(uuid_v7)), "Bnd:UuidV7:np=false");
                assert_eq!(parse(quote!(uuid_v8, no_proptest)), "Bnd:UuidV8:np=true");
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn rejects_all_invalid_and_conflicting_domain_arguments() {
                for (bad, expected_msg) in [
                    (quote!(), "requires at least one constraint"),
                    (quote!(unknown_clause), "unrecognized"),
                    (quote!(0..10), "use inclusive"),
                    (quote!(10..=1), "numeric range minimum must be <= maximum"),
                    (quote!(..10), "use inclusive"),
                    (quote!(..), "unsupported unbounded range"),
                    (quote!(42), ""),
                    (quote!(0..=10, 1..=5), "duplicate range constraint"),
                    (quote!(0..=10 1..=5), ""),
                    (quote!(index_below(0)), "must be > 0"),
                    (quote!(index_below()), ""),
                    (quote!(index_below(4), index_below(8)), "duplicate primary constraint"),
                    (quote!(0..=10, index_below(4)), "duplicate primary constraint"),
                    (quote!(index_below(4 5)), "unexpected extra tokens"),
                    (quote!(index_below("x")), ""),
                    (quote!(index_below(999999999999999999999999999999)), ""),
                    (quote!(1..=5, widens_to()), ""),
                    (quote!("bad"..=10), "expected an integer literal or `const` path bound"),
                    (quote!(-"bad"..=10), "expected an integer literal or `const` path bound"),
                    (
                        quote!(<u8 as Trait>::MAX..=10),
                        "expected an integer literal or `const` path bound",
                    ),
                    (
                        quote!(
                            #[allow(dead_code)]
                            MAX..=10
                        ),
                        "expected an integer literal or `const` path bound",
                    ),
                    (quote!(len(10..=2)), "length range minimum must be <= maximum"),
                    (quote!(len(1..=4 extra)), "unexpected extra tokens inside length range"),
                    (quote!(-9999999999999999999999999999999999999999999..=0), "invalid integer"),
                    (quote!(0..=9999999999999999999999999999999999999999999), "invalid integer"),
                    (quote!(300u8..=400), "overflows"),
                    (quote!(-1u8..=5), "unary `-`"),
                    (quote!(1u8..=5, max_scale = 2), "integer bound suffix `u8` cannot be used"),
                    (quote!(max_scale = 2u8), "does not match expected type `u32`"),
                    (quote!(0..="bad"), "expected an integer literal or `const` path bound"),
                    (quote!(..="bad"), "expected an integer literal or `const` path bound"),
                    (quote!("bad"..), "expected an integer literal or `const` path bound"),
                    (
                        quote!(1..=MAX_PLACES, max_scale = 2),
                        "decimal range bounds require numeric literals",
                    ),
                    (
                        quote!(MIN_PLACES..=10, max_scale = 2),
                        "decimal range bounds require numeric literals",
                    ),
                    (
                        quote!(..=MAX_PLACES, max_scale = 2),
                        "cannot mix incompatible constraint families",
                    ),
                    (
                        quote!(MIN_PLACES.., max_scale = 2),
                        "cannot mix incompatible constraint families",
                    ),
                    (quote!(normalize()), ""),
                    (quote!(normalize(trim)), "requires at least one predicate clause"),
                    (quote!(borrowed = CodeRef), "requires at least one predicate clause"),
                    (quote!(chars(1..8)), ""),
                    (quote!(bytes("x")), ""),
                    (quote!(each_char()), ""),
                    (quote!(predicate(123)), ""),
                    (quote!(non_empty, borrowed Foo), ""),
                    (quote!(non_empty, borrowed = 123), ""),
                    (
                        quote!(predicate(a::Check), predicate(b::Check)),
                        "duplicate error variant `Check`",
                    ),
                    (quote!(non_empty, predicate(Empty)), "duplicate error variant `Empty`"),
                    (quote!(bytes(1..=4), predicate(ByteLen)), "duplicate error variant `ByteLen`"),
                    (quote!(chars(1..=4), predicate(CharLen)), "duplicate error variant `CharLen`"),
                    (
                        quote!(printable_line, predicate(InvalidChar)),
                        "duplicate error variant `InvalidChar`",
                    ),
                    (
                        quote!(normal_relative_path, predicate(AbsoluteRoot)),
                        "duplicate error variant `AbsoluteRoot`",
                    ),
                    (
                        quote!(1..=9, no_proptest, no_proptest),
                        "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `#[verin::domain]`",
                    ),
                    (
                        quote!(1..=9, manual_proptest, manual_proptest),
                        "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `#[verin::domain]`",
                    ),
                    (
                        quote!(1..=9, no_proptest, manual_proptest),
                        "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `#[verin::domain]`",
                    ),
                    (
                        quote!(1..=9, manual_proptest, no_proptest),
                        "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `#[verin::domain]`",
                    ),
                    (quote!(len(1..=2), len(2..=4)), "duplicate `len(...)`"),
                    (quote!(len("bad")), ""),
                    (
                        quote!(len_entries(0..=2), len_entries(1..=3)),
                        "duplicate `len_entries(...)`",
                    ),
                    (quote!(len_entries("bad")), ""),
                    (quote!(distinct, distinct), "duplicate `distinct` clause"),
                    (
                        quote!(distinct_by(Item::id), distinct_by(Item::id)),
                        "duplicate `distinct_by` clause",
                    ),
                    (
                        quote!(distinct_by(Item::id), distinct),
                        "cannot combine `distinct` and `distinct_by`",
                    ),
                    (
                        quote!(distinct, distinct_by(Item::id)),
                        "cannot combine `distinct` and `distinct_by`",
                    ),
                    (quote!(distinct_by(Item::id extra)), "unexpected extra tokens"),
                    (quote!(distinct_by(Item::id, bogus)), "unknown `distinct_by` option"),
                    (quote!(distinct_by(Item::id, 123)), ""),
                    (quote!(distinct_by(123)), ""),
                    (quote!(max_scale = 29), "must be <= 28"),
                    (quote!(max_scale = 2, max_scale = 3), "duplicate `max_scale`"),
                    (quote!(max_scale 2), ""),
                    (quote!(max_scale = "x"), ""),
                    (quote!(max_scale = 99999999999999999), ""),
                    (quote!(finite, http_url), "cannot mix incompatible boundary clauses"),
                    (quote!(finite, max_scale = 2), "cannot mix incompatible boundary clauses"),
                    (quote!(0.0..=1.0, 0.5..=2.0), "duplicate range constraint"),
                    (quote!(250ms..=30s, 1s..=5s), "duplicate range constraint"),
                    (quote!(1s..10s), ""),
                    (quote!(0.0..1.0), ""),
                    (quote!(0..=10, non_empty), "cannot mix incompatible constraint families"),
                    (quote!(1s..=2s, non_empty), "cannot mix incompatible constraint families"),
                    (
                        quote!(len(1..=4), len_entries(0..=2)),
                        "cannot mix incompatible constraint families",
                    ),
                    (quote!(0.0..=1.0, non_empty), "cannot mix incompatible constraint families"),
                    (quote!(1..=10, error_copy), "`error_copy` is only valid on string"),
                    (quote!(1s..=5s, widens_to(X)), "unsupported modifier clause on duration"),
                    (quote!(1s..=5s, error_copy), "unsupported modifier clause on duration"),
                    (
                        quote!(non_empty, widens_to(X)),
                        "`widens_to(...)` is only supported on numeric",
                    ),
                    (quote!(len(1..=4), widens_to(X)), "unsupported modifier clause on collection"),
                    (quote!(len(1..=4), error_copy), "unsupported modifier clause on collection"),
                    (
                        quote!(len_entries(1..=4), widens_to(X)),
                        "unsupported modifier clause on map",
                    ),
                    (quote!(len_entries(1..=4), error_copy), "unsupported modifier clause on map"),
                    (quote!(finite, widens_to(X)), "unsupported modifier clause on boundary"),
                    (quote!(finite, error_copy), "unsupported modifier clause on boundary"),
                    (quote!(non_empty, borrowed = A, borrowed = B), "duplicate `borrowed = ...`"),
                    (quote!(1..=5, widens_to(A, A)), "duplicate `widens_to` target"),
                    (quote!(1..=5, widens_to(A), widens_to(A)), "duplicate `widens_to` target"),
                    (quote!(index_below(4foo)), "unexpected literal suffix"),
                    (quote!(max_scale = 2foo), "unexpected literal suffix"),
                    (quote!(-8s..=4), "unexpected literal suffix"),
                    (quote!(1..=4foo), "unsupported literal suffix `foo`"),
                    (quote!(..=4foo), "unsupported literal suffix `foo`"),
                    (quote!(1foo..), "unsupported literal suffix `foo`"),
                    (quote!(-1..=4foo), "unsupported literal suffix `foo`"),
                    (quote!(MIN..=4foo), "unsupported literal suffix `foo`"),
                    (quote!(1s..=4foo), "unsupported literal suffix `foo`"),
                    (quote!(1..=4s), "unsupported duration unit ``"),
                    (quote!(1u8..=4s), "unsupported duration unit `u8`"),
                    (quote!(1f64..=4s), "unsupported duration unit `f64`"),
                ] {
                    let err = syn::parse2::<DomainArgs>(bad).err().unwrap().to_string();
                    assert!(
                        err.contains(expected_msg),
                        "expected `{expected_msg}` in error `{err}`"
                    );
                }
            }

            #[test]
            fn rejects_duplicate_and_conflicting_uuid_clauses() {
                for (bad, expected_msg) in [
                    (quote!(finite, uuid_v4), "cannot mix incompatible boundary clauses"),
                    (quote!(uuid_v4, finite), "cannot mix incompatible boundary clauses"),
                    (quote!(uuid_v4, uuid_v7), "duplicate UUID version clause"),
                    (quote!(uuid_v7, uuid_v7), "duplicate UUID version clause"),
                    (quote!(uuid_v4, non_empty), "cannot mix incompatible constraint families"),
                    (quote!(uuid_v4, widens_to(X)), "unsupported modifier clause on boundary"),
                    (quote!(uuid_v4, error_copy), "unsupported modifier clause on boundary"),
                ] {
                    let err = syn::parse2::<DomainArgs>(bad).err().unwrap().to_string();
                    assert!(
                        err.contains(expected_msg),
                        "expected `{expected_msg}` in error `{err}`"
                    );
                }
            }
        }
    }

    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn accepts_integer_const_parameters_only_on_numeric_domains() {
            for prim in ["u8", "i16", "usize", "i128"] {
                super::super::test_support::check_const_param(prim);
            }
        }

        #[test]
        fn rejects_conditional_collection_parameters() {
            for attr in [quote!(#[cfg(any())]), quote!(#[cfg_attr(all(), cfg(any()))])] {
                for (args, item) in [
                    (quote!(len(1..=2)), quote!(struct Items<T, #attr U>(Vec<(T, U)>);)),
                    (
                        quote!(len_entries(1..=2)),
                        quote!(struct Entries<#attr K, V>(BTreeMap<K, V>);),
                    ),
                ] {
                    let error = expand(args, item).unwrap_err();
                    assert!(error.to_string().contains("on collection type parameters"));
                }
            }
            expand(
                quote!(len(1..=2)),
                quote!(
                    struct Items<#[allow(unused)] T>(Vec<T>);
                ),
            )
            .unwrap();
        }

        #[test]
        fn refuses_self_beside_shadowing_item_in_string_predicate() {
            for (item, refused) in [
                (
                    quote!(
                        struct Tag;
                    ),
                    true,
                ),
                (
                    quote!(
                        struct Other;
                    ),
                    false,
                ),
            ] {
                let min = quote!({ #item Self::MIN });
                let attr = quote!(predicate(verin::LenBytes<#min, 4>));
                let code = expand(
                    attr,
                    quote!(
                        struct Tag(String);
                    ),
                );
                assert_eq!(code.is_err(), refused);
            }
        }

        #[test]
        fn bounds_verified_clone_by_clone_eq_law_of_element_or_key_type() {
            const LAW: &str = ":: verin :: __private :: __verus_internal :: VerusCloneEq";
            let set = quote!(
                pub struct Item(Vec<r#u64>);
            );
            let map = quote!(
                pub struct Item(BTreeMap<r#u64, u8>);
            );
            let generic = quote!(
                pub struct Item<V>(BTreeMap<r#u64, V>);
            );
            let elem = quote!(<Vec<r#u64> as ::verin::__private::SeqCarrier>::Elem);
            let key = quote!(<BTreeMap<r#u64, u8> as ::verin::__private::MapCarrier>::Key);
            let generic_key = quote!(<BTreeMap<r#u64, V> as ::verin::__private::MapCarrier>::Key);
            for (attr, item, payload) in [
                (quote!(distinct), set.clone(), &elem),
                (quote!(len(1..=4), distinct), set.clone(), &elem),
                (quote!(len_entries(1..=4)), map, &key),
                (quote!(len_entries(1..=4)), generic, &generic_key),
            ] {
                let out = expand(attr, quote!(#[derive(Clone)] #item)).unwrap().to_string();
                let (_, clone) = out.split_once("clone :: Clone for Item ").unwrap();
                let (signature, body) = clone.split_once("ensures").unwrap();
                assert!(signature.contains(&format!("{payload} : {LAW}")));
                let step = format!("proof {{ < {payload} as {LAW} > :: lemma_clone_eq () ;");
                assert!(body.contains(&step));
            }

            let len = expand(quote!(len(1..=4)), quote!(#[derive(Clone)] #set)).unwrap();
            assert!(!len.to_string().contains(LAW));
        }

        #[test]
        fn witnesses_removed_clone_against_standard_macros() {
            let item = |attr| quote!(#attr pub struct Count(u8););
            for (attr, outer, inner) in [
                (quote!(#[derive(Clone)]), quote!(derive), quote!(Clone)),
                (
                    quote!(#[std::derive(::core::clone::Clone)]),
                    quote!(std::derive),
                    quote!(::core::clone::Clone),
                ),
                (quote!(#[::core::derive(Clone)]), quote!(::core::derive), quote!(Clone)),
                (
                    quote!(#[::core::derive(::std::clone::Clone)]),
                    quote!(::core::derive),
                    quote!(::std::clone::Clone),
                ),
            ] {
                let out = expand(quote!(1..=3), item(attr)).unwrap().to_string();
                let caller = quote!(
                    use #outer as __verin_attr;
                    use #inner as __VerinClone;
                );
                let standard = quote!(
                    mod __verin_std {
                        pub(crate) use ::core::clone::Clone as __VerinClone;
                        pub(crate) use ::core::prelude::v1::derive as __verin_attr;
                    }
                    use __verin_std::*;
                    #[__verin_attr(__VerinClone)]
                    struct __VerinCloneWitness;
                );
                assert!(out.contains(&caller.to_string()));
                assert!(out.contains(&standard.to_string()));
            }
        }

        #[test]
        fn emits_builtin_derive_by_full_path() {
            let item = quote!(
                #[derive(Debug)]
                pub struct Count(u8);
            );
            let out = expand(quote!(1..=3), item).unwrap().to_string();
            assert!(out.contains("# [derive (Debug)]"));
            assert!(out.contains("# [:: core :: derive (:: core :: fmt :: Debug"));
            assert!(!out.contains("# [derive (:: core"));
        }

        #[test]
        fn macro_in_any_domain_shape_meets_no_generated_name() {
            use super::super::test_support::{EXPECTED, SHAPES, meet_shape, names};

            for width in 0..=2 {
                for shape in 0..SHAPES {
                    let met = meet_shape(shape, width);
                    assert_ne!(met.macros, 0, "{shape}");
                    assert_eq!(met.items, names(&[]), "{shape}");
                    assert!(met.bindings.is_subset(&names(&EXPECTED)), "{shape}: {met:?}");
                }
            }
        }

        #[test]
        fn macro_in_generic_bound_meets_only_necessary_shadowing_aliases() {
            use super::super::test_support::{EXPECTED, meet_parameter, names};

            for (shadow, alias) in [
                (0, None),
                (1, Some("__VerinDomainOwner")),
                (2, Some("__VerinDomainOwner")),
                (3, Some("__VerinDomainError")),
                (4, Some("__VerinDomainError")),
            ] {
                for (distinct, checker) in [(0, None), (1, None), (2, Some("__VerinDistinctRow"))] {
                    for (width, inline) in (0..=2).flat_map(|n| [(n, false), (n, true)]) {
                        let met = meet_parameter(width, inline, shadow, distinct);
                        let checker = checker.filter(|_| width > 1);
                        let known: Vec<&str> = alias.into_iter().chain(checker).collect();
                        assert_ne!(met.macros, 0);
                        assert_eq!(met.items, names(&known));
                        assert!(met.bindings.is_subset(&names(&EXPECTED)));
                    }
                }
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_numeric_duration_string_collection_and_boundary_domains() {
            let pct = expand(
                quote!(..=100),
                quote!(
                    pub struct Pct(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(pct.contains(":: verin :: AtMost < 100i128 >"));
            assert!(pct.contains("AboveMax"));
            assert!(!pct.contains("BelowMin"));
            assert!(!pct.contains("fn widen"));
            #[cfg(feature = "proptest")]
            assert!(pct.contains("Arbitrary"));

            let non_pos = expand(
                quote!(..=0),
                quote!(
                    pub struct NonPos(i32);
                ),
            )
            .unwrap()
            .to_string();
            assert!(non_pos.contains(":: verin :: AtMost < 0i128 >"));
            assert!(!non_pos.contains("fn widen"));

            for unsigned in [quote!(u8), quote!(u16), quote!(u32), quote!(u64), quote!(usize)] {
                let auto_at_most =
                    expand(quote!(0..=100), quote!(pub struct AutoAtMost(#unsigned);))
                        .unwrap()
                        .to_string();
                assert!(auto_at_most.contains(":: verin :: AtMost < 100i128 >"));
                assert!(!auto_at_most.contains(":: verin :: Within"));
                assert!(!auto_at_most.contains("BelowMin"));
            }

            let auto_u8_at_least = expand(
                quote!(1..=255),
                quote!(
                    pub struct Channel(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(auto_u8_at_least.contains(":: verin :: AtLeast < 1i128 >"));
            assert!(auto_u8_at_least.contains("BelowMin"));
            assert!(!auto_u8_at_least.contains("AboveMax"));

            let full_u8_kept = expand(
                quote!(0..=255),
                quote!(
                    pub struct FullU8(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(full_u8_kept.contains(":: verin :: Within < 0i128 , 255i128 >"));

            for (range_tok, ty_tok, expected_pred) in [
                (quote!(1..=65535), quote!(u16), ":: verin :: AtLeast < 1i128 >"),
                (quote!(1..=4294967295), quote!(u32), ":: verin :: AtLeast < 1i128 >"),
                (quote!(1..=18446744073709551615), quote!(u64), ":: verin :: AtLeast < 1i128 >"),
                (quote!(-128..=0), quote!(i8), ":: verin :: AtMost < 0i128 >"),
                (quote!(0..=127), quote!(i8), ":: verin :: AtLeast < 0i128 >"),
                (quote!(-32768..=0), quote!(i16), ":: verin :: AtMost < 0i128 >"),
                (quote!(-2147483648..=0), quote!(i32), ":: verin :: AtMost < 0i128 >"),
                (quote!(-9223372036854775808..=0), quote!(i64), ":: verin :: AtMost < 0i128 >"),
                (
                    quote!(-170141183460469231731687303715884105728..=0),
                    quote!(i128),
                    ":: verin :: AtMost < 0i128 >",
                ),
            ] {
                let rendered =
                    expand(range_tok, quote!(pub struct BoundCanon(#ty_tok);)).unwrap().to_string();
                assert!(rendered.contains(expected_pred), "got: {rendered}");
                assert!(!rendered.contains(":: verin :: Within"));
            }

            for non_unsigned in
                [quote!(i8), quote!(i32), quote!(crate::primitive::u8), quote!((u8, u8))]
            {
                let kept_within =
                    expand(quote!(0..=100), quote!(pub struct KeptWithin(#non_unsigned);))
                        .unwrap()
                        .to_string();
                assert!(kept_within.contains(":: verin :: Within < 0i128 , 100i128 >"));
                assert!(kept_within.contains("BelowMin"));
                assert!(kept_within.contains("AboveMax"));
                assert!(!kept_within.contains(":: verin :: AtMost"));
            }

            let pos_u8 = expand(
                quote!(1..=100),
                quote!(
                    pub struct PosU8(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(pos_u8.contains(":: verin :: Within < 1i128 , 100i128 >"));
            assert!(!pos_u8.contains("fn widen"));
            assert!(pos_u8.contains("MIN_I128 >= 0"));

            let off = expand(
                quote!(-10..=10),
                quote!(
                    pub struct Off(i8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(off.contains(":: verin :: Within < - 10i128 , 10i128 >"));
            assert!(!off.contains("MIN_I128 >= 0"));

            let min = expand(
                quote!(5..),
                quote!(
                    pub struct Min(u16);
                ),
            )
            .unwrap()
            .to_string();
            assert!(min.contains(":: verin :: AtLeast < 5i128 >"));
            assert!(min.contains("BelowMin"));
            assert!(!min.contains("AboveMax"));

            let idx = expand(
                quote!(index_below(4)),
                quote!(
                    pub struct Idx(usize);
                ),
            )
            .unwrap()
            .to_string();
            assert!(idx.contains(":: verin :: IndexBelow < 4usize >"));
            assert!(idx.contains("OutOfRange"));
            assert!(idx.contains("fn get_from"));
            assert!(idx.contains("fn get_mut_from"));
            assert!(idx.contains("const fn checked_add (& self"));
            assert!(idx.contains("const fn checked_sub (& self"));

            let one = expand(
                quote!(1..=5, widens_to(A)),
                quote!(
                    pub struct One(u16);
                ),
            )
            .unwrap()
            .to_string();
            assert!(one.contains("fn widen (self) -> A"));
            assert!(!one.contains("fn widen <"));
            assert!(!one.contains("__VerinWidenTargetFor"));
            assert!(one.contains("impl :: core :: convert :: From < One > for A"));

            let two = expand(
                quote!(1..=5, widens_to(A, B, [u8; 1])),
                quote!(
                    pub struct Two(u16);
                ),
            )
            .unwrap()
            .to_string();
            assert!(
                two.contains("fn widen < __VerinT : __VerinWidenTargetForTwo > (self) -> __VerinT")
            );
            assert!(two.contains("const _ : () = { pub trait __VerinWidenTargetForTwo"));
            assert!(!two.contains("unreachable_pub"));
            assert!(!two.contains("non_snake_case"));
            assert!(!two.contains("non_camel_case_types"));
            assert!(two.contains("pub fn widen_to_a (self) -> A"));
            assert!(two.contains("pub fn widen_to_b (self) -> B"));
            assert!(two.contains("impl :: core :: convert :: From < Two > for A"));
            assert!(two.contains("impl :: core :: convert :: From < Two > for B"));

            // Pruned redundant `non_empty` must not collide with `predicate(Empty)` (`L114`),
            // whereas reachable `non_empty` before `bytes(1..=4)` must still reject `predicate(Empty)`.
            let pruned_empty = expand(
                quote!(bytes(1..=4), non_empty, predicate(Empty)),
                quote!(
                    pub struct PrunedEmpty(String);
                ),
            )
            .unwrap()
            .to_string();
            assert!(pruned_empty.contains("enum PrunedEmptyError"));
            assert!(pruned_empty.contains("Empty"));
            assert!(
                expand(
                    quote!(non_empty, bytes(1..=4), predicate(Empty)),
                    quote!(
                        pub struct ReachableEmpty(String);
                    ),
                )
                .is_err()
            );

            let no_prop = expand(
                quote!(1..=10, no_proptest),
                quote!(
                    pub struct NoProp(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(no_prop.contains("struct NoProp"));
            assert!(!no_prop.contains("Arbitrary"));

            let dur = expand(
                quote!(250ms..=30s),
                quote!(
                    pub struct Dur(Duration);
                ),
            )
            .unwrap()
            .to_string();
            assert!(dur.contains("struct Dur"));

            let str_dom = expand(
                quote!(non_empty),
                quote!(
                    pub struct Str(String);
                ),
            )
            .unwrap()
            .to_string();
            assert!(str_dom.contains("struct Str"));

            let nz_dom = expand(
                quote!(2..=10),
                quote!(
                    pub struct NzDom(NonZeroU8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(
                nz_dom.contains("const_new < const __VERIN_VALUE : :: core :: primitive :: u8 >")
            );
            assert!(nz_dom.contains("post-monomorphization error"));
            assert!(nz_dom.contains("ConstCtor"));
            assert!(nz_dom.contains("MIN_I128 >= 0"));

            let alias_nz_dom = expand(
                quote!(1..=10),
                quote!(
                    pub struct AliasNzDom(MyNz);
                ),
            )
            .unwrap()
            .to_string();
            assert!(
                alias_nz_dom
                    .contains("const_new < const __VERIN_VALUE : :: core :: primitive :: i128 >")
            );
            assert!(alias_nz_dom.contains("ConstCtor"));

            let vec_dom = expand(
                quote!(len(1..=4)),
                quote!(
                    pub struct VecDom(Vec<u8>);
                ),
            )
            .unwrap()
            .to_string();
            assert!(vec_dom.contains("struct VecDom"));

            let gen_vec_dom = expand(
                quote!(len(0..=8)),
                quote!(
                    pub struct GenVecDom<Item>(Vec<Item>);
                ),
            )
            .unwrap()
            .to_string();
            assert!(gen_vec_dom.contains("struct GenVecDom < Item >"));

            let map_dom = expand(
                quote!(len_entries(0..=8)),
                quote!(
                    pub struct MapDom(BTreeMap<u8, u8>);
                ),
            )
            .unwrap()
            .to_string();
            assert!(map_dom.contains("struct MapDom"));

            let prob = expand(
                quote!(0.0..=1.0),
                quote!(
                    pub struct Prob(f64);
                ),
            )
            .unwrap()
            .to_string();
            assert!(prob.contains("FloatInRange"));

            let fin = expand(
                quote!(finite),
                quote!(
                    pub struct Fin(f64);
                ),
            )
            .unwrap()
            .to_string();
            assert!(fin.contains(":: verin :: Finite"));

            let hook = expand(
                quote!(http_url, no_serde, schemars_cfg(feature = "schema")),
                quote!(
                    pub struct Hook(Url);
                ),
            )
            .unwrap()
            .to_string();
            assert!(hook.contains(":: verin :: HttpUrl"));
            assert!(!hook.contains("Serialize for Hook"));
            #[cfg(feature = "schemars")]
            assert!(hook.contains("# [cfg (feature = \"schema\")]"));

            let gated_num = expand(
                quote!(1..=10, serde_cfg(feature = "wire"), no_schemars),
                quote!(
                    pub struct GatedNum(u8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(!gated_num.contains("JsonSchema for GatedNum"));
            #[cfg(feature = "serde")]
            assert!(gated_num.contains("# [cfg (feature = \"wire\")]"));

            let const_num = expand(
                quote!(1..=MAX_PLACES),
                quote!(
                    pub struct ConstPlace(u16);
                ),
            )
            .unwrap()
            .to_string();
            assert!(const_num.contains("MAX_PLACES as :: core :: primitive :: i128"));

            let const_both = expand(
                quote!(MIN_PLACES..=MAX_PLACES),
                quote!(
                    pub struct ConstRange(u16);
                ),
            )
            .unwrap()
            .to_string();
            assert!(const_both.contains("MIN_PLACES as :: core :: primitive :: i128"));
            assert!(const_both.contains("MAX_PLACES as :: core :: primitive :: i128"));

            let const_idx = expand(
                quote!(index_below(MAX_SLOTS)),
                quote!(
                    pub struct ConstIdx(usize);
                ),
            )
            .unwrap()
            .to_string();
            assert!(const_idx.contains("IndexBelow < { MAX_SLOTS } >"));

            let const_str = expand(
                quote!(chars(MIN_CHARS..=MAX_CHARS), bytes(1..=MAX_BYTES), each_char(ascii_digit)),
                quote!(
                    pub struct ConstStr(String);
                ),
            )
            .unwrap()
            .to_string();
            assert!(const_str.contains("LenChars < { MIN_CHARS } , { MAX_CHARS } >"));
            assert!(const_str.contains("LenBytes < 1usize , { MAX_BYTES } >"));

            let const_either = expand(
                quote!(chars(MIN_CHARS..=MAX_CHARS), bytes(2 | 4), each_char(ascii_digit)),
                quote!(
                    pub struct ConstEither(String);
                ),
            )
            .unwrap()
            .to_string();
            assert!(const_either.contains("LenChars < { MIN_CHARS } , { MAX_CHARS } >"));
            assert!(const_either.contains("LenBytesEither < 2usize , 4usize >"));

            // NonZero carriers: auto-canonicalization, known_int_bounds, const_new<const N: prim>.
            for (ty, expected_bounds) in [
                (quote!(NonZeroU8), (Some(1_i128), Some(i128::from(u8::MAX)))),
                (quote!(NonZeroU16), (Some(1), Some(i128::from(u16::MAX)))),
                (quote!(NonZeroU32), (Some(1), Some(i128::from(u32::MAX)))),
                (quote!(NonZeroU64), (Some(1), Some(i128::from(u64::MAX)))),
                (quote!(NonZeroUsize), (Some(1), None)),
                (quote!(NonZeroI8), (Some(i128::from(i8::MIN)), Some(i128::from(i8::MAX)))),
                (quote!(NonZeroI16), (Some(i128::from(i16::MIN)), Some(i128::from(i16::MAX)))),
                (quote!(NonZeroI32), (Some(i128::from(i32::MIN)), Some(i128::from(i32::MAX)))),
                (quote!(NonZeroI64), (Some(i128::from(i64::MIN)), Some(i128::from(i64::MAX)))),
                (quote!(NonZeroI128), (Some(i128::MIN), Some(i128::MAX))),
                (quote!(NonZeroIsize), (None, None)),
                (quote!(core::num::NonZero<u8>), (Some(1), Some(i128::from(u8::MAX)))),
                (
                    quote!(std::num::NonZero<i32>),
                    (Some(i128::from(i32::MIN)), Some(i128::from(i32::MAX))),
                ),
            ] {
                let parsed_ty: syn::Type = syn::parse2(ty).unwrap();
                assert_eq!(super::super::known_int_bounds(&parsed_ty), expected_bounds);
            }

            let nz_u8 = expand(
                quote!(1..=100),
                quote!(
                    pub struct NzPct(core::num::NonZeroU8);
                ),
            )
            .unwrap()
            .to_string();
            assert!(nz_u8.contains(":: verin :: AtMost < 100i128 >"));
            assert!(nz_u8.contains(
                "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: u8 >"
            ));
            assert!(nz_u8.contains("MIN_I128 == 1i128"));

            let nz_i16 = expand(
                quote!(-5..=5),
                quote!(
                    pub struct NzDelta(core::num::NonZero<i16>);
                ),
            )
            .unwrap()
            .to_string();
            assert!(nz_i16.contains(":: verin :: Within < - 5i128 , 5i128 >"));
            assert!(nz_i16.contains(
                "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: i16 >"
            ));
        }

        #[test]
        fn rejects_out_of_range_integer_literal_bounds() {
            for (attr, carrier, expected) in [
                (quote!(0..=300), quote!(u8), "exceeds carrier maximum 255"),
                (quote!(-1..=5), quote!(u8), "is below carrier minimum 0"),
                (quote!(0..=5), quote!(NonZeroU8), "is below carrier minimum 1"),
                (quote!(0..=0), quote!(NonZeroI8), "has no valid value for non-zero carrier"),
                (quote!(300..), quote!(u8), "exceeds carrier maximum 255"),
                (quote!(-1..), quote!(u8), "is below carrier minimum 0"),
                (quote!(..=300), quote!(u8), "exceeds carrier maximum 255"),
                (quote!(..=-1), quote!(u8), "is below carrier minimum 0"),
                (
                    quote!(0..=18446744073709551616),
                    quote!(u64),
                    "exceeds carrier maximum 18446744073709551615",
                ),
            ] {
                let err = expand(attr, quote!(struct Bad(#carrier);)).unwrap_err().to_string();
                assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            }
            for (attr, carrier) in [
                (quote!(0..=0), quote!(i8)),
                (quote!(-1..=0), quote!(NonZeroI8)),
                (quote!(0..=1), quote!(NonZeroI8)),
                (quote!(0..=300), quote!(usize)),
                (quote!(0..=300), quote!(MyInt)),
            ] {
                assert!(expand(attr, quote!(struct Good(#carrier);)).is_ok());
            }
        }

        #[test]
        fn rejects_wrong_std_carriers_with_clear_errors() {
            let span = proc_macro2::Span::call_site();
            for (ty, expected) in [
                (quote!(String), "use `chars(...)`"),
                (quote!(Vec<u8>), "use `len(...)`"),
                (quote!(BTreeMap<u8, u8>), "use `len_entries(...)`"),
                (quote!(bool), "supported integer carrier"),
                (quote!(rust_decimal::Decimal), "for `Decimal` ranges"),
            ] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                let err =
                    super::super::reject_non_numeric_carrier(&ty, span).unwrap_err().to_string();
                assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            }
            assert!(
                super::super::reject_non_numeric_model_carrier(&syn::parse_quote!(f64), span)
                    .unwrap_err()
                    .to_string()
                    .contains("floating-point model fields")
            );
            for ty in [quote!(u8), quote!(<T as Trait>::Assoc), quote!(fn())] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                assert!(super::super::reject_non_numeric_carrier(&ty, span).is_ok());
            }

            for (ty, expected) in [
                (quote!(BTreeMap<String, u8>), "use `len_entries(...)`"),
                (quote!(String), "use `chars(...)`"),
                (quote!(BTreeSet<u8>), "require a `Vec<T>` carrier"),
                (quote!(NonZeroU8), "require a `Vec<T>` carrier"),
                (quote!(rust_decimal::Decimal), "require a `Vec<T>` carrier"),
                (quote!([u8; 4]), "require a `Vec<T>` carrier"),
            ] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                let err = super::super::reject_non_vec_carrier(&ty, span).unwrap_err().to_string();
                assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            }
            assert!(
                super::super::reject_non_vec_carrier(&syn::parse_quote!(Vec<u8>), span).is_ok()
            );

            for (ty, expected) in [
                (quote!(Vec<u8>), "use `len(...)`"),
                (quote!(String), "use `chars(...)`"),
                (quote!(HashMap<String, u8>), "requires a `BTreeMap<K, V>` carrier"),
                (quote!(NonZeroU8), "requires a `BTreeMap<K, V>` carrier"),
                (quote!(rust_decimal::Decimal), "requires a `BTreeMap<K, V>` carrier"),
                (quote!((u8, u8)), "requires a `BTreeMap<K, V>` carrier"),
            ] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                let err = super::super::reject_non_map_carrier(&ty, span).unwrap_err().to_string();
                assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            }
            assert!(
                super::super::reject_non_map_carrier(&syn::parse_quote!(BTreeMap<u8, u8>), span)
                    .is_ok()
            );

            for (ty, expected) in [
                (quote!(Vec<u8>), "use `len(...)`"),
                (quote!(BTreeMap<u8, u8>), "use `len_entries(...)`"),
                (quote!(u8), "require a string carrier"),
                (quote!(NonZeroU8), "require a string carrier"),
                (quote!(rust_decimal::Decimal), "require a string carrier"),
                (quote!([u8; 4]), "require a string carrier"),
            ] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                let err = super::super::reject_non_str_carrier(&ty, span).unwrap_err().to_string();
                assert!(err.contains(expected), "expected `{expected}` in `{err}`");
            }
            for ty in [quote!(String), quote!(&str), quote!(Box<str>)] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                assert!(super::super::reject_non_str_carrier(&ty, span).is_ok());
            }

            for ty in [
                quote!(String),
                quote!(u32),
                quote!(NonZeroU8),
                quote!(rust_decimal::Decimal),
                quote!([u8; 4]),
            ] {
                let ty: syn::Type = syn::parse2(ty).unwrap();
                let err = super::super::reject_non_date_carrier(&ty, span).unwrap_err().to_string();
                assert!(err.contains("`chrono::NaiveDate` carrier"), "{err}");
            }
            assert!(
                super::super::reject_non_date_carrier(&syn::parse_quote!(NaiveDate), span).is_ok()
            );

            for attr in [quote!(1..=9), quote!(1..), quote!(..=9)] {
                let err = expand(
                    attr,
                    quote!(
                        struct BadStrInt(String);
                    ),
                )
                .unwrap_err()
                .to_string();
                assert!(err.contains("use `chars(...)`"));
            }
        }

        #[test]
        fn reads_integer_ranges_on_a_decimal_as_decimal_ranges() {
            for ty in [quote!(Decimal), quote!((r#Decimal))] {
                let item = quote! { struct Amount(#ty); };
                let output = expand(quote!(-5..=100), item.clone()).unwrap().to_string();
                let min = -5_i128;
                let dispatch = quote!(IntOrDecimalRange<#min, 100i128>);
                assert!(output.contains(&dispatch.to_string()), "{output}");
                let no_prop =
                    expand(quote!(-5..=100, no_proptest), item.clone()).unwrap().to_string();
                assert!(!no_prop.contains("Arbitrary"), "{no_prop}");
                // One-sided, named, widens_to, const_param, and index_below stay on numeric
                // expansion so `type Decimal = u8;` aliases retain full integer support.
                for attr in [
                    quote!(1..),
                    quote!(..=-1),
                    quote!(1..=MAX),
                    quote!(1..=9, widens_to(Wide)),
                    quote!(1..=9, const_param(u8)),
                    quote!(index_below(4)),
                ] {
                    let expanded = expand(attr, item.clone()).unwrap().to_string();
                    assert!(!expanded.contains("DecimalInRange"), "{expanded}");
                }
            }
            {
                let item = quote! { struct Amount(::rust_decimal::Decimal); };
                let output = expand(quote!(-5..=100), item.clone()).unwrap().to_string();
                let min = -5_i128;
                let predicate = quote!(::verin::DecimalInRange<#min, 0u32, 100i128, 0u32>);
                assert!(output.contains(&predicate.to_string()));
                for (attr, message) in [
                    (quote!(1..), "require a closed inclusive range"),
                    (quote!(..=-1), "require a closed inclusive range"),
                    (quote!(1..=MAX), "decimal range bounds require numeric literals"),
                    (quote!(1..=9, widens_to(Wide)), "do not support `Decimal`"),
                    (quote!(1..=9, const_param(u8)), "do not support `Decimal`"),
                ] {
                    let error = expand(attr, item.clone()).unwrap_err().to_string();
                    assert!(error.contains(message), "{error}");
                }
                assert!(expand(quote!(index_below(4)), item).is_ok());
            }
            for ty in [
                quote!(u8),
                quote!([Decimal; 1]),
                quote!(Decimal2),
                quote!(money::Decimal),
                quote!(<Money as Carrier>::Decimal),
                quote!(rust_decimal::Other),
            ] {
                let output = expand(quote!(1..=9), quote! { struct Amount(#ty); }).unwrap();
                assert!(!output.to_string().contains("DecimalInRange"));
                assert!(!output.to_string().contains("IntOrDecimalRange"));
            }

            for ty in [quote!(f64), quote!(f32), quote!(::core::primitive::f64)] {
                let item = quote! { struct Prob(#ty); };
                let output = expand(quote!(0..=1), item.clone()).unwrap().to_string();
                let predicate = quote!(::verin::FloatInRange<0i64, 1u64, 1i64, 1u64>);
                assert!(output.contains(&predicate.to_string()));
                for (attr, message) in [
                    (quote!(0..), "require a closed inclusive range"),
                    (quote!(..=1), "require a closed inclusive range"),
                    (quote!(0..=MAX), "decimal range bounds require numeric literals"),
                    (quote!(0..=1, widens_to(Wide)), "do not support binary float"),
                    (quote!(0..=1, const_param(u8)), "do not support binary float"),
                ] {
                    let error = expand(attr, item.clone()).unwrap_err().to_string();
                    assert!(error.contains(message), "{error}");
                }
                assert!(expand(quote!(index_below(4)), item).is_ok());
            }
        }

        #[test]
        fn rejects_hidden_owner_in_numeric_and_string_bounds() {
            for (attr, item, expected) in [
                (
                    "1..=Limit::<{ use Other as Band; Self::MAX }>::MAX",
                    "struct Band(u8);",
                    "hides the type of this name",
                ),
                (
                    "Limit::<{ type Band = Other; Self::MIN }>::MIN..=10",
                    "struct Band(u8);",
                    "hides the type of this name",
                ),
                (
                    "Limit::<{ use defaults::*; Self::MIN }>::MIN..",
                    "struct Band(u8);",
                    "glob import may hide `Band`",
                ),
                (
                    "..=Limit::<{ type Band = Other; Self::MAX }>::MAX",
                    "struct Band(u8);",
                    "hides the type of this name",
                ),
                (
                    "index_below(Limit::<{ use Other as Band; Self::MAX }>::MAX)",
                    "struct Band(usize);",
                    "hides the type of this name",
                ),
                (
                    "bytes(1..=Limit::<{ type Band = Other; Self::MAX }>::MAX)",
                    "struct Band(String);",
                    "hides the type of this name",
                ),
                (
                    "chars(Limit::<{ use Other as Band; Self::MIN }>::MIN..=10)",
                    "struct Band(String);",
                    "hides the type of this name",
                ),
            ] {
                let err =
                    expand(attr.parse().unwrap(), item.parse().unwrap()).unwrap_err().to_string();
                assert!(err.contains(expected), "{err}");
            }
        }

        #[test]
        fn documents_an_invalid_character_for_every_character_rule() {
            for attr in [
                quote!(printable_line, each_char(ascii_digit)),
                quote!(each_char(ascii_digit), printable_line),
            ] {
                let output = expand(attr, quote! { struct Digits(String); }).unwrap().to_string();
                assert!(output.contains("Character violated the allowed character class."));
                assert!(!output.contains("single-line printable ASCII"));
            }
        }

        #[test]
        fn checks_an_index_bound_against_the_target() {
            let item = quote!(
                struct Index(usize);
            );
            let output = expand(quote!(index_below(4294967296)), item).unwrap().to_string();
            assert!(output.contains("IndexBelow < 4294967296usize >"));
            let check =
                quote!(4294967296u64 <= ::core::primitive::usize::MAX as ::core::primitive::u64);
            assert!(output.contains(&check.to_string()));
        }

        #[test]
        fn refuses_an_attribute_on_every_literal_option() {
            let off = quote!(#[cfg(any())]);
            for (attr, ty) in [
                (quote!(#off 1..=2), quote!(u8)),
                (quote!(..=#off 2), quote!(u8)),
                (quote!(1ms..=#off 2ms), quote!(Duration)),
                (quote!(0.0..=#off 1.0), quote!(f64)),
                (quote!(index_below(#off 4)), quote!(usize)),
                (quote!(chars(#off 4)), quote!(String)),
                (quote!(bytes(1..=#off 4)), quote!(String)),
                (quote!(len(#off 1..=4)), quote!(Vec<u8>)),
            ] {
                let error = expand(attr, quote! { struct Row(#ty); }).unwrap_err().to_string();
                assert_eq!(error, "attributes are not supported on a literal");
            }
        }

        #[test]
        fn drops_only_a_lone_transparent_hint() {
            for (attr, ty) in [
                (quote!(1..=2), quote!(u8)),
                (quote!(1ms..=2ms), quote!(Duration)),
                (quote!(finite), quote!(f64)),
                (quote!(non_empty), quote!(String)),
                (quote!(distinct), quote!(Vec<u8>)),
                (quote!(len_entries(1..=2)), quote!(BTreeMap<u8, u8>)),
            ] {
                let plain = expand(attr.clone(), quote! { struct Row(#ty); }).unwrap();
                let item = quote! { #[repr(transparent)] struct Row(#ty); };
                let written = expand(attr.clone(), item).unwrap();
                assert_eq!(written.to_string(), plain.to_string());
                let item = quote! { #[repr(C)] struct Row(#ty); };
                let other = expand(attr, item).unwrap().to_string();
                assert!(other.contains("# [repr (C)]"));
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rejects_invalid_struct_shapes_and_invalid_args() {
            for (attr, item) in [
                (
                    quote!(),
                    quote!(
                        pub struct Empty(u8);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        fn not_a_struct() {}
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct Generic<T>(T);
                    ),
                ),
                (
                    quote!(len(0..=8)),
                    quote!(
                        pub struct GenericLifetime<'a>(Vec<&'a str>);
                    ),
                ),
                (
                    quote!(len(0..=8)),
                    quote!(
                        pub struct GenericConst<const N: usize>(Vec<[u8; N]>);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct WithWhere(u8)
                        where
                            u8: Copy;
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        #[derive(Deserialize)]
                        pub struct WithDe(u8);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        #[derive(Default)]
                        pub struct WithDefault(u8);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct WithFieldAttr(#[cfg(test)] u8);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct Named {
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct Unit;
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct Zero();
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct Pair(u8, u8);
                    ),
                ),
                (
                    quote!(..=10),
                    quote!(
                        pub struct PubField(pub u8);
                    ),
                ),
                (
                    quote!(max_scale = 2),
                    quote!(
                        pub struct BadFloat(f64);
                    ),
                ),
                (
                    quote!(1..=10, no_serde, serde_cfg(test)),
                    quote!(
                        pub struct BadEmit(u8);
                    ),
                ),
            ] {
                assert!(expand(attr, item).is_err());
            }
        }

        #[test]
        fn allows_derived_serialize_only_on_serde_opt_out_domains() {
            for (attr, item) in [
                (
                    quote!(0..=9, no_serde),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct OptOut(u8);
                    ),
                ),
                (
                    quote!(0..=9, manual_serde),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct OptOut(u8);
                    ),
                ),
                (
                    quote!(0..=9, serde_cfg(any())),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct OptOut(u8);
                    ),
                ),
                (
                    quote!(len(1..=4), distinct_by(Item::key)),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct DistinctLenOptOut(Vec<Item>);
                    ),
                ),
                (
                    quote!(distinct_by(Item::key)),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct DistinctOptOut(Vec<Item>);
                    ),
                ),
            ] {
                assert!(expand(attr, item).is_ok());
            }
            for (attr, item) in [
                (
                    quote!(0..=9),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct DefaultSerde(u8);
                    ),
                ),
                (
                    quote!(distinct_by(Item::key, wire_key_preserving)),
                    quote!(
                        #[derive(Debug, serde::Serialize)]
                        pub struct DistinctWireSerde(Vec<Item>);
                    ),
                ),
                (
                    quote!(0..=9, no_serde),
                    quote!(
                        #[derive(Debug, serde::Deserialize)]
                        pub struct StillRejectDe(u8);
                    ),
                ),
            ] {
                assert!(expand(attr, item).is_err());
            }
        }

        #[test]
        fn proves_clone_of_every_verus_error() {
            use crate::verus_emit::test_support::error_clone_sources;

            for (attr, item, errors) in [
                (
                    quote!(1..=4),
                    quote!(
                        pub struct Item(u8);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(1..),
                    quote!(
                        pub struct Item(u8);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(..=4),
                    quote!(
                        pub struct Item(u8);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(index_below(4)),
                    quote!(
                        pub struct Item(usize);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(len(1..=4)),
                    quote!(
                        pub struct Item(Vec<u8>);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(distinct),
                    quote!(
                        pub struct Item(Vec<u8>);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(len_entries(1..=4)),
                    quote!(
                        pub struct Item(BTreeMap<u8, u8>);
                    ),
                    vec!["ItemError"],
                ),
                (
                    quote!(chars(1..=4), normalize(trim_ascii), borrowed = ItemRef),
                    quote!(
                        pub struct Item(String);
                    ),
                    vec!["ItemError", "ItemRefError"],
                ),
            ] {
                let out = expand(attr, item).unwrap();
                for error in errors {
                    assert_eq!(error_clone_sources(&out, error), (false, 1, 1, 1), "{out}");
                }
            }
        }

        #[test]
        fn keeps_derived_clone_for_plain_only_errors() {
            use crate::verus_emit::test_support::error_clone_sources;

            for (attr, item) in [
                (
                    quote!(distinct),
                    quote!(
                        pub struct Item(Vec<Custom>);
                    ),
                ),
                (
                    quote!(len_entries(1..=4)),
                    quote!(
                        pub struct Item(BTreeMap<String, u8>);
                    ),
                ),
                (
                    quote!(predicate(path::Check)),
                    quote!(
                        pub struct Item(String);
                    ),
                ),
                (
                    quote!(predicate(path::Check), error_copy),
                    quote!(
                        pub struct Item(String);
                    ),
                ),
            ] {
                let out = expand(attr, item).unwrap();
                assert_eq!(error_clone_sources(&out, "ItemError"), (true, 0, 0, 0));
            }
        }

        #[test]
        fn rejects_duplicate_error_copy_clauses() {
            let expected = "duplicate `error_copy` clause in `#[verin::domain]`";
            let err = expand(
                quote!(chars(1..=4), error_copy, error_copy),
                quote!(
                    pub struct DupErrorCopy(String);
                ),
            )
            .unwrap_err();
            assert_eq!(err.to_string(), expected);

            let separated = expand(
                quote!(error_copy, chars(1..=4), error_copy),
                quote!(
                    pub struct DupErrorCopySep(String);
                ),
            )
            .unwrap_err();
            assert_eq!(separated.to_string(), expected);
        }

        #[test]
        fn rejects_duplicate_finite_clauses() {
            let expected = "duplicate `finite` clause in `#[verin::domain]`";
            let err = expand(
                quote!(finite, finite),
                quote!(
                    pub struct DupFinite(f64);
                ),
            )
            .unwrap_err();
            assert_eq!(err.to_string(), expected);

            let separated = expand(
                quote!(finite, no_proptest, finite),
                quote!(
                    pub struct DupFiniteSep(f64);
                ),
            )
            .unwrap_err();
            assert_eq!(separated.to_string(), expected);
        }

        #[test]
        fn rejects_duplicate_http_url_clauses() {
            let expected = "duplicate `http_url` clause in `#[verin::domain]`";
            let err = expand(
                quote!(http_url, http_url),
                quote!(
                    pub struct DupHttpUrl(Url);
                ),
            )
            .unwrap_err();
            assert_eq!(err.to_string(), expected);

            let separated = expand(
                quote!(http_url, no_proptest, http_url),
                quote!(
                    pub struct DupHttpUrlSep(Url);
                ),
            )
            .unwrap_err();
            assert_eq!(separated.to_string(), expected);
        }

        #[test]
        fn rejects_duplicate_normalize_clauses() {
            let expected = "duplicate `normalize(...)` clause in `#[verin::domain]`; list normalizers in one `normalize(...)` clause";
            let err = expand(
                quote!(normalize(trim), normalize(ascii_lowercase), chars(1..=4)),
                quote!(
                    pub struct DupNormalize(String);
                ),
            )
            .unwrap_err();
            assert_eq!(err.to_string(), expected);

            let separated = expand(
                quote!(normalize(trim), chars(1..=4), normalize(trim_ascii)),
                quote!(
                    pub struct DupNormalizeSep(String);
                ),
            )
            .unwrap_err();
            assert_eq!(separated.to_string(), expected);

            let multi_first = expand(
                quote!(normalize(trim, ascii_lowercase), chars(1..=4), normalize(trim_ascii)),
                quote!(
                    pub struct DupNormalizeMulti(String);
                ),
            )
            .unwrap_err();
            assert_eq!(multi_first.to_string(), expected);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod domain_args {
        mod parse {
            use proptest::prelude::*;
            use quote::{format_ident, quote};

            use super::super::super::DomainArgs;

            #[test]
            fn parses_qualified_bounds_and_clause_combinations() {
                use proptest::test_runner::{Config, TestRunner};

                let mut runner = TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&("T[a-z]{1,8}", 0_u32..=28), |(name, scale)| {
                        let ty = format_ident!("{name}");
                        let args = syn::parse2::<DomainArgs>(
                            quote!(#ty::MIN..=#ty::MAX, no_serde, schemars_cfg(feature = #name)),
                        )
                        .unwrap();
                        prop_assert_eq!(
                            super::super::super::test_support::summarize(&args),
                            format!("Num:Within({name} :: MIN,{name} :: MAX):w=0:np=false")
                        );
                        prop_assert!(args.emit.apply_serde(quote!(())).is_empty());
                        let expected = quote! { #[cfg(feature = #name)] const _: () = { ::verin::__verin_if_schemars! { () } }; };
                        prop_assert_eq!(
                            args.emit.apply_schemars(quote!(())).to_string(),
                            expected.to_string()
                        );
                        let lit =
                            format!("{scale}{name}").parse::<proc_macro2::TokenStream>().unwrap();
                        for (bad, expected) in [
                            (
                                quote!(finite, no_serde, serde_cfg(feature = #name)),
                                concat!(
                                    "duplicate or conflicting `no_serde` / `manual_serde` / `serde_cfg(...)` ",
                                    "clause in `#[verin::domain]`"
                                )
                                .to_owned(),
                            ),
                            (
                                quote!(1..=5, widens_to(#ty), widens_to(#ty)),
                                format!("duplicate `widens_to` target `{name}`"),
                            ),
                            (
                                quote!(non_empty, borrowed = #ty, borrowed = Other),
                                "duplicate `borrowed = ...` clause in `#[verin::domain]`"
                                    .to_owned(),
                            ),
                            (
                                quote!(max_scale = #lit),
                                format!("unexpected literal suffix `{name}` in `max_scale`"),
                            ),
                        ] {
                            let err = syn::parse2::<DomainArgs>(bad).err().unwrap();
                            prop_assert_eq!(err.to_string(), expected);
                        }
                        Ok(())
                    })
                    .unwrap();
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn parses_valid_clauses_and_rejects_conflicts_for_arbitrary_bounds() {
                use proptest::test_runner::{Config, TestRunner};

                let inputs = (
                    -50_i128..=50,
                    0_i128..=50,
                    1_usize..=64,
                    0_u32..=28,
                    1_u32..500,
                    any::<bool>(),
                    any::<bool>(),
                );
                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&inputs, |(lo, span, idx, scale, suffix, reverse, skip)| {
                    let hi = lo + span;
                    let lo_lit = proc_macro2::Literal::i128_unsuffixed(lo);
                    let hi_lit = proc_macro2::Literal::i128_unsuffixed(hi);
                    let target_a = format_ident!("WideA{suffix}");
                    let target_b = format_ident!("WideB{suffix}");
                    let ref_ty = format_ident!("Ref{suffix}");
                    let unknown = format_ident!("bad_clause_{suffix}");

                    let parse = |ts| {
                        super::super::super::test_support::summarize(
                            &syn::parse2::<DomainArgs>(ts).unwrap(),
                        )
                    };
                    prop_assert_eq!(
                        parse(quote!(#lo_lit..=#hi_lit)),
                        format!("Num:Within({lo},{hi}):w=0:np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(#lo_lit..=#lo_lit)),
                        format!("Num:Within({lo},{lo}):w=0:np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(..=#hi_lit)),
                        format!("Num:AtMost({hi}):w=0:np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(#lo_lit..)),
                        format!("Num:AtLeast({lo}):w=0:np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(index_below(#idx))),
                        format!("Num:IndexBelow({idx}):w=0:np=false")
                    );
                    prop_assert_eq!(
                        parse(
                            quote!(#lo_lit..=#hi_lit, widens_to(#target_a, #target_b), no_proptest)
                        ),
                        format!("Num:Within({lo},{hi}):w=2:np=true")
                    );
                    let modifier = skip.then(|| quote!(, no_proptest));

                    prop_assert_eq!(
                        parse(quote!(250ms..=30s #modifier)),
                        format!("Dur:InRange(250000000,30000000000):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(..=1d #modifier)),
                        format!("Dur:AtMost(86400000000000):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(10ms.. #modifier)),
                        format!("Dur:AtLeast(10000000):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(1s..=5s #modifier)),
                        format!("Dur:InRange(1000000000,5000000000):np={skip}")
                    );

                    prop_assert_eq!(
                        parse(quote!(non_empty #modifier)),
                        format!("Str:n=0:p=1:b=:ec=false:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(
                            normalize(trim, ascii_uppercase, ascii_lowercase),
                            chars(1..=8),
                            bytes(1..=16),
                            non_empty,
                            each_char(ascii_digit | '-'),
                            printable_line,
                            normal_relative_path,
                            predicate(MyCheck),
                            borrowed = #ref_ty,
                            error_copy,
                            no_proptest,
                        )),
                        format!("Str:n=3:p=7:b={ref_ty}:ec=true:np=true")
                    );

                    prop_assert_eq!(
                        parse(quote!(len(1..=64), distinct_by(Item::id) #modifier)),
                        format!("Col:VecLen(1,64,By):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(
                            quote!(len(1..=64), distinct_by(Item::id, wire_key_preserving) #modifier)
                        ),
                        format!("Col:VecLen(1,64,ByWire):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(len(0..=10) #modifier)),
                        format!("Col:VecLen(0,10,None):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(len(1..=5), distinct #modifier)),
                        format!("Col:VecLen(1,5,Ord):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(len(1..=4) #modifier)),
                        format!("Col:VecLen(1,4,None):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(distinct #modifier)),
                        format!("Col:VecDist(Ord):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(distinct_by(Item::id) #modifier)),
                        format!("Col:VecDist(By):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(distinct_by(Item::id, wire_key_preserving) #modifier)),
                        format!("Col:VecDist(ByWire):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(len_entries(0..=8) #modifier)),
                        format!("Col:Map(0,8):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(len_entries(1..=4) #modifier)),
                        format!("Col:Map(1,4):np={skip}")
                    );

                    prop_assert_eq!(
                        parse(quote!(0.01..=99.99, max_scale = #scale)),
                        format!("Bnd:DecRange(1,2:9999,2:ms=Some({scale})):np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(0..=100, max_scale = #scale)),
                        format!("Bnd:DecRange(0,0:100,0:ms=Some({scale})):np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(0.0..=1.0 #modifier)),
                        format!("Bnd:DecRange(0,1:10,1:ms=None):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(max_scale = #scale)),
                        format!("Bnd:DecScale({scale}):np=false")
                    );
                    prop_assert_eq!(
                        parse(quote!(max_scale = 28 #modifier)),
                        format!("Bnd:DecScale(28):np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(finite #modifier)),
                        format!("Bnd:Finite:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(http_url #modifier)),
                        format!("Bnd:HttpUrl:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v1 #modifier)),
                        format!("Bnd:UuidV1:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v3 #modifier)),
                        format!("Bnd:UuidV3:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v4 #modifier)),
                        format!("Bnd:UuidV4:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v5 #modifier)),
                        format!("Bnd:UuidV5:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v6 #modifier)),
                        format!("Bnd:UuidV6:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v7 #modifier)),
                        format!("Bnd:UuidV7:np={skip}")
                    );
                    prop_assert_eq!(
                        parse(quote!(uuid_v8 #modifier)),
                        format!("Bnd:UuidV8:np={skip}")
                    );

                    let next = proc_macro2::Literal::i128_unsuffixed(hi + 1);
                    let excess = scale + 29;
                    let large = u64::from(u32::MAX) + u64::from(excess);
                    let overflow =
                        proc_macro2::Literal::u128_unsuffixed(u128::MAX - u128::from(scale));
                    let invalid = format!("bad_{suffix}");
                    let duration = format!("{idx}s").parse::<proc_macro2::TokenStream>().unwrap();
                    let decimal = proc_macro2::Literal::f64_unsuffixed(f64::from(scale));
                    let first = quote!(#lo_lit..=#hi_lit);
                    let second = quote!(#next..);
                    let duplicate =
                        if reverse { quote!(#second, #first) } else { quote!(#first, #second) };
                    let version = [
                        quote!(uuid_v1),
                        quote!(uuid_v3),
                        quote!(uuid_v4),
                        quote!(uuid_v5),
                        quote!(uuid_v6),
                        quote!(uuid_v7),
                        quote!(uuid_v8),
                    ][idx % 7]
                        .clone();
                    for (bad, expected_msg) in [
                        (quote!(#unknown), "unrecognized"),
                        (quote!(borrowed = #ref_ty), "requires at least one predicate clause"),
                        (quote!(#next..=#hi_lit), "numeric range minimum must be <= maximum"),
                        (quote!(#lo_lit..#hi_lit), "use inclusive"),
                        (quote!(..#hi_lit), "use inclusive"),
                        (duplicate, "duplicate range constraint"),
                        (quote!(1s..=#duration, #first), "duplicate range constraint"),
                        (quote!(0.0..=#decimal, #first), "duplicate range constraint"),
                        (
                            quote!(1s..=#duration, error_copy),
                            "unsupported modifier clause on duration",
                        ),
                        (quote!(#first, index_below(#idx)), "duplicate primary constraint"),
                        (quote!(index_below(#idx #idx)), "unexpected extra tokens"),
                        (quote!(finite, #version), "cannot mix incompatible boundary clauses"),
                        (quote!(#version, #version), "duplicate UUID version clause"),
                        (quote!(max_scale = #scale, max_scale = #scale), "duplicate `max_scale`"),
                        (quote!(len(0..=#idx), len(1..=#idx)), "duplicate `len(...)`"),
                        (
                            quote!(len_entries(0..=#idx), len_entries(1..=#idx)),
                            "duplicate `len_entries(...)`",
                        ),
                        (quote!(#first, non_empty), "cannot mix incompatible constraint families"),
                        (quote!(#first, error_copy), "`error_copy` is only valid on string"),
                        (
                            quote!(non_empty, widens_to(#target_a)),
                            "`widens_to(...)` is only supported on numeric",
                        ),
                        (
                            quote!(len(0..=#idx), error_copy),
                            "unsupported modifier clause on collection",
                        ),
                        (
                            quote!(len_entries(0..=#idx), error_copy),
                            "unsupported modifier clause on map",
                        ),
                        (quote!(#version, error_copy), "unsupported modifier clause on boundary"),
                        (quote!(widens_to(#target_a), index_below(0)), "must be > 0"),
                        (quote!(len(0..=#idx), distinct, distinct), "duplicate `distinct`"),
                        (quote!(distinct, distinct_by(#target_a::id)), "cannot combine `distinct`"),
                        (quote!(distinct_by(#target_a::id #unknown)), "unexpected extra tokens"),
                        (
                            quote!(distinct_by(#target_a::id, #unknown)),
                            "unknown `distinct_by` option",
                        ),
                        (quote!(max_scale = #excess), "must be <= 28"),
                        (
                            quote!(1s..=5s, widens_to(#target_a)),
                            "unsupported modifier clause on duration",
                        ),
                        (
                            quote!(len(0..=#idx), len_entries(0..=#idx)),
                            "cannot mix incompatible constraint families",
                        ),
                        (
                            quote!(len(0..=#idx), widens_to(#target_a)),
                            "unsupported modifier clause on collection",
                        ),
                        (
                            quote!(len_entries(0..=#idx), widens_to(#target_a)),
                            "unsupported modifier clause on map",
                        ),
                        (
                            quote!(#version, widens_to(#target_a)),
                            "unsupported modifier clause on boundary",
                        ),
                        (quote!(widens_to(#target_a), ..), "unsupported unbounded range"),
                        (quote!(#lo_lit..=#overflow), "invalid integer"),
                        (quote!(-#overflow..=#hi_lit), "invalid integer"),
                        (quote!(-#invalid..=#hi_lit), "expected an integer literal"),
                        (quote!(#lo_lit..=#invalid), "expected an integer literal"),
                        (
                            quote!(#lo_lit..=#target_a, max_scale = #scale),
                            "decimal range bounds require numeric literals",
                        ),
                        (
                            quote!(#target_a..=#hi_lit, max_scale = #scale),
                            "decimal range bounds require numeric literals",
                        ),
                        (
                            quote!(predicate(#target_a::Check), predicate(#target_b::Check)),
                            "duplicate error variant",
                        ),
                        (quote!(index_below(#idx +)), ""),
                        (quote!(#first, widens_to(#idx)), ""),
                        (quote!(normalize(#unknown)), ""),
                        (quote!(chars(0..#idx)), ""),
                        (quote!(bytes(#invalid)), ""),
                        (quote!(each_char(#idx)), ""),
                        (quote!(predicate(#idx)), ""),
                        (quote!(non_empty, borrowed #ref_ty), ""),
                        (quote!(non_empty, borrowed = #idx), ""),
                        (quote!(len(#invalid)), ""),
                        (quote!(len_entries(#invalid)), ""),
                        (quote!(distinct_by(#idx)), ""),
                        (quote!(distinct_by(#target_a::id, #idx)), ""),
                        (quote!(max_scale #scale), ""),
                        (quote!(max_scale = #invalid), ""),
                        (quote!(max_scale = #large), ""),
                        (quote!(#idx), ""),
                        (quote!(1s..#duration), ""),
                        (quote!(0.0..#decimal), ""),
                        (quote!(#first #second), ""),
                        (quote!(..=#invalid), ""),
                        (quote!(#invalid..), ""),
                    ] {
                        let err = syn::parse2::<DomainArgs>(bad).err().unwrap().to_string();
                        prop_assert!(err.contains(expected_msg));
                    }
                    Ok(())
                })
                .unwrap();
            }
        }
    }

    mod expand {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::expand;

        #[test]
        fn witnesses_every_path_of_removed_clone() {
            use proptest::test_runner::{Config, TestRunner};

            let outers = [quote!(derive), quote!(std::derive), quote!(::core::derive)];
            let inners = [quote!(Clone), quote!(core::clone::Clone), quote!(::std::clone::Clone)];
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&any::<u16>(), |id| {
                    let name = format_ident!("Count{id}");
                    for (args, ty) in [
                        (quote!(1..=3), quote!(u8)),
                        (quote!(len(1..=3)), quote!(Vec<u8>)),
                        (quote!(len_entries(1..=3)), quote!(BTreeMap<u8, u8>)),
                        (quote!(bytes(1..=3)), quote!(String)),
                    ] {
                        for outer in &outers {
                            for inner in &inners {
                                let item =
                                    quote!(#[#outer(Debug, #inner, Eq)] pub struct #name(#ty););
                                let out = expand(args.clone(), item).unwrap().to_string();
                                let kept = quote!(#[#outer(Debug, Eq)]).to_string();
                                prop_assert!(out.contains(&kept));
                                let caller = quote!(
                                    use #outer as __verin_attr;
                                    use #inner as __VerinClone;
                                );
                                prop_assert!(out.contains(&caller.to_string()));
                            }
                        }
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn witnesses_each_attribute_before_removed_clone() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(any::<u16>(), any::<bool>()), |(id, before)| {
                    let helper = format_ident!("helper{id}");
                    let root = format_ident!("root{id}");
                    let others = quote!(
                        #[doc = "text"]
                        #[#helper]
                        #[#root::change]
                        #[::verus::change]
                        #[::core::derive(Debug)]
                    );
                    let clone = quote!(#[derive(Clone)]);
                    let attrs =
                        if before { quote!(#others #clone) } else { quote!(#clone #others) };
                    let helper_check = quote!(#[#helper(::core::clone::Clone)]).to_string();
                    let tool_check = quote!(#[#root::change] __verin_field: ()).to_string();
                    let crate_check = quote!(#[::verus::change] __verin_field: ()).to_string();
                    let derive_check = quote!(
                        use ::core::derive as __verin_attr;
                        use ::core::clone::Clone as __VerinClone;
                    )
                    .to_string();
                    for (args, ty) in [
                        (quote!(1..=3), quote!(u8)),
                        (quote!(len(1..=3)), quote!(Vec<u8>)),
                        (quote!(len_entries(1..=3)), quote!(BTreeMap<u8, u8>)),
                        (quote!(bytes(1..=3)), quote!(String)),
                    ] {
                        let item = quote!(#attrs pub struct Count(#ty););
                        let out = expand(args, item).unwrap().to_string();
                        prop_assert!(out.contains("__VerinCloneWitness"));
                        for check in [&helper_check, &tool_check, &crate_check, &derive_check] {
                            prop_assert_eq!(out.contains(check), before);
                        }
                        prop_assert!(!out.contains("doc (::"));
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn both_emitters_use_requested_const_param_width() {
            use proptest::test_runner::{Config, TestRunner};
            let widths =
                ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "i128", "isize"];
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::sample::select(widths.to_vec()), |prim| {
                super::super::test_support::check_const_param(prim);
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn emits_builtin_derive_by_full_path_across_domain_kinds() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&any::<u16>(), |suffix| {
                    let name = format_ident!("Count{suffix}");
                    for (args, ty) in [
                        (quote!(1..=3), quote!(u8)),
                        (quote!(len(1..=3)), quote!(Vec<u8>)),
                        (quote!(bytes(1..=3)), quote!(String)),
                        (quote!(0.0..=1.0), quote!(f64)),
                    ] {
                        let out = expand(args, quote!(pub struct #name(#ty);)).unwrap().to_string();
                        prop_assert!(out.contains("# [:: core :: derive ("));
                        prop_assert!(!out.contains("# [derive ("));
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn checks_every_collection_parameter() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("T[a-z]{1,8}", 0..4usize), |(name, depth)| {
                    let ty = format_ident!("{name}");
                    for (leaf, refused) in
                        [(quote!(r#cfg(all())), true), (quote!(allow(unused)), false)]
                    {
                        let attr =
                            (0..depth).fold(leaf, |inner, _| quote!(cfg_attr(any(), #inner)));
                        let result = expand(
                            quote!(len(1..=2)),
                            quote!(struct Items<T, #[#attr] #ty>(Vec<(T, #ty)>);),
                        );
                        prop_assert_eq!(result.is_err(), refused);
                        let map = expand(
                            quote!(len_entries(1..=2)),
                            quote!(struct Entries<#[#attr] #ty, V>(BTreeMap<#ty, V>);),
                        );
                        prop_assert_eq!(map.is_err(), refused);
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn bounds_verified_clone_by_clone_eq_law_for_every_scalar_spelling() {
            use proptest::test_runner::{Config, TestRunner};

            let scalars = prop::sample::select(vec![
                "u8",
                "i16",
                "u32",
                "i64",
                "u128",
                "usize",
                "core::primitive::u64",
                "::std::primitive::i8",
                "r#u16",
            ]);
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("Q[a-z]{1,8}", scalars, 2_u8..=9), |(stem, scalar, max)| {
                    let name = format_ident!("{stem}");
                    let ty: syn::Type = syn::parse_str(scalar).unwrap();
                    let max = proc_macro2::Literal::u8_unsuffixed(max);
                    let law = quote!(::verin::__private::__verus_internal::VerusCloneEq);
                    let elem = quote!(<Vec<#ty> as ::verin::__private::SeqCarrier>::Elem);
                    for (attr, item, payload, laws) in [
                        (quote!(distinct), quote!(struct #name(Vec<#ty>);), elem.clone(), 1),
                        (
                            quote!(len(1..=#max), distinct),
                            quote!(struct #name(Vec<#ty>);),
                            elem.clone(),
                            1,
                        ),
                        (quote!(len(1..=#max)), quote!(struct #name(Vec<#ty>);), elem, 0),
                        (
                            quote!(len_entries(1..=#max)),
                            quote!(struct #name(BTreeMap<#ty, #ty>);),
                            quote!(<BTreeMap<#ty, #ty> as ::verin::__private::MapCarrier>::Key),
                            1,
                        ),
                        (
                            quote!(len_entries(1..=#max)),
                            quote!(struct #name<V>(BTreeMap<#ty, V>);),
                            quote!(<BTreeMap<#ty, V> as ::verin::__private::MapCarrier>::Key),
                            1,
                        ),
                    ] {
                        let bound = format!("{payload} : {law}");
                        let step = quote!(<#payload as #law>::lemma_clone_eq();).to_string();
                        let plain = expand(attr.clone(), item.clone()).unwrap().to_string();
                        prop_assert_eq!(plain.matches("VerusCloneEq").count(), 0);
                        let out = expand(attr, quote!(#[derive(Clone)] #item)).unwrap();
                        let out = out.to_string();
                        prop_assert_eq!(out.matches(&bound).count(), laws);
                        prop_assert_eq!(out.matches(&step).count(), laws);
                    }
                    Ok(())
                })
                .unwrap();
        }

        fn widen_targets(output: proc_macro2::TokenStream) -> Vec<syn::Ident> {
            fn read<T: syn::parse::Parse>(part: impl quote::ToTokens) -> Option<T> {
                syn::parse2(part.into_token_stream()).ok()
            }

            let file: syn::File = syn::parse2(output).unwrap();
            let block = file
                .items
                .iter()
                .filter_map(read::<syn::ItemConst>)
                .filter_map(|item| read::<syn::ExprBlock>(item.expr))
                .map(|body| body.block.stmts)
                .find(|stmts| quote!(#(#stmts)*).to_string().contains("fn widen <"))
                .unwrap();
            let bound = block.iter().find_map(read::<syn::ItemTrait>).unwrap().ident;
            block
                .iter()
                .filter_map(read::<syn::ItemImpl>)
                .filter(|item| item.trait_.as_ref().is_some_and(|(path, _)| path.is_ident(&bound)))
                .map(|item| read(item.self_ty).unwrap())
                .collect()
        }

        #[test]
        fn seals_only_declared_targets() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0u16..1000, 2usize..=5), |(suffix, count)| {
                    let owner = format_ident!("Owner{suffix}");
                    let targets: Vec<_> = (0..count).map(|i| format_ident!("Wide{i}")).collect();
                    let output = expand(
                        quote!(1..=4, widens_to(#(#targets),*)),
                        quote!(pub struct #owner(u8);),
                    )
                    .unwrap();

                    prop_assert_eq!(widen_targets(output), targets);
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn distinct_by_leaves_only_owner_struct_at_module_scope() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0u16..1000, 0usize..5), |(id, depth)| {
                    let name = format_ident!("Batch{id}{}", "_".repeat(depth));
                    let param = format_ident!("__VerinDistinct{name}");
                    let item = quote!(pub struct #name<#param>(Vec<(u8, #param)>););
                    for attr in [
                        quote!(distinct_by(key)),
                        quote!(len(0..=2), distinct_by(key, wire_key_preserving)),
                    ] {
                        let tokens = expand(attr, item.clone()).unwrap();
                        let file: syn::File = syn::parse2(tokens).unwrap();
                        let structs: Vec<_> = file
                            .items
                            .iter()
                            .filter_map(|item| match item {
                                syn::Item::Struct(s) => Some(&s.ident),
                                _ => None,
                            })
                            .collect();
                        prop_assert_eq!(structs, [&name]);
                    }
                    Ok(())
                })
                .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            #[allow(clippy::too_many_lines)]
            fn expands_all_domain_kinds_and_rejects_malformed_structs(
                suffix in 1u32..500u32,
                hi in 1u8..=100u8,
                idx in 1usize..=32usize,
            ) {
                let name = format_ident!("Dom{suffix}");
                let hi_lit = proc_macro2::Literal::u8_unsuffixed(hi);

                for unsigned in [quote!(u8), quote!(u16), quote!(u32), quote!(u64), quote!(usize)] {
                    let auto_at_most = expand(
                        quote!(0..=#hi_lit),
                        quote!(pub struct #name(#unsigned);),
                    )
                    .unwrap()
                    .to_string();
                    prop_assert!(auto_at_most.contains(":: verin :: AtMost"));
                    prop_assert!(!auto_at_most.contains(":: verin :: Within"));
                    prop_assert!(!auto_at_most.contains("fn widen"));
                }

                for non_unsigned in
                    [quote!(i8), quote!(i16), quote!(crate::primitive::u8), quote!((u8, u8))]
                {
                    let kept_within = expand(
                        quote!(0..=#hi_lit),
                        quote!(pub struct #name(#non_unsigned);),
                    )
                    .unwrap()
                    .to_string();
                    prop_assert!(kept_within.contains(":: verin :: Within"));
                    prop_assert!(!kept_within.contains(":: verin :: AtMost"));
                    prop_assert!(!kept_within.contains("fn widen"));
                }

                let signed_within = expand(quote!(-5..=#hi_lit), quote!(pub struct #name(i16);))
                    .unwrap()
                    .to_string();
                prop_assert!(signed_within.contains(":: verin :: Within"));
                prop_assert!(signed_within.contains("BelowMin"));
                prop_assert!(signed_within.contains("AboveMax"));
                prop_assert!(!signed_within.contains("MIN_I128 == 0"));
                #[cfg(feature = "proptest")]
                prop_assert!(signed_within.contains("Arbitrary"));

                let u8_pinned_max =
                    expand(quote!(#hi_lit..=255), quote!(pub struct #name(u8);))
                        .unwrap()
                        .to_string();
                prop_assert!(u8_pinned_max.contains(":: verin :: AtLeast"));
                prop_assert!(u8_pinned_max.contains("MAX_I128 == 255i128"));
                prop_assert!(!u8_pinned_max.contains("AboveMax"));

                let i8_pinned_min =
                    expand(quote!(-128..=#hi_lit), quote!(pub struct #name(i8);))
                        .unwrap()
                        .to_string();
                prop_assert!(i8_pinned_min.contains(":: verin :: AtMost"));
                prop_assert!(i8_pinned_min.contains("MIN_I128 == - 128i128"));
                prop_assert!(!i8_pinned_min.contains("BelowMin"));

                let i128_pinned_max = expand(
                    quote!(#hi_lit..=170141183460469231731687303715884105727),
                    quote!(pub struct #name(i128);),
                )
                .unwrap()
                .to_string();
                prop_assert!(i128_pinned_max.contains(":: verin :: AtLeast"));

                let i64_pinned_min = expand(
                    quote!(-9223372036854775808..=#hi_lit),
                    quote!(pub struct #name(i64);),
                )
                .unwrap()
                .to_string();
                prop_assert!(i64_pinned_min.contains(":: verin :: AtMost"));

                let i32_pinned_min =
                    expand(quote!(-2147483648..=#hi_lit), quote!(pub struct #name(i32);))
                        .unwrap()
                        .to_string();
                prop_assert!(i32_pinned_min.contains(":: verin :: AtMost"));

                let full_u8 =
                    expand(quote!(0..=255), quote!(pub struct #name(u8);)).unwrap().to_string();
                prop_assert!(full_u8.contains(":: verin :: Within"));

                let at_most =
                    expand(quote!(..=#hi_lit), quote!(pub struct #name(u8);)).unwrap().to_string();
                prop_assert!(at_most.contains(":: verin :: AtMost"));
                prop_assert!(at_most.contains("MIN_I128 >= 0"));
                prop_assert!(!at_most.contains("fn widen"));

                let at_least =
                    expand(quote!(1..), quote!(pub struct #name(u16);)).unwrap().to_string();
                prop_assert!(at_least.contains(":: verin :: AtLeast"));

                let idx_dom = expand(quote!(index_below(#idx)), quote!(pub struct #name(usize);))
                    .unwrap()
                    .to_string();
                prop_assert!(idx_dom.contains(":: verin :: IndexBelow"));
                prop_assert!(idx_dom.contains("fn get_from"));

                let const_num =
                    expand(quote!(MIN_PLACES..=MAX_PLACES), quote!(pub struct #name(u16);))
                        .unwrap()
                        .to_string();
                prop_assert!(const_num.contains("MIN_PLACES as :: core :: primitive :: i128"));
                prop_assert!(const_num.contains("MAX_PLACES as :: core :: primitive :: i128"));

                let const_idx =
                    expand(quote!(index_below(MAX_SLOTS)), quote!(pub struct #name(usize);))
                        .unwrap()
                        .to_string();
                let expected_idx = "IndexBelow < { MAX_SLOTS } >";
                prop_assert!(const_idx.contains(expected_idx));

                let nz_pct =
                    expand(quote!(1..=100), quote!(pub struct #name(core::num::NonZeroU8);))
                        .unwrap()
                        .to_string();
                prop_assert!(nz_pct.contains(":: verin :: AtMost < 100i128 >"));
                prop_assert!(
                    nz_pct.contains(
                        "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: u8 >"
                    )
                );

                let nz_delta =
                    expand(quote!(-5..=5), quote!(pub struct #name(core::num::NonZero<i16>);))
                        .unwrap()
                        .to_string();
                prop_assert!(nz_delta.contains(":: verin :: Within < - 5i128 , 5i128 >"));
                prop_assert!(
                    nz_delta.contains(
                        "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: i16 >"
                    )
                );

                let one_widen = expand(quote!(1..=5, widens_to(A)), quote!(pub struct #name(u16);))
                    .unwrap()
                    .to_string();
                prop_assert!(one_widen.contains("fn widen (self) -> A"));
                prop_assert!(!one_widen.contains("fn widen <"));
                prop_assert!(!one_widen.contains("__VerinWidenTargetFor"));

                let two_widen = expand(
                    quote!(1..=5, widens_to(A, B, [u8; 1]), no_proptest),
                    quote!(pub struct #name(u16);),
                )
                .unwrap()
                .to_string();
                let expected_widen =
                    format!("fn widen < __VerinT : __VerinWidenTargetFor{name} > (self) -> __VerinT");
                let expected_seal =
                    format!("const _ : () = {{ pub trait __VerinWidenTargetFor{name}");
                prop_assert!(two_widen.contains(&expected_widen));
                prop_assert!(two_widen.contains(&expected_seal));
                prop_assert!(!two_widen.contains("non_snake_case"));
                prop_assert!(two_widen.contains("pub fn widen_to_a (self) -> A"));
                prop_assert!(two_widen.contains("pub fn widen_to_b (self) -> B"));
                prop_assert!(!two_widen.contains("Arbitrary"));

                let pruned_empty = expand(
                    quote!(bytes(1..=4), non_empty, predicate(Empty)),
                    quote!(pub struct #name(String);),
                )
                .unwrap()
                .to_string();
                prop_assert!(pruned_empty.contains("Empty"));
                prop_assert!(
                    expand(
                        quote!(non_empty, bytes(1..=4), predicate(Empty)),
                        quote!(pub struct #name(String);),
                    )
                    .is_err()
                );

                let struct_sig = format!("struct {name}");

                let dur = expand(quote!(250ms..=30s), quote!(pub struct #name(Duration);))
                    .unwrap()
                    .to_string();
                prop_assert!(dur.contains(&struct_sig));

                let str_dom =
                    expand(quote!(non_empty), quote!(pub struct #name(String);)).unwrap().to_string();
                prop_assert!(str_dom.contains(&struct_sig));

                let nz_dom = expand(quote!(2..=100), quote!(pub struct #name(NonZeroU8);))
                    .unwrap()
                    .to_string();
                prop_assert!(
                    nz_dom
                        .contains("const_new < const __VERIN_VALUE : :: core :: primitive :: u8 >")
                );
                prop_assert!(nz_dom.contains("ConstCtor"));
                prop_assert!(nz_dom.contains("MIN_I128 >= 0"));

                let alias_nz_dom = expand(quote!(1..=100), quote!(pub struct #name(MyNz);))
                    .unwrap()
                    .to_string();
                prop_assert!(
                    alias_nz_dom
                        .contains("const_new < const __VERIN_VALUE : :: core :: primitive :: i128 >")
                );
                prop_assert!(alias_nz_dom.contains("ConstCtor"));

                let vec_dom = expand(quote!(len(1..=4)), quote!(pub struct #name(Vec<u8>);))
                    .unwrap()
                    .to_string();
                prop_assert!(vec_dom.contains(&struct_sig));

                let gen_vec_dom =
                    expand(quote!(len(0..=16)), quote!(pub struct #name<Item>(Vec<Item>);))
                        .unwrap()
                        .to_string();
                prop_assert!(gen_vec_dom.contains(&struct_sig));

                let map_dom = expand(
                    quote!(len_entries(0..=8)),
                    quote!(pub struct #name(BTreeMap<u8, u8>);),
                )
                .unwrap()
                .to_string();
                prop_assert!(map_dom.contains(&struct_sig));

                let gen_map_dom = expand(
                    quote!(len_entries(0..=8)),
                    quote!(pub struct #name<K, V>(BTreeMap<K, V>) where K: Ord;),
                )
                .unwrap()
                .to_string();
                prop_assert!(gen_map_dom.contains(&struct_sig));

                let float_dom =
                    expand(quote!(0.0..=1.0), quote!(pub struct #name(f64);)).unwrap().to_string();
                prop_assert!(float_dom.contains("FloatInRange"));

                let fin_dom =
                    expand(quote!(finite), quote!(pub struct #name(f64);)).unwrap().to_string();
                prop_assert!(fin_dom.contains(":: verin :: Finite"));

                let url_dom = expand(
                    quote!(http_url, no_serde, schemars_cfg(feature = "schema")),
                    quote!(pub struct #name(Url);),
                )
                .unwrap()
                .to_string();
                prop_assert!(url_dom.contains(":: verin :: HttpUrl"));
                prop_assert!(!url_dom.contains("Serialize for"));

                for (attr, item) in [
                    (quote!(), quote!(pub struct #name(u8);)),
                    (quote!(..=10), quote!(fn #name() {})),
                    (quote!(..=10), quote!(pub struct #name<T>(T);)),
                    (quote!(len(0..=8)), quote!(pub struct #name<'a>(Vec<&'a str>);)),
                    (quote!(len(0..=8)), quote!(pub struct #name<const N: usize>(Vec<[u8; N]>);)),
                    (quote!(..=10), quote!(pub struct #name { x: u8 })),
                    (quote!(..=10), quote!(pub struct #name;)),
                    (quote!(..=10), quote!(pub struct #name();)),
                    (quote!(..=10), quote!(pub struct #name(u8, u8);)),
                    (quote!(..=10), quote!(pub struct #name(pub u8);)),
                    (quote!(..=10), quote!(pub struct #name(#[cfg(test)] u8);)),
                    (quote!(..=10), quote!(pub struct #name(u8) where u8: Copy;)),
                    (quote!(..=10), quote!(#[derive(Deserialize)] pub struct #name(u8);)),
                    (quote!(..=10), quote!(#[derive(Default)] pub struct #name(u8);)),
                    (quote!(1..=10, no_serde, serde_cfg(test)), quote!(pub struct #name(u8);)),
                    (quote!(non_empty, borrowed = A, borrowed = B), quote!(pub struct #name(String);)),
                    (quote!(1..=5, widens_to(A, A)), quote!(pub struct #name(u8);)),
                    (quote!(index_below(4foo)), quote!(pub struct #name(usize);)),
                    (quote!(max_scale = 2foo), quote!(pub struct #name(Decimal);)),
                    (quote!(-8s..=4), quote!(pub struct #name(i8);)),
                    (quote!(max_scale = 2), quote!(pub struct #name(f64);)),
                ] {
                    prop_assert!(expand(attr, item).is_err());
                }
            }
        }

        #[test]
        fn duplicate_error_copy_rejected_adjacent_and_separated() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(1_u8..=16, 0_u8..=3), |(max_len, variant)| {
                    let name = format_ident!("ErrCopyDup{max_len}_{variant}");
                    let max_lit = proc_macro2::Literal::u8_unsuffixed(max_len);
                    let attr = match variant {
                        0 => quote!(chars(1..=#max_lit), error_copy, error_copy),
                        1 => quote!(error_copy, chars(1..=#max_lit), error_copy),
                        2 => quote!(error_copy, non_empty, chars(1..=#max_lit), error_copy),
                        _ => quote!(chars(1..=#max_lit), error_copy, non_empty, error_copy),
                    };
                    let err = expand(attr, quote!(pub struct #name(String);)).unwrap_err();
                    prop_assert_eq!(
                        err.to_string(),
                        "duplicate `error_copy` clause in `#[verin::domain]`"
                    );
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn duplicate_finite_rejected_adjacent_and_separated() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0_u16..1000, 0_u8..=3), |(id, variant)| {
                    let name = format_ident!("FiniteDup{id}_{variant}");
                    let attr = match variant {
                        0 => quote!(finite, finite),
                        1 => quote!(finite, no_proptest, finite),
                        2 => quote!(finite, no_serde, finite),
                        _ => quote!(no_schemars, finite, no_proptest, finite),
                    };
                    let err = expand(attr, quote!(pub struct #name(f64);)).unwrap_err();
                    prop_assert_eq!(
                        err.to_string(),
                        "duplicate `finite` clause in `#[verin::domain]`"
                    );
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn duplicate_http_url_rejected_adjacent_and_separated() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0_u16..1000, 0_u8..=3), |(id, variant)| {
                    let name = format_ident!("HttpUrlDup{id}_{variant}");
                    let attr = match variant {
                        0 => quote!(http_url, http_url),
                        1 => quote!(http_url, no_proptest, http_url),
                        2 => quote!(http_url, no_serde, http_url),
                        _ => quote!(no_schemars, http_url, no_proptest, http_url),
                    };
                    let err = expand(attr, quote!(pub struct #name(Url);)).unwrap_err();
                    prop_assert_eq!(
                        err.to_string(),
                        "duplicate `http_url` clause in `#[verin::domain]`"
                    );
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn duplicate_normalize_rejected_adjacent_and_separated() {
            use proptest::test_runner::{Config, TestRunner};

            let norms = proptest::sample::select(&[
                "trim",
                "trim_ascii",
                "ascii_lowercase",
                "ascii_uppercase",
            ]);
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(
                    &(norms.clone(), norms.clone(), norms, 1_u8..=16, 0_u8..=4),
                    |(first, first_extra, second, max_len, variant)| {
                        let name = format_ident!("NormDup{max_len}_{variant}");
                        let first_id = format_ident!("{first}");
                        let first_extra_id = format_ident!("{first_extra}");
                        let second_id = format_ident!("{second}");
                        let max_lit = proc_macro2::Literal::u8_unsuffixed(max_len);
                        let attr = match variant {
                            0 => quote!(
                                normalize(#first_id),
                                normalize(#second_id),
                                chars(1..=#max_lit)
                            ),
                            1 => quote!(
                                normalize(#first_id),
                                chars(1..=#max_lit),
                                normalize(#second_id)
                            ),
                            2 => quote!(
                                chars(1..=#max_lit),
                                normalize(#first_id),
                                non_empty,
                                normalize(#second_id)
                            ),
                            3 => quote!(
                                normalize(#first_id),
                                non_empty,
                                chars(1..=#max_lit),
                                normalize(#second_id)
                            ),
                            _ => quote!(
                                normalize(#first_id, #first_extra_id),
                                chars(1..=#max_lit),
                                normalize(#second_id)
                            ),
                        };
                        let err = expand(attr, quote!(pub struct #name(String);)).unwrap_err();
                        prop_assert_eq!(
                            err.to_string(),
                            "duplicate `normalize(...)` clause in `#[verin::domain]`; list normalizers in one `normalize(...)` clause"
                        );
                        Ok(())
                    },
                )
                .unwrap();
        }

        #[test]
        fn gives_each_error_one_clone_and_proves_it_for_verus() {
            use proptest::test_runner::{Config, TestRunner};

            use crate::verus_emit::test_support::error_clone_sources;

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("Q[a-z]{1,8}", 1_u8..=9), |(stem, max)| {
                    let name = format_ident!("{stem}");
                    let view = format_ident!("{stem}Ref");
                    let elem = format_ident!("{stem}Elem");
                    let max = proc_macro2::Literal::u8_unsuffixed(max);
                    let error = format!("{stem}Error");
                    for (attr, item) in [
                        (quote!(1..=#max), quote!(pub struct #name(u16);)),
                        (quote!(#max..), quote!(struct #name(i8);)),
                        (quote!(..=#max), quote!(pub(crate) struct #name(i64);)),
                        (quote!(index_below(#max)), quote!(pub struct #name(usize);)),
                        (quote!(len(1..=#max)), quote!(pub struct #name(Vec<u8>);)),
                        (quote!(len(1..=#max), distinct), quote!(pub struct #name(Vec<char>);)),
                        (
                            quote!(len_entries(1..=#max)),
                            quote!(pub struct #name(BTreeMap<u8, String>);),
                        ),
                        (
                            quote!(bytes(1..=#max), normalize(trim_ascii), borrowed = #view),
                            quote!(pub struct #name(String);),
                        ),
                    ] {
                        let out = expand(attr, item).unwrap();
                        prop_assert_eq!(error_clone_sources(&out, &error), (false, 1, 1, 1));
                    }
                    for (attr, item) in [
                        (quote!(len(1..=#max)), quote!(pub struct #name(Vec<#elem>);)),
                        (
                            quote!(len_entries(1..=#max)),
                            quote!(pub struct #name(BTreeMap<#elem, u8>);),
                        ),
                        (
                            quote!(predicate(#elem), bytes(1..=#max)),
                            quote!(pub struct #name(String);),
                        ),
                    ] {
                        let out = expand(attr, item).unwrap();
                        prop_assert_eq!(error_clone_sources(&out, &error), (true, 0, 0, 0));
                    }
                    Ok(())
                })
                .unwrap();
        }
    }
}
