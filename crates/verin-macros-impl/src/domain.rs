//! Implementation of `#[verin::domain(...)]`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Expr, ExprLit, ExprRange, ExprUnary, Fields, Ident, ItemStruct, Lit, RangeLimits, Token, Type,
    UnOp, Visibility, parenthesized,
};

use crate::domain_boundary::{
    BoundaryDomainArgs, DecimalLit, expand_boundary_domain, looks_like_float_or_decimal_range,
    parse_decimal_or_float_range,
};
use crate::domain_collection::{
    CollectionDomainArgs, CollectionKind, VecDistinct, expand_collection_domain,
};
use crate::domain_duration::{
    DurationConstraint, expand_duration_domain, looks_like_duration_range, parse_duration_range,
};
use crate::domain_str::{
    StrDomainArgs, StrPredSpec, expand_string_domain, parse_bytes_spec, parse_chars_spec,
    parse_custom_predicate, parse_each_char, parse_normalizers, parse_usize_range,
};
use crate::schema_emit::{emit_domain_json_schema, emit_int_arbitrary};
use crate::serde_emit::emit_refined_serde;
use crate::verus_emit::emit_numeric_verus;

enum DomainKind {
    Numeric { constraint: NumericConstraint, widens_to: Vec<Type>, no_proptest: bool },
    Duration { constraint: DurationConstraint, no_proptest: bool },
    String(StrDomainArgs),
    Collection(CollectionDomainArgs),
    Boundary { args: BoundaryDomainArgs, no_proptest: bool },
}

pub(crate) enum NumericConstraint {
    Within(i128, i128),
    AtLeast(i128),
    AtMost(i128),
    IndexBelow(usize),
}

struct DomainArgs {
    kind: DomainKind,
}

impl Parse for DomainArgs {
    #[allow(clippy::too_many_lines)]
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut num_constraint: Option<NumericConstraint> = None;
        let mut dur_constraint: Option<DurationConstraint> = None;
        let mut widens_to: Vec<Type> = Vec::new();
        let mut str_norms = Vec::new();
        let mut str_preds = Vec::new();
        let mut borrowed: Option<Ident> = None;
        let mut no_proptest = false;
        let mut error_copy = false;
        let mut vec_len: Option<(usize, usize)> = None;
        let mut vec_distinct: Option<VecDistinct> = None;
        let mut map_len: Option<(usize, usize)> = None;
        let mut dec_range: Option<(DecimalLit, DecimalLit)> = None;
        let mut max_scale: Option<u32> = None;
        let mut finite = false;
        let mut http_url = false;

        while !input.is_empty() {
            if let Ok(ident) = input.parse::<Ident>() {
                match ident.to_string().as_str() {
                    "index_below" => {
                        if num_constraint.is_some() {
                            return Err(syn::Error::new(
                                ident.span(),
                                "duplicate primary constraint in `#[verin::domain]`",
                            ));
                        }
                        let content;
                        parenthesized!(content in input);
                        let lit: syn::LitInt = content.parse()?;
                        let n: usize = lit.base10_parse()?;
                        if n == 0 {
                            return Err(syn::Error::new(
                                lit.span(),
                                "`index_below(0)` leaves no valid index; bound must be > 0",
                            ));
                        }
                        if !content.is_empty() {
                            return Err(
                                content.error("unexpected extra tokens inside `index_below(...)`")
                            );
                        }
                        num_constraint = Some(NumericConstraint::IndexBelow(n));
                    }
                    "widens_to" => {
                        let content;
                        parenthesized!(content in input);
                        let targets: Punctuated<Type, Token![,]> =
                            Punctuated::parse_separated_nonempty(&content)?;
                        widens_to.extend(targets);
                    }
                    "normalize" => {
                        str_norms.extend(parse_normalizers(input)?);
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
                        let _: Token![=] = input.parse()?;
                        borrowed = Some(input.parse::<Ident>()?);
                    }
                    "no_proptest" => {
                        no_proptest = true;
                    }
                    "error_copy" => {
                        error_copy = true;
                    }
                    "len" => {
                        if vec_len.is_some() {
                            return Err(syn::Error::new(
                                ident.span(),
                                "duplicate `len(...)` clause in `#[verin::domain]`",
                            ));
                        }
                        vec_len = Some(parse_usize_range(input)?);
                    }
                    "len_entries" => {
                        if map_len.is_some() {
                            return Err(syn::Error::new(
                                ident.span(),
                                "duplicate `len_entries(...)` clause in `#[verin::domain]`",
                            ));
                        }
                        map_len = Some(parse_usize_range(input)?);
                    }
                    "distinct" => {
                        if vec_distinct.is_some() {
                            return Err(syn::Error::new(
                                ident.span(),
                                "duplicate `distinct` clause in `#[verin::domain]`",
                            ));
                        }
                        vec_distinct = Some(VecDistinct::Ord);
                    }
                    "distinct_by" => {
                        if vec_distinct.is_some() {
                            return Err(syn::Error::new(
                                ident.span(),
                                "duplicate `distinct` / `distinct_by` clause in `#[verin::domain]`",
                            ));
                        }
                        let content;
                        parenthesized!(content in input);
                        let key_fn: syn::ExprPath = content.parse()?;
                        if !content.is_empty() {
                            return Err(
                                content.error("unexpected extra tokens inside `distinct_by(...)`")
                            );
                        }
                        vec_distinct = Some(VecDistinct::By(key_fn));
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
                        let scale: u32 = lit.base10_parse()?;
                        if scale > 28 {
                            return Err(syn::Error::new(
                                lit.span(),
                                "`max_scale` must be <= 28 for `Decimal`",
                            ));
                        }
                        max_scale = Some(scale);
                    }
                    "finite" => {
                        finite = true;
                    }
                    "http_url" => {
                        http_url = true;
                    }
                    _ => {
                        return Err(syn::Error::new(
                            ident.span(),
                            format!("unrecognized `#[verin::domain]` clause `{ident}`"),
                        ));
                    }
                }
            } else {
                if num_constraint.is_some() || dur_constraint.is_some() || dec_range.is_some() {
                    return Err(input.error("duplicate range constraint in `#[verin::domain]`"));
                }
                let range_expr: ExprRange = input.parse()?;
                if looks_like_duration_range(&range_expr) {
                    dur_constraint = Some(parse_duration_range(&range_expr)?);
                } else if looks_like_float_or_decimal_range(&range_expr) {
                    dec_range = Some(parse_decimal_or_float_range(&range_expr)?);
                } else {
                    num_constraint = Some(parse_numeric_range(&range_expr)?);
                }
            }

            if !input.is_empty() {
                let _: Token![,] = input.parse()?;
            }
        }

        let has_str = !str_norms.is_empty() || !str_preds.is_empty() || borrowed.is_some();
        let vec_kind = match (vec_len, vec_distinct) {
            (Some((min, max)), distinct) => Some(CollectionKind::VecLen { min, max, distinct }),
            (None, Some(distinct)) => Some(CollectionKind::VecDistinctOnly(distinct)),
            (None, None) => None,
        };
        let boundary_kind = match (dec_range, max_scale, finite, http_url) {
            (Some((min, max)), ms, false, false) => {
                Some(BoundaryDomainArgs::DecimalRange { min, max, max_scale: ms })
            }
            (None, Some(ms), false, false) => Some(BoundaryDomainArgs::DecimalScaleOnly(ms)),
            (None, None, true, false) => Some(BoundaryDomainArgs::Finite),
            (None, None, false, true) => Some(BoundaryDomainArgs::HttpUrl),
            (None, None, false, false) => None,
            _ => {
                return Err(syn::Error::new(
                    Span::call_site(),
                    "cannot mix incompatible boundary clauses in one `#[verin::domain]`",
                ));
            }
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
                DomainKind::Numeric { constraint, widens_to, no_proptest }
            }
            (None, Some(constraint), false, None, None, None) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on duration `#[verin::domain]`",
                    ));
                }
                DomainKind::Duration { constraint, no_proptest }
            }
            (None, None, true, None, None, None) => {
                if !widens_to.is_empty() {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "`widens_to(...)` is only supported on numeric `#[verin::domain]` types",
                    ));
                }
                if str_preds.is_empty() {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "string `#[verin::domain]` requires at least one predicate clause",
                    ));
                }
                DomainKind::String(StrDomainArgs {
                    normalizers: str_norms,
                    predicates: str_preds,
                    borrowed,
                    no_proptest,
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
                DomainKind::Collection(CollectionDomainArgs { kind, no_proptest })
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
                    no_proptest,
                })
            }
            (None, None, false, None, None, Some(boundary)) => {
                if !widens_to.is_empty() || error_copy {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "unsupported modifier clause on boundary `#[verin::domain]`",
                    ));
                }
                DomainKind::Boundary { args: boundary, no_proptest }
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

        Ok(Self { kind })
    }
}

fn parse_numeric_range(range: &ExprRange) -> syn::Result<NumericConstraint> {
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            Ok(NumericConstraint::Within(parse_i128_expr(start)?, parse_i128_expr(end)?))
        }
        (None, RangeLimits::Closed(_), Some(end)) => {
            Ok(NumericConstraint::AtMost(parse_i128_expr(end)?))
        }
        (Some(start), RangeLimits::HalfOpen(_), None) => {
            Ok(NumericConstraint::AtLeast(parse_i128_expr(start)?))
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

fn parse_i128_expr(expr: &Expr) -> syn::Result<i128> {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => lit.base10_parse::<i128>(),
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => {
            if let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = inner.as_ref() {
                let neg = format!("-{}", lit.base10_digits());
                neg.parse::<i128>().map_err(|err| {
                    syn::Error::new(lit.span(), format!("invalid integer bound: {err}"))
                })
            } else {
                Err(syn::Error::new(expr.span(), "expected an integer literal bound"))
            }
        }
        _ => Err(syn::Error::new(expr.span(), "expected an integer literal bound")),
    }
}

fn is_unsigned_int_type(ty: &Type) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    tp.path
        .get_ident()
        .is_some_and(|id| matches!(id.to_string().as_str(), "u8" | "u16" | "u32" | "u64" | "usize"))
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
    let item_struct: ItemStruct = syn::parse2(item)?;

    if !item_struct.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_struct.generics.span(),
            "`#[verin::domain]` does not support generic type parameters yet",
        ));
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

    let vis = &item_struct.vis;
    let name = &item_struct.ident;
    let attrs = &item_struct.attrs;
    let inner_ty = &field.ty;

    let (raw_constraint, widens_to, no_proptest) = match args.kind {
        DomainKind::String(str_args) => {
            return Ok(expand_string_domain(vis, name, attrs, &str_args));
        }
        DomainKind::Duration { constraint: dur, no_proptest } => {
            return Ok(expand_duration_domain(vis, name, attrs, &dur, no_proptest));
        }
        DomainKind::Collection(coll) => {
            return expand_collection_domain(vis, name, attrs, inner_ty, &coll);
        }
        DomainKind::Boundary { args: boundary, no_proptest } => {
            return expand_boundary_domain(vis, name, attrs, inner_ty, &boundary, no_proptest);
        }
        DomainKind::Numeric { constraint, widens_to, no_proptest } => {
            (constraint, widens_to, no_proptest)
        }
    };

    let err_name = format_ident!("{name}Error");

    // Auto-canonicalize `0..=MAX` on unsigned integers to `AtMost(MAX)` so no
    // dead `BelowMin` error variant or branch is ever generated.
    let constraint = match raw_constraint {
        NumericConstraint::Within(0, max) if is_unsigned_int_type(inner_ty) => {
            NumericConstraint::AtMost(max)
        }
        other => other,
    };

    let (pred_ty, gate_ty, err_def, try_new_map, extra_methods) = match constraint {
        NumericConstraint::Within(min, max) => (
            quote! { ::verin::Within<#min, #max> },
            quote! { ::verin::__private::WithinGate<#inner_ty, #min, #max> },
            quote! {
                /// Domain validation error returned when constructing this type.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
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
            },
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::Within<#min, #max>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::RangeError::BelowMin { value }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value })
                    }
                    ::core::result::Result::Err(::verin::RangeError::AboveMax { value }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value })
                    }
                }
            },
            quote! {},
        ),
        NumericConstraint::AtLeast(min) => (
            quote! { ::verin::AtLeast<#min> },
            quote! { ::verin::__private::AtLeastGate<#inner_ty, #min> },
            quote! {
                /// Domain validation error returned when constructing this type.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Value fell below the allowed inclusive minimum.
                    BelowMin {
                        /// Rejected value.
                        value: #inner_ty,
                    },
                }

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::BelowMin { value } => {
                                ::core::write!(f, "value {value} is below the allowed minimum")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::AtLeast<#min>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::BelowMin { value }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value })
                    }
                }
            },
            quote! {},
        ),
        NumericConstraint::AtMost(max) => (
            quote! { ::verin::AtMost<#max> },
            quote! { ::verin::__private::AtMostGate<#inner_ty, #max> },
            quote! {
                /// Domain validation error returned when constructing this type.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Value exceeded the allowed inclusive maximum.
                    AboveMax {
                        /// Rejected value.
                        value: #inner_ty,
                    },
                }

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::AboveMax { value } => {
                                ::core::write!(f, "value {value} exceeds the allowed maximum")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::AtMost<#max>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::AboveMax { value }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value })
                    }
                }
            },
            quote! {},
        ),
        NumericConstraint::IndexBelow(n) => (
            quote! { ::verin::IndexBelow<#n> },
            quote! { ::verin::__private::IndexGate<#n> },
            quote! {
                /// Domain validation error returned when constructing this index.
                #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Index was greater than or equal to the upper bound.
                    OutOfRange {
                        /// Rejected index value.
                        value: usize,
                    },
                }

                impl ::core::fmt::Display for #err_name {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            Self::OutOfRange { value } => {
                                ::core::write!(f, "index {value} is out of range")
                            }
                        }
                    }
                }

                impl ::core::error::Error for #err_name {}
            },
            quote! {
                match ::verin::Refined::<usize, ::verin::IndexBelow<#n>>::const_try_new(raw) {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(::verin::IndexOutOfRange { value }) => {
                        ::core::result::Result::Err(#err_name::OutOfRange { value })
                    }
                }
            },
            quote! {
                /// Panic-free shared indexing into a fixed-size `[T; N]` array.
                #[inline]
                #[must_use]
                #vis const fn get_from<'a, T>(&self, array: &'a [T; #n]) -> &'a T {
                    self.0.get_from(array)
                }

                /// Panic-free mutable indexing into a fixed-size `[T; N]` array.
                #[inline]
                #[must_use]
                #vis const fn get_mut_from<'a, T>(&self, array: &'a mut [T; #n]) -> &'a mut T {
                    self.0.get_mut_from(array)
                }

                /// Checked addition preserving the `0..N` bound.
                #[inline]
                #[must_use]
                #vis const fn checked_add(self, rhs: usize) -> ::core::option::Option<Self> {
                    match self.0.checked_add(rhs) {
                        ::core::option::Option::Some(idx) => ::core::option::Option::Some(Self(idx)),
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                }

                /// Checked subtraction preserving the `0..N` bound.
                #[inline]
                #[must_use]
                #vis const fn checked_sub(self, rhs: usize) -> ::core::option::Option<Self> {
                    match self.0.checked_sub(rhs) {
                        ::core::option::Option::Some(idx) => ::core::option::Option::Some(Self(idx)),
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                }
            },
        ),
    };

    let widen_impls: Vec<TokenStream> = widens_to
        .iter()
        .map(|target| {
            quote! {
                const _: () = ::verin::__private::force_gate::<
                    <#pred_ty as ::verin::__private::Implies<
                        #inner_ty,
                        <#target as ::verin::DomainType>::Predicate,
                    >>::EdgeGate,
                >();

                impl ::core::convert::From<#name> for #target {
                    #[inline]
                    fn from(value: #name) -> Self {
                        <#target as ::verin::DomainType>::from_refined(value.0.weaken())
                    }
                }
            }
        })
        .collect();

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
        _ => quote! {
            /// Zero-cost proof-preserving widening into a declared target domain type.
            #[inline]
            #[must_use]
            #vis fn widen<T: ::core::convert::From<Self>>(self) -> T {
                <T as ::core::convert::From<Self>>::from(self)
            }
        },
    };

    let panic_msg = format!("constant value violates domain invariant for `{name}`");
    let serde_impls = emit_refined_serde(name, inner_ty, &pred_ty);
    let schema_impls = emit_domain_json_schema(name);
    let arb_impls = if no_proptest { TokenStream::new() } else { emit_int_arbitrary(name) };
    let verus_impls = emit_numeric_verus(
        vis,
        name,
        attrs,
        inner_ty,
        &pred_ty,
        &err_name,
        &constraint,
        is_unsigned_int_type(inner_ty),
        &try_new_map,
        &widens_to,
    );

    Ok(quote! {
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        ::verin::__verin_if_not_verus! {
            #(#attrs)*
            #[repr(transparent)]
            #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);
        }

        #err_def

        ::verin::__verin_if_not_verus! {
            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the domain invariant and construct `Self`.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the domain invariant.
                #[inline]
                #vis const fn try_new(raw: #inner_ty) -> ::core::result::Result<Self, #err_name> {
                    #try_new_map
                }

                /// Compile-time checked constant constructor.
                ///
                /// Invalid constants fail to compile with zero runtime overhead.
                #[inline]
                #[must_use]
                #vis const fn const_new<const N: #inner_ty>() -> Self {
                    const {
                        #[allow(clippy::panic)]
                        match Self::try_new(N) {
                            ::core::result::Result::Ok(value) => value,
                            ::core::result::Result::Err(_) => ::core::panic!(#panic_msg),
                        }
                    }
                }

                /// Zero-cost shared borrow of the underlying value.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#inner_ty {
                    self.0.as_inner()
                }

                /// Consume this domain value and return the underlying carrier.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #inner_ty {
                    self.0.into_inner()
                }

                #widen_method
                #extra_methods
            }
        }

        #verus_impls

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
                self.0.as_ref()
            }
        }

        impl ::core::borrow::Borrow<#inner_ty> for #name {
            #[inline]
            fn borrow(&self) -> &#inner_ty {
                self.0.borrow()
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

        #(#widen_impls)*
        #serde_impls
        #schema_impls
        #arb_impls
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod domain_args {
        mod parse {
            use quote::quote;

            use super::super::super::DomainArgs;

            #[test]
            fn parses_all_valid_domain_argument_families() {
                for ok in [
                    quote!(..=100),
                    quote!(0..=100),
                    quote!(-10..=10),
                    quote!(5..),
                    quote!(index_below(4)),
                    quote!(1..=5, widens_to(A, B), no_proptest),
                    quote!(250ms..=30s),
                    quote!(..=1d),
                    quote!(10ms..),
                    quote!(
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
                    ),
                    quote!(len(1..=64), distinct_by(Item::id)),
                    quote!(len(0..=10)),
                    quote!(len(1..=5), distinct),
                    quote!(distinct),
                    quote!(distinct_by(Item::id)),
                    quote!(len_entries(0..=8)),
                    quote!(0.01..=999_999.99, max_scale = 2),
                    quote!(0.0..=1.0),
                    quote!(max_scale = 4),
                    quote!(finite),
                    quote!(http_url),
                ] {
                    assert!(syn::parse2::<DomainArgs>(ok).is_ok());
                }
            }

            #[test]
            fn rejects_all_invalid_and_conflicting_domain_arguments() {
                for bad in [
                    quote!(),
                    quote!(unknown_clause),
                    quote!(0..10),
                    quote!(..),
                    quote!(42),
                    quote!(0..=10, 1..=5),
                    quote!(0..=10 1..=5),
                    quote!(index_below(0)),
                    quote!(index_below(4), index_below(8)),
                    quote!(index_below(4 5)),
                    quote!(index_below("x")),
                    quote!(index_below(999999999999999999999999999999)),
                    quote!(1..=5, widens_to()),
                    quote!("bad"..=10),
                    quote!(-"bad"..=10),
                    quote!(-9999999999999999999999999999999999999999999..=0),
                    quote!(0..="bad"),
                    quote!(..="bad"),
                    quote!("bad"..),
                    quote!(normalize()),
                    quote!(normalize(trim)),
                    quote!(chars(1..8)),
                    quote!(bytes("x")),
                    quote!(each_char()),
                    quote!(predicate(123)),
                    quote!(non_empty, borrowed Foo),
                    quote!(non_empty, borrowed = 123),
                    quote!(len(1..=2), len(2..=4)),
                    quote!(len("bad")),
                    quote!(len_entries(0..=2), len_entries(1..=3)),
                    quote!(len_entries("bad")),
                    quote!(distinct, distinct),
                    quote!(distinct, distinct_by(Item::id)),
                    quote!(distinct_by(Item::id extra)),
                    quote!(distinct_by(123)),
                    quote!(max_scale = 29),
                    quote!(max_scale = 2, max_scale = 3),
                    quote!(max_scale 2),
                    quote!(max_scale = "x"),
                    quote!(max_scale = 99999999999999999),
                    quote!(finite, http_url),
                    quote!(0.0..=1.0, 0.5..=2.0),
                    quote!(250ms..=30s, 1s..=5s),
                    quote!(1s..10s),
                    quote!(0.0..1.0),
                    quote!(0..=10, non_empty),
                    quote!(1s..=2s, non_empty),
                    quote!(len(1..=4), len_entries(0..=2)),
                    quote!(0.0..=1.0, non_empty),
                    quote!(1..=10, error_copy),
                    quote!(1s..=5s, widens_to(X)),
                    quote!(1s..=5s, error_copy),
                    quote!(non_empty, widens_to(X)),
                    quote!(len(1..=4), widens_to(X)),
                    quote!(len(1..=4), error_copy),
                    quote!(len_entries(1..=4), widens_to(X)),
                    quote!(len_entries(1..=4), error_copy),
                    quote!(finite, widens_to(X)),
                    quote!(finite, error_copy),
                ] {
                    assert!(syn::parse2::<DomainArgs>(bad).is_err());
                }
                for ok_no_prop in [
                    quote!(1s..=5s, no_proptest),
                    quote!(len(1..=4), no_proptest),
                    quote!(len_entries(1..=4), no_proptest),
                    quote!(finite, no_proptest),
                ] {
                    assert!(syn::parse2::<DomainArgs>(ok_no_prop).is_ok());
                }
            }
        }
    }

    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_numeric_duration_string_collection_and_boundary_domains() {
            for (attr, item) in [
                (
                    quote!(..=100),
                    quote!(
                        pub struct Pct(u8);
                    ),
                ),
                (
                    quote!(..=0),
                    quote!(
                        pub struct NonPos(i32);
                    ),
                ),
                (
                    quote!(0..=100),
                    quote!(
                        pub struct AutoAtMost(u8);
                    ),
                ),
                (
                    quote!(0..=100),
                    quote!(
                        pub struct SignedZero(i32);
                    ),
                ),
                (
                    quote!(1..=100),
                    quote!(
                        pub struct PosU8(u8);
                    ),
                ),
                (
                    quote!(-10..=10),
                    quote!(
                        pub struct Off(i8);
                    ),
                ),
                (
                    quote!(5..),
                    quote!(
                        pub struct Min(u16);
                    ),
                ),
                (
                    quote!(index_below(4)),
                    quote!(
                        pub struct Idx(usize);
                    ),
                ),
                (
                    quote!(1..=5, widens_to(A)),
                    quote!(
                        pub struct One(u16);
                    ),
                ),
                (
                    quote!(1..=5, widens_to(A, B)),
                    quote!(
                        pub struct Two(u16);
                    ),
                ),
                (
                    quote!(1..=10, no_proptest),
                    quote!(
                        pub struct NoProp(u8);
                    ),
                ),
                (
                    quote!(0..=10),
                    quote!(
                        pub struct NonPath((u8, u8));
                    ),
                ),
                (
                    quote!(250ms..=30s),
                    quote!(
                        pub struct Dur(Duration);
                    ),
                ),
                (
                    quote!(non_empty),
                    quote!(
                        pub struct Str(String);
                    ),
                ),
                (
                    quote!(len(1..=4)),
                    quote!(
                        pub struct VecDom(Vec<u8>);
                    ),
                ),
                (
                    quote!(len_entries(0..=8)),
                    quote!(
                        pub struct MapDom(BTreeMap<u8, u8>);
                    ),
                ),
                (
                    quote!(0.0..=1.0),
                    quote!(
                        pub struct Prob(f64);
                    ),
                ),
                (
                    quote!(finite),
                    quote!(
                        pub struct Fin(f64);
                    ),
                ),
                (
                    quote!(http_url),
                    quote!(
                        pub struct Hook(Url);
                    ),
                ),
            ] {
                assert!(expand(attr, item).is_ok());
            }
        }

        #[test]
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
                    quote!(len(1..=4)),
                    quote!(
                        pub struct NotVec(String);
                    ),
                ),
                (
                    quote!(max_scale = 2),
                    quote!(
                        pub struct BadFloat(f64);
                    ),
                ),
            ] {
                assert!(expand(attr, item).is_err());
            }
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

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn parses_valid_clauses_and_rejects_conflicts_for_arbitrary_bounds(
                    lo in -50i128..=50i128,
                    span in 0i128..=50i128,
                    idx in 1usize..=64usize,
                    scale in 0u32..=28u32,
                    suffix in 1u32..500u32,
                ) {
                    let hi = lo + span;
                    let lo_lit = proc_macro2::Literal::i128_unsuffixed(lo);
                    let hi_lit = proc_macro2::Literal::i128_unsuffixed(hi);
                    let target_a = format_ident!("WideA{suffix}");
                    let target_b = format_ident!("WideB{suffix}");
                    let ref_ty = format_ident!("Ref{suffix}");
                    let unknown = format_ident!("bad_clause_{suffix}");

                    for ok in [
                        quote!(#lo_lit..=#hi_lit),
                        quote!(..=#hi_lit),
                        quote!(#lo_lit..),
                        quote!(index_below(#idx)),
                        quote!(#lo_lit..=#hi_lit, widens_to(#target_a, #target_b), no_proptest),
                        quote!(250ms..=30s),
                        quote!(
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
                        ),
                        quote!(len(1..=64), distinct_by(Item::id)),
                        quote!(len(0..=10)),
                        quote!(len(1..=5), distinct),
                        quote!(distinct),
                        quote!(len_entries(0..=8)),
                        quote!(0.01..=99.99, max_scale = #scale),
                        quote!(0.0..=1.0),
                        quote!(max_scale = #scale),
                        quote!(finite),
                        quote!(http_url),
                    ] {
                        prop_assert!(syn::parse2::<DomainArgs>(ok).is_ok());
                    }

                    for bad in [
                        quote!(),
                        quote!(#unknown),
                        quote!(0..10),
                        quote!(..),
                        quote!(42),
                        quote!(0..=10, 1..=5),
                        quote!(0..=10 1..=5),
                        quote!(index_below(0)),
                        quote!(index_below(4), index_below(8)),
                        quote!(index_below(4 5)),
                        quote!(index_below("x")),
                        quote!(index_below(999999999999999999999999999999)),
                        quote!(1..=5, widens_to()),
                        quote!("bad"..=10),
                        quote!(-"bad"..=10),
                        quote!(-9999999999999999999999999999999999999999999..=0),
                        quote!(0..="bad"),
                        quote!(..="bad"),
                        quote!("bad"..),
                        quote!(normalize()),
                        quote!(normalize(trim)),
                        quote!(chars(1..8)),
                        quote!(bytes("x")),
                        quote!(each_char()),
                        quote!(predicate(123)),
                        quote!(non_empty, borrowed Foo),
                        quote!(non_empty, borrowed = 123),
                        quote!(len(1..=2), len(2..=4)),
                        quote!(len("bad")),
                        quote!(len_entries(0..=2), len_entries(1..=3)),
                        quote!(len_entries("bad")),
                        quote!(distinct, distinct),
                        quote!(distinct, distinct_by(Item::id)),
                        quote!(distinct_by(Item::id extra)),
                        quote!(distinct_by(123)),
                        quote!(max_scale = 29),
                        quote!(max_scale = 2, max_scale = 3),
                        quote!(max_scale 2),
                        quote!(max_scale = "x"),
                        quote!(max_scale = 99999999999999999),
                        quote!(finite, http_url),
                        quote!(0.0..=1.0, 0.5..=2.0),
                        quote!(250ms..=30s, 1s..=5s),
                        quote!(1s..10s),
                        quote!(0.0..1.0),
                        quote!(0..=10, non_empty),
                        quote!(1s..=2s, non_empty),
                        quote!(len(1..=4), len_entries(0..=2)),
                        quote!(0.0..=1.0, non_empty),
                        quote!(1..=10, error_copy),
                        quote!(1s..=5s, widens_to(X)),
                        quote!(1s..=5s, error_copy),
                        quote!(non_empty, widens_to(X)),
                        quote!(len(1..=4), widens_to(X)),
                        quote!(len(1..=4), error_copy),
                        quote!(len_entries(1..=4), widens_to(X)),
                        quote!(len_entries(1..=4), error_copy),
                        quote!(finite, widens_to(X)),
                        quote!(finite, error_copy),
                    ] {
                        prop_assert!(syn::parse2::<DomainArgs>(bad).is_err());
                    }
                    for ok_no_prop in [
                        quote!(1s..=5s, no_proptest),
                        quote!(len(1..=4), no_proptest),
                        quote!(len_entries(1..=4), no_proptest),
                        quote!(finite, no_proptest),
                    ] {
                        prop_assert!(syn::parse2::<DomainArgs>(ok_no_prop).is_ok());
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
            fn expands_all_domain_kinds_and_rejects_malformed_structs(
                suffix in 1u32..500u32,
                hi in 1u8..=100u8,
                idx in 1usize..=32usize,
            ) {
                let name = format_ident!("Dom{suffix}");
                let hi_lit = proc_macro2::Literal::u8_unsuffixed(hi);

                let auto_at_most =
                    expand(quote!(0..=#hi_lit), quote!(pub struct #name(u8);)).unwrap().to_string();
                prop_assert!(auto_at_most.contains("AtMost"));

                let signed_within = expand(quote!(-5..=#hi_lit), quote!(pub struct #name(i16);))
                    .unwrap()
                    .to_string();
                prop_assert!(signed_within.contains("Within"));

                let non_path = expand(quote!(0..=#hi_lit), quote!(pub struct #name((u8, u8));))
                    .unwrap()
                    .to_string();
                prop_assert!(non_path.contains("Within"));

                for (attr, item) in [
                    (quote!(..=#hi_lit), quote!(pub struct #name(u8);)),
                    (quote!(1..), quote!(pub struct #name(u16);)),
                    (quote!(index_below(#idx)), quote!(pub struct #name(usize);)),
                    (quote!(1..=5, widens_to(A)), quote!(pub struct #name(u16);)),
                    (quote!(1..=5, widens_to(A, B), no_proptest), quote!(pub struct #name(u16);)),
                    (quote!(250ms..=30s), quote!(pub struct #name(Duration);)),
                    (quote!(non_empty), quote!(pub struct #name(String);)),
                    (quote!(len(1..=4)), quote!(pub struct #name(Vec<u8>);)),
                    (quote!(0.0..=1.0), quote!(pub struct #name(f64);)),
                ] {
                    prop_assert!(expand(attr, item).is_ok());
                }

                for (attr, item) in [
                    (quote!(), quote!(pub struct #name(u8);)),
                    (quote!(..=10), quote!(fn #name() {})),
                    (quote!(..=10), quote!(pub struct #name<T>(T);)),
                    (quote!(..=10), quote!(pub struct #name { x: u8 })),
                    (quote!(..=10), quote!(pub struct #name(u8, u8);)),
                    (quote!(..=10), quote!(pub struct #name(pub u8);)),
                    (quote!(len(1..=4)), quote!(pub struct #name(String);)),
                    (quote!(max_scale = 2), quote!(pub struct #name(f64);)),
                ] {
                    prop_assert!(expand(attr, item).is_err());
                }
            }
        }
    }
}
