//! Implementation of `#[verin::model]` with field constraints and
//! `#[verin::check(Variant, "message", Self::method)]` cross-field invariants.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Expr, Fields, Ident, ItemStruct, LitInt, LitStr, Token, Type, Visibility};

use crate::bounds::OrderedRange;
use crate::domain_boundary::{
    DateRangeConstraint, NaiveDateCeDays, looks_like_date_range, parse_date_range,
};
use crate::domain_collection::{extract_map_kv_types_opt, extract_vec_elem_type_opt};
use crate::domain_str::parse_usize_range;
use crate::schema_emit::{
    ModelArbField, ModelSchemaField, emit_model_arbitrary, emit_model_json_schema,
};
use crate::serde_emit::{ModelSerdeField, RefinedReader, emit_model_serde};
use crate::verus_emit::{
    ModelVerusCheck, ModelVerusField, emit_composite_model_verus, emit_model_verus,
    is_verus_builtin_type, is_verus_int_key_type,
};

enum CheckMode {
    SelfRef(TokenStream),
    FieldsExecOnly(TokenStream),
    FieldsWithSpec { exec_expr: TokenStream, spec_expr: TokenStream },
}

struct CheckSpec {
    variant: Ident,
    message: LitStr,
    mode: CheckMode,
}

fn parse_expr_preserving_tokens(input: ParseStream<'_>) -> syn::Result<TokenStream> {
    let start = input.cursor();
    drop(input.parse::<Expr>()?);
    let end = input.cursor();
    let mut cur = start;
    let mut out = TokenStream::new();
    while let Some((tt, next)) = cur.token_tree() {
        if cur == end {
            break;
        }
        out.extend(core::iter::once(tt));
        cur = next;
    }
    Ok(crate::preserve_expr_none_groups(out))
}

impl Parse for CheckSpec {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let variant: Ident = input.parse()?;
        let _: Token![,] = input.parse()?;
        let message: LitStr = input.parse()?;
        crate::reject_lit_suffix(message.suffix(), message.span(), "`#[verin::check]` message")?;
        let _: Token![,] = input.parse()?;
        let mode = if input.peek2(Token![=]) {
            let exec_key: Ident = input.parse()?;
            if exec_key != "exec" {
                return Err(syn::Error::new(
                    exec_key.span(),
                    "expected `exec = ...` in borrowed-field `#[verin::check(...)]`",
                ));
            }
            drop(input.parse::<Token![=]>());
            let exec_expr = parse_expr_preserving_tokens(input)?;
            let comma = input.parse::<Token![,]>();
            if input.is_empty() {
                CheckMode::FieldsExecOnly(exec_expr)
            } else {
                let _: Token![,] = comma?;
                let spec_key: Ident = input.parse()?;
                if spec_key != "spec" {
                    return Err(syn::Error::new(
                        spec_key.span(),
                        "expected `spec = ...` after `exec = ...` in `#[verin::check(...)]`",
                    ));
                }
                let _: Token![=] = input.parse()?;
                let spec_expr = parse_expr_preserving_tokens(input)?;
                drop(input.parse::<Token![,]>());
                CheckMode::FieldsWithSpec { exec_expr, spec_expr }
            }
        } else {
            let check_expr = parse_expr_preserving_tokens(input)?;
            drop(input.parse::<Token![,]>());
            CheckMode::SelfRef(check_expr)
        };
        if !input.is_empty() {
            return Err(input.error("unexpected extra tokens in `#[verin::check(...)]`"));
        }
        Ok(Self { variant, message, mode })
    }
}

enum FieldConstraint {
    DateRange(OrderedRange<NaiveDateCeDays>),
    DateAtLeast(NaiveDateCeDays),
    DateAtMost(NaiveDateCeDays),
    LenItems(OrderedRange<usize>),
    LenEntries(OrderedRange<usize>),
    Bytes(OrderedRange<usize>),
    Chars(OrderedRange<usize>),
    NonEmpty,
    NumWithin(OrderedRange<i128>),
    NumAtLeast(i128),
    NumAtMost(i128),
}

struct ParsedFieldConstraint {
    constraint: FieldConstraint,
    suffixes: crate::RangeIntSuffixes,
}

fn parse_signed_i128(input: ParseStream<'_>) -> syn::Result<(i128, Option<crate::IntSuffixSpan>)> {
    let negative = input.parse::<Token![-]>().is_ok();
    let lit: LitInt = input.parse()?;
    let val = if negative {
        let neg = format!("-{}", lit.base10_digits());
        neg.parse::<i128>()
            .map_err(|err| syn::Error::new(lit.span(), format!("invalid integer bound: {err}")))?
    } else {
        lit.base10_parse::<i128>()?
    };
    let suffix =
        crate::validate_int_lit_suffix(val, negative, lit.suffix(), lit.span(), "numeric bound")?;
    Ok((val, suffix.map(|suffix| crate::IntSuffixSpan { suffix, span: lit.span() })))
}

fn is_inline_duration_lit(expr: &syn::Expr) -> bool {
    matches!(
        crate::peel_expr_group(expr),
        syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(lit), .. })
            if matches!(lit.suffix(), "ns" | "us" | "ms" | "s" | "m" | "h" | "d")
    )
}

fn looks_like_inline_duration_range(range: &syn::ExprRange) -> bool {
    range.start.as_deref().is_some_and(is_inline_duration_lit)
        || range.end.as_deref().is_some_and(is_inline_duration_lit)
}

impl Parse for ParsedFieldConstraint {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut suffixes = crate::RangeIntSuffixes::default();
        let constraint = if let Ok(ident) = input.parse::<Ident>() {
            match ident.to_string().as_str() {
                "len" => FieldConstraint::LenItems(parse_usize_range(input)?),
                "len_entries" => FieldConstraint::LenEntries(parse_usize_range(input)?),
                "bytes" => FieldConstraint::Bytes(parse_usize_range(input)?),
                "chars" => FieldConstraint::Chars(parse_usize_range(input)?),
                "non_empty" => FieldConstraint::NonEmpty,
                other
                    if crate::domain_boundary::Rfc9562Version::from_clause(other).is_some()
                        || matches!(
                            other,
                            "http_url"
                                | "finite"
                                | "printable_line"
                                | "normalize"
                                | "normal_relative_path"
                                | "index_below"
                                | "each_char"
                                | "distinct"
                                | "distinct_by"
                                | "max_scale"
                                | "predicate"
                                | "widens_to"
                                | "borrowed"
                                | "const_param"
                                | "error_copy"
                        ) =>
                {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "`{other}` is a `#[verin::domain(...)]` clause and is not supported inline on `#[verin::model]` fields; define a `#[verin::domain(...)]` newtype instead (inline model fields support `len`, `len_entries`, `chars`, `bytes`, `non_empty`, integer literal ranges, and date literal ranges)"
                        ),
                    ));
                }
                other => {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!("unrecognized `#[verin(...)]` field constraint `{other}`"),
                    ));
                }
            }
        } else if looks_like_date_range(input) {
            match parse_date_range(input)? {
                DateRangeConstraint::InRange(ordered) => FieldConstraint::DateRange(ordered),
                DateRangeConstraint::AtLeast(min_days) => FieldConstraint::DateAtLeast(min_days),
                DateRangeConstraint::AtMost(max_days) => FieldConstraint::DateAtMost(max_days),
            }
        } else {
            let range_fork = input.fork();
            if let Ok(range) = range_fork.parse::<syn::ExprRange>() {
                if crate::domain_boundary::looks_like_float_or_decimal_range(&range) {
                    return Err(syn::Error::new(
                        range.span(),
                        "float and `Decimal` ranges are not supported inline on `#[verin::model]` fields; define a `#[verin::domain(...)]` newtype instead",
                    ));
                }
                if looks_like_inline_duration_range(&range) {
                    return Err(syn::Error::new(
                        range.span(),
                        "`Duration` ranges are not supported inline on `#[verin::model]` fields; define a `#[verin::domain(...)]` newtype instead",
                    ));
                }
            }
            if input.parse::<Token![..=]>().is_ok() {
                let (max, max_suffix) = parse_signed_i128(input)?;
                suffixes = crate::RangeIntSuffixes::new(None, max_suffix);
                FieldConstraint::NumAtMost(max)
            } else {
                let span = input.span();
                let (min, min_suffix) = parse_signed_i128(input)?;
                if input.parse::<Token![..=]>().is_ok() {
                    let (max, max_suffix) = parse_signed_i128(input)?;
                    suffixes = crate::RangeIntSuffixes::new(min_suffix, max_suffix);
                    let ordered = OrderedRange::try_new(min, max).ok_or_else(|| {
                        syn::Error::new(span, "numeric range minimum must be <= maximum")
                    })?;
                    FieldConstraint::NumWithin(ordered)
                } else if input.parse::<Token![..]>().is_ok() {
                    if !input.is_empty() && !input.peek(Token![,]) {
                        return Err(
                            input.error("use inclusive `..=` numeric ranges like `0..=100`")
                        );
                    }
                    suffixes = crate::RangeIntSuffixes::new(min_suffix, None);
                    FieldConstraint::NumAtLeast(min)
                } else {
                    return Err(input.error("expected `..=` or `..` after numeric bound"));
                }
            }
        };

        drop(input.parse::<Token![,]>());
        if !input.is_empty() {
            return Err(input.error(
                "unexpected trailing tokens in `#[verin(...)]` field constraint; inline model fields accept a single constraint (`len`, `len_entries`, `chars`, `bytes`, `non_empty`, integer literal range, or date literal range) — define a `#[verin::domain(...)]` newtype for combined clauses",
            ));
        }
        Ok(Self { constraint, suffixes })
    }
}

#[cfg(test)]
impl Parse for FieldConstraint {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        ParsedFieldConstraint::parse(input).map(|parsed| parsed.constraint)
    }
}

/// Whether `#[derive(Default)]` is permitted on the macro target item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefaultDerivePolicy {
    Allow,
    ForbidModel,
    ForbidDomain,
}

/// Whether `#[derive(Serialize)]` is permitted on the macro target item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SerializeDerivePolicy {
    Allow,
    Forbid,
}

fn is_canonical_deserialize_derive(path: &syn::Path) -> bool {
    let segs: Vec<String> =
        path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => only == "Deserialize",
        [root, leaf]
            if matches!(root.as_str(), "serde" | "serde_derive") && leaf == "Deserialize" =>
        {
            true
        }
        [root, mid, leaf] if root == "serde" && mid == "de" && leaf == "Deserialize" => true,
        _ => false,
    }
}

fn is_canonical_serialize_derive(path: &syn::Path) -> bool {
    let segs: Vec<String> =
        path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => only == "Serialize",
        [root, leaf]
            if matches!(root.as_str(), "serde" | "serde_derive") && leaf == "Serialize" =>
        {
            true
        }
        [root, mid, leaf] if root == "serde" && mid == "ser" && leaf == "Serialize" => true,
        _ => false,
    }
}

fn is_canonical_json_schema_derive(path: &syn::Path) -> bool {
    let segs: Vec<String> =
        path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => only == "JsonSchema",
        [root, leaf]
            if matches!(root.as_str(), "schemars" | "schemars_derive") && leaf == "JsonSchema" =>
        {
            true
        }
        _ => false,
    }
}

fn visit_derive_paths(
    meta: &syn::Meta,
    visit: &mut impl FnMut(&syn::Path) -> syn::Result<()>,
) -> syn::Result<()> {
    let syn::Meta::List(list) = meta else {
        return Ok(());
    };
    match crate::parse_util::classify_builtin_attr(&list.path) {
        crate::parse_util::BuiltinAttr::Derive => {
            let parser = syn::punctuated::Punctuated::<syn::Path, Token![,]>::parse_terminated;
            if let Ok(paths) = syn::parse::Parser::parse2(parser, list.tokens.clone()) {
                for path in &paths {
                    visit(path)?;
                }
            }
            Ok(())
        }
        crate::parse_util::BuiltinAttr::CfgAttr => {
            for nested in crate::parse_cfg_attr_metas(list.tokens.clone()) {
                visit_derive_paths(&nested, visit)?;
            }
            Ok(())
        }
        crate::parse_util::BuiltinAttr::Cfg | crate::parse_util::BuiltinAttr::Other => Ok(()),
    }
}

pub(crate) fn reject_forbidden_derive(
    attr: &Attribute,
    default_policy: DefaultDerivePolicy,
    serialize_policy: SerializeDerivePolicy,
    target_macro: &str,
) -> syn::Result<()> {
    visit_derive_paths(&attr.meta, &mut |path| {
        if crate::verus_emit::is_canonical_std_derive(path, "default", "Default") {
            let reason = match default_policy {
                DefaultDerivePolicy::Allow => None,
                DefaultDerivePolicy::ForbidModel => {
                    Some("default field values can bypass model invariants")
                }
                DefaultDerivePolicy::ForbidDomain => {
                    Some("a default value can bypass domain invariants")
                }
            };
            if let Some(reason) = reason {
                return Err(syn::Error::new(
                    path.span(),
                    format!(
                        "`#[derive(Default)]` is forbidden on `{target_macro}` because {reason}; if this name is another derive, rename its import, or use a `self::` path if the import is at module level"
                    ),
                ));
            }
        }
        if is_canonical_deserialize_derive(path) {
            return Err(syn::Error::new(
                path.span(),
                format!(
                    "`#[derive(Deserialize)]` is forbidden on `{target_macro}` because derived deserialization bypasses invariants and size limits; enable `verin`'s `serde` feature instead; if this name is another derive, rename its import, or use a `self::` path if the import is at module level"
                ),
            ));
        }
        if serialize_policy == SerializeDerivePolicy::Forbid && is_canonical_serialize_derive(path)
        {
            return Err(syn::Error::new(
                path.span(),
                format!(
                    "`#[derive(Serialize)]` is forbidden on `{target_macro}` because `{target_macro}` already implements `Serialize` when `verin`'s `serde` feature is enabled; remove `Serialize` from `#[derive(...)]` and enable `verin`'s `serde` feature instead; if this name is another derive, rename its import, or use a `self::` path if the import is at module level"
                ),
            ));
        }
        if is_canonical_json_schema_derive(path) {
            return Err(syn::Error::new(
                path.span(),
                format!(
                    "`#[derive(JsonSchema)]` is forbidden on `{target_macro}` because `{target_macro}` already implements `JsonSchema` when `verin`'s `schemars` feature is enabled; remove `JsonSchema` from `#[derive(...)]` and enable `verin`'s `schemars` feature instead; if this name is another derive, rename its import, or use a `self::` path if the import is at module level"
                ),
            ));
        }
        Ok(())
    })
}

fn reject_self_ref_clone_copy_derive(attr: &Attribute) -> syn::Result<()> {
    visit_derive_paths(&attr.meta, &mut |path| {
        let derive_name = if crate::verus_emit::is_canonical_std_derive(path, "clone", "Clone") {
            Some("Clone")
        } else if crate::verus_emit::is_canonical_std_derive(path, "marker", "Copy") {
            Some("Copy")
        } else {
            None
        };
        if let Some(name) = derive_name {
            return Err(syn::Error::new(
                path.span(),
                format!(
                    "`#[derive({name})]` is not allowed on `#[verin::model]` with a `&Self` `#[verin::check]` predicate because a rejected candidate could escape via `Clone` or `Copy`; remove `Clone` and `Copy` from `#[derive(...)]`, or switch to `#[verin::check(..., exec = Self::check_fn)]` when every field is `Copy`"
                ),
            ));
        }
        Ok(())
    })
}

fn reject_forbidden_model_derive(attr: &Attribute) -> syn::Result<()> {
    reject_forbidden_derive(
        attr,
        DefaultDerivePolicy::ForbidModel,
        SerializeDerivePolicy::Forbid,
        "#[verin::model]",
    )
}

fn is_option_type(ty: &Type) -> bool {
    let Type::Path(tp) = crate::peel_type_group(ty) else {
        return false;
    };
    if tp.qself.is_some() {
        return false;
    }
    let mut iter = tp.path.segments.iter();
    let last =
        match (tp.path.leading_colon.is_some(), iter.next(), iter.next(), iter.next(), iter.next())
        {
            (false, Some(only), None, None, None)
                if crate::unraw_ident(&only.ident) == "Option" =>
            {
                only
            }
            (_, Some(root), Some(mid), Some(leaf), None)
                if matches!(crate::unraw_ident(&root.ident).as_str(), "core" | "std")
                    && crate::unraw_ident(&mid.ident) == "option"
                    && crate::unraw_ident(&leaf.ident) == "Option" =>
            {
                leaf
            }
            _ => return false,
        };
    matches!(last.arguments, syn::PathArguments::AngleBracketed(_))
}

fn is_verin_check_attr(attr: &Attribute) -> bool {
    let segs: Vec<String> =
        attr.path().segments.iter().map(|s| crate::unraw_ident(&s.ident)).collect();
    matches!(segs.as_slice(), [a, b] if a == "verin" && b == "check")
}

fn snake_to_pascal(ident: &Ident) -> syn::Result<Ident> {
    let raw = crate::unraw_ident(ident);
    let mut out = String::new();
    for part in raw.split('_').filter(|s| !s.is_empty()) {
        for (idx, ch) in part.chars().enumerate() {
            if idx == 0 {
                out.extend(ch.to_uppercase());
            } else {
                out.push(ch);
            }
        }
    }
    if out.is_empty() || out == "Self" {
        return Err(syn::Error::new(
            ident.span(),
            format!(
                "field `{raw}` cannot synthesize a valid error variant identifier in `#[verin::model]`"
            ),
        ));
    }
    syn::parse_str::<Ident>(&out).map(|_| Ident::new(&out, ident.span())).map_err(|_| {
        syn::Error::new(
            ident.span(),
            format!(
                "field `{raw}` synthesizes invalid error variant identifier `{out}` in `#[verin::model]`"
            ),
        )
    })
}

pub(crate) fn fresh_local(base: &str, reserved: &std::collections::BTreeSet<String>) -> Ident {
    let mut name = String::from(base);
    while reserved.contains(&name) {
        name.push('_');
    }
    format_ident!("{name}")
}

/// Return `true` when `tokens` contains a macro invocation (`path!(...)` at any
/// nesting depth) whose expanded tokens are invisible to this proc macro.
/// Unary/binary `!` operators (`!0 & 2`, `a != b`, `if !(a)`, `{} !(a)`) do not
/// match because keywords and braced blocks cannot end a macro path.
pub(crate) fn has_macro_call(tokens: TokenStream) -> bool {
    use proc_macro2::TokenTree::{Group, Ident, Punct};

    let trees: Vec<_> = tokens.into_iter().collect();
    trees.windows(3).any(|window| match window {
        [path, Punct(bang), Group(_)] if bang.as_char() == '!' => match path {
            Ident(last) => syn::parse2::<syn::Ident>(last.to_token_stream()).is_ok(),
            Group(group) => group.delimiter() == proc_macro2::Delimiter::None,
            _ => false,
        },
        _ => false,
    }) || trees
        .into_iter()
        .any(|tree| matches!(tree, Group(group) if has_macro_call(group.stream())))
}

fn constraint_tokens(
    constraint: &FieldConstraint,
    field_ty: &TokenStream,
) -> (TokenStream, TokenStream, TokenStream) {
    match constraint {
        FieldConstraint::DateRange(range) => {
            let min = *range.min().as_inner();
            let max = *range.max().as_inner();
            (
                quote! { ::verin::DateInRange<#min, #max> },
                quote! { ::verin::RangeError<#field_ty> },
                quote! { ::verin::__private::force_gate::<::verin::__private::DateRangeGate<#min, #max>>(); },
            )
        }
        FieldConstraint::DateAtLeast(min) => {
            let min = *min.as_inner();
            (
                quote! { ::verin::DateAtLeast<#min> },
                quote! { ::verin::BelowMin<#field_ty> },
                quote! { ::verin::__private::force_gate::<::verin::__private::DateBoundGate<#min>>(); },
            )
        }
        FieldConstraint::DateAtMost(max) => {
            let max = *max.as_inner();
            (
                quote! { ::verin::DateAtMost<#max> },
                quote! { ::verin::AboveMax<#field_ty> },
                quote! { ::verin::__private::force_gate::<::verin::__private::DateBoundGate<#max>>(); },
            )
        }
        FieldConstraint::LenItems(range) => {
            let (min, max) = (range.min(), range.max());
            (
                quote! { ::verin::LenItems<#min, #max> },
                quote! { ::verin::LenError },
                quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
            )
        }
        FieldConstraint::LenEntries(range) => {
            let (min, max) = (range.min(), range.max());
            let cardinality_guard = if min > 0 {
                let key_ty = quote!(<#field_ty as ::verin::__private::MapCarrier>::Key);
                quote! {
                    let () = <() as ::verin::__private::DistinctMinWithinCardinality<
                        #key_ty,
                        #min,
                        { ::verin::__private::cardinality_limit(<#key_ty as ::verin::Value>::__VERIN_MAX_CARDINALITY) },
                        { ::verin::__private::distinct_min_within_cardinality(<#key_ty as ::verin::Value>::__VERIN_MAX_CARDINALITY, #min) },
                    >>::CHECK;
                }
            } else {
                TokenStream::new()
            };
            (
                quote! { ::verin::LenEntries<#min, #max> },
                quote! { ::verin::LenError },
                quote! {
                    ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>();
                    #cardinality_guard
                },
            )
        }
        FieldConstraint::Bytes(range) => {
            let (min, max) = (range.min(), range.max());
            (
                quote! { ::verin::StrRule<::verin::LenBytes<#min, #max>> },
                quote! { ::verin::ByteLenError },
                quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
            )
        }
        FieldConstraint::Chars(range) => {
            let (min, max) = (range.min(), range.max());
            (
                quote! { ::verin::StrRule<::verin::LenChars<#min, #max>> },
                quote! { ::verin::CharLenError },
                quote! { ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>(); },
            )
        }
        FieldConstraint::NonEmpty => (
            quote! { ::verin::StrRule<::verin::NonEmpty> },
            quote! { ::verin::EmptyError },
            quote! {},
        ),
        FieldConstraint::NumWithin(range) => {
            let (min, max) = (range.min(), range.max());
            (
                quote! { ::verin::Within<#min, #max> },
                quote! { ::verin::RangeError<#field_ty> },
                quote! { ::verin::__private::force_gate::<::verin::__private::WithinGate<#field_ty, #min, #max>>(); },
            )
        }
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

fn alloc_arb_var(
    base: &str,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> Ident {
    let ident = crate::fresh_hygienic_ident(base, reserved);
    masks.entry(ident.to_string()).or_insert_with(|| ident.clone()).clone()
}

fn field_tuple_tag(len: usize) -> TokenStream {
    match len {
        2 => quote!(::verin::__private::FieldTagTup2),
        3 => quote!(::verin::__private::FieldTagTup3),
        4 => quote!(::verin::__private::FieldTagTup4),
        5 => quote!(::verin::__private::FieldTagTup5),
        6 => quote!(::verin::__private::FieldTagTup6),
        7 => quote!(::verin::__private::FieldTagTup7),
        _ => quote!(::verin::__private::FieldTagTup8),
    }
}

enum FieldShape<'a> {
    Unary(TokenStream, &'a Type),
    Binary(TokenStream, &'a Type, &'a Type),
    CowSlice(&'a Type),
    Tuple(&'a syn::punctuated::Punctuated<Type, syn::Token![,]>),
}

fn classify_field_shape(ty: &Type) -> Option<FieldShape<'_>> {
    use crate::container_path::{ContainerKind, classify_container};
    match classify_container(ty)? {
        #[cfg(feature = "serde")]
        ContainerKind::RefinedVec(_) | ContainerKind::RefinedMap(_, _) => None,
        ContainerKind::Option(inner) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagOpt), inner))
        }
        ContainerKind::Box(inner) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagBox), inner))
        }
        ContainerKind::BoxSlice(elem) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagBoxSlice), elem))
        }
        ContainerKind::CowSlice(elem) => Some(FieldShape::CowSlice(elem)),
        ContainerKind::CowOther(inner) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagCow), inner))
        }
        ContainerKind::Vec(elem) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagVec), elem))
        }
        ContainerKind::Array(elem) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagArr), elem))
        }
        ContainerKind::BTreeSet(elem) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagSet), elem))
        }
        ContainerKind::TotalMap(val) => {
            Some(FieldShape::Unary(quote!(::verin::__private::FieldTagTotalMap), val))
        }
        ContainerKind::BTreeMap(k, v) => {
            Some(FieldShape::Binary(quote!(::verin::__private::FieldTagMap), k, v))
        }
        ContainerKind::Result(ok, err) => {
            Some(FieldShape::Binary(quote!(::verin::__private::FieldTagRes), ok, err))
        }
        ContainerKind::Tuple(elems) => Some(FieldShape::Tuple(elems)),
    }
}

fn emit_composed_arb(
    ty: &Type,
    carrier: &TokenStream,
    depth: usize,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> TokenStream {
    let Some(shape) = classify_field_shape(ty) else {
        return quote! {
            ::verin::__private::field_leaf(
                &::verin::__private::field_on(&(#carrier), ::verin::__private::FieldLeaf)[()],
            )
        };
    };
    match shape {
        FieldShape::Unary(tag, inner) => {
            let d = alloc_arb_var(&format!("__verin_ad_{depth}"), reserved, masks);
            let body = emit_composed_arb(inner, &quote!(#d), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::field_run(
                    &::verin::__private::field_on(&(#carrier), #tag)[()],
                    |#d| #body,
                )
            }
        }
        FieldShape::Binary(tag, first, second) => {
            let dk = alloc_arb_var(&format!("__verin_ak_{depth}"), reserved, masks);
            let dv = alloc_arb_var(&format!("__verin_av_{depth}"), reserved, masks);
            let bk = emit_composed_arb(first, &quote!(#dk), depth + 1, reserved, masks);
            let bv = emit_composed_arb(second, &quote!(#dv), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::field_run2(
                    &::verin::__private::field_on(&(#carrier), #tag)[()],
                    |#dk| #bk,
                    |#dv| #bv,
                )
            }
        }
        FieldShape::CowSlice(elem) => {
            let d = alloc_arb_var(&format!("__verin_ad_{depth}"), reserved, masks);
            let inner_d = alloc_arb_var(&format!("__verin_av_{depth}"), reserved, masks);
            let body = emit_composed_arb(elem, &quote!(#inner_d), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::field_run(
                    &::verin::__private::field_on(&(#carrier), ::verin::__private::FieldTagCow)[()],
                    |#d| {
                        ::verin::__private::field_run(
                            &::verin::__private::field_on(&#d, ::verin::__private::FieldTagVec)[()],
                            |#inner_d| #body,
                        )
                    },
                )
            }
        }
        FieldShape::Tuple(elems) => {
            let tag = field_tuple_tag(elems.len());
            let vars: Vec<Ident> = (0..elems.len())
                .map(|i| alloc_arb_var(&format!("__verin_at_{depth}_{i}"), reserved, masks))
                .collect();
            let bodies: Vec<TokenStream> = elems
                .iter()
                .zip(&vars)
                .map(|(elem, var)| {
                    emit_composed_arb(elem, &quote!(#var), depth + 1, reserved, masks)
                })
                .collect();
            quote! {
                ::verin::__private::field_run(
                    &::verin::__private::field_on(&(#carrier), #tag)[()],
                    |(#(#vars,)*)| (#(#bodies,)*),
                )
            }
        }
    }
}

fn emit_len_items_arb(
    field_ty: &Type,
    field_carrier: &TokenStream,
    min: usize,
    max: usize,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> TokenStream {
    let elem_var = alloc_arb_var("__verin_ae", reserved, masks);
    let elem_expr = if let Some(crate::container_path::ContainerKind::Vec(elem_ty)) =
        crate::container_path::classify_container(field_ty)
    {
        emit_composed_arb(elem_ty, &quote!(#elem_var), 0, reserved, masks)
    } else {
        quote! {
            ::verin::__private::field_leaf(
                &::verin::__private::field_on(&#elem_var, ::verin::__private::FieldLeaf)[()],
            )
        }
    };
    quote! {
        ::verin::__private::field_bounded_vec(
            &::verin::__private::field_bounded_vec_on(
                &::verin::__private::ModelField::elem(&(#field_carrier)),
            )[()],
            #min,
            #max,
            || {
                let #elem_var = ::verin::__private::ModelField::elem(&(#field_carrier));
                ::verin::__private::field_item_part(
                    &::verin::__private::field_item_part_on(&#elem_var)[()],
                    #elem_expr,
                )
            },
        )
    }
}

fn emit_len_entries_arb(
    field_ty: &Type,
    field_carrier: &TokenStream,
    min: usize,
    max: usize,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> TokenStream {
    let key_var = alloc_arb_var("__verin_ak", reserved, masks);
    let val_var = alloc_arb_var("__verin_av", reserved, masks);
    let (key_expr, val_expr) =
        if let Some(crate::container_path::ContainerKind::BTreeMap(k_ty, v_ty)) =
            crate::container_path::classify_container(field_ty)
        {
            (
                emit_composed_arb(k_ty, &quote!(#key_var), 0, reserved, masks),
                emit_composed_arb(v_ty, &quote!(#val_var), 0, reserved, masks),
            )
        } else {
            (
                quote! {
                    ::verin::__private::field_leaf(
                        &::verin::__private::field_on(&#key_var, ::verin::__private::FieldLeaf)[()],
                    )
                },
                quote! {
                    ::verin::__private::field_leaf(
                        &::verin::__private::field_on(&#val_var, ::verin::__private::FieldLeaf)[()],
                    )
                },
            )
        };
    quote! {
        ::verin::__private::bounded_map_strategy_with(
            #min,
            #max,
            || {
                let #key_var = ::verin::__private::ModelField::key(&(#field_carrier));
                ::verin::__private::field_item_part(
                    &::verin::__private::field_item_part_on(&#key_var)[()],
                    #key_expr,
                )
            },
            || {
                let #val_var = ::verin::__private::ModelField::val(&(#field_carrier));
                ::verin::__private::field_item_part(
                    &::verin::__private::field_item_part_on(&#val_var)[()],
                    #val_expr,
                )
            },
        )
    }
}

fn emit_masked_field_arb(
    field_ident: &Ident,
    reserved: &std::collections::BTreeSet<String>,
    build: impl FnOnce(&TokenStream, &mut std::collections::BTreeMap<String, Ident>) -> TokenStream,
) -> TokenStream {
    let mut masks = std::collections::BTreeMap::new();
    let model_var = alloc_arb_var("__verin_m", reserved, &mut masks);
    let field_carrier = quote! {
        ::verin::__private::ModelField::of_field(|#model_var: &Self| &#model_var.#field_ident)
    };
    let expr = build(&field_carrier, &mut masks);
    let mask_refs: Vec<&Ident> = masks.values().collect();
    let local_masks = crate::emit_local_masks(&mask_refs);
    quote! { { #local_masks #expr } }
}

fn field_arb_spec(
    field_ident: &Ident,
    field_ty: &Type,
    resolved_ty: &TokenStream,
    constraint: Option<&FieldConstraint>,
    reserved: &std::collections::BTreeSet<String>,
) -> ModelArbField {
    let Some(c) = constraint else {
        let strat_expr = emit_masked_field_arb(field_ident, reserved, |carrier, masks| {
            emit_composed_arb(field_ty, carrier, 0, reserved, masks)
        });
        return ModelArbField { strat_expr };
    };
    let strat_expr = match c {
        FieldConstraint::DateRange(range) => {
            let (min, max) = DateRangeConstraint::InRange(*range).bounds_ce_days();
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::DateAtLeast(min) => {
            let (min, max) = DateRangeConstraint::AtLeast(*min).bounds_ce_days();
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::DateAtMost(max) => {
            let (min, max) = DateRangeConstraint::AtMost(*max).bounds_ce_days();
            quote! { ::verin::__private::date_range_strategy(#min, #max) }
        }
        FieldConstraint::LenItems(range) => {
            emit_masked_field_arb(field_ident, reserved, |carrier, masks| {
                emit_len_items_arb(field_ty, carrier, range.min(), range.max(), reserved, masks)
            })
        }
        FieldConstraint::LenEntries(range) => {
            emit_masked_field_arb(field_ident, reserved, |carrier, masks| {
                emit_len_entries_arb(field_ty, carrier, range.min(), range.max(), reserved, masks)
            })
        }
        FieldConstraint::Bytes(range) => {
            let (min, max) = (range.min(), range.max());
            quote! {
                ::verin::__private::text_field_strategy(
                    0,
                    ::core::option::Option::None,
                    #min,
                    ::core::option::Option::Some(#max),
                )
            }
        }
        FieldConstraint::Chars(range) => {
            let (min, max) = (range.min(), range.max());
            quote! {
                ::verin::__private::text_field_strategy(
                    #min,
                    ::core::option::Option::Some(#max),
                    0,
                    ::core::option::Option::None,
                )
            }
        }
        FieldConstraint::NonEmpty => quote! {
            ::verin::__private::text_field_strategy(
                1,
                ::core::option::Option::None,
                1,
                ::core::option::Option::None,
            )
        },
        FieldConstraint::NumWithin(range) => {
            let (min, max) = (range.min(), range.max());
            quote! { ::verin::__private::bounded_int_strategy::<#resolved_ty>(#min, #max) }
        }
        FieldConstraint::NumAtLeast(min) => quote! {
            ::verin::__private::bounded_int_strategy::<#resolved_ty>(
                #min,
                <#resolved_ty as ::verin::Numeric>::MAX_I128,
            )
        },
        FieldConstraint::NumAtMost(max) => quote! {
            ::verin::__private::bounded_int_strategy::<#resolved_ty>(
                <#resolved_ty as ::verin::Numeric>::MIN_I128,
                #max,
            )
        },
    };
    ModelArbField { strat_expr }
}

fn field_schema_spec(
    ident: Ident,
    getter: &TokenStream,
    gen_param: &Ident,
    constrained: Option<(&FieldConstraint, &TokenStream)>,
) -> ModelSchemaField {
    let Some((constraint, pred)) = constrained else {
        return ModelSchemaField {
            ident,
            schema_expr: quote! {
                ::verin::__private::field_schemars(#getter, #gen_param)
            },
            uses_generator: true,
        };
    };
    match constraint {
        FieldConstraint::DateRange(range) => ModelSchemaField {
            ident,
            schema_expr: DateRangeConstraint::InRange(*range).schema_expr(),
            uses_generator: false,
        },
        FieldConstraint::DateAtLeast(min) => ModelSchemaField {
            ident,
            schema_expr: DateRangeConstraint::AtLeast(*min).schema_expr(),
            uses_generator: false,
        },
        FieldConstraint::DateAtMost(max) => ModelSchemaField {
            ident,
            schema_expr: DateRangeConstraint::AtMost(*max).schema_expr(),
            uses_generator: false,
        },
        FieldConstraint::LenItems(range) => {
            let (min, max) = (range.min(), range.max());
            ModelSchemaField {
                ident,
                schema_expr: quote! {
                    ::verin::__private::field_seq_schemars(#getter, #min, #max, #gen_param)
                },
                uses_generator: true,
            }
        }
        FieldConstraint::LenEntries(range) => {
            let (min, max) = (range.min(), range.max());
            ModelSchemaField {
                ident,
                schema_expr: quote! {
                    ::verin::__private::field_map_schemars(#getter, #min, #max, #gen_param)
                },
                uses_generator: true,
            }
        }
        FieldConstraint::Bytes(..)
        | FieldConstraint::Chars(..)
        | FieldConstraint::NonEmpty
        | FieldConstraint::NumWithin(..)
        | FieldConstraint::NumAtLeast(_)
        | FieldConstraint::NumAtMost(_) => ModelSchemaField {
            ident,
            schema_expr: quote! {
                ::verin::__private::field_rule_schemars::<#pred, _, _>(#getter)
            },
            uses_generator: false,
        },
    }
}

fn is_verus_int_type(ty: &Type) -> bool {
    crate::verus_emit::is_verus_int_key_type(ty)
        && crate::verus_emit::extract_primitive_ident(ty)
            .is_some_and(|id| crate::unraw_ident(id) != "u128")
}

fn is_verus_string_type(ty: &Type) -> bool {
    crate::verus_emit::is_std_string_type(ty)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn verus_field_spec(
    ident: &Ident,
    verus_arg_ident: &Ident,
    spec_getter: &Ident,
    field_ty: &Type,
    variant: &Ident,
    err_name: &Ident,
    collector_ident: &Ident,
    tags_ident: &Ident,
    matches_fn: &Ident,
    push_step_fn: &Ident,
    step_fn_ident: &Ident,
    out_ident: &Ident,
    tag_idx: usize,
    err_ident: &Ident,
    actual_ident: &Ident,
    constraint: &FieldConstraint,
) -> Option<ModelVerusField> {
    enum IntBound {
        Within(i128, i128),
        AtLeast(i128),
        AtMost(i128),
    }

    let self_field = quote! { self.#ident };
    let self_getter = quote! { self.#spec_getter() };
    let arg_ident = quote! { #verus_arg_ident };
    let deref_arg = quote! { (*#verus_arg_ident) };

    let mk_from_check = |spec_fn: &dyn Fn(&TokenStream) -> TokenStream,
                         check_fast_expr: TokenStream,
                         check_ref_expr: TokenStream| {
        let spec_on_deref = spec_fn(&deref_arg);
        ModelVerusField {
            variant: variant.clone(),
            spec_on_self: spec_fn(&self_field),
            spec_on_getter: spec_fn(&self_getter),
            spec_on_arg: spec_fn(&arg_ident),
            exec_fast: quote! {
                if let ::core::result::Result::Err(#err_ident) = #check_fast_expr {
                    return ::core::result::Result::Err(#err_name::#variant(#err_ident));
                }
            },
            exec_all: quote! {
                #tags_ident = #step_fn_ident(
                    &#verus_arg_ident,
                    &mut #collector_ident,
                    #tags_ident,
                );
            },
            step_helper: Some(quote! {
                #[inline]
                fn #step_fn_ident(
                    #verus_arg_ident: &#field_ty,
                    #collector_ident: &mut ::verin::ValidationCollector<#err_name>,
                    #tags_ident: ::verin::__private::vstd::prelude::Ghost<::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>>,
                ) -> (#out_ident: ::verin::__private::vstd::prelude::Ghost<::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>>)
                    requires
                        ::verin::__private::vstd::prelude::old(#collector_ident).spec_wf(),
                        #matches_fn(
                            ::verin::__private::vstd::prelude::old(#collector_ident)@,
                            ::verin::__private::vstd::prelude::old(#collector_ident).spec_truncated(),
                            ::verin::__private::vstd::prelude::old(#collector_ident).spec_limit(),
                            #tags_ident@,
                        ),
                    ensures
                        final(#collector_ident).spec_wf(),
                        final(#collector_ident).spec_limit() == ::verin::__private::vstd::prelude::old(#collector_ident).spec_limit(),
                        #out_ident@ == ::verin::__private::__verus_internal::spec_push_if(
                            #tags_ident@,
                            !(#spec_on_deref),
                            #tag_idx as ::verin::__private::vstd::prelude::int,
                        ),
                        #matches_fn(
                            final(#collector_ident)@,
                            final(#collector_ident).spec_truncated(),
                            final(#collector_ident).spec_limit(),
                            #out_ident@,
                        ),
                {
                    match #check_ref_expr {
                        ::core::result::Result::Err(#err_ident) => #push_step_fn(
                            false,
                            #collector_ident,
                            #err_name::#variant(#err_ident),
                            #tags_ident,
                            #tag_idx,
                        ),
                        ::core::result::Result::Ok(_) => #tags_ident,
                    }
                }
            }),
            key_ty: None,
        }
    };

    let mk_len_bounds = |min: usize, max: usize, len_expr: TokenStream, key_ty: Option<Type>| {
        let spec_fn = |expr: &TokenStream| {
            quote! {
                (#min as ::verin::__private::vstd::prelude::int) <= (#expr)@.len()
                    && (#expr)@.len() <= (#max as ::verin::__private::vstd::prelude::int)
            }
        };
        ModelVerusField {
            variant: variant.clone(),
            spec_on_self: spec_fn(&self_field),
            spec_on_getter: spec_fn(&self_getter),
            spec_on_arg: spec_fn(&arg_ident),
            exec_fast: quote! {
                {
                    let #actual_ident = #len_expr;
                    if #actual_ident < #min || #actual_ident > #max {
                        return ::core::result::Result::Err(#err_name::#variant(::verin::LenError { actual: #actual_ident }));
                    }
                }
            },
            exec_all: quote! {
                {
                    let #actual_ident = #len_expr;
                    #tags_ident = #push_step_fn(
                        !(#actual_ident < #min || #actual_ident > #max),
                        &mut #collector_ident,
                        #err_name::#variant(::verin::LenError { actual: #actual_ident }),
                        #tags_ident,
                        #tag_idx,
                    );
                }
            },
            step_helper: None,
            key_ty,
        }
    };

    let int_bound = match *constraint {
        FieldConstraint::NumWithin(range) => Some(IntBound::Within(range.min(), range.max())),
        FieldConstraint::NumAtLeast(min) => Some(IntBound::AtLeast(min)),
        FieldConstraint::NumAtMost(max) => Some(IntBound::AtMost(max)),
        _ => None,
    };
    if let Some(bound) = int_bound {
        if !is_verus_int_type(field_ty) {
            return None;
        }
        return Some(match bound {
            IntBound::Within(min, max) => mk_from_check(
                &|expr| {
                    quote! {
                        (#min as ::verin::__private::vstd::prelude::int)
                            <= ((#expr)@ as ::verin::__private::vstd::prelude::int)
                            && ((#expr)@ as ::verin::__private::vstd::prelude::int)
                                <= (#max as ::verin::__private::vstd::prelude::int)
                    }
                },
                quote! { ::verin::Refined::<#field_ty, ::verin::Within<#min, #max>>::const_try_new(#verus_arg_ident) },
                quote! { ::verin::Refined::<#field_ty, ::verin::Within<#min, #max>>::const_try_new(*#verus_arg_ident) },
            ),
            IntBound::AtLeast(min) => mk_from_check(
                &|expr| {
                    quote! {
                        (#min as ::verin::__private::vstd::prelude::int)
                            <= ((#expr)@ as ::verin::__private::vstd::prelude::int)
                    }
                },
                quote! { ::verin::Refined::<#field_ty, ::verin::AtLeast<#min>>::const_try_new(#verus_arg_ident) },
                quote! { ::verin::Refined::<#field_ty, ::verin::AtLeast<#min>>::const_try_new(*#verus_arg_ident) },
            ),
            IntBound::AtMost(max) => mk_from_check(
                &|expr| {
                    quote! {
                        ((#expr)@ as ::verin::__private::vstd::prelude::int)
                            <= (#max as ::verin::__private::vstd::prelude::int)
                    }
                },
                quote! { ::verin::Refined::<#field_ty, ::verin::AtMost<#max>>::const_try_new(#verus_arg_ident) },
                quote! { ::verin::Refined::<#field_ty, ::verin::AtMost<#max>>::const_try_new(*#verus_arg_ident) },
            ),
        });
    }

    match *constraint {
        FieldConstraint::Bytes(..) | FieldConstraint::Chars(..) | FieldConstraint::NonEmpty => {
            if !is_verus_string_type(field_ty) {
                return None;
            }
            let str_pred = match *constraint {
                FieldConstraint::Bytes(range) => {
                    let (min, max) = (range.min(), range.max());
                    quote! { ::verin::LenBytes<#min, #max> }
                }
                FieldConstraint::Chars(range) => {
                    let (min, max) = (range.min(), range.max());
                    quote! { ::verin::LenChars<#min, #max> }
                }
                _ => quote! { ::verin::NonEmpty },
            };
            Some(mk_from_check(
                &|expr| {
                    quote! { <#str_pred as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds((#expr)@) }
                },
                quote! { <#str_pred as ::verin::__private::__verus_internal::VerusStrPred>::verus_check_str(::verin::__private::String::as_str(&#verus_arg_ident)) },
                quote! { <#str_pred as ::verin::__private::__verus_internal::VerusStrPred>::verus_check_str(::verin::__private::String::as_str(#verus_arg_ident)) },
            ))
        }
        FieldConstraint::LenItems(range)
            if extract_vec_elem_type_opt(field_ty).is_some_and(is_verus_builtin_type) =>
        {
            Some(mk_len_bounds(
                range.min(),
                range.max(),
                quote! { ::verin::__private::Vec::len(&#verus_arg_ident) },
                None,
            ))
        }
        FieldConstraint::LenEntries(range) => {
            let (k, v) = extract_map_kv_types_opt(field_ty)?;
            if !(is_verus_int_key_type(k) && is_verus_builtin_type(v)) {
                return None;
            }
            Some(mk_len_bounds(
                range.min(),
                range.max(),
                quote! { ::verin::__private::BTreeMap::len(&#verus_arg_ident) },
                Some(k.clone()),
            ))
        }
        _ => None,
    }
}

struct ModelField {
    clean: TokenStream,
    ident: Ident,
    arg_ident: Ident,
    ty: Type,
    resolved_ty: TokenStream,
    pred_ty: Option<TokenStream>,
    constraint: Option<FieldConstraint>,
}

/// Expand `#[verin::model]` on a named-field struct.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the model attributes, struct shape, field
/// constraints, or `#[verin::check(...)]` invariants are invalid.
#[allow(clippy::too_many_lines)]
pub fn expand(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let emit = crate::EmitControls::parse_attr_options(attr, "#[verin::model]")?;

    let item_struct: ItemStruct = syn::parse2(item)?;
    if !item_struct.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_struct.generics.span(),
            "`#[verin::model]` does not support generic type parameters yet",
        ));
    }
    crate::reject_where_clause(&item_struct.generics, "#[verin::model]")?;

    let Fields::Named(ref named) = item_struct.fields else {
        return Err(syn::Error::new(
            item_struct.fields.span(),
            "`#[verin::model]` requires a struct with named fields",
        ));
    };

    let mut struct_attrs = Vec::new();
    let mut checks = Vec::new();
    for attr in &item_struct.attrs {
        if is_verin_check_attr(attr) {
            let spec: CheckSpec = attr.parse_args()?;
            checks.push(spec);
        } else {
            reject_forbidden_model_derive(attr)?;
            struct_attrs.push(attr.clone());
        }
    }
    let any_self_ref = checks.iter().any(|c| matches!(c.mode, CheckMode::SelfRef(_)));
    if any_self_ref {
        for attr in &struct_attrs {
            reject_self_ref_clone_copy_derive(attr)?;
        }
    }

    let vis = &item_struct.vis;
    let name = &item_struct.ident;
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));

    let mut fields: Vec<ModelField> = Vec::with_capacity(named.named.len());
    let mut schema_fields: Vec<ModelSchemaField> = Vec::new();
    let mut verus_field_checks: Vec<ModelVerusField> = Vec::new();
    let mut all_fields_verus_eligible = true;
    let mut all_unconstrained_builtin = true;
    let mut has_date_fields = false;
    let mut gates = Vec::new();
    let mut err_variants = Vec::new();
    let mut seen_err_variants = std::collections::BTreeSet::<String>::new();
    let mut display_arms = Vec::new();
    let mut fast_checks = Vec::new();
    let mut all_checks = Vec::new();
    let mut getters = Vec::new();

    let all_field_idents: Vec<Ident> = named.named.iter().filter_map(|f| f.ident.clone()).collect();
    let all_field_tys: Vec<Type> =
        named.named.iter().map(|f| crate::peel_type_group(&f.ty).clone()).collect();
    let field_names_set: std::collections::BTreeSet<String> =
        all_field_idents.iter().map(crate::unraw_ident).collect();
    let seal_ident = fresh_local("__verin_model_seal", &field_names_set);
    let verus_reserved = crate::verus_emit::model_verus_reserved(
        name,
        &err_name,
        &seal_ident,
        &all_field_idents,
        &all_field_tys,
        checks.iter().flat_map(|check| match &check.mode {
            CheckMode::FieldsWithSpec { exec_expr, spec_expr } => {
                vec![exec_expr.clone(), spec_expr.clone()]
            }
            CheckMode::SelfRef(_) | CheckMode::FieldsExecOnly(_) => Vec::new(),
        }),
    );
    let mut verus_method_reserved = field_names_set;
    let mut plain_reserved = verus_method_reserved.clone();
    plain_reserved.insert(crate::unraw_ident(name));
    for field in &named.named {
        crate::verus_emit::collect_token_idents(field.ty.to_token_stream(), &mut plain_reserved);
    }
    for check in &checks {
        match &check.mode {
            CheckMode::SelfRef(expr) | CheckMode::FieldsExecOnly(expr) => {
                crate::verus_emit::collect_token_idents(expr.clone(), &mut plain_reserved);
            }
            CheckMode::FieldsWithSpec { exec_expr, spec_expr } => {
                crate::verus_emit::collect_model_method_idents(
                    exec_expr.clone(),
                    name,
                    &err_name,
                    &mut verus_method_reserved,
                );
                crate::verus_emit::collect_model_method_idents(
                    spec_expr.clone(),
                    name,
                    &err_name,
                    &mut verus_method_reserved,
                );
                crate::verus_emit::collect_token_idents(exec_expr.clone(), &mut plain_reserved);
                crate::verus_emit::collect_token_idents(spec_expr.clone(), &mut plain_reserved);
            }
        }
    }
    let verus_spec_getters =
        crate::verus_emit::allocate_model_spec_getters(&all_field_idents, &verus_method_reserved);
    let verus_collector_ident = crate::fresh_hygienic_ident("__verin_collector", &verus_reserved);
    let verus_tags_ident = crate::fresh_hygienic_ident("__verin_tags", &verus_reserved);
    let verus_matches_fn = crate::fresh_hygienic_ident("__verin_matches", &verus_reserved);
    let verus_push_step_fn = crate::fresh_hygienic_ident("__verin_push_step", &verus_reserved);
    let verus_out_ident = crate::fresh_hygienic_ident("__verin_out", &verus_reserved);
    let verus_err_ident = crate::fresh_hygienic_ident("__verin_err", &verus_reserved);
    let verus_actual_ident = crate::fresh_hygienic_ident("__verin_actual", &verus_reserved);
    let collector_ident = crate::fresh_hygienic_ident("__verin_collector", &plain_reserved);
    let candidate_ident = crate::fresh_hygienic_ident("__verin_candidate", &plain_reserved);
    // Constructor signatures share scope with written field types. When no field
    // type contains a macro call, every caller identifier is visible so we can
    // emit local masks safely. When a macro call is present, its expansion could
    // refer to a name shadowed by a mask, so we omit parameter masks and use
    // dedicated reserved argument names instead.
    let has_hidden_names = named.named.iter().any(|f| has_macro_call(f.ty.to_token_stream()));
    let (arg_base, max_errors_base) = if has_hidden_names {
        ("__verin_field", "__verin_error_limit")
    } else {
        ("__verin_arg", "__verin_max_errors")
    };
    let max_errors_ident = crate::fresh_hygienic_ident(max_errors_base, &plain_reserved);
    let err_local = crate::fresh_hygienic_ident("__verin_err", &plain_reserved);
    let report_local = crate::fresh_hygienic_ident("__verin_report", &plain_reserved);
    let gen_param = crate::fresh_hygienic_ident("__verin_generator", &plain_reserved);
    let f_var = crate::fresh_hygienic_ident("__verin_fmt", &plain_reserved);
    let inner_var = crate::fresh_hygienic_ident("__verin_inner", &plain_reserved);
    let model_var = crate::fresh_hygienic_ident("__verin_model", &plain_reserved);
    let checks_have_macro = checks.iter().any(|c| match &c.mode {
        CheckMode::SelfRef(expr)
        | CheckMode::FieldsExecOnly(expr)
        | CheckMode::FieldsWithSpec { exec_expr: expr, .. } => has_macro_call(expr.clone()),
    });
    let check_args_ident = crate::fresh_hygienic_ident(
        if has_hidden_names || checks_have_macro {
            "__verin_check_input"
        } else {
            "__verin_check_args"
        },
        &plain_reserved,
    );

    let check_allow = crate::parse_util::type_allow(&struct_attrs);
    let mut field_type_allow = TokenStream::new();
    let mut field_allow = TokenStream::new();
    for (idx, (ident, field)) in
        named.named.iter().filter_map(|f| f.ident.as_ref().map(|id| (id, f))).enumerate()
    {
        if !matches!(field.vis, Visibility::Inherited) {
            return Err(syn::Error::new(
                field.vis.span(),
                "fields of `#[verin::model]` must be private to protect the construction boundary",
            ));
        }
        if crate::unraw_ident(ident) == "into_parts" {
            return Err(syn::Error::new(
                ident.span(),
                format!(
                    "field `{ident}` collides with generated method `{ident}` on `#[verin::model]`"
                ),
            ));
        }

        field_type_allow.extend(crate::parse_util::type_allow(&field.attrs));

        let ty = crate::peel_type_group(&field.ty);
        let preserved_ty = crate::preserve_expr_none_groups(ty.to_token_stream());
        let resolved_ty = crate::parse_util::model_owner(preserved_ty, name)?;
        let arg_ident = crate::fresh_hygienic_ident(&format!("{arg_base}_{idx}"), &plain_reserved);
        let getter = quote! { |#model_var: &Self| &#model_var.#ident };
        let mut kept_attrs = Vec::new();
        let mut field_constraint: Option<FieldConstraint> = None;

        for attr in &field.attrs {
            if crate::path_is_unraw_ident(attr.path(), "verin") {
                if field_constraint.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "duplicate `#[verin(...)]` constraint on field",
                    ));
                }
                if is_option_type(ty) {
                    return Err(syn::Error::new(
                        attr.span(),
                        "inline `#[verin(...)]` constraints are not supported on `Option<T>` fields; wrap the inner value in a `#[verin::domain(...)]` type and use `Option<Domain>`",
                    ));
                }
                let parsed: ParsedFieldConstraint = attr.parse_args()?;
                for entry in parsed.suffixes.iter() {
                    gates.push(crate::emit_int_suffix_guard(entry, &resolved_ty));
                }
                match &parsed.constraint {
                    FieldConstraint::NumWithin(range) => {
                        crate::domain::reject_non_numeric_model_carrier(ty, ty.span())?;
                        crate::domain::validate_known_int_range(
                            ty,
                            Some(range.min()),
                            Some(range.max()),
                            attr.span(),
                        )?;
                    }
                    FieldConstraint::NumAtLeast(min) => {
                        crate::domain::reject_non_numeric_model_carrier(ty, ty.span())?;
                        crate::domain::validate_known_int_range(ty, Some(*min), None, attr.span())?;
                    }
                    FieldConstraint::NumAtMost(max) => {
                        crate::domain::reject_non_numeric_model_carrier(ty, ty.span())?;
                        crate::domain::validate_known_int_range(ty, None, Some(*max), attr.span())?;
                    }
                    FieldConstraint::LenItems(_) => {
                        crate::domain::reject_non_vec_carrier(ty, ty.span())?;
                    }
                    FieldConstraint::LenEntries(_) => {
                        crate::domain::reject_non_map_carrier(ty, ty.span())?;
                    }
                    FieldConstraint::Bytes(_)
                    | FieldConstraint::Chars(_)
                    | FieldConstraint::NonEmpty => {
                        crate::domain::reject_non_str_carrier(ty, ty.span())?;
                    }
                    FieldConstraint::DateRange(_)
                    | FieldConstraint::DateAtLeast(_)
                    | FieldConstraint::DateAtMost(_) => {
                        crate::domain::reject_non_date_carrier(ty, ty.span())?;
                    }
                }
                field_constraint = Some(match parsed.constraint {
                    FieldConstraint::NumWithin(range) => {
                        let (known_min, known_max) = crate::domain::known_int_bounds(ty);
                        match (known_min == Some(range.min()), known_max == Some(range.max())) {
                            (true, false) => {
                                let expected_min = range.min();
                                gates.push(quote! {
                                    const _: () = ::core::assert!(
                                        <#resolved_ty as ::verin::Numeric>::MIN_I128 == #expected_min,
                                        "carrier minimum does not match canonicalized lower bound; shadowed primitive alias is not allowed"
                                    );
                                });
                                FieldConstraint::NumAtMost(range.max())
                            }
                            (false, true) => {
                                let expected_max = range.max();
                                gates.push(quote! {
                                    const _: () = ::core::assert!(
                                        <#resolved_ty as ::verin::Numeric>::MAX_I128 == #expected_max,
                                        "carrier maximum does not match canonicalized upper bound; shadowed primitive alias is not allowed"
                                    );
                                });
                                FieldConstraint::NumAtLeast(range.min())
                            }
                            _ => FieldConstraint::NumWithin(range),
                        }
                    }
                    other => other,
                });
            } else {
                crate::reject_conditional_member_attr(attr, "`#[verin::model]` fields")?;
                kept_attrs.push(attr.clone());
            }
        }
        let clean = quote! {
            #(#kept_attrs)*
            #ident: #resolved_ty
        };

        let field_dep_attrs = crate::extract_deprecated_attrs(&kept_attrs);
        let getter_allow = crate::parse_util::member_allow(&kept_attrs);
        field_allow.extend(getter_allow.clone());
        let getter_doc = format!("Borrow the validated `{ident}` field.");
        getters.push(quote! {
            #[doc = #getter_doc]
            #(#field_dep_attrs)*
            #getter_allow
            #[inline]
            #[must_use]
            #vis const fn #ident(&self) -> &#resolved_ty {
                &self.#ident
            }
        });

        let pred_ty = if let Some(ref constraint) = field_constraint {
            if matches!(
                constraint,
                FieldConstraint::DateRange(..)
                    | FieldConstraint::DateAtLeast(_)
                    | FieldConstraint::DateAtMost(_)
            ) {
                has_date_fields = true;
            }
            let (pred_ty, field_err_ty, gate_stmt) = constraint_tokens(constraint, &resolved_ty);
            schema_fields.push(field_schema_spec(
                ident.clone(),
                &getter,
                &gen_param,
                Some((constraint, &pred_ty)),
            ));
            if !gate_stmt.is_empty() {
                gates.push(quote! { const _: () = { #gate_stmt }; });
            }
            let variant = snake_to_pascal(ident)?;
            if !seen_err_variants.insert(crate::unraw_ident(&variant)) {
                return Err(syn::Error::new(
                    ident.span(),
                    format!("duplicate error variant `{variant}` synthesized in `#[verin::model]`"),
                ));
            }
            let verus_arg_ident =
                crate::fresh_hygienic_ident(&format!("__verin_arg_{idx}"), &verus_reserved);
            let verus_step_fn =
                crate::fresh_hygienic_ident(&format!("__verin_field_step_{idx}"), &verus_reserved);
            let verus_spec_getter = &verus_spec_getters[idx];
            if let Some(vf) = verus_field_spec(
                ident,
                &verus_arg_ident,
                verus_spec_getter,
                ty,
                &variant,
                &err_name,
                &verus_collector_ident,
                &verus_tags_ident,
                &verus_matches_fn,
                &verus_push_step_fn,
                &verus_step_fn,
                &verus_out_ident,
                verus_field_checks.len(),
                &verus_err_ident,
                &verus_actual_ident,
                constraint,
            ) {
                verus_field_checks.push(vf);
            } else {
                all_fields_verus_eligible = false;
            }
            let field_label = crate::unraw_ident(ident);
            let variant_doc = format!("Field `{ident}` violated its domain constraint.");
            err_variants.push(quote! {
                #[doc = #variant_doc]
                #variant(#field_err_ty),
            });
            display_arms.push(quote! {
                Self::#variant(#inner_var) => ::core::write!(#f_var, "field `{}`: {}", #field_label, #inner_var),
            });
            fast_checks.push(quote! {
                if let ::core::result::Result::Err(#err_local) = <#pred_ty as ::verin::Predicate<_>>::check(&#arg_ident) {
                    return ::core::result::Result::Err(#err_name::#variant(#err_local));
                }
            });
            all_checks.push(quote! {
                if let ::core::result::Result::Err(#err_local) = <#pred_ty as ::verin::Predicate<_>>::check(&#arg_ident) {
                    ::verin::ValidationCollector::push(&mut #collector_ident, #err_name::#variant(#err_local));
                }
            });
            Some(pred_ty)
        } else {
            if !is_verus_builtin_type(ty) {
                all_unconstrained_builtin = false;
            }
            schema_fields.push(field_schema_spec(ident.clone(), &getter, &gen_param, None));
            None
        };
        fields.push(ModelField {
            clean,
            ident: ident.clone(),
            arg_ident,
            ty: ty.clone(),
            resolved_ty,
            pred_ty,
            constraint: field_constraint,
        });
    }

    let Some((first_field, rest_fields)) = fields.split_first() else {
        return Err(syn::Error::new(named.span(), "`#[verin::model]` requires at least one field"));
    };

    let field_idents: Vec<Ident> = fields.iter().map(|f| f.ident.clone()).collect();
    let arg_idents: Vec<Ident> = fields.iter().map(|f| f.arg_ident.clone()).collect();
    let raw_field_tys: Vec<Type> = fields.iter().map(|f| f.ty.clone()).collect();
    let field_tys: Vec<TokenStream> = fields.iter().map(|f| f.resolved_ty.clone()).collect();
    let clean_fields: Vec<TokenStream> = fields.iter().map(|f| f.clean.clone()).collect();

    let any_verus_spec = checks.iter().any(|c| matches!(c.mode, CheckMode::FieldsWithSpec { .. }));
    let any_exec_only = checks.iter().any(|c| matches!(c.mode, CheckMode::FieldsExecOnly(_)));
    let any_plain_check = any_self_ref || any_exec_only;
    if any_verus_spec && (any_plain_check || !all_fields_verus_eligible) {
        return Err(syn::Error::new(
            name.span(),
            "`#[verin::model]` with `exec = ..., spec = ...` checks cannot mix plain `#[verin::check]` or non-Verus field constraints",
        ));
    }
    let verus_eligible = !any_plain_check
        && all_fields_verus_eligible
        && (any_verus_spec || all_unconstrained_builtin);

    let needs_drop_expr = quote! {
        #(::verin::__private::field_needs_drop(|#model_var: &Self| &#model_var.#field_idents))||*
    };

    let mut check_defs = Vec::new();
    let mut inv_fast_checks = Vec::new();
    let mut inv_all_checks = Vec::new();
    let mut verus_checks = Vec::new();
    let field_indices: Vec<syn::Index> = (0..fields.len()).map(syn::Index::from).collect();
    for (c_idx, check) in checks.iter().enumerate() {
        let variant = &check.variant;
        if !seen_err_variants.insert(crate::unraw_ident(variant)) {
            return Err(syn::Error::new(
                variant.span(),
                format!("duplicate error variant `{variant}` in `#[verin::model]`"),
            ));
        }
        let msg = &check.message;
        let variant_doc = format!("Cross-field invariant violated: {}", msg.value());
        err_variants.push(quote! {
            #[doc = #variant_doc]
            #variant,
        });
        display_arms.push(quote! {
            Self::#variant => ::core::fmt::Formatter::write_str(#f_var, #msg),
        });
        // Emit distinct `ModelCheck` impls for `try_new` and `try_new_all` so a
        // helper method written exclusively for a check has two call sites and
        // does not trip `clippy::single_call_fn`. Implementing `ModelCheck`
        // directly `for #name` keeps `Self` natively bound to the model inside
        // closures, macros, and glob imports without token rewriting.
        let all_idx = checks.len() + c_idx;
        let mut emit_check_impls =
            |args_ty: TokenStream, test: TokenStream, exec: Option<&TokenStream>| {
                let allow = exec.map(|_| &field_type_allow);
                for idx in [c_idx, all_idx] {
                    check_defs.push(quote! {
                        #allow
                        impl ::verin::__private::ModelCheck<#args_ty, #idx> for #name {
                            #[inline]
                            fn holds(#check_args_ident: #args_ty) -> ::core::primitive::bool {
                                #test
                            }
                        }
                    });
                }
                // Field-tuple impls carry field type allowances, so also emit an
                // uncalled `&Self` impl where only field reads carry allowances
                // to ensure deprecated check functions are still diagnosed.
                if let Some(expr) = exec.filter(|_| !field_type_allow.is_empty()) {
                    check_defs.push(quote! {
                        impl ::verin::__private::ModelCheck<&Self, #c_idx> for #name {
                            fn holds(#check_args_ident: &Self) -> ::core::primitive::bool {
                                (#expr)(#(#field_allow &#check_args_ident.#field_idents),*)
                            }
                        }
                    });
                }
            };
        match &check.mode {
            CheckMode::SelfRef(expr) => {
                emit_check_impls(quote! { &Self }, quote! { (#expr)(#check_args_ident) }, None);
                inv_fast_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<&Self, #c_idx>>::holds(#candidate_ident) {
                        return ::core::result::Result::Err(#err_name::#variant);
                    }
                });
                inv_all_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<&Self, #all_idx>>::holds(#candidate_ident) {
                        ::verin::ValidationCollector::push(&mut #collector_ident, #err_name::#variant);
                    }
                });
            }
            CheckMode::FieldsExecOnly(exec_expr) => {
                emit_check_impls(
                    quote! { (#(&#field_tys,)*) },
                    quote! { (#exec_expr)(#(#check_args_ident.#field_indices),*) },
                    Some(exec_expr),
                );
                let args = if any_self_ref {
                    quote! { (#(&#candidate_ident.#field_idents,)*) }
                } else {
                    quote! { (#(&#arg_idents,)*) }
                };
                inv_fast_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<_, #c_idx>>::holds(#args) {
                        return ::core::result::Result::Err(#err_name::#variant);
                    }
                });
                inv_all_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<_, #all_idx>>::holds(#args) {
                        ::verin::ValidationCollector::push(&mut #collector_ident, #err_name::#variant);
                    }
                });
            }
            CheckMode::FieldsWithSpec { exec_expr, spec_expr } => {
                emit_check_impls(
                    quote! { (#(&#field_tys,)*) },
                    quote! { (#exec_expr)(#(#check_args_ident.#field_indices),*) },
                    Some(exec_expr),
                );
                inv_fast_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<_, #c_idx>>::holds((#(&#arg_idents,)*)) {
                        return ::core::result::Result::Err(#err_name::#variant);
                    }
                });
                inv_all_checks.push(quote! {
                    if !<Self as ::verin::__private::ModelCheck<_, #all_idx>>::holds((#(&#arg_idents,)*)) {
                        ::verin::ValidationCollector::push(&mut #collector_ident, #err_name::#variant);
                    }
                });
                verus_checks.push(ModelVerusCheck { variant, exec_expr, spec_expr });
            }
        }
    }

    let is_composite = err_variants.is_empty();
    for f in &fields {
        let raw_field = crate::unraw_ident(&f.ident);
        let collides = if is_composite {
            raw_field == "new"
        } else {
            matches!(raw_field.as_str(), "try_new" | "try_new_all" | "try_new_all_capped")
        };
        if collides {
            let ident = &f.ident;
            return Err(syn::Error::new(
                ident.span(),
                format!(
                    "field `{ident}` collides with generated method `{ident}` on `#[verin::model]`"
                ),
            ));
        }
    }

    let into_parts_ret = if let [single] = fields.as_slice() {
        let ty = &single.resolved_ty;
        quote! { #ty }
    } else {
        quote! { (#(#field_tys),*) }
    };
    let into_parts_body = if let [single] = fields.as_slice() {
        let id = &single.ident;
        quote! { self.#id }
    } else {
        quote! { (#(self.#field_idents),*) }
    };

    let serde_fields: Vec<ModelSerdeField<'_>> = fields
        .iter()
        .map(|f| ModelSerdeField {
            ident: &f.ident,
            ty: f.resolved_ty.clone(),
            reader: f.pred_ty.as_ref().map(|pred| match f.constraint {
                Some(FieldConstraint::LenItems(_)) => RefinedReader::Sequence(pred),
                Some(FieldConstraint::LenEntries(_)) => RefinedReader::Map(pred),
                _ => RefinedReader::Rule(pred),
            }),
        })
        .collect();
    let type_allow = quote!(#check_allow #field_type_allow);
    let item_allow = crate::parse_util::member_allow(&struct_attrs);
    let allow_dep = quote!(#item_allow #type_allow);
    let check_args_mask = if has_hidden_names || checks_have_macro {
        TokenStream::new()
    } else {
        crate::emit_local_masks(&[&check_args_ident])
    };
    let checks_impl = (!check_defs.is_empty()).then(|| {
        quote! {
            #item_allow #check_allow
            const _: () = {
                #check_args_mask
                #(#check_defs)*
            };
        }
    });
    let wrap_impls = |tokens| crate::parse_util::wrap_with_attrs(&allow_dep, tokens);
    let manual_serde = emit.apply_manual_serde_check(name);
    let serde_impls = wrap_impls(quote! {
        #manual_serde
    });
    let generated_serde = wrap_impls(emit.apply_serde(emit_model_serde(
        name,
        &serde_fields,
        has_date_fields,
        is_composite,
        &field_allow,
    )));
    let serde_impls = quote! { #generated_serde #serde_impls };
    #[cfg(feature = "schemars")]
    let schema_impls = {
        let raw_schema_impls = emit_model_json_schema(name, &gen_param, &schema_fields);
        let model_mask = crate::emit_local_masks(&[&model_var]);
        wrap_impls(emit.apply_schemars(quote! {
            #field_allow
            const _: () = {
                #model_mask
                #raw_schema_impls
            };
        }))
    };
    #[cfg(not(feature = "schemars"))]
    let schema_impls = {
        let _ = (&schema_fields, &gen_param);
        wrap_impls(emit.apply_schemars(emit_model_json_schema(name, &gen_param, &schema_fields)))
    };
    let manual_schemars = wrap_impls(emit.apply_manual_schemars_check(name));
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let arb_impls = match emit.proptest {
        crate::ProptestControl::Default => {
            let first_arb = field_arb_spec(
                &first_field.ident,
                &first_field.ty,
                &first_field.resolved_ty,
                first_field.constraint.as_ref(),
                &plain_reserved,
            );
            let rest_arb: Vec<ModelArbField> = rest_fields
                .iter()
                .map(|f| {
                    field_arb_spec(
                        &f.ident,
                        &f.ty,
                        &f.resolved_ty,
                        f.constraint.as_ref(),
                        &plain_reserved,
                    )
                })
                .collect();
            let arb_allow = quote!(#allow_dep #field_allow);
            crate::parse_util::wrap_with_attrs(
                &arb_allow,
                emit_model_arbitrary(name, &first_arb, &rest_arb, is_composite),
            )
        }
        crate::ProptestControl::Never => TokenStream::new(),
        crate::ProptestControl::Manual => wrap_impls(emit.proptest.apply_manual_check(name)),
    };

    let mut arg_names: Vec<&Ident> = arg_idents.iter().collect();
    if !is_composite {
        arg_names.push(&max_errors_ident);
    }
    let arg_masks =
        if has_hidden_names { TokenStream::new() } else { crate::emit_local_masks(&arg_names) };

    let value_flags = emit.value_flags_body(false, None);
    let value_non_json_map_key =
        emit.value_non_json_map_key_body(crate::ValueNonJsonMapKey::Forbidden);
    let field_value_checks: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let allow_raw_carrier = matches!(
                f.constraint,
                Some(
                    FieldConstraint::DateRange(..)
                        | FieldConstraint::DateAtLeast(_)
                        | FieldConstraint::DateAtMost(_)
                )
            );
            let forbid_borrowed_schemars = matches!(
                f.constraint,
                Some(
                    FieldConstraint::Bytes(..)
                        | FieldConstraint::Chars(..)
                        | FieldConstraint::NonEmpty
                )
            );
            emit.emit_field_check(allow_raw_carrier, forbid_borrowed_schemars, &f.resolved_ty)
        })
        .collect();

    if is_composite {
        let verus_impl = emit_composite_model_verus(
            vis,
            name,
            &struct_attrs,
            &clean_fields,
            &field_idents,
            &raw_field_tys,
            &seal_ident,
            &into_parts_ret,
            &into_parts_body,
        );
        return Ok(quote! {
            #allow_dep
            const _: () = {
                #( #field_value_checks )*

                impl ::verin::__private::ValueSeal for #name {}

                impl ::verin::Value for #name {
                    #value_flags
                    #value_non_json_map_key
                }
            };

            ::verin::__verin_if_not_verus! {
                #(#struct_attrs)*
                #vis struct #name {
                    #(#clean_fields,)*
                    /// Private construction seal preventing derive bypasses.
                    #[doc(hidden)]
                    #seal_ident: ::verin::__private::ModelSeal,
                }

                #allow_dep
                const _: () = {
                    impl #name {
                        #(#getters)*

                        /// Consume the model and return its validated fields in declaration order.
                        #[inline]
                        #[must_use]
                        #field_allow
                        #vis fn into_parts(self) -> #into_parts_ret {
                            #into_parts_body
                        }
                    }

                    const _: () = {
                        #arg_masks

                        impl #name {
                            /// Infallible constructor for composite models whose fields
                            /// already carry their own domain invariants.
                            #[inline]
                            #[must_use]
                            #[allow(clippy::too_many_arguments)]
                            #field_allow
                            #vis const fn new(#(#arg_idents: #field_tys),*) -> Self {
                                Self {
                                    #(#field_idents: #arg_idents,)*
                                    #seal_ident: ::verin::__private::ModelSeal::new(),
                                }
                            }
                        }
                    };
                };
            }

            #verus_impl
            #serde_impls
            #schema_impls
            #arb_impls
        });
    }

    let inv_all_block = if inv_all_checks.is_empty() {
        quote! {}
    } else if all_checks.is_empty() {
        quote! { #(#inv_all_checks)* }
    } else {
        quote! {
            if ::verin::ValidationCollector::is_empty(&#collector_ident) {
                #(#inv_all_checks)*
            }
        }
    };

    let body_masks = crate::emit_local_masks(&[
        &collector_ident,
        &candidate_ident,
        &err_local,
        &report_local,
        &model_var,
    ]);
    let display_masks = crate::emit_local_masks(&[&f_var, &inner_var]);

    let (struct_and_core_impl, try_new_all_body) = if verus_eligible {
        let verus_impl = emit_model_verus(
            vis,
            name,
            &struct_attrs,
            &clean_fields,
            &field_idents,
            &raw_field_tys,
            &seal_ident,
            &err_name,
            &verus_field_checks,
            &verus_checks,
            &into_parts_ret,
            &into_parts_body,
        );
        let (plain_seal_ty, plain_seal_init) = if any_verus_spec {
            (
                quote! { ::verin::__private::CheckedModelSeal<(#(#field_tys,)*)> },
                quote! { ::verin::__private::CheckedModelSeal::new() },
            )
        } else {
            (
                quote! { ::verin::__private::ModelSeal },
                quote! { ::verin::__private::ModelSeal::new() },
            )
        };
        let core = quote! {
            ::verin::__verin_if_not_verus! {
                #(#struct_attrs)*
                #vis struct #name {
                    #(#clean_fields,)*
                    /// Private construction seal preventing derive bypasses.
                    #[doc(hidden)]
                    #type_allow
                    #seal_ident: #plain_seal_ty,
                }

                #checks_impl

                #allow_dep
                const _: () = {
                    impl #name {
                        #(#getters)*

                        /// Consume the model and return its validated fields in declaration order.
                        #[inline]
                        #[must_use]
                        #field_allow
                        #vis fn into_parts(self) -> #into_parts_ret {
                            #into_parts_body
                        }
                    }

                    const _: () = {
                        #arg_masks

                        impl #name {
                            /// Fail-fast constructor enforcing every field constraint and
                            /// cross-field invariant before constructing `Self`.
                            ///
                            /// # Errors
                            ///
                            /// Returns the first field or invariant error encountered.
                            #[inline]
                            #[allow(clippy::too_many_arguments)]
                            #field_allow
                            #vis fn try_new(#(#arg_idents: #field_tys),*) -> ::core::result::Result<Self, #err_name> {
                                #body_masks
                                #(#fast_checks)*
                                #(#inv_fast_checks)*
                                ::core::result::Result::Ok(Self {
                                    #(#field_idents: #arg_idents,)*
                                    #seal_ident: #plain_seal_init,
                                })
                            }
                        }
                    };
                };
            }

            #verus_impl
        };
        let all_body = quote! {
            #(#all_checks)*
            #inv_all_block
            match ::verin::ValidationCollector::into_report(#collector_ident) {
                ::core::option::Option::Some(#report_local) => ::core::result::Result::Err(#report_local),
                ::core::option::Option::None => {
                    ::core::result::Result::Ok(Self {
                        #(#field_idents: #arg_idents,)*
                        #seal_ident: #plain_seal_init,
                    })
                }
            }
        };
        (core, all_body)
    } else {
        let (seal_ty, seal_init) = if any_self_ref {
            (
                quote! { ::verin::__private::SelfRefModelSeal },
                quote! { ::verin::__private::SelfRefModelSeal::new() },
            )
        } else if any_exec_only {
            (
                quote! { ::verin::__private::CheckedModelSeal<(#(#field_tys,)*)> },
                quote! { ::verin::__private::CheckedModelSeal::new() },
            )
        } else {
            (
                quote! { ::verin::__private::ModelSeal },
                quote! { ::verin::__private::ModelSeal::new() },
            )
        };
        let try_new_body = if any_self_ref {
            quote! {
                #(#fast_checks)*
                ::verin::__private::validate_candidate(
                    Self {
                        #(#field_idents: #arg_idents,)*
                        #seal_ident: #seal_init,
                    },
                    #needs_drop_expr,
                    |#candidate_ident| {
                        #(#inv_fast_checks)*
                        ::core::result::Result::Ok(())
                    },
                )
            }
        } else {
            quote! {
                #(#fast_checks)*
                #(#inv_fast_checks)*
                ::core::result::Result::Ok(Self {
                    #(#field_idents: #arg_idents,)*
                    #seal_ident: #seal_init,
                })
            }
        };
        let opaque_verus =
            crate::verus_emit::emit_opaque_ex_type_spec(name, None, None, &allow_dep);
        let core = quote! {
            #(#struct_attrs)*
            #vis struct #name {
                #(#clean_fields,)*
                /// Private construction seal preventing derive bypasses.
                #[doc(hidden)]
                #type_allow
                #seal_ident: #seal_ty,
            }

            #opaque_verus

            #checks_impl

            #allow_dep
            const _: () = {
                impl #name {
                    #(#getters)*

                    /// Consume the model and return its validated fields in declaration order.
                    #[inline]
                    #[must_use]
                    #field_allow
                    #vis fn into_parts(self) -> #into_parts_ret {
                        #into_parts_body
                    }
                }

                const _: () = {
                    #arg_masks

                    impl #name {
                        /// Fail-fast constructor enforcing every field constraint and
                        /// cross-field invariant in declaration order.
                        ///
                        /// # Errors
                        ///
                        /// Returns the first field or invariant error encountered.
                        #[inline]
                        #[allow(clippy::too_many_arguments)]
                        #field_allow
                        #vis fn try_new(#(#arg_idents: #field_tys),*) -> ::core::result::Result<Self, #err_name> {
                            #body_masks
                            #try_new_body
                        }
                    }
                };
            };
        };
        let all_body = if !any_self_ref {
            quote! {
                #(#all_checks)*
                #inv_all_block
                match ::verin::ValidationCollector::into_report(#collector_ident) {
                    ::core::option::Option::Some(#report_local) => ::core::result::Result::Err(#report_local),
                    ::core::option::Option::None => {
                        ::core::result::Result::Ok(Self {
                            #(#field_idents: #arg_idents,)*
                            #seal_ident: #seal_init,
                        })
                    }
                }
            }
        } else if all_checks.is_empty() {
            quote! {
                ::verin::__private::validate_candidate(
                    Self {
                        #(#field_idents: #arg_idents,)*
                        #seal_ident: #seal_init,
                    },
                    #needs_drop_expr,
                    |#candidate_ident| {
                        #(#inv_all_checks)*
                        match ::verin::ValidationCollector::into_report(#collector_ident) {
                            ::core::option::Option::Some(#report_local) => ::core::result::Result::Err(#report_local),
                            ::core::option::Option::None => ::core::result::Result::Ok(()),
                        }
                    },
                )
            }
        } else {
            quote! {
                #(#all_checks)*
                if let ::core::option::Option::Some(#report_local) =
                    ::verin::ValidationCollector::into_report(#collector_ident)
                {
                    return ::core::result::Result::Err(#report_local);
                }
                let mut #collector_ident = ::verin::ValidationCollector::with_limit(#max_errors_ident);
                ::verin::__private::validate_candidate(
                    Self {
                        #(#field_idents: #arg_idents,)*
                        #seal_ident: #seal_init,
                    },
                    #needs_drop_expr,
                    |#candidate_ident| {
                        #(#inv_all_checks)*
                        match ::verin::ValidationCollector::into_report(#collector_ident) {
                            ::core::option::Option::Some(#report_local) => ::core::result::Result::Err(#report_local),
                            ::core::option::Option::None => ::core::result::Result::Ok(()),
                        }
                    },
                )
            }
        };
        (core, all_body)
    };

    let try_new_all_block = quote! {
        #allow_dep
        const _: () = {
            const _: () = {
                #arg_masks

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
                    #[allow(clippy::too_many_arguments)]
                    #vis fn try_new_all(
                        #(#arg_idents: #field_tys),*
                    ) -> ::core::result::Result<Self, ::verin::ValidationReport<#err_name>> {
                        Self::try_new_all_capped(::verin::DEFAULT_MAX_REPORT_ERRORS, #(#arg_idents),*)
                    }

                    /// Bounded multi-error constructor with an explicit error cap.
                    ///
                    /// # Errors
                    ///
                    /// Returns a [`verin::ValidationReport`] capped at `max_errors.max(1)`.
                    #[inline]
                    #[allow(clippy::too_many_arguments)]
                    #field_allow
                    #vis fn try_new_all_capped(
                        #max_errors_ident: ::core::primitive::usize,
                        #(#arg_idents: #field_tys),*
                    ) -> ::core::result::Result<Self, ::verin::ValidationReport<#err_name>> {
                        #body_masks
                        let mut #collector_ident = ::verin::ValidationCollector::with_limit(#max_errors_ident);
                        #try_new_all_body
                    }
                }
            };
        };
    };
    let try_new_all_impl = if verus_eligible {
        quote! { ::verin::__verin_if_not_verus! { #try_new_all_block } }
    } else {
        try_new_all_block
    };

    let (derive_clone, err_clone) = crate::verus_emit::error_clone(&err_name, verus_eligible);
    let err_enum_def = quote! {
        /// Domain validation error returned when constructing this model.
        #[::core::derive(::core::fmt::Debug, #derive_clone ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #(#err_variants)*
        }
    };

    Ok(quote! {
        #(#type_allow #gates)*

        #type_allow
        const _: () = {
            #( #field_value_checks )*
        };

        #type_allow
        #err_enum_def
        #err_clone

        #allow_dep
        const _: () = {
            #display_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #f_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        #(#display_arms)*
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            impl ::verin::__private::ValueSeal for #name {}

            impl ::verin::Value for #name {
                #value_flags
                #value_non_json_map_key
            }
        };

        #struct_and_core_impl

        #try_new_all_impl

        #serde_impls
        #schema_impls
        #arb_impls
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod scope_support {
    use std::collections::BTreeSet;

    use proc_macro2::{Delimiter, TokenStream, TokenTree};
    use quote::{ToTokens, format_ident, quote};

    /// Collect the set of generated item/type-param names visible at every
    /// `hidden` occurrence in `tokens` (skipping Verus-only groups and impl
    /// members, which require an explicit path). An item is visible in the
    /// whole group declaring it, while a type parameter stays visible until
    /// the end of its item.
    pub(crate) fn captures(
        tokens: TokenStream,
        outer: &BTreeSet<String>,
        members: bool,
        out: &mut Vec<BTreeSet<String>>,
    ) {
        let items: Vec<TokenTree> = tokens.into_iter().collect();
        let mut scope = outer.clone();
        for pair in items.windows(2) {
            let name = pair[1].to_string();
            let declares = match pair[0].to_string().as_str() {
                "type" | "trait" | "struct" | "enum" | "fn" | "const" | "mod" | "use" => {
                    !members
                        && !matches!(pair[1], TokenTree::Group(_))
                        && !matches!(name.as_str(), "Row" | "RowError" | "_" | "fn")
                }
                _ => false,
            };
            if declares {
                scope.insert(name);
            }
        }
        let mut local = scope.clone();
        let mut angle = false;
        let (mut verus, mut in_impl_header) = (false, false);
        for item in items {
            let next_angle = item.to_string() == "<";
            match item {
                TokenTree::Ident(ident) if angle && ident.to_string().starts_with("__Verin") => {
                    local.insert(ident.to_string());
                }
                TokenTree::Ident(ident) if ident == "hidden" => out.push(local.clone()),
                TokenTree::Ident(ident) if ident == "__verin_if_verus" => verus = true,
                TokenTree::Ident(ident) if ident == "impl" => in_impl_header = true,
                TokenTree::Punct(end) if end.as_char() == ';' => local.clone_from(&scope),
                TokenTree::Group(group) if !std::mem::take(&mut verus) => {
                    let is_brace = group.delimiter() == Delimiter::Brace;
                    captures(group.stream(), &local, is_brace && in_impl_header, out);
                    if is_brace {
                        local.clone_from(&scope);
                    }
                    in_impl_header &= !is_brace;
                }
                _ => {}
            }
            angle = next_angle;
        }
    }

    /// Expand a model whose fields use macro-expanded types across the given
    /// `shapes` and check mode, returning the generated-name capture set for
    /// every occurrence of `hidden`.
    pub(super) fn scopes(shapes: &[u8], check: u8) -> Vec<BTreeSet<String>> {
        let fields = shapes.iter().enumerate().map(|(idx, shape)| {
            let field = format_ident!("f{idx}");
            match shape {
                0 => quote!(#[allow(deprecated)] #field: hidden!()),
                1 => quote!(#[verin(1..=5)] #field: hidden!()),
                2 => quote!(#[verin(len(1..=3))] #field: Vec<hidden!()>),
                3 => quote!(#[verin(len_entries(1..=3))] #field: BTreeMap<u8, hidden!()>),
                4 => quote!(#[verin(non_empty)] #field: hidden!()),
                _ => quote!(#field: (hidden!(), [u8; hidden!()])),
            }
        });
        let check = match check {
            0 => TokenStream::new(),
            1 => quote!(#[verin::check(Bad, "bad", Self::ok)]),
            _ => quote!(#[verin::check(Bad, "bad", exec = Self::ok)]),
        };
        let item = quote!(#check pub struct Row { #(#fields,)* });
        let expanded = super::expand(&TokenStream::new(), item).unwrap();
        let mut out = Vec::new();
        captures(expanded.into_token_stream(), &BTreeSet::new(), false, &mut out);
        out
    }
}

#[cfg(test)]
mod test_support {
    use super::FieldConstraint;

    pub(super) fn summarize(fc: &FieldConstraint) -> String {
        match fc {
            FieldConstraint::DateRange(r) => format!("DateRange({},{})", r.min(), r.max()),
            FieldConstraint::DateAtLeast(a) => format!("DateAtLeast({a})"),
            FieldConstraint::DateAtMost(b) => format!("DateAtMost({b})"),
            FieldConstraint::LenItems(r) => format!("LenItems({},{})", r.min(), r.max()),
            FieldConstraint::LenEntries(r) => format!("LenEntries({},{})", r.min(), r.max()),
            FieldConstraint::Bytes(r) => format!("Bytes({},{})", r.min(), r.max()),
            FieldConstraint::Chars(r) => format!("Chars({},{})", r.min(), r.max()),
            FieldConstraint::NonEmpty => "NonEmpty".to_owned(),
            FieldConstraint::NumWithin(r) => format!("NumWithin({},{})", r.min(), r.max()),
            FieldConstraint::NumAtLeast(a) => format!("NumAtLeast({a})"),
            FieldConstraint::NumAtMost(b) => format!("NumAtMost({b})"),
        }
    }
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
                let mode_tag = |mode: &CheckMode| match mode {
                    CheckMode::SelfRef(_) => 0_u8,
                    CheckMode::FieldsExecOnly(_) => 1_u8,
                    CheckMode::FieldsWithSpec { .. } => 2_u8,
                };

                let self_ref: CheckSpec =
                    syn::parse2(quote!(BadOrder, "end before start", Self::valid)).unwrap();
                assert_eq!(self_ref.variant, "BadOrder");
                assert_eq!(mode_tag(&self_ref.mode), 0);

                let exec_only: CheckSpec =
                    syn::parse2(quote!(Empty, "start < end", exec = Self::check_span)).unwrap();
                assert_eq!(exec_only.variant, "Empty");
                assert_eq!(mode_tag(&exec_only.mode), 1);

                let verus_spec: CheckSpec = syn::parse2(quote!(
                    Empty,
                    "start < end",
                    exec = Self::check_span,
                    spec = Self::spec_span
                ))
                .unwrap();
                assert_eq!(verus_spec.variant, "Empty");
                assert_eq!(mode_tag(&verus_spec.mode), 2);
            }

            #[test]
            fn rejects_malformed_check_specs() {
                for bad in [
                    quote!(123, "msg", Self::ok),
                    quote!(V "msg", Self::ok),
                    quote!(V, 123, Self::ok),
                    quote!(V, "msg" Self::ok),
                    quote!(V, "msg", @),
                    quote!(V, "msg"junk, Self::ok),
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
            use super::super::super::test_support::summarize;

            #[test]
            fn distinguishes_invalid_days_from_dates_outside_carrier() {
                let leap = syn::parse_str::<FieldConstraint>("-0004-02-29..").unwrap();
                assert_eq!(summarize(&leap), "DateAtLeast(-1767)");
                for date in [
                    "-0004-02-29",
                    "0000-02-29",
                    "+0004-02-29",
                    "-0400-02-29",
                    "-262143-01-01",
                    "+262142-12-31",
                ] {
                    for bound in [format!("{date}.."), format!("..={date}")] {
                        syn::parse_str::<FieldConstraint>(&bound).unwrap();
                    }
                }
                for (date, expected) in [
                    ("-0100-02-29", "invalid Gregorian date `-0100-02-29`"),
                    ("2025-02-29", "invalid Gregorian date `2025-02-29`"),
                    ("+10001-02-29", "invalid Gregorian date `+10001-02-29`"),
                    ("-6000004-02-29", "date `-6000004-02-29` is outside chrono::NaiveDate range"),
                    ("-262144-12-31", "date `-262144-12-31` is outside chrono::NaiveDate range"),
                    ("+262143-01-01", "date `+262143-01-01` is outside chrono::NaiveDate range"),
                ] {
                    for bound in [format!("{date}.."), format!("..={date}")] {
                        let error = syn::parse_str::<FieldConstraint>(&bound).err().unwrap();
                        assert_eq!(error.to_string(), expected);
                    }
                }
            }

            #[test]
            fn parses_all_valid_field_constraints() {
                let parse = |ts| summarize(&syn::parse2::<FieldConstraint>(ts).unwrap());
                assert_eq!(parse(quote!(-5i8..=5i8)), "NumWithin(-5,5)");
                assert_eq!(parse(quote!(0000 - 01 - 01..=0001 - 01 - 01)), "DateRange(-365,1)");
                assert_eq!(parse(quote!(-0001 - 01 - 01..=+0001 - 01 - 01)), "DateRange(-730,1)");
                assert_eq!(parse(quote!(0001 - 02 - 28..=0400 - 02 - 29)), "DateRange(59,145791)");
                assert_eq!(
                    parse(quote!(1600 - 03 - 01..=1900 - 02 - 28)),
                    "DateRange(584083,693654)"
                );
                assert_eq!(
                    parse(quote!(1970 - 01 - 01..=2000 - 02 - 29)),
                    "DateRange(719163,730179)"
                );
                assert_eq!(
                    parse(quote!(2023 - 02 - 28..=2024 - 01 - 31)),
                    "DateRange(738579,738916)"
                );
                assert_eq!(
                    parse(quote!(2024 - 02 - 29..=2024 - 03 - 01)),
                    "DateRange(738945,738946)"
                );
                assert_eq!(
                    parse(quote!(2024 - 04 - 30..=2024 - 05 - 31)),
                    "DateRange(739006,739037)"
                );
                assert_eq!(
                    parse(quote!(2024 - 06 - 30..=2024 - 07 - 31)),
                    "DateRange(739067,739098)"
                );
                assert_eq!(
                    parse(quote!(2024 - 08 - 31..=2024 - 09 - 30)),
                    "DateRange(739129,739159)"
                );
                assert_eq!(
                    parse(quote!(2024 - 10 - 31..=2024 - 11 - 30)),
                    "DateRange(739190,739220)"
                );
                assert_eq!(
                    parse(quote!(2024 - 12 - 31..=2035 - 04 - 30)),
                    "DateRange(739251,743023)"
                );
                assert_eq!(
                    parse(quote!(2400 - 02 - 29..=9999 - 12 - 31)),
                    "DateRange(876276,3652059)"
                );
                assert_eq!(
                    parse(quote!(2025 - 01 - 01..=2025 - 01 - 01)),
                    "DateRange(739252,739252)"
                );
                assert_eq!(parse(quote!(2025 - 01 - 01..)), "DateAtLeast(739252)");
                assert_eq!(parse(quote!(..=2035 - 12 - 31)), "DateAtMost(743268)");
                assert_eq!(parse(quote!(-262143 - 01 - 01..=2025 - 01 - 01)), "DateAtMost(739252)");
                assert_eq!(
                    parse(quote!(2025 - 01 - 01..=+262142 - 12 - 31)),
                    "DateAtLeast(739252)"
                );
                assert_eq!(
                    parse(quote!(-262143 - 01 - 01..=+262142 - 12 - 31)),
                    format!(
                        "DateRange({},{})",
                        verin_core::NAIVE_DATE_MIN_CE_DAYS,
                        verin_core::NAIVE_DATE_MAX_CE_DAYS
                    )
                );
                assert_eq!(parse(quote!(len(1..=3))), "LenItems(1,3)");
                assert_eq!(parse(quote!(len_entries(0..=8))), "LenEntries(0,8)");
                assert_eq!(parse(quote!(bytes(1..=16))), "Bytes(1,16)");
                assert_eq!(parse(quote!(chars(2..=17))), "Chars(2,17)");
                assert_eq!(parse(quote!(non_empty)), "NonEmpty");
                assert_eq!(parse(quote!(-5..=5)), "NumWithin(-5,5)");
                assert_eq!(parse(quote!(1..=5)), "NumWithin(1,5)");
                assert_eq!(parse(quote!(1..)), "NumAtLeast(1)");
                assert_eq!(parse(quote!(-7..)), "NumAtLeast(-7)");
                assert_eq!(parse(quote!(..=10)), "NumAtMost(10)");
                assert_eq!(parse(quote!(..=-5)), "NumAtMost(-5)");

                let g_neg = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(-5),
                ));
                let g_pos = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(5),
                ));
                assert_eq!(parse(quote!(#g_neg..=#g_pos)), "NumWithin(-5,5)");
                let g_bad = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(1 + 2),
                ));
                assert!(syn::parse2::<FieldConstraint>(quote!(..=#g_bad)).is_err());
                assert!(syn::parse2::<FieldConstraint>(quote!(..=(5))).is_err());
            }

            #[test]
            fn accepts_one_trailing_comma() {
                for rule in [
                    quote!(1..=3),
                    quote!(1..),
                    quote!(..=3),
                    quote!(2025 - 01 - 01..=2025 - 01 - 02),
                    quote!(2025 - 01 - 01..),
                    quote!(..=2025 - 01 - 01),
                    quote!(non_empty),
                    quote!(chars(1..=3)),
                    quote!(bytes(1..=3)),
                    quote!(len(1..=3)),
                    quote!(len_entries(1..=3)),
                ] {
                    let parse = |ts| syn::parse2::<FieldConstraint>(ts).map(|c| summarize(&c));
                    let plain = parse(rule.clone()).unwrap();
                    assert_eq!(parse(quote!(#rule,)).unwrap(), plain);
                    for bad in [quote!(#rule,,), quote!(#rule, 1)] {
                        let error = parse(bad).err().unwrap().to_string();
                        assert!(error.contains("unexpected trailing tokens"), "{error}");
                    }
                }
            }

            #[test]
            fn rejects_integer_bound_suffix_overflow_and_negated_unsigned() {
                for (bad, expected_msg) in [
                    (quote!(300u8..=400), "overflows"),
                    (quote!(-1u8..=5), "unary `-`"),
                    (quote!(-0usize..=5), "unary `-`"),
                    (quote!(9999999999999999999999999999999999999999..=1), "number too large"),
                ] {
                    let err = syn::parse2::<FieldConstraint>(bad).err().unwrap();
                    assert!(
                        err.to_string().contains(expected_msg),
                        "expected `{expected_msg}` in `{err}`"
                    );
                }
            }

            #[test]
            fn rejects_domain_only_inline_field_constraints() {
                for (bad, expected_msg) in [
                    (
                        quote!(http_url),
                        "`http_url` is a `#[verin::domain(...)]` clause and is not supported inline",
                    ),
                    (
                        quote!(uuid_v1),
                        "`uuid_v1` is a `#[verin::domain(...)]` clause and is not supported inline",
                    ),
                    (
                        quote!(uuid_v4),
                        "`uuid_v4` is a `#[verin::domain(...)]` clause and is not supported inline",
                    ),
                    (
                        quote!(widens_to(Wide)),
                        "`widens_to` is a `#[verin::domain(...)]` clause and is not supported inline",
                    ),
                    (
                        quote!(finite),
                        "`finite` is a `#[verin::domain(...)]` clause and is not supported inline",
                    ),
                    (
                        quote!(0.00..=9.99, max_scale = 2),
                        "float and `Decimal` ranges are not supported inline",
                    ),
                    (quote!(0..=1.5), "float and `Decimal` ranges are not supported inline"),
                    (quote!(..=1.5), "float and `Decimal` ranges are not supported inline"),
                    (quote!(250ms..=30s), "`Duration` ranges are not supported inline"),
                    (quote!(0..=30s), "`Duration` ranges are not supported inline"),
                    (quote!(..=30s), "`Duration` ranges are not supported inline"),
                    (
                        quote!(len(1..=5), distinct),
                        "unexpected trailing tokens in `#[verin(...)]` field constraint",
                    ),
                ] {
                    let err = syn::parse2::<FieldConstraint>(bad).err().unwrap();
                    assert!(
                        err.to_string().contains(expected_msg),
                        "expected `{expected_msg}` in `{err}`"
                    );
                }

                for (attr, field_ty, expected_msg) in [
                    (quote!(0..=300), quote!(u8), "exceeds carrier maximum 255"),
                    (quote!(300..), quote!(u8), "exceeds carrier maximum 255"),
                    (quote!(..=-1), quote!(u8), "is below carrier minimum 0"),
                    (quote!(0..=5), quote!(core::num::NonZeroU8), "is below carrier minimum 1"),
                    (quote!(1..=9), quote!(String), "use `chars(...)`"),
                    (quote!(1..), quote!(String), "use `chars(...)`"),
                    (quote!(..=9), quote!(String), "use `chars(...)`"),
                    (quote!(len(1..=2)), quote!(BTreeMap<String, u8>), "use `len_entries(...)`"),
                    (quote!(len_entries(1..=2)), quote!(Vec<u8>), "use `len(...)`"),
                    (quote!(chars(1..=2)), quote!(u8), "require a string carrier"),
                    (quote!(0..=9), quote!(f64), "floating-point model fields"),
                    (quote!(0..=9), quote!(rust_decimal::Decimal), "for `Decimal` ranges"),
                    (
                        quote!(2025 - 01 - 01..=2035 - 12 - 31),
                        quote!(String),
                        "`chrono::NaiveDate`",
                    ),
                ] {
                    let item = quote!(struct M { #[verin(#attr)] x: #field_ty });
                    let err = super::super::super::expand(&quote!(), item).unwrap_err().to_string();
                    assert!(err.contains(expected_msg), "expected `{expected_msg}` in `{err}`");
                }
            }

            #[test]
            fn rejects_all_invalid_field_constraints() {
                let off = quote!(#[cfg(any())]);
                for (bad, expected_msg) in [
                    (quote!(bogus), "unrecognized `#[verin(...)]` field constraint `bogus`"),
                    (quote!(chars(1..=#off 4)), "attributes are not supported on a literal"),
                    (quote!(non_empty extra), "unexpected trailing tokens"),
                    (quote!(1..=5 extra), "unexpected trailing tokens"),
                    (quote!(..=10 extra), "unexpected trailing tokens"),
                    (quote!(2025 - 01 - 01..=2025 - 01 - 02 extra), "unexpected trailing tokens"),
                    (quote!(..=2025 - 01 - 01 extra), "unexpected trailing tokens"),
                    (
                        quote!(300000 - 01 - 01..=300001 - 01 - 01),
                        "outside chrono::NaiveDate range",
                    ),
                    (quote!(..=300000 - 01 - 01), "outside chrono::NaiveDate range"),
                    (quote!(-999999999999 - 01 - 01..), "invalid date year"),
                    (quote!(..=1 + 2), "unexpected trailing tokens"),
                    (quote!(..=2025 - x), "unexpected trailing tokens"),
                    (quote!(1 + 2), "expected `..=` or `..` after numeric bound"),
                    (quote!(2025 - x), "expected `..=` or `..` after numeric bound"),
                    (quote!(1), "expected `..=` or `..` after numeric bound"),
                    (quote!(1..10), "use inclusive `..=` numeric ranges"),
                    (quote!(10..=1), "numeric range minimum must be <= maximum"),
                    (quote!(2025 - 01 - 01), "expected `..=` or `..` after date literal"),
                    (quote!(2025 - 01 - 01..2026 - 01 - 01), "use inclusive `..=` date ranges"),
                    (
                        quote!(2026 - 01 - 01..=2025 - 01 - 01),
                        "date range minimum must be less than or equal to maximum",
                    ),
                    (quote!(2025 - 01 - 00..=2025 - 01 - 02), "invalid Gregorian date"),
                    (quote!(2025 - 00 - 01..=2025 - 01 - 02), "invalid Gregorian date"),
                    (quote!(2025 - 13 - 01..=2026 - 01 - 01), "invalid Gregorian date"),
                    (quote!(1900 - 02 - 29..=2000 - 01 - 01), "invalid Gregorian date"),
                    (quote!(2023 - 02 - 29..=2024 - 01 - 01), "invalid Gregorian date"),
                    (quote!(2024 - 02 - 30..=2024 - 03 - 01), "invalid Gregorian date"),
                    (quote!(2000 - 02 - 30..=2000 - 03 - 01), "invalid Gregorian date"),
                    (quote!(2024 - 01 - 32..=2024 - 02 - 01), "invalid Gregorian date"),
                    (quote!(2024 - 03 - 32..), "invalid Gregorian date"),
                    (quote!(2024 - 04 - 31..), "invalid Gregorian date"),
                    (quote!(2024 - 05 - 32..), "invalid Gregorian date"),
                    (quote!(2024 - 06 - 31..), "invalid Gregorian date"),
                    (quote!(2024 - 07 - 32..), "invalid Gregorian date"),
                    (quote!(2024 - 08 - 32..), "invalid Gregorian date"),
                    (quote!(2024 - 09 - 31..), "invalid Gregorian date"),
                    (quote!(2024 - 10 - 32..), "invalid Gregorian date"),
                    (quote!(2024 - 11 - 31..), "invalid Gregorian date"),
                    (quote!(2024 - 12 - 32..), "invalid Gregorian date"),
                    (quote!(2025 - 02 - 29..=2026 - 01 - 01), "invalid Gregorian date"),
                    (quote!(2025 - 01 - 01..=2025 - 01 - 99), "invalid Gregorian date"),
                    (
                        quote!(6000000 - 01 - 01..=6000000 - 01 - 02),
                        "outside chrono::NaiveDate range",
                    ),
                    (
                        quote!(-6000000 - 01 - 01..=-6000000 - 01 - 01),
                        "outside chrono::NaiveDate range",
                    ),
                    (
                        quote!(999999999 - 01 - 01..=999999999 - 01 - 02),
                        "outside chrono::NaiveDate range",
                    ),
                    (quote!(999999999 - 02 - 29..=999999999 - 03 - 01), "invalid Gregorian date"),
                    (quote!(..=2025 - 02 - 29), "invalid Gregorian date"),
                    (quote!(2025 - 02 - 29..), "invalid Gregorian date"),
                    (quote!(2025 - 01 - 01..=2025 - 99 - 01), "invalid Gregorian date"),
                    (quote!(2025foo - 01 - 01..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(2025 - 01foo - 01..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(2025 - 01 - 01foo..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(2025u8 - 01 - 01..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(2025 - 01u8 - 01..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(2025 - 01 - 01u8..=2026 - 01 - 01), "unexpected literal suffix"),
                    (quote!(-8s..=4), "unexpected literal suffix"),
                    (quote!(1foo..=4), "unexpected literal suffix"),
                ] {
                    let err = syn::parse2::<FieldConstraint>(bad).err().unwrap();
                    assert!(
                        err.to_string().contains(expected_msg),
                        "expected `{expected_msg}` in `{err}`"
                    );
                }

                for bad in [
                    quote!(len("x")),
                    quote!(len_entries("x")),
                    quote!(bytes("x")),
                    quote!(chars("x")),
                    quote!(2025 - 01 - 01..="x"),
                    quote!(9999999999999999999999999999999 - 01 - 01..=2026 - 01 - 01),
                    quote!(2025 - 01 - 01..=2026 + 01 - 01),
                    quote!(2025 - 01 - 01..=2026 - x - 01),
                    quote!(2025 - 9999999999999999999999999 - 01..=2026 - 01 - 01),
                    quote!(2025 - 01 + 01..=2026 - 01 - 01),
                    quote!(2025 - 01 - x..=2026 - 01 - 01),
                    quote!(2025 - 01 - 9999999999999999999999999..=2026 - 01 - 01),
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

    mod has_macro_call {
        use quote::quote;

        use super::super::has_macro_call;

        #[test]
        fn detects_calls_at_any_depth_and_ignores_operators() {
            let forwarded_path =
                proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(a::b));
            for call in [
                quote!(hidden!()),
                quote!(a::b![u8]),
                quote!(#forwarded_path!(u8)),
                quote!(Vec<(u8, hidden!())>),
                quote!([u8; { 1 + hidden! {} }]),
            ] {
                assert!(has_macro_call(call.clone()), "{call}");
            }
            for non_call in [
                quote!(u8),
                quote!(Vec<(u8, [u8; 2])>),
                quote!(fn(u8) -> !),
                quote!([u8; !0usize & 2]),
                quote!([u8; !(0usize) & 2]),
                quote!([u8; if A != (B) { 2 } else { 3 }]),
                quote!([u8; if !(A) { 2 } else { 3 }]),
                quote!([u8; 4 - !(A)]),
                quote!(
                    [u8; {
                        {}
                        !(0usize) & 2
                    }]
                ),
            ] {
                assert!(!has_macro_call(non_call.clone()), "{non_call}");
            }
        }
    }

    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn keeps_self_outside_import_scope() {
            for item in [
                quote!(
                    use other::LIMIT as Tag;
                ),
                quote!(
                    use other::{LIMIT as r#Tag};
                ),
                quote!(
                    use other::Tag;
                ),
            ] {
                let out = expand(
                    &quote!(),
                    quote! {
                        struct Tag { x: [u8; { #item Self::MIN + Tag }] }
                    },
                )
                .unwrap()
                .to_string();
                let block = quote!({ type __VerinOwner = Tag; { #item __VerinOwner::MIN + Tag } });
                assert!(out.contains(&block.to_string()));
                let checks = expand(&quote!(), quote! {
                    #[verin::check(Bad, "bad", exec = { #item Self::valid }, spec = { #item Self::spec_valid })]
                    struct Tag { x: u8 }
                }).unwrap().to_string();
                for method in [quote!(valid), quote!(spec_valid)] {
                    let preserved = quote!({ #item Self::#method });
                    assert!(checks.contains(&preserved.to_string()));
                    assert!(!checks.contains(&quote!({ #item Tag::#method }).to_string()));
                }
            }
        }

        #[test]
        fn preserves_native_self_in_spec_callback_beside_local_items() {
            for local in [quote!(Packet), quote!(Other)] {
                let out = expand(
                    &quote!(),
                    quote! {
                        #[verin::check(Bad, "bad", exec = Self::valid, spec = {
                            struct #local;
                            Self::valid_spec
                        })]
                        struct Packet { x: u8 }
                    },
                )
                .unwrap()
                .to_string();
                assert!(out.contains("Self :: valid_spec"), "{out}");
                assert!(!out.contains("Packet :: valid_spec"), "{out}");
            }
        }

        #[test]
        fn witnesses_attributes_before_removed_clone() {
            for field in [quote!(n: u8), quote!(#[verin(1..=2)] n: u8)] {
                let model = |attrs| expand(&quote!(), quote!(#attrs struct M { #field })).unwrap();
                let before = model(quote!(#[other::change] #[derive(Clone)])).to_string();
                let after = model(quote!(#[derive(Clone)] #[other::change])).to_string();
                let check = quote!(#[other::change] __verin_field: ()).to_string();
                assert!(before.contains(&check));
                assert!(!after.contains(&check));
                assert!(after.contains("__VerinCloneWitness"));
            }
        }

        #[test]
        fn refuses_self_beside_item_hiding_model() {
            let hidden = quote!({
                struct Packet;
                Self::valid
            });
            let error = expand(
                &quote!(),
                quote!(
                    struct Packet {
                        x: [u8; #hidden],
                    }
                ),
            )
            .unwrap_err();
            assert!(error.to_string().contains("hides the type of this name"));
            // Check callbacks run directly inside `impl ModelCheck<_, _> for Packet`,
            // so `Self` stays bound to `Packet` even beside a local item named `Packet`.
            for item in [
                quote!(
                    #[verin::check(Bad, "bad", exec = #hidden)]
                    struct Packet {
                        x: u8,
                    }
                ),
                quote!(
                    #[verin::check(Bad, "bad", exec = #hidden, spec = Self::valid_spec)]
                    struct Packet {
                        x: u8,
                    }
                ),
            ] {
                let out = expand(&quote!(), item).unwrap().to_string();
                assert!(out.contains("Self :: valid"), "{out}");
            }
        }

        #[test]
        fn checks_value_bound_on_every_field() {
            for check in [quote!(), quote!(#[verin::check(Bad, "bad", Self::valid)])] {
                let out = expand(
                    &quote!(),
                    quote! {
                        #check
                        struct Triple { first: A, middle: B, last: C }
                    },
                )
                .unwrap()
                .to_string();
                for ty in [quote!(A), quote!(B), quote!(C)] {
                    let raw = quote!(let () = <() as ::verin::__private::NoRawBoundaryCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_RAW_CARRIER }>>::CHECK;);
                    let owned = quote!(let () = <() as ::verin::__private::OwnedBoundaryCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_BORROWED }>>::CHECK;);
                    let proptest = quote!(let () = <() as ::verin::__private::FieldSupportsProptest<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_PROPTEST }>>::CHECK;);
                    let serde = quote!(let () = <() as ::verin::__private::FieldSupportsSerde<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SERDE }>>::CHECK;);
                    let lossy_option = quote!(let () = <() as ::verin::__private::NoLossyOptionWire<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_LOSSY_OPTION }>>::CHECK;);
                    let map_key = quote!(let () = <() as ::verin::__private::JsonMapKeyCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NON_JSON_MAP_KEY }>>::CHECK;);
                    let schemars = quote!(let () = <() as ::verin::__private::FieldSupportsSchemars<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SCHEMARS }>>::CHECK;);
                    assert!(out.contains(&raw.to_string()));
                    assert!(out.contains(&owned.to_string()));
                    assert!(out.contains(&proptest.to_string()));
                    assert!(out.contains(&serde.to_string()));
                    assert!(out.contains(&lossy_option.to_string()));
                    assert!(out.contains(&map_key.to_string()));
                    assert!(out.contains(&schemars.to_string()));
                }
            }
            for constraint in [quote!(chars(1..=2)), quote!(bytes(1..=2)), quote!(non_empty)] {
                let out = expand(
                    &quote!(no_proptest, no_serde),
                    quote! {
                        struct InlineStr {
                            #[verin(#constraint)]
                            label: &'static str,
                        }
                    },
                )
                .unwrap()
                .to_string();
                let expected = quote!(
                    let () = <() as ::verin::__private::FieldSupportsSchemars<
                        &'static str,
                        {
                            <&'static str as ::verin::Value>::__VERIN_BOUNDARY_FLAGS
                                & (::verin::__private::VALUE_FLAG_NO_SCHEMARS
                                    | ::verin::__private::VALUE_FLAG_BORROWED)
                        }
                    >>::CHECK;
                );
                assert!(out.contains(&expected.to_string()), "{out}");
            }
        }

        #[test]
        fn bounds_verified_model_clone_by_clone_eq_law_of_each_map_key() {
            const LAW: &str = ":: verin :: __private :: __verus_internal :: VerusCloneEq";
            let out = expand(
                &quote!(),
                quote! {
                    #[derive(Clone)]
                    pub struct Item {
                        #[verin(len_entries(1..=4))]
                        first: BTreeMap<u64, u8>,
                        #[verin(len_entries(1..=4))]
                        second: BTreeMap<u32, u8>,
                        #[verin(len(1..=4))]
                        list: Vec<u16>,
                    }
                },
            )
            .unwrap()
            .to_string();
            let (_, clone) = out.split_once("Clone for Item where ").unwrap();
            let (bounds, _) = clone.split_once('{').unwrap();
            assert!(bounds.contains(&format!("> u64 : {LAW}")));
            assert!(bounds.contains(&format!("> u32 : {LAW}")));
            let steps = format!(
                "< u64 as {LAW} > :: lemma_clone_eq () ; < u32 as {LAW} > :: lemma_clone_eq () ;"
            );
            assert!(out.contains(&steps));
            assert_eq!(out.matches(LAW).count(), 4);
        }

        #[test]
        fn emits_cardinality_guard_for_positive_min_len_entries_only() {
            let positive = expand(
                &quote!(),
                quote! {
                    pub struct Positive {
                        #[verin(len_entries(1..=4))]
                        entries: BTreeMap<bool, u8>,
                    }
                },
            )
            .unwrap()
            .to_string();
            assert!(positive.contains("DistinctMinWithinCardinality"));

            let zero = expand(
                &quote!(),
                quote! {
                    pub struct ZeroMin {
                        #[verin(len_entries(0..=4))]
                        entries: BTreeMap<bool, u8>,
                    }
                },
            )
            .unwrap()
            .to_string();
            assert!(!zero.contains("DistinctMinWithinCardinality"));
        }

        #[test]
        fn emits_int_suffix_carrier_guard_for_suffixed_numeric_field() {
            let out = expand(
                &quote!(no_proptest),
                quote! {
                    pub struct Suffixed {
                        #[verin(1u8..=5u8)]
                        count: u8,
                    }
                },
            )
            .unwrap()
            .to_string();
            assert!(
                out.contains("assert_int_suffix_carrier :: < u8 , :: core :: primitive :: u8"),
                "{out}"
            );
        }

        #[test]
        fn preserves_caller_lints_on_model_field_types() {
            let out = expand(
                &quote!(no_proptest),
                quote! {
                    #[cfg_attr(item, allow(deprecated))]
                    pub struct Record {
                        #[cfg_attr(field, cfg_attr(inner, expect(deprecated, dead_code)))]
                        old: Old,
                        #[verin(1..=3)]
                        live: u8,
                    }
                },
            )
            .unwrap()
            .to_string();
            let item = "# [cfg_attr (item , allow (deprecated))]";
            let field = "# [cfg_attr (field , cfg_attr (inner , allow (deprecated)))]";
            assert!(out.contains(&format!(
                "{item} {field} const _ : () = {{ let () = < () as :: verin :: __private :: NoRawBoundaryCarrier < Old"
            )));
            assert!(!out.contains("# [allow (deprecated)]"));
        }

        #[test]
        fn emits_manual_proptest_check() {
            let out = expand(
                &quote!(manual_proptest),
                quote! {
                    pub struct Record {
                        #[verin(1..=3)]
                        n: u8,
                    }
                },
            )
            .unwrap()
            .to_string();
            assert!(out.contains("__verin_if_proptest"));
            assert!(out.contains("Arbitrary"));
        }

        #[test]
        fn preserves_nested_deprecation_only() {
            let out = expand(
                &quote!(no_proptest),
                quote! {
                    pub struct Record {
                        #[cfg_attr(any(), allow(dead_code), cfg_attr(feature = "legacy", deprecated(note = "old")))]
                        #[verin(1..=3)]
                        old: u8,
                    }
                },
            )
            .unwrap()
            .to_string();
            assert!(out.contains(
                "# [cfg_attr (any () , cfg_attr (feature = \"legacy\" , allow (deprecated)))]"
            ));
            assert!(!out.contains("# [allow (deprecated)]"));
            assert_eq!(
                out.matches(
                    "# [cfg_attr (any () , cfg_attr (feature = \"legacy\" , deprecated (note = \"old\")))]"
                )
                .count(),
                2
            );
        }

        #[test]
        fn scope_scanner_detects_imported_aliases() {
            let code = quote!({
                use Other as Alias;
                const _: () = { hidden!() };
            });
            let mut scopes = Vec::new();

            super::super::scope_support::captures(code, &[].into(), false, &mut scopes);

            assert_eq!(scopes, [["Other".to_owned()].into()]);
        }

        #[test]
        fn no_generated_name_is_in_scope_of_macro_field_type() {
            for check in 0..3 {
                let scopes = super::super::scope_support::scopes(&[0, 1, 2, 3, 4, 5], check);

                assert!(scopes.len() > 12);
                assert!(scopes.iter().all(std::collections::BTreeSet::is_empty), "{scopes:?}");
            }
        }

        /// Keep two call sites per check so crates denying `clippy::single_call_fn`
        /// do not reject check-only helper methods.
        #[test]
        fn invokes_check_callback_twice_and_isolates_field_allowances() {
            let allowed = expand(
                &quote!(),
                quote! {
                    #[verin::check(Bad, "bad", exec = Self::ok)]
                    pub struct Row { #[allow(deprecated)] a: Old, b: u8 }
                },
            )
            .unwrap()
            .to_string();
            assert_eq!(
                allowed
                    .matches("# [allow (deprecated)] impl :: verin :: __private :: ModelCheck")
                    .count(),
                2
            );
            assert!(allowed.contains(
                "} impl :: verin :: __private :: ModelCheck < & Self , 0usize > for Row"
            ));
            let fields = quote!(
                pub struct Row {
                    a: hidden!(),
                }
            );
            let whole = expand(&quote!(), quote!(#[verin::check(Bad, "bad", Self::ok)] #fields));
            let parts =
                expand(&quote!(), quote!(#[verin::check(Bad, "bad", exec = Self::ok)] #fields));

            assert_eq!(
                whole.unwrap().to_string().matches("(Self :: ok) (__verin_check_input)").count(),
                2
            );
            assert_eq!(
                parts
                    .unwrap()
                    .to_string()
                    .matches("(Self :: ok) (__verin_check_input . 0)")
                    .count(),
                2
            );
        }

        #[test]
        #[allow(clippy::too_many_lines)]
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
                        _foo__bar: NaiveDate,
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
                        #[verin(0..=100)]
                        pct: u8,
                        #[verin(1..=255)]
                        ch: u8,
                        /// Plain field without inline attr.
                        plain: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            for expected in [
                "# [foo :: check]",
                "# [verin :: other]",
                "pub enum MultiError",
                "StartDate (:: verin :: RangeError < NaiveDate >)",
                "FooBar (:: verin :: BelowMin < NaiveDate >)",
                "C (:: verin :: AboveMax < NaiveDate >)",
                "D (:: verin :: LenError)",
                "E (:: verin :: LenError)",
                "F (:: verin :: ByteLenError)",
                "G (:: verin :: CharLenError)",
                "H (:: verin :: EmptyError)",
                "I (:: verin :: RangeError < i8 >)",
                "J (:: verin :: BelowMin < u8 >)",
                "K (:: verin :: AboveMax < u8 >)",
                "Pct (:: verin :: AboveMax < u8 >)",
                "Ch (:: verin :: BelowMin < u8 >)",
                "MIN_I128 == 0i128",
                "MAX_I128 == 255i128",
                "BadOrder ,",
                "Self :: BadOrder => :: core :: fmt :: Formatter :: write_str (__verin_fmt , \"end before start\")",
                ":: verin :: DateInRange < 738945i32 , 743023i32 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: DateRangeGate < 738945i32 , 743023i32 >> ()",
                ":: verin :: DateAtLeast < 739252i32 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: DateBoundGate < 739252i32 >> ()",
                ":: verin :: DateAtMost < 743268i32 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: DateBoundGate < 743268i32 >> ()",
                ":: verin :: LenItems < 1usize , 3usize >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 1usize , 3usize >> ()",
                ":: verin :: LenEntries < 0usize , 8usize >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 0usize , 8usize >> ()",
                ":: verin :: StrRule < :: verin :: LenBytes < 1usize , 16usize >>",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 1usize , 16usize >> ()",
                ":: verin :: StrRule < :: verin :: LenChars < 1usize , 16usize >>",
                ":: verin :: StrRule < :: verin :: NonEmpty >",
                ":: verin :: Within < - 5i128 , 5i128 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: WithinGate < i8 , - 5i128 , 5i128 >> ()",
                ":: verin :: AtLeast < 1i128 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: AtLeastGate < u8 , 1i128 >> ()",
                ":: verin :: AtMost < 10i128 >",
                ":: verin :: __private :: force_gate :: < :: verin :: __private :: AtMostGate < u8 , 10i128 >> ()",
                "pub fn try_new",
                "pub fn try_new_all",
                "pub fn try_new_all_capped",
                "pub const fn start_date (& self) -> & NaiveDate { & self . start_date }",
                "pub fn into_parts (self) -> (NaiveDate , NaiveDate , NaiveDate , Vec < u8 > , BTreeMap < u8 , u8 > , String , String , String , i8 , u8 , u8 , u8 , u8 , u8) { (self . start_date , self . _foo__bar , self . c , self . d , self . e , self . f , self . g , self . h , self . i , self . j , self . k , self . pct , self . ch , self . plain) }",
                "(Self :: valid) (__verin_check_args)",
                "if ! < Self as :: verin :: __private :: ModelCheck < & Self , 0usize >> :: holds (__verin_candidate)",
                "if let :: core :: option :: Option :: Some (__verin_report) = :: verin :: ValidationCollector :: into_report (__verin_collector)",
                "impl :: verin :: Value for Multi",
            ] {
                assert!(multi.contains(expected), "missing `{expected}` in:\n{multi}");
            }
            let ext_date = expand(
                &quote!(),
                quote!(
                    pub struct ExtDate {
                        #[verin(2025-01-01..=10000-01-01)]
                        d: NaiveDate,
                        #[verin(0..=255)]
                        full: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(ext_date.contains("DateInRange"));
            assert!(ext_date.contains("Full (:: verin :: RangeError < u8 >)"));
            #[cfg(feature = "schemars")]
            assert!(ext_date.contains("extended_date_field_schemars"));
            let check_only = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Ok, "must hold", Self::ok)]
                    #[derive(Debug, PartialEq, Eq)]
                    pub struct CheckOnly {
                        x: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(check_only.contains("validate_candidate"));
            assert!(check_only.contains("SelfRefModelSeal"));

            let self_ref_clone_err = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Ok, "must hold", Self::ok)]
                    #[derive(Debug, Clone)]
                    pub struct SelfRefClone {
                        x: u8,
                    }
                ),
            )
            .unwrap_err()
            .to_string();
            assert!(self_ref_clone_err.contains("`#[derive(Clone)]`"));
            assert!(self_ref_clone_err.contains("exec = Self::check_fn"));

            let self_ref_copy_err = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Ok, "must hold", Self::ok)]
                    #[cfg_attr(all(), derive(core::marker::Copy))]
                    pub struct SelfRefCopy {
                        x: u8,
                    }
                ),
            )
            .unwrap_err()
            .to_string();
            assert!(self_ref_copy_err.contains("`#[derive(Copy)]`"));
            assert!(self_ref_copy_err.contains("exec = Self::check_fn"));

            for opt_ty in [
                quote!(Option<u8>),
                quote!(core::option::Option<u8>),
                quote!(std::option::Option<String>),
                quote!(::core::option::Option<u8>),
                quote!(::std::option::Option<String>),
            ] {
                let err = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct OptField {
                            #[verin(0..=5)]
                            val: #opt_ty,
                        }
                    ),
                )
                .unwrap_err()
                .to_string();
                assert!(err.contains(
                    "inline `#[verin(...)]` constraints are not supported on `Option<T>` fields"
                ));
            }
            for non_opt_ty in [
                quote!([u8; 2]),
                quote!(<u8 as Copy>::Item),
                quote!(Option),
                quote!(::Option<u8>),
                quote!(other::option::Option<u8>),
                quote!(core::other::Option<u8>),
                quote!(core::option::Other<u8>),
                quote!(core::option::Option::Extra),
                quote!(u8),
            ] {
                let ty: syn::Type = syn::parse2(non_opt_ty).unwrap();
                assert!(!super::super::is_option_type(&ty));
            }

            let exec_only = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Order, "lo <= hi", exec = Self::ordered)]
                    pub struct ExecOnly {
                        #[verin(1..=10)]
                        lo: u8,
                        #[verin(1..=10)]
                        hi: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(exec_only.contains("CheckedModelSeal"));
            assert!(
                exec_only.contains(
                    "(Self :: ordered) (__verin_check_args . 0 , __verin_check_args . 1)"
                )
            );
            assert!(exec_only.contains(
                "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 , & __verin_arg_1 ,))"
            ));
            assert!(!exec_only.contains("validate_candidate"));
            assert!(!exec_only.contains("__verin_if_not_verus"));

            let mixed_checks = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Order, "lo <= hi", exec = Self::ordered)]
                    #[verin::check(SelfOk, "self ok", Self::ok)]
                    pub struct MixedChecks {
                        lo: u8,
                        hi: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(mixed_checks.contains("SelfRefModelSeal"));
            assert!(mixed_checks.contains("validate_candidate"));
            assert!(
                mixed_checks.contains(
                    "(Self :: ordered) (__verin_check_args . 0 , __verin_check_args . 1)"
                )
            );
            assert!(mixed_checks.contains(
                "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_candidate . lo , & __verin_candidate . hi ,))"
            ));
            assert!(mixed_checks.contains("(Self :: ok) (__verin_check_args)"));
            assert!(
                mixed_checks
                    .contains("if ! < Self as :: verin :: __private :: ModelCheck < & Self , 1usize >> :: holds (__verin_candidate)")
            );
            assert!(ext_date.contains("ModelSeal"));
            assert!(!multi.contains("const _ : () = { } ;"));
            assert!(!multi.contains("__verin_if_not_verus"));
            #[cfg(feature = "proptest")]
            {
                assert!(multi.contains("Arbitrary"));
                assert!(multi.contains("date_range_strategy"));
                assert!(multi.contains("field_bounded_vec"));
                assert!(multi.contains("bounded_map_strategy_with"));
                assert!(multi.contains("text_field_strategy"));
                assert!(multi.contains("bounded_int_strategy"));
                assert!(multi.contains("field_leaf"));
            }
            #[cfg(feature = "serde")]
            {
                assert!(multi.contains("Serialize"));
                assert!(multi.contains("Deserialize"));
            }

            let single = expand(
                &quote!(no_proptest),
                quote!(
                    pub struct Single {
                        #[verin(0000-01-01..=2026-01-01)]
                        only: NaiveDate,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!single.contains("Arbitrary"));
            assert!(!single.contains("const _ : () = { } ;"));
            assert!(single.contains(":: verin :: DateInRange < - 365i32 , 739617i32 >"));
            assert!(
                single.contains("pub fn into_parts (self) -> NaiveDate { self . only }"),
                "unexpected single into_parts in:\n{single}"
            );

            let gateless = expand(
                &quote!(no_proptest),
                quote!(
                    pub struct Gateless {
                        #[verin(non_empty)]
                        label: String,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(gateless.contains(":: verin :: StrRule < :: verin :: NonEmpty >"));
            assert!(!gateless.contains("force_gate"));
            assert!(!gateless.contains("const _ : () = { } ;"));
            assert!(gateless.contains("pub fn into_parts (self) -> String { self . label }"));
            #[cfg(feature = "serde")]
            {
                assert!(gateless.contains("Serialize"));
                assert!(gateless.contains("Deserialize"));
            }

            let aliases = expand(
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
            .unwrap()
            .to_string();
            assert!(aliases.contains(":: verin :: LenItems < 1usize , 3usize >"));
            assert!(aliases.contains(":: verin :: LenEntries < 0usize , 4usize >"));
            assert!(aliases.contains(
                "pub fn into_parts (self) -> (MyVecAlias , MyMapAlias) { (self . v , self . m) }"
            ));

            let dep_struct = expand(
                &quote!(no_proptest),
                quote!(
                    #[deprecated]
                    pub struct DepModel {
                        #[verin(1..=10)]
                        x: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(dep_struct.contains("# [allow (deprecated)]"));
            let dep_field = expand(
                &quote!(no_proptest),
                quote!(
                    pub struct DepFieldModel {
                        id: u8,
                        #[deprecated(note = "old")]
                        old: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(dep_field.contains("# [allow (deprecated)]"));
            assert!(dep_field.contains("# [deprecated (note = \"old\")]"));
            #[cfg(feature = "proptest")]
            {
                assert!(aliases.contains("field_bounded_vec"));
                assert!(aliases.contains("ModelField :: elem"));
                assert!(aliases.contains("bounded_map_strategy_with"));
                assert!(aliases.contains("ModelField :: key"));
                assert!(aliases.contains("ModelField :: val"));
            }

            let verus_one = expand(
                &quote!(),
                quote!(
                    #[derive(Clone)]
                    #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                    pub struct VerifiedOne {
                        value: usize,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(verus_one.contains("__verin_if_not_verus !"));
            assert!(verus_one.contains("CheckedModelSeal"));
            assert!(verus_one.contains("(Self :: check_ok) (__verin_check_args . 0)"));
            assert!(verus_one.contains("< Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 ,))"));
            assert!(verus_one.contains("Self :: spec_ok"));
            assert!(verus_one.contains("pub fn into_parts (self) -> usize { self . value }"));

            let verus_two = expand(
                &quote!(),
                quote!(
                    #[derive(Debug, Clone)]
                    #[verin::check(Empty, "start < end", exec = Self::check_span, spec = Self::spec_span)]
                    pub struct VerifiedTwo {
                        #[verin(1..=100)]
                        start: usize,
                        #[verin(1..=100)]
                        end: usize,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(verus_two.contains("__verin_if_not_verus !"));
            assert!(verus_two.contains(
                "(Self :: check_span) (__verin_check_args . 0 , __verin_check_args . 1)"
            ));
            assert!(
                verus_two
                    .contains("< Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 , & __verin_arg_1 ,))")
            );
            assert!(verus_two.contains("Self :: spec_span"));
            assert!(verus_two.contains("const_try_new"));
            assert!(verus_two.contains(
                "pub fn into_parts (self) -> (usize , usize) { (self . start , self . end) }"
            ));

            let non_path = expand(
                &quote!(no_proptest),
                quote!(
                    #[derive(123)]
                    pub struct NonPathField {
                        #[verin(1..=2)]
                        arr: [u8; 1],
                        #[verin(non_empty)]
                        alias_str: MyStrAlias,
                        #[verin(len(1..=4))]
                        custom_vec: Vec<CustomItem>,
                        #[verin(len_entries(1..=4))]
                        str_map: BTreeMap<String, u64>,
                        #[verin(len_entries(1..=4))]
                        custom_val_map: BTreeMap<u32, CustomItem>,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!non_path.contains("type_invariant"));
            assert!(non_path.contains("__VerinExOpaque"));

            let mixed_unconstrained = expand(
                &quote!(no_proptest),
                quote!(
                    pub struct MixedUnconstrained {
                        #[verin(1..=10)]
                        score: u16,
                        extra: CustomItem,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!mixed_unconstrained.contains("type_invariant"));
            assert!(mixed_unconstrained.contains("__VerinExOpaque"));

            let explicit_spec_custom_field = expand(
                &quote!(no_proptest),
                quote!(
                    #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                    pub struct ExplicitSpecCustomField {
                        inner: EditSpan,
                        limit: usize,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(explicit_spec_custom_field.contains(":: verin :: __private :: verus !"));
            assert!(!explicit_spec_custom_field.contains("mod __verin_verus_"));
            let singleton_dates = expand(
                &quote!(no_proptest),
                quote!(
                    pub struct SingletonDates {
                        #[verin(2025-06-15..=2025-06-15)]
                        exact: NaiveDate,
                        #[verin(+262142-12-31..)]
                        at_max: NaiveDate,
                        #[verin(..=-262143-01-01)]
                        at_min: NaiveDate,
                        #[verin(-0001-01-01..=2025-12-31)]
                        neg_range: NaiveDate,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(singleton_dates.contains("struct SingletonDates"));
            #[cfg(feature = "schemars")]
            {
                assert!(singleton_dates.contains("singleton_date_field_schemars (739417i32)"));
                assert!(singleton_dates.contains("singleton_date_field_schemars (95745399i32)"));
                assert!(singleton_dates.contains("singleton_date_field_schemars (- 95746129i32)"));
                assert!(singleton_dates.contains("extended_date_field_schemars ()"));
            }
            let hygiene_model = expand(
                &quote!(),
                quote!(
                    pub struct HygieneModel {
                        #[verin(1..=10)]
                        __verin_model_seal: u8,
                        #[verin(1..=10)]
                        __map: u8,
                        next: Option<Box<Self>>,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(hygiene_model.contains("__verin_model_seal_ :"));
            assert!(hygiene_model.contains("Option < Box < HygieneModel > >"));
            let fwd_msg = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!("must hold"),
            ));
            let fwd_hi = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(10),
            ));
            let fwd_model = expand(
                &quote!(),
                quote!(
                    #[verin::check(Bad, #fwd_msg, Self::ok)]
                    pub struct FwdModel {
                        #[verin(1..=#fwd_hi)]
                        n: u8,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(fwd_model.contains("Within < 1i128 , 10i128 >"));
            assert!(fwd_model.contains("\"must hold\""));
            let fwd_bad = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(unknown_rule),
            ));
            assert!(
                expand(
                    &quote!(),
                    quote!(
                        #[verin::check(Bad, #fwd_msg)]
                        pub struct BadFwdCheck {
                            n: u8,
                        }
                    ),
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(),
                    quote!(
                        pub struct BadFwdField {
                            #[verin(#fwd_bad)]
                            n: u8,
                        }
                    ),
                )
                .is_err()
            );
            for colliding in ["try_new", "try_new_all", "try_new_all_capped", "into_parts"] {
                let fld = quote::format_ident!("{colliding}");
                assert!(
                    expand(
                        &quote!(),
                        quote!(
                            pub struct BadMethodCollision {
                                #[verin(1..=10)]
                                #fld: u8,
                            }
                        ),
                    )
                    .is_err()
                );
            }

            for bad in [
                quote!(
                    pub struct BadCfg {
                        #[cfg(feature = "extra")]
                        #[verin(1..=2)]
                        x: u8,
                    }
                ),
                quote!(
                    pub struct BadDigit {
                        #[verin(1..=2)]
                        _1st: u8,
                    }
                ),
                quote!(
                    pub struct BadUnderscores {
                        #[verin(1..=2)]
                        __: u8,
                    }
                ),
                quote!(
                    pub struct BadSelf {
                        #[verin(1..=2)]
                        _self: u8,
                    }
                ),
                quote!(
                    pub struct BadDupField {
                        #[verin(1..=2)]
                        _id: u8,
                        #[verin(1..=2)]
                        id: u8,
                    }
                ),
                quote!(
                    #[verin::check(Id, "dup", Self::ok)]
                    pub struct BadFieldCheckDup {
                        #[verin(1..=2)]
                        id: u8,
                    }
                ),
                quote!(
                    #[verin::check(Bad, "a", Self::ok)]
                    #[verin::check(Bad, "b", Self::ok)]
                    pub struct BadDupCheck {
                        x: u8,
                    }
                ),
            ] {
                assert!(expand(&quote!(), bad).is_err());
            }

            assert!(
                expand(
                    &quote!(no_serde, schemars_cfg(feature = "schema")),
                    quote!(
                        #[doc = "benign doc"]
                        #[cfg_attr(all(), allow(dead_code))]
                        #[cfg_attr(123)]
                        #[derive(123)]
                        pub struct BenignAttrs {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string()
                .contains("__verin_model_seal")
            );
        }

        #[cfg(feature = "proptest")]
        #[test]
        fn expands_an_open_upper_date_bound_to_the_carrier_maximum() {
            let (lo, hi) = (730_120_i32, 95_745_399_i32);
            let sampler = quote!(::verin::__private::date_range_strategy(#lo, #hi)).to_string();

            let expanded = expand(
                &quote!(),
                quote!(
                    pub struct M {
                        #[verin(2000-01-01..)]
                        d: NaiveDate,
                    }
                ),
            )
            .unwrap()
            .to_string();

            assert_eq!(
                (expanded.matches("date_range_strategy").count(), expanded.contains(&sampler)),
                (1, true),
                "`2000-01-01..` must expand to exactly one sampler, {sampler}",
            );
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
                        pub struct CompositeNewCollision {
                            new: u8,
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
                        #[derive(Debug, Default)]
                        pub struct BadDefault {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[core::prelude::v1::derive(Default)]
                        pub struct BadQualifiedDefault {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[cfg_attr(all(), derive(Default))]
                        pub struct BadCfgDefault {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[cfg_attr(a, cfg_attr(b, derive(serde::Deserialize)))]
                        pub struct BadNestedCfgDeserialize {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        #[derive(serde::Deserialize)]
                        pub struct BadDeserialize {
                            #[verin(1..=2)]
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
                            #[verin(2025-01-01..=2035-12-31)]
                            a: NaiveDate,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct WithWhere
                        where
                            u8: Copy,
                        {
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct NestedCfgField {
                            #[cfg_attr(all(), cfg(test))]
                            #[verin(1..=2)]
                            x: u8,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub struct CfgAttrVerinField {
                            #[cfg_attr(all(), verin(1..=2))]
                            x: u8,
                        }
                    ),
                ),
            ] {
                assert!(expand(&attr, item).is_err());
            }

            let comp_single = expand(
                &quote!(),
                quote!(
                    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                    pub struct SingleComposite {
                        producer: ProducerId,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(comp_single.contains("pub const fn new"));
            assert!(!comp_single.contains("SingleCompositeError"));
            assert!(!comp_single.contains("try_new"));
            assert!(comp_single.contains("fn into_parts (self) -> ProducerId"));

            let comp_multi = expand(
                &quote!(no_proptest),
                quote!(
                    #[derive(Debug, Clone, PartialEq, Eq)]
                    pub struct EventId {
                        producer: ProducerId,
                        seq: LocalSeq,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(comp_multi.contains("pub const fn new"));
            assert!(!comp_multi.contains("EventIdError"));
            assert!(comp_multi.contains("fn into_parts (self) -> (ProducerId , LocalSeq)"));
            assert!(comp_multi.contains("impl :: core :: clone :: Clone for EventId"));
            // Verus refuses `&mut` to a field of a type with an invariant.
            assert!(!comp_single.contains("type_invariant"));
            assert!(!comp_multi.contains("type_invariant"));
            let with_rule = expand(
                &quote!(),
                quote!(
                    pub struct Ruled {
                        #[verin(1..=9)]
                        part: u8,
                    }
                ),
            );
            assert!(with_rule.unwrap().to_string().contains("verifier :: type_invariant"));
        }

        #[test]
        fn omits_check_arg_mask_when_check_callback_contains_macro() {
            for check_attr in [
                quote!(#[verin::check(TooBig, "too big", exec = policy!(Self))]),
                quote!(#[verin::check(TooBig, "too big", exec = policy!(Self), spec = Self::ok_spec)]),
            ] {
                let out = expand(
                    &quote!(no_proptest),
                    quote!(
                        #check_attr
                        pub struct PolicyItem {
                            n: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                assert!(out.contains("policy ! (Self)"), "{out}");
                assert!(!out.contains("fn __verin_check_input ()"), "{out}");
            }
        }

        #[test]
        fn proves_clone_of_model_error_only_when_verus_eligible() {
            use crate::verus_emit::test_support::error_clone_sources;

            for (field, sources) in [
                (quote!(#[verin(1..=4)] part: u8), (false, 1, 1, 1)),
                (quote!(#[verin(len(1..=4))] part: Vec<Custom>), (true, 0, 0, 0)),
            ] {
                let out = expand(&quote!(), quote!(pub struct Item { #field })).unwrap();
                assert_eq!(error_clone_sources(&out, "ItemError"), sources);
            }
        }
    }

    mod reject_forbidden_derive {
        use syn::Attribute;

        use super::super::{DefaultDerivePolicy, SerializeDerivePolicy, reject_forbidden_derive};

        #[test]
        fn rejects_serialize_derives_according_to_policy() {
            for canonical_ser in [
                syn::parse_quote!(#[derive(Serialize)]),
                syn::parse_quote!(#[derive(serde::Serialize)]),
                syn::parse_quote!(#[derive(::serde_derive::Serialize)]),
                syn::parse_quote!(#[derive(serde::ser::Serialize)]),
                syn::parse_quote!(#[cfg_attr(all(), derive(Serialize))]),
            ] {
                for (dp, sp, target, expect_err) in [
                    (
                        DefaultDerivePolicy::ForbidModel,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::model]",
                        true,
                    ),
                    (
                        DefaultDerivePolicy::ForbidDomain,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::domain]",
                        true,
                    ),
                    (
                        DefaultDerivePolicy::ForbidDomain,
                        SerializeDerivePolicy::Allow,
                        "#[verin::domain]",
                        false,
                    ),
                    (
                        DefaultDerivePolicy::Allow,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::closed_set]",
                        true,
                    ),
                ] {
                    assert_eq!(
                        reject_forbidden_derive(&canonical_ser, dp, sp, target).is_err(),
                        expect_err
                    );
                }
            }
        }

        #[test]
        fn rejects_json_schema_and_default_derives() {
            for canonical_schema in [
                syn::parse_quote!(#[derive(JsonSchema)]),
                syn::parse_quote!(#[derive(schemars::JsonSchema)]),
                syn::parse_quote!(#[derive(::schemars_derive::JsonSchema)]),
                syn::parse_quote!(#[cfg_attr(all(), derive(JsonSchema))]),
            ] {
                for (dp, sp, target) in [
                    (
                        DefaultDerivePolicy::ForbidModel,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::model]",
                    ),
                    (
                        DefaultDerivePolicy::ForbidDomain,
                        SerializeDerivePolicy::Allow,
                        "#[verin::domain]",
                    ),
                    (
                        DefaultDerivePolicy::Allow,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::closed_set]",
                    ),
                ] {
                    assert!(reject_forbidden_derive(&canonical_schema, dp, sp, target).is_err());
                }
            }
            for canonical_default in [
                syn::parse_quote!(#[derive(Debug, Default)]),
                syn::parse_quote!(#[derive(core::default::Default)]),
                syn::parse_quote!(#[derive(::std::default::Default)]),
                syn::parse_quote!(#[derive(core::prelude::v1::Default)]),
                syn::parse_quote!(#[cfg_attr(all(), derive(Default))]),
            ] {
                assert!(
                    reject_forbidden_derive(
                        &canonical_default,
                        DefaultDerivePolicy::ForbidModel,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::model]",
                    )
                    .unwrap_err()
                    .to_string()
                    .contains("model invariants")
                );
                assert!(
                    reject_forbidden_derive(
                        &canonical_default,
                        DefaultDerivePolicy::ForbidDomain,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::domain]",
                    )
                    .unwrap_err()
                    .to_string()
                    .contains("domain invariants")
                );
                assert!(
                    reject_forbidden_derive(
                        &canonical_default,
                        DefaultDerivePolicy::Allow,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::closed_set]",
                    )
                    .is_ok()
                );
            }
        }

        #[test]
        fn rejects_deserialize_and_allows_safe_or_unparseable_attributes() {
            for canonical_deser in [
                syn::parse_quote!(#[derive(Deserialize)]),
                syn::parse_quote!(#[derive(serde::Deserialize)]),
                syn::parse_quote!(#[derive(::serde_derive::Deserialize)]),
                syn::parse_quote!(#[derive(serde::de::Deserialize)]),
                syn::parse_quote!(#[cfg_attr(a, cfg_attr(b, derive(Deserialize)))]),
            ] {
                let model_err = reject_forbidden_derive(
                    &canonical_deser,
                    DefaultDerivePolicy::ForbidModel,
                    SerializeDerivePolicy::Forbid,
                    "#[verin::model]",
                )
                .unwrap_err();
                assert!(model_err.to_string().contains("bypasses invariants and size limits"));
                let closed_set_err = reject_forbidden_derive(
                    &canonical_deser,
                    DefaultDerivePolicy::Allow,
                    SerializeDerivePolicy::Allow,
                    "#[verin::closed_set]",
                )
                .unwrap_err();
                assert!(closed_set_err.to_string().contains("bypasses invariants and size limits"));
            }

            let ok_attrs: [Attribute; 15] = [
                syn::parse_quote!(#[derive(Debug, Clone)]),
                syn::parse_quote!(#[derive(self::Default, self::Deserialize, self::Serialize, self::JsonSchema)]),
                syn::parse_quote!(#[derive(self::core::default::Default, self::serde::Deserialize, self::serde::Serialize, self::schemars::JsonSchema)]),
                syn::parse_quote!(#[derive(crate::tags::Default, crate::tags::Deserialize, crate::tags::Serialize, crate::tags::JsonSchema)]),
                syn::parse_quote!(#[derive(::Default, ::Deserialize, ::Serialize, ::JsonSchema)]),
                syn::parse_quote!(#[derive(other::Deserialize, serde::other::Deserialize, serde::de::Other, other::de::Deserialize, serde::Other, other::Serialize, serde::other::Serialize, serde::ser::Other, other::ser::Serialize, other::JsonSchema, schemars::Other)]),
                syn::parse_quote!(#[derive(1 + 2)]),
                syn::parse_quote!(#[cfg_attr(all(), derive(Debug))]),
                syn::parse_quote!(#[cfg_attr(1 + 2)]),
                syn::parse_quote!(#[cfg(test)]),
                syn::parse_quote!(#[rustfmt::derive(Default)]),
                syn::parse_quote!(#[rustfmt::r#derive(r#Deserialize)]),
                syn::parse_quote!(#[rustfmt::cfg_attr(all(), derive(Deserialize))]),
                syn::parse_quote!(#[allow(dead_code)]),
                syn::parse_quote!(#[doc = "note"]),
            ];
            for ok_attr in ok_attrs {
                assert!(
                    reject_forbidden_derive(
                        &ok_attr,
                        DefaultDerivePolicy::ForbidModel,
                        SerializeDerivePolicy::Forbid,
                        "#[verin::model]",
                    )
                    .is_ok()
                );
            }
        }
    }

    mod emit_composed_arb {
        use proc_macro2::{TokenStream, TokenTree};
        use quote::quote;

        use super::super::emit_composed_arb;

        fn method_calls(tokens: TokenStream) -> Vec<String> {
            let mut found = Vec::new();
            let mut list: Vec<TokenTree> = tokens.into_iter().collect();
            let mut i = 0;
            while i < list.len() {
                if let TokenTree::Group(group) = &list[i] {
                    found.extend(method_calls(group.stream()));
                }
                let is_dot = matches!(&list[i], TokenTree::Punct(p) if p.as_char() == '.');
                if is_dot && let Some(TokenTree::Ident(name)) = list.get(i + 1) {
                    let next = list.get(i + 2);
                    let is_call = matches!(
                        next,
                        Some(TokenTree::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Parenthesis
                    ) || matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == ':');
                    if is_call {
                        found.push(name.to_string());
                    }
                }
                i += 1;
            }
            list.clear();
            found
        }

        #[test]
        fn emits_match_field_tags_for_all_container_kinds_and_tuple_widths() {
            let carrier = quote!(field);
            let cases: &[(syn::Type, &str)] = &[
                (syn::parse_quote!(u8), "field_leaf"),
                (syn::parse_quote!(verin::Refined<Vec<u8>, LenItems<0, 3>>), "field_leaf"),
                (
                    syn::parse_quote!(verin::Refined<BTreeMap<u8, u8>, LenEntries<0, 3>>),
                    "field_leaf",
                ),
                (syn::parse_quote!(Option<u8>), "FieldTagOpt"),
                (syn::parse_quote!(Box<u8>), "FieldTagBox"),
                (syn::parse_quote!(Box<[u8]>), "FieldTagBoxSlice"),
                (syn::parse_quote!(Cow<'static, [u8]>), "FieldTagCow"),
                (syn::parse_quote!(Cow<'static, (u8, u8)>), "FieldTagTup2"),
                (syn::parse_quote!(Vec<u8>), "FieldTagVec"),
                (syn::parse_quote!([u8; 2]), "FieldTagArr"),
                (syn::parse_quote!(BTreeSet<u8>), "FieldTagSet"),
                (syn::parse_quote!(TotalMap<Slot, u8>), "FieldTagTotalMap"),
                (syn::parse_quote!(BTreeMap<u8, u8>), "FieldTagMap"),
                (syn::parse_quote!(Result<u8, u8>), "FieldTagRes"),
                (syn::parse_quote!((u8, u8)), "FieldTagTup2"),
                (syn::parse_quote!((u8, u8, u8)), "FieldTagTup3"),
                (syn::parse_quote!((u8, u8, u8, u8)), "FieldTagTup4"),
                (syn::parse_quote!((u8, u8, u8, u8, u8)), "FieldTagTup5"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8)), "FieldTagTup6"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8, u8)), "FieldTagTup7"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8, u8, u8)), "FieldTagTup8"),
            ];
            let reserved = std::collections::BTreeSet::new();
            let mut masks = std::collections::BTreeMap::new();
            for (ty, expected) in cases {
                let tokens = emit_composed_arb(ty, &carrier, 0, &reserved, &mut masks);
                let rendered = tokens.to_string();
                assert!(rendered.contains(expected), "{rendered}");
                assert_eq!(method_calls(tokens), Vec::<String>::new(), "{rendered}");
            }
            assert_eq!(
                method_calls(quote!(a.0; a.field; a.arr[0]; a.b(); a.c::<u8>())),
                ["b", "c"]
            );
            assert!(masks.contains_key("__verin_ad_0"));
            assert!(masks.contains_key("__verin_ak_0"));
            assert!(masks.contains_key("__verin_av_0"));
            assert!(masks.contains_key("__verin_at_0_0"));

            let vec_ty: syn::Type = syn::parse_quote!(Vec<Option<u8>>);
            let vec_tokens =
                super::super::emit_len_items_arb(&vec_ty, &carrier, 0, 3, &reserved, &mut masks);
            assert_eq!(method_calls(vec_tokens), Vec::<String>::new());
            let alias_ty: syn::Type = syn::parse_quote!(MyVecAlias);
            let alias_tokens =
                super::super::emit_len_items_arb(&alias_ty, &carrier, 0, 3, &reserved, &mut masks);
            assert_eq!(method_calls(alias_tokens), Vec::<String>::new());

            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, Option<u8>>);
            let map_tokens =
                super::super::emit_len_entries_arb(&map_ty, &carrier, 0, 3, &reserved, &mut masks);
            assert_eq!(method_calls(map_tokens), Vec::<String>::new());
            let map_alias_ty: syn::Type = syn::parse_quote!(MyMapAlias);
            let map_alias_tokens = super::super::emit_len_entries_arb(
                &map_alias_ty,
                &carrier,
                0,
                3,
                &reserved,
                &mut masks,
            );
            assert_eq!(method_calls(map_alias_tokens), Vec::<String>::new());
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
                    msg in proptest::string::string_regex("[a-z ]{1,16}").expect("valid pattern"),
                ) {
                    let mode_tag = |mode: &CheckMode| match mode {
                        CheckMode::SelfRef(_) => 0_u8,
                        CheckMode::FieldsExecOnly(_) => 1_u8,
                        CheckMode::FieldsWithSpec { .. } => 2_u8,
                    };
                    let var = format_ident!("Err{suffix}");
                    let s: CheckSpec = syn::parse2(quote!(#var, #msg, Self::valid)).unwrap();
                    prop_assert_eq!(mode_tag(&s.mode), 0);

                    let e: CheckSpec =
                        syn::parse2(quote!(#var, #msg, exec = Self::exec_fn)).unwrap();
                    prop_assert_eq!(mode_tag(&e.mode), 1);

                    let v: CheckSpec = syn::parse2(quote!(
                        #var,
                        #msg,
                        exec = Self::exec_fn,
                        spec = Self::spec_fn
                    ))
                    .unwrap();
                    prop_assert_eq!(mode_tag(&v.mode), 2);

                    for (tag, check) in [
                        (0, quote!(Self::valid)),
                        (1, quote!(exec = Self::exec_fn)),
                        (2, quote!(exec = Self::exec_fn, spec = Self::spec_fn)),
                    ] {
                        let comma: CheckSpec = syn::parse2(quote!(#var, #msg, #check,)).unwrap();
                        prop_assert_eq!(mode_tag(&comma.mode), tag);
                        prop_assert!(syn::parse2::<CheckSpec>(quote!(#var, #msg, #check,,)).is_err());
                    }

                    let suffixed = format!("{msg:?}junk{suffix}")
                        .parse::<proc_macro2::Literal>()
                        .unwrap();
                    for bad in [
                        quote!(123, #msg, Self::ok),
                        quote!(#var #msg, Self::ok),
                        quote!(#var, 123, Self::ok),
                        quote!(#var, #msg Self::ok),
                        quote!(#var, #msg, @),
                        quote!(#var, #suffixed, Self::ok),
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
            use proc_macro2::Literal;
            use proptest::prelude::*;
            use quote::{format_ident, quote};

            use super::super::super::FieldConstraint;

            #[test]
            fn checks_signed_cycles_and_both_carrier_edges() {
                use super::super::super::test_support::summarize;
                use proptest::test_runner::{Config, TestRunner};
                TestRunner::new(Config {
                    cases: 16,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(&(1..655i32, 1..=28i32), |(cycle, day)| {
                    // Shift a whole cycle back from years 1..=400. Year 400
                    // keeps its leap day, unlike the other three centuries.
                    for offset in 1..=400 {
                        let year = offset - cycle * 400;
                        let feb = format!("{year}-02-29..");
                        let result = syn::parse_str::<FieldConstraint>(&feb);
                        let leap = offset % 4 == 0 && !matches!(offset, 100 | 200 | 300);
                        if leap {
                            // The first day of year 1 is CE day 1. Each full
                            // Gregorian cycle shifts the date by 146097 days.
                            let prior = offset - 1;
                            let days = prior * 365 + prior / 4 - prior / 100 + 60 - cycle * 146_097;
                            prop_assert_eq!(
                                summarize(&result.unwrap()),
                                format!("DateAtLeast({days})")
                            );
                        } else {
                            let error = result.err().unwrap().to_string();
                            prop_assert!(error.contains("invalid Gregorian date"));
                        }
                    }

                    let parse =
                        |s: &str| syn::parse_str::<FieldConstraint>(s).map(|c| summarize(&c));
                    let low = format!("-262143-01-{day}");
                    let high = format!("+262142-12-{}", 32 - day);
                    let min = -95_746_129 + day - 1;
                    let max = 95_745_399 - day + 1;
                    prop_assert_eq!(
                        parse(&format!("{low}..={high}")).unwrap(),
                        format!("DateRange({min},{max})")
                    );
                    let reversed = parse(&format!("{high}..={low}")).unwrap_err();
                    prop_assert!(reversed.to_string().contains("date range minimum"));
                    for range in
                        [format!("-262144-12-31..={high}"), format!("{low}..=+262143-01-01")]
                    {
                        let error = parse(&range).unwrap_err();
                        prop_assert!(error.to_string().contains("outside chrono::NaiveDate range"));
                    }
                    Ok(())
                })
                .unwrap();
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn parses_valid_constraints_and_rejects_invalid_ones() {
                use proptest::test_runner::{Config, TestRunner};
                TestRunner::new(Config {
                    cases: 32,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                })
                .run(
                    &(
                        -50i128..=50i128,
                        0i128..=50i128,
                        0usize..=10usize,
                        0usize..=10usize,
                        1u32..500u32,
                        1i32..=9999i32,
                        1u32..=12u32,
                        0u32..=30u32,
                    ),
                    |(lo, span, min_len, extra_len, suffix, year, month, day_raw)| {
                        let hi = lo + span;
                        let max_len = min_len + extra_len;
                        let unknown = format_ident!("bad_{suffix}");

                        let leap_days = |y: i32| y / 4 - y / 100 + y / 400;
                        let prev = year - 1;
                        let is_leap = leap_days(year) > leap_days(prev);
                        let lengths =
                            [31, 28 + u32::from(is_leap), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
                        let month_index = (month - 1) as usize;
                        let max_day = lengths[month_index];
                        let day = (day_raw % max_day) + 1;
                        let ordinal = lengths[..month_index].iter().sum::<u32>() + day;
                        let expected_days =
                            prev * 365 + leap_days(prev) + i32::try_from(ordinal).unwrap();

                        let y_lit = Literal::i32_unsuffixed(year);
                        let m_lit = Literal::u32_unsuffixed(month);
                        let d_lit = Literal::u32_unsuffixed(day);
                        let bad_d_lit = Literal::u32_unsuffixed(max_day + 1);

                        let parse = |ts| {
                            super::super::super::test_support::summarize(
                                &syn::parse2::<FieldConstraint>(ts).unwrap(),
                            )
                        };
                        prop_assert_eq!(
                            parse(quote!(..=#y_lit-#m_lit-#d_lit)),
                            format!("DateAtMost({expected_days})")
                        );
                        prop_assert_eq!(
                            parse(quote!(#y_lit-#m_lit-#d_lit..)),
                            format!("DateAtLeast({expected_days})")
                        );
                        prop_assert_eq!(
                            parse(quote!(#y_lit-#m_lit-#d_lit..=#y_lit-#m_lit-#d_lit)),
                            format!("DateRange({expected_days},{expected_days})")
                        );

                        let g_lo = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                            proc_macro2::Delimiter::None,
                            quote!(#lo),
                        ));
                        let g_hi = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                            proc_macro2::Delimiter::None,
                            quote!(#hi),
                        ));
                        prop_assert_eq!(
                            parse(quote!(#g_lo..=#g_hi)),
                            format!("NumWithin({lo},{hi})")
                        );
                        let first_day = day.min(max_day - 1);
                        let first_lit = Literal::u32_unsuffixed(first_day);
                        let first_days = expected_days - i32::from(day == max_day);
                        let next_d_lit = Literal::u32_unsuffixed(first_day + 1);
                        prop_assert_eq!(
                            parse(quote!(#y_lit-#m_lit-#first_lit..=#y_lit-#m_lit-#next_d_lit)),
                            format!("DateRange({first_days},{})", first_days + 1)
                        );
                        let inv_err = syn::parse2::<FieldConstraint>(quote!(
                            #y_lit-#m_lit-#next_d_lit..=#y_lit-#m_lit-#first_lit
                        ))
                        .err()
                        .unwrap()
                        .to_string();
                        prop_assert!(
                            inv_err.contains(
                                "date range minimum must be less than or equal to maximum"
                            )
                        );

                        let overflow_err = syn::parse2::<FieldConstraint>(quote!(
                            #y_lit-#m_lit-#bad_d_lit..
                        ))
                        .err()
                        .unwrap()
                        .to_string();
                        prop_assert!(overflow_err.contains("invalid Gregorian date"));

                        prop_assert_eq!(
                            parse(quote!(-262143-01-01..=#y_lit-#m_lit-#d_lit)),
                            format!("DateAtMost({expected_days})")
                        );
                        prop_assert_eq!(
                            parse(quote!(#y_lit-#m_lit-#d_lit..=+262142-12-31)),
                            format!("DateAtLeast({expected_days})")
                        );
                        prop_assert_eq!(
                            parse(quote!(len(#min_len..=#max_len))),
                            format!("LenItems({min_len},{max_len})")
                        );
                        prop_assert_eq!(
                            parse(quote!(len_entries(#min_len..=#max_len))),
                            format!("LenEntries({min_len},{max_len})")
                        );
                        prop_assert_eq!(
                            parse(quote!(bytes(#min_len..=#max_len))),
                            format!("Bytes({min_len},{max_len})")
                        );
                        prop_assert_eq!(
                            parse(quote!(chars(#min_len..=#max_len))),
                            format!("Chars({min_len},{max_len})")
                        );
                        prop_assert_eq!(parse(quote!(#lo..=#hi)), format!("NumWithin({lo},{hi})"));
                        prop_assert_eq!(parse(quote!(#lo..)), format!("NumAtLeast({lo})"));
                        prop_assert_eq!(parse(quote!(..=#hi)), format!("NumAtMost({hi})"));

                        let unknown_msg =
                            format!("unrecognized `#[verin(...)]` field constraint `{unknown}`");
                        let unknown_err = syn::parse2::<FieldConstraint>(quote!(#unknown))
                            .err()
                            .unwrap()
                            .to_string();
                        prop_assert!(unknown_err.contains(&unknown_msg));

                        let above = hi + 1;
                        for (bad, expected_msg) in [
                            (quote!(#lo..=#hi extra), "unexpected trailing tokens"),
                            (quote!(..=#hi extra), "unexpected trailing tokens"),
                            (quote!(#above..=#lo), "numeric range minimum must be <= maximum"),
                            (quote!(#lo..#above), "use inclusive `..=` numeric ranges"),
                            (quote!(..=#y_lit-#m_lit-#d_lit extra), "unexpected trailing tokens"),
                            (quote!(..=#y_lit-#m_lit-#bad_d_lit), "invalid Gregorian date"),
                        ] {
                            let err =
                                syn::parse2::<FieldConstraint>(bad).err().unwrap().to_string();
                            prop_assert!(err.contains(expected_msg));
                        }
                        Ok(())
                    },
                )
                .unwrap();
            }
        }
    }

    mod has_macro_call {
        use proptest::prelude::*;
        use quote::quote;

        use super::super::has_macro_call;

        #[test]
        fn depends_only_on_innermost_type() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 128,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let wrappers = proptest::collection::vec(0_u8..4, 0..=5);

            TestRunner::new(config)
                .run(&(0_u8..6, wrappers), |(core, wrappers)| {
                    let mut ty = match core {
                        0 => quote!(hidden!()),
                        1 => quote!([u8; a::len![2]]),
                        2 => quote!([u8; !0usize & 2]),
                        3 => quote!([u8; !(A != (B)) as usize]),
                        4 => quote!(fn(u8) -> !),
                        _ => quote!(u8),
                    };
                    for wrapper in wrappers {
                        ty = match wrapper {
                            0 => quote!((#ty, u8)),
                            1 => quote!([#ty; 2]),
                            2 => quote!(Vec<#ty>),
                            _ => quote!([u8; { size::<#ty>() }]),
                        };
                    }

                    prop_assert_eq!(has_macro_call(ty), core < 2);
                    Ok(())
                })
                .unwrap();
        }
    }

    mod expand {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::expand;

        #[test]
        fn keeps_self_outside_import_scope() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0_u16..1000), |id| {
                let owner = format_ident!("Tag{id}");
                let item = quote!(use other::{LIMIT as #owner};);
                let out = expand(
                    &quote!(),
                    quote! {
                        struct #owner { x: [u8; { #item Self::MIN + #owner + __VerinOwner }] }
                    },
                )
                .unwrap()
                .to_string();
                let block = quote!({
                    type __VerinOwner_ = #owner;
                    { #item __VerinOwner_::MIN + #owner + __VerinOwner }
                });
                prop_assert!(out.contains(&block.to_string()));
                let checks = expand(&quote!(), quote! {
                    #[verin::check(Bad, "bad", exec = { #item Self::valid }, spec = { #item Self::spec_valid })]
                    struct #owner { x: u8 }
                }).unwrap().to_string();
                for method in [quote!(valid), quote!(spec_valid)] {
                    let preserved = quote!({ #item Self::#method });
                    prop_assert!(checks.contains(&preserved.to_string()));
                }
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn preserves_native_self_in_spec_callback_beside_local_items() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0_u16..1000), |id| {
                let owner = format_ident!("Packet{id}");
                for local in [&owner, &format_ident!("Other{id}")] {
                    let out = expand(
                        &quote!(),
                        quote! {
                            #[verin::check(Bad, "bad", exec = Self::valid, spec = {
                                type #local = Helper;
                                Self::valid_spec
                            })]
                            struct #owner { x: u8 }
                        },
                    )
                    .unwrap()
                    .to_string();
                    prop_assert!(out.contains("Self :: valid_spec"));
                }
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn isolates_callback_lints() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0_u16..1000), |id| {
                let gate = format_ident!("gate{id}");
                for mode in [quote!(exec = Self::ok), quote!(exec = Self::ok, spec = Self::valid)] {
                    let out = expand(
                        &quote!(),
                        quote! {
                            #[verin::check(Bad, "bad", #mode)]
                            pub struct Row { a: u8, #[cfg_attr(#gate, allow(deprecated))] b: Old }
                        },
                    )
                    .unwrap()
                    .to_string();
                    let scoped = format!(
                        "# [cfg_attr ({gate} , allow (deprecated))] impl :: verin :: __private :: ModelCheck"
                    );
                    prop_assert_eq!(out.matches(&scoped).count(), 2);
                    let unscoped =
                        "} impl :: verin :: __private :: ModelCheck < & Self , 0usize > for Row";
                    prop_assert!(out.contains(unscoped));
                }
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn checks_value_bound_at_any_field_position() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(1_usize..9, 0_u16..1000), |(len, suffix)| {
                    let fields = (0..len).map(|i| format_ident!("field_{i}")).collect::<Vec<_>>();
                    let types =
                        (0..len).map(|i| format_ident!("T{suffix}_{i}")).collect::<Vec<_>>();
                    for check in [quote!(), quote!(#[verin::check(Bad, "bad", Self::valid)])] {
                        let out = expand(
                            &quote!(),
                            quote! {
                                #check
                                struct Record { #(#fields: #types,)* }
                            },
                        )
                        .unwrap()
                        .to_string();
                        for ty in &types {
                            let raw = quote!(let () = <() as ::verin::__private::NoRawBoundaryCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_RAW_CARRIER }>>::CHECK;);
                            let owned = quote!(let () = <() as ::verin::__private::OwnedBoundaryCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_BORROWED }>>::CHECK;);
                            let proptest = quote!(let () = <() as ::verin::__private::FieldSupportsProptest<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_PROPTEST }>>::CHECK;);
                            let serde = quote!(let () = <() as ::verin::__private::FieldSupportsSerde<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SERDE }>>::CHECK;);
                            let lossy_option = quote!(let () = <() as ::verin::__private::NoLossyOptionWire<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_LOSSY_OPTION }>>::CHECK;);
                            let map_key = quote!(let () = <() as ::verin::__private::JsonMapKeyCarrier<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NON_JSON_MAP_KEY }>>::CHECK;);
                            let schemars = quote!(let () = <() as ::verin::__private::FieldSupportsSchemars<#ty, { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SCHEMARS }>>::CHECK;);
                            prop_assert!(out.contains(&raw.to_string()));
                            prop_assert!(out.contains(&owned.to_string()));
                            prop_assert!(out.contains(&proptest.to_string()));
                            prop_assert!(out.contains(&serde.to_string()));
                            prop_assert!(out.contains(&lossy_option.to_string()));
                            prop_assert!(out.contains(&map_key.to_string()));
                            prop_assert!(out.contains(&schemars.to_string()));
                        }
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn bounds_verified_model_clone_by_clone_eq_law_for_any_map_keys() {
            use proptest::test_runner::{Config, TestRunner};

            let keys = proptest::collection::vec(
                prop::sample::select(vec!["u8", "i16", "u64", "usize", "core::primitive::i32"]),
                0..4,
            );
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("Q[a-z]{1,8}", keys), |(stem, keys)| {
                    let name = format_ident!("{stem}");
                    let fields = (0..).zip(&keys).map(|(index, key)| {
                        let field = format_ident!("field_{index}");
                        let key: syn::Type = syn::parse_str(key).unwrap();
                        quote!(#[verin(len_entries(1..=4))] #field: BTreeMap<#key, u8>,)
                    });
                    let item = quote!(struct #name { #(#fields)* #[verin(1..=4)] last: u8 });
                    let plain = expand(&quote!(), item.clone()).unwrap().to_string();
                    prop_assert_eq!(plain.matches("VerusCloneEq").count(), 0);
                    let out = expand(&quote!(), quote!(#[derive(Clone)] #item)).unwrap();
                    let out = out.to_string();
                    prop_assert_eq!(
                        out.matches("VerusCloneEq > :: lemma_clone_eq ()").count(),
                        keys.len()
                    );
                    prop_assert_eq!(
                        out.matches(": :: verin :: __private :: __verus_internal :: VerusCloneEq")
                            .count(),
                        keys.len()
                    );
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn no_generated_name_is_in_scope_of_any_macro_field_type() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 128,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let shapes = proptest::collection::vec(0_u8..=5, 1..=6);

            TestRunner::new(config)
                .run(&(shapes, 0_u8..=2), |(shapes, check)| {
                    let scopes = super::super::scope_support::scopes(&shapes, check);

                    prop_assert!(scopes.len() > shapes.len());
                    prop_assert!(scopes.iter().all(std::collections::BTreeSet::is_empty));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn preserves_deprecation_conditions() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0_u16..1000, any::<bool>()), |(id, checked)| {
                    let gate = format_ident!("gate{id}");
                    let constraint = checked.then(|| quote!(#[verin(1..=3)]));
                    let out = expand(
                        &quote!(no_proptest),
                        quote! {
                            pub struct Record {
                                #[cfg_attr(#gate, allow(dead_code), cfg_attr(feature = "legacy", deprecated))]
                                #[cfg_attr(policy, expect(deprecated))]
                                #constraint
                                old: u8,
                                live: u8,
                            }
                        },
                    )
                    .unwrap()
                    .to_string();
                    let getter =
                        format!("# [cfg_attr ({gate} , cfg_attr (feature = \"legacy\" , deprecated))]");
                    let allow = format!(
                        "# [cfg_attr ({gate} , cfg_attr (feature = \"legacy\" , allow (deprecated)))]"
                    );
                    prop_assert_eq!(out.matches(&getter).count(), 2);
                    prop_assert!(out.contains(&allow));
                    prop_assert!(out.contains("# [cfg_attr (policy , allow (deprecated))]"));
                    prop_assert!(!out.contains("# [allow (deprecated)]"));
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

            #[cfg(feature = "proptest")]
            #[test]
            fn samples_exactly_the_declared_one_sided_or_endpoint_touching_date_interval(
                (year, month, day) in prop_oneof![
                    (-262_143_i32..=262_142_i32, 1_u32..=12_u32, 1_u32..=28_u32),
                    (Just(-262_143_i32), Just(1_u32), 1_u32..=3_u32),
                    (Just(262_142_i32), Just(12_u32), 29_u32..=31_u32),
                ],
                form in 0_usize..4,
            ) {
                let (min, max) = (-95_746_129_i32, 95_745_399_i32);
                let days = verin_core::ymd_to_ce_days(year, month, day).unwrap();
                let date = format!("{year}-{month:02}-{day:02}");
                let declared = [
                    (format!("{date}.."), (days, max)),
                    (format!("..={date}"), (min, days)),
                    (format!("-262143-01-01..={date}"), (min, days)),
                    (format!("{date}..=+262142-12-31"), (days, max)),
                ];
                let (spelling, (lo, hi)) = &declared[form];
                let bounds: proc_macro2::TokenStream = spelling.parse().unwrap();
                let sampler = quote!(::verin::__private::date_range_strategy(#lo, #hi)).to_string();

                let expanded = expand(&quote!(), quote!(pub struct M {
                    #[verin(#bounds)]
                    d: NaiveDate,
                }))
                .unwrap()
                .to_string();

                prop_assert_eq!(
                    (expanded.matches("date_range_strategy").count(), expanded.contains(&sampler)),
                    (1, true),
                    "`{}` must expand to exactly one sampler, {}",
                    spelling,
                    sampler
                );
            }

            #[test]
            #[allow(clippy::too_many_lines)]
            fn expands_valid_models_and_rejects_invalid_ones_for_any_name(
                suffix in 1u32..500u32,
            ) {
                let name = format_ident!("Model{suffix}");
                let field_a = format_ident!("first_field_{suffix}");

                let multi = expand(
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
                            _foo__bar: NaiveDate,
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
                            #[verin(0..=100)]
                            pct: u8,
                            #[verin(1..=255)]
                            ch: u8,
                            /// Plain field.
                            plain: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();

                let expected_err_enum = format!("pub enum {name}Error");
                let expected_pascal = format!(
                    "FirstField{suffix} (:: verin :: RangeError < NaiveDate >)"
                );
                let expected_getter = format!(
                    "pub const fn {field_a} (& self) -> & NaiveDate {{ & self . {field_a} }}"
                );
                let expected_into_parts = format!(
                    "pub fn into_parts (self) -> (NaiveDate , NaiveDate , NaiveDate , Vec < u8 > , BTreeMap < u8 , u8 > , String , String , String , i8 , u8 , u8 , u8 , u8 , u8) {{ (self . {field_a} , self . _foo__bar , self . c , self . d , self . e , self . f , self . g , self . h , self . i , self . j , self . k , self . pct , self . ch , self . plain) }}"
                );
                let expected_value_impl = format!("impl :: verin :: Value for {name}");

                prop_assert!(multi.contains(&expected_err_enum));
                prop_assert!(multi.contains(&expected_pascal));
                prop_assert!(multi.contains(&expected_getter));
                prop_assert!(multi.contains(&expected_into_parts));
                prop_assert!(multi.contains(&expected_value_impl));
                for expected in [
                    "# [foo :: check]",
                    "# [verin :: other]",
                    "FooBar (:: verin :: BelowMin < NaiveDate >)",
                    "C (:: verin :: AboveMax < NaiveDate >)",
                    "D (:: verin :: LenError)",
                    "E (:: verin :: LenError)",
                    "F (:: verin :: ByteLenError)",
                    "G (:: verin :: CharLenError)",
                    "H (:: verin :: EmptyError)",
                    "I (:: verin :: RangeError < i8 >)",
                    "J (:: verin :: BelowMin < u8 >)",
                    "K (:: verin :: AboveMax < u8 >)",
                    "Pct (:: verin :: AboveMax < u8 >)",
                    "Ch (:: verin :: BelowMin < u8 >)",
                    "MIN_I128 == 0i128",
                    "MAX_I128 == 255i128",
                    "BadOrder ,",
                    "Self :: BadOrder => :: core :: fmt :: Formatter :: write_str (__verin_fmt , \"end before start\")",
                    ":: verin :: DateInRange < 738945i32 , 743023i32 >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: DateRangeGate < 738945i32 , 743023i32 >> ()",
                    ":: verin :: DateAtLeast < 739252i32 >",
                    ":: verin :: DateAtMost < 743268i32 >",
                    ":: verin :: LenItems < 1usize , 3usize >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 1usize , 3usize >> ()",
                    ":: verin :: LenEntries < 0usize , 8usize >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 0usize , 8usize >> ()",
                    ":: verin :: StrRule < :: verin :: LenBytes < 1usize , 16usize >>",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: LenGate < 1usize , 16usize >> ()",
                    ":: verin :: StrRule < :: verin :: LenChars < 1usize , 16usize >>",
                    ":: verin :: StrRule < :: verin :: NonEmpty >",
                    ":: verin :: Within < - 5i128 , 5i128 >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: WithinGate < i8 , - 5i128 , 5i128 >> ()",
                    ":: verin :: AtLeast < 1i128 >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: AtLeastGate < u8 , 1i128 >> ()",
                    ":: verin :: AtMost < 10i128 >",
                    ":: verin :: __private :: force_gate :: < :: verin :: __private :: AtMostGate < u8 , 10i128 >> ()",
                    "pub fn try_new",
                    "pub fn try_new_all",
                    "pub fn try_new_all_capped",
                    "(Self :: valid) (__verin_check_args)",
                    "if ! < Self as :: verin :: __private :: ModelCheck < & Self , 0usize >> :: holds (__verin_candidate)",
                    "if let :: core :: option :: Option :: Some (__verin_report) = :: verin :: ValidationCollector :: into_report (__verin_collector)",
                ] {
                    prop_assert!(multi.contains(expected));
                }
                let empty_gate = "const _ : () = { } ;";
                prop_assert!(!multi.contains(empty_gate));
                prop_assert!(!multi.contains("__verin_if_not_verus"));
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(multi.contains("Arbitrary"));
                    prop_assert!(multi.contains("date_range_strategy"));
                    prop_assert!(multi.contains("field_bounded_vec"));
                    prop_assert!(multi.contains("bounded_map_strategy_with"));
                    prop_assert!(multi.contains("text_field_strategy"));
                    prop_assert!(multi.contains("bounded_int_strategy"));
                    prop_assert!(multi.contains("field_leaf"));
                }
                #[cfg(feature = "serde")]
                {
                    prop_assert!(multi.contains("Serialize"));
                    prop_assert!(multi.contains("Deserialize"));
                }

                let check_only = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[verin::check(Ok, "must hold", Self::ok)]
                        pub struct #name {
                            x: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(check_only.contains("validate_candidate"));
                prop_assert!(check_only.contains("SelfRefModelSeal"));

                let exec_only = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[verin::check(Order, "lo <= hi", exec = Self::ordered)]
                        pub struct #name {
                            #[verin(1..=10)]
                            lo: u8,
                            #[verin(1..=10)]
                            hi: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let expected_ordered =
                    "(Self :: ordered) (__verin_check_args . 0 , __verin_check_args . 1)";
                prop_assert!(exec_only.contains("CheckedModelSeal"));
                prop_assert!(exec_only.contains(expected_ordered));
                prop_assert!(exec_only.contains(
                    "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 , & __verin_arg_1 ,))"
                ));
                prop_assert!(!exec_only.contains("validate_candidate"));
                prop_assert!(!exec_only.contains("__verin_if_not_verus"));

                let mixed_checks = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[verin::check(Order, "lo <= hi", exec = Self::ordered)]
                        #[verin::check(SelfOk, "self ok", Self::ok)]
                        pub struct #name {
                            lo: u8,
                            hi: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(mixed_checks.contains("SelfRefModelSeal"));
                prop_assert!(mixed_checks.contains("validate_candidate"));
                prop_assert!(mixed_checks.contains(expected_ordered));
                prop_assert!(mixed_checks.contains(
                    "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_candidate . lo , & __verin_candidate . hi ,))"
                ));
                prop_assert!(mixed_checks.contains("(Self :: ok) (__verin_check_args)"));
                prop_assert!(mixed_checks.contains(
                    "if ! < Self as :: verin :: __private :: ModelCheck < & Self , 1usize >> :: holds (__verin_candidate)"
                ));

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
                let single_into_parts = "pub fn into_parts (self) -> u8 { self . only }";
                prop_assert!(!ok_single.contains("Arbitrary"));
                prop_assert!(!ok_single.contains(empty_gate));
                prop_assert!(ok_single.contains(":: verin :: Within < 1i128 , 10i128 >"));
                prop_assert!(ok_single.contains(single_into_parts));
                #[cfg(feature = "serde")]
                {
                    prop_assert!(ok_single.contains("Serialize"));
                    prop_assert!(ok_single.contains("Deserialize"));
                }

                let dep_struct = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[deprecated]
                        pub struct #name {
                            #[verin(1..=10)]
                            only: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(dep_struct.contains("# [allow (deprecated)]"));
                let dep_field = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            id: u8,
                            #[deprecated]
                            old: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(dep_field.contains("# [allow (deprecated)]"));

                let ok_gateless = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            #[verin(non_empty)]
                            label: String,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let gateless_into_parts = "pub fn into_parts (self) -> String { self . label }";
                prop_assert!(ok_gateless.contains(":: verin :: StrRule < :: verin :: NonEmpty >"));
                prop_assert!(!ok_gateless.contains("force_gate"));
                prop_assert!(!ok_gateless.contains(empty_gate));
                prop_assert!(ok_gateless.contains(gateless_into_parts));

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
                .unwrap()
                .to_string();
                let aliases_into_parts = "pub fn into_parts (self) -> (MyVecAlias , MyMapAlias) { (self . v , self . m) }";
                prop_assert!(ok_aliases.contains(":: verin :: LenItems < 1usize , 3usize >"));
                prop_assert!(ok_aliases.contains(":: verin :: LenEntries < 0usize , 4usize >"));
                prop_assert!(ok_aliases.contains(aliases_into_parts));
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(ok_aliases.contains("field_bounded_vec"));
                    prop_assert!(ok_aliases.contains("ModelField :: elem"));
                    prop_assert!(ok_aliases.contains("bounded_map_strategy_with"));
                    prop_assert!(ok_aliases.contains("ModelField :: key"));
                    prop_assert!(ok_aliases.contains("ModelField :: val"));
                }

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
                .unwrap()
                .to_string();
                let verus_one_into_parts = "pub fn into_parts (self) -> usize { self . value }";
                prop_assert!(ok_verus_one.contains("__verin_if_not_verus !"));
                prop_assert!(ok_verus_one.contains("CheckedModelSeal"));
                let expected_spec_ok = "Self :: spec_ok";
                let expected_check_one = "(Self :: check_ok) (__verin_check_args . 0)";
                prop_assert!(ok_verus_one.contains(expected_check_one));
                prop_assert!(ok_verus_one.contains(
                    "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 ,))"
                ));
                prop_assert!(ok_verus_one.contains(expected_spec_ok));
                prop_assert!(ok_verus_one.contains(verus_one_into_parts));

                let ok_verus_two = expand(
                    &quote!(),
                    quote!(
                        #[derive(Debug, Clone)]
                        #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                        pub struct #name {
                            #[verin(1..=100)]
                            start: usize,
                            #[verin(1..=100)]
                            end: usize,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let verus_two_into_parts =
                    "pub fn into_parts (self) -> (usize , usize) { (self . start , self . end) }";
                let expected_check_two =
                    "(Self :: check_ok) (__verin_check_args . 0 , __verin_check_args . 1)";
                prop_assert!(ok_verus_two.contains("__verin_if_not_verus !"));
                prop_assert!(ok_verus_two.contains(expected_check_two));
                prop_assert!(ok_verus_two.contains(
                    "if ! < Self as :: verin :: __private :: ModelCheck < _ , 0usize >> :: holds ((& __verin_arg_0 , & __verin_arg_1 ,))"
                ));
                prop_assert!(ok_verus_two.contains(expected_spec_ok));
                prop_assert!(ok_verus_two.contains("const_try_new"));
                prop_assert!(ok_verus_two.contains(verus_two_into_parts));

                let ok_non_path = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[derive(123)]
                        #[derive(Debug)]
                        pub struct #name {
                            #[verin(1..=2)]
                            arr: [u8; 1],
                            #[verin(non_empty)]
                            alias_str: MyStrAlias,
                            #[verin(len(1..=4))]
                            custom_vec: Vec<CustomItem>,
                            #[verin(len_entries(1..=4))]
                            str_map: BTreeMap<String, u64>,
                            #[verin(len_entries(1..=4))]
                            custom_val_map: BTreeMap<u32, CustomItem>,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let expected_verus_block = ":: verin :: __private :: verus !";
                prop_assert!(!ok_non_path.contains("type_invariant"));
                prop_assert!(ok_non_path.contains("__VerinExOpaque"));

                let ok_mixed_unconstrained = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            #[verin(1..=10)]
                            score: u16,
                            extra: CustomItem,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(!ok_mixed_unconstrained.contains("type_invariant"));
                prop_assert!(ok_mixed_unconstrained.contains("__VerinExOpaque"));

                let ok_explicit_custom = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[doc = "model doc"]
                        #[cfg_attr(all(), allow(dead_code))]
                        #[cfg_attr(123)]
                        #[derive(123)]
                        #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                        pub struct #name {
                            inner: EditSpan,
                            limit: usize,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(ok_explicit_custom.contains(expected_verus_block));
                prop_assert!(!ok_explicit_custom.contains("mod __verin_verus_"));
                prop_assert!(ok_explicit_custom.contains("__verin_model_seal"));

                let ok_hygiene = expand(
                    &quote!(),
                    quote!(
                        pub struct #name {
                            #[verin(1..=10)]
                            __verin_model_seal: u8,
                            #[verin(1..=10)]
                            __map: u8,
                            next: Option<Box<Self>>,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let expected_self_rewritten = format!("Option < Box < {name} > >");
                prop_assert!(ok_hygiene.contains("__verin_model_seal_ :"));
                prop_assert!(ok_hygiene.contains(&expected_self_rewritten));
                let fwd_msg = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!("must hold"),
                ));
                let fwd_hi = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(10),
                ));
                let fwd_model = expand(
                    &quote!(),
                    quote!(
                        #[verin::check(Bad, #fwd_msg, Self::ok)]
                        pub struct #name {
                            #[verin(1..=#fwd_hi)]
                            n: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(fwd_model.contains("Within < 1i128 , 10i128 >"));
                prop_assert!(fwd_model.contains("\"must hold\""));
                let fwd_bad = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(unknown_rule),
                ));
                let bad_fwd_check = expand(
                    &quote!(),
                    quote!(
                        #[verin::check(Bad, #fwd_msg)]
                        pub struct #name {
                            n: u8,
                        }
                    ),
                );
                let bad_fwd_field = expand(
                    &quote!(),
                    quote!(
                        pub struct #name {
                            #[verin(#fwd_bad)]
                            n: u8,
                        }
                    ),
                );
                prop_assert!(bad_fwd_check.is_err());
                prop_assert!(bad_fwd_field.is_err());
                for colliding in ["try_new", "try_new_all", "try_new_all_capped", "into_parts"] {
                    let fld = format_ident!("{colliding}");
                    let res = expand(
                        &quote!(),
                        quote!(
                            pub struct #name {
                                #[verin(1..=10)]
                                #fld: u8,
                            }
                        ),
                    );
                    prop_assert!(res.is_err());
                }

                let full_u8_model = expand(
                    &quote!(),
                    quote!(
                        pub struct #name {
                            #[verin(0..=255)]
                            full: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(full_u8_model.contains("Full (:: verin :: RangeError < u8 >)"));

                for (attr, item) in [
                    (quote!(extra), quote!(pub struct #name { #[verin(1..=2)] x: u8 })),
                    (quote!(123), quote!(pub struct #name { #[verin(1..=2)] x: u8 })),
                    (quote!(), quote!(fn #name() {})),
                    (quote!(), quote!(pub struct #name<T> { #[verin(1..=2)] x: T })),
                    (quote!(), quote!(pub struct #name(u8);)),
                    (quote!(), quote!(pub struct #name {})),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] pub x: u8 })),
                    (quote!(), quote!(pub struct #name { new: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] #[verin(1..=3)] x: u8 })),
                    (quote!(), quote!(pub struct #name { #[cfg(feature = "extra")] #[verin(1..=2)] x: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] _1st: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] __: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] _self: u8 })),
                    (quote!(), quote!(pub struct #name { #[verin(1..=2)] _id: u8, #[verin(1..=2)] id: u8 })),
                    (
                        quote!(),
                        quote!(#[verin::check(Id, "dup", Self::ok)] pub struct #name { #[verin(1..=2)] id: u8 }),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[verin::check(Dup, "a", Self::ok)]
                            #[verin::check(Dup, "b", Self::ok)]
                            pub struct #name { x: u8 }
                        ),
                    ),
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
                            pub struct #name { #[verin(2025-01-01..=2035-12-31)] a: NaiveDate }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[derive(Debug, Default)]
                            pub struct #name { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[core::prelude::v1::derive(Default)]
                            pub struct #name { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[cfg_attr(all(), derive(Default))]
                            pub struct #name { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[cfg_attr(a, cfg_attr(b, derive(serde::Deserialize)))]
                            pub struct #name { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[derive(serde::Deserialize)]
                            pub struct #name { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name where u8: Copy { #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[cfg_attr(all(), cfg(test))] #[verin(1..=2)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[cfg_attr(all(), verin(1..=2))] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            #[verin::check(V, "msg"junk, Self::ok)]
                            pub struct #name { x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[verin(-8s..=4)] x: i8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[verin(1foo..=4)] x: u8 }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[verin(2025foo-01-01..=2026-01-01)] d: NaiveDate }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[verin(2025-01foo-01..=2026-01-01)] d: NaiveDate }
                        ),
                    ),
                    (
                        quote!(),
                        quote!(
                            pub struct #name { #[verin(2025-01-01foo..=2026-01-01)] d: NaiveDate }
                        ),
                    ),
                ] {
                    prop_assert!(expand(&attr, item).is_err());
                }

                let singleton_dates = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            #[verin(2025-06-15..=2025-06-15)]
                            exact: NaiveDate,
                            #[verin(+262142-12-31..)]
                            at_max: NaiveDate,
                            #[verin(..=-262143-01-01)]
                            at_min: NaiveDate,
                            #[verin(-0001-01-01..=2025-12-31)]
                            neg_range: NaiveDate,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(singleton_dates.contains("struct "));
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(
                        singleton_dates.contains("singleton_date_field_schemars (739417i32)")
                    );
                    prop_assert!(
                        singleton_dates.contains("singleton_date_field_schemars (95745399i32)")
                    );
                    prop_assert!(
                        singleton_dates.contains("singleton_date_field_schemars (- 95746129i32)")
                    );
                    prop_assert!(singleton_dates.contains("extended_date_field_schemars ()"));
                }

                let comp_single = expand(
                    &quote!(),
                    quote!(
                        #[derive(Debug, Clone, Copy)]
                        pub struct #name {
                            producer: ProducerId,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(comp_single.contains("pub const fn new"));
                prop_assert!(!comp_single.contains("try_new"));

                let comp_multi = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[derive(Debug, Clone)]
                        pub struct #name {
                            producer: ProducerId,
                            seq: LocalSeq,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(comp_multi.contains("pub const fn new"));
                prop_assert!(comp_multi.contains("spec_producer"));
                prop_assert!(comp_multi.contains("spec_seq"));

                let raw_attr_model = expand(
                    &quote!(no_proptest),
                    quote!(
                        #[r#verin::r#check(Bad, "bad", exec = check_v, spec = spec_v)]
                        #[derive(Debug, Clone, Copy)]
                        pub struct #name {
                            #[r#verin(1..=10)]
                            v: u8,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(!raw_attr_model.contains("r#verin"));
                prop_assert!(raw_attr_model.contains("Bad"));

                let raw_u128_model = expand(
                    &quote!(no_proptest),
                    quote!(
                        pub struct #name {
                            #[verin(1..=10)]
                            count: core::primitive::r#u128,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(!raw_u128_model.contains("const_try_new"));
            }
        }

        #[test]
        fn gives_model_error_one_clone_and_proves_it_for_verus() {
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
                .run(&("Q[a-z]{1,8}", "[a-z]{3}_f", 1_u8..=9), |(stem, field, max)| {
                    let name = format_ident!("{stem}");
                    let elem = format_ident!("{stem}Elem");
                    let field = format_ident!("{field}");
                    let max = proc_macro2::Literal::u8_unsuffixed(max);
                    let error = format!("{stem}Error");
                    for (constraint, ty, sources) in [
                        (quote!(1..=#max), quote!(u16), (false, 1, 1, 1)),
                        (quote!(len(1..=#max)), quote!(Vec<u8>), (false, 1, 1, 1)),
                        (quote!(len(1..=#max)), quote!(Vec<#elem>), (true, 0, 0, 0)),
                    ] {
                        let item = quote!(struct #name { #[verin(#constraint)] #field: #ty });
                        let out = expand(&quote!(), item).unwrap();
                        prop_assert_eq!(error_clone_sources(&out, &error), sources);
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod reject_forbidden_derive {
        use proptest::prelude::*;
        use syn::Attribute;

        use super::super::{DefaultDerivePolicy, SerializeDerivePolicy, reject_forbidden_derive};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn enforces_forbidden_derive_policy_for_any_macro_label(
                policy in prop_oneof![
                    Just(DefaultDerivePolicy::Allow),
                    Just(DefaultDerivePolicy::ForbidModel),
                    Just(DefaultDerivePolicy::ForbidDomain),
                ],
                serialize_policy in prop_oneof![
                    Just(SerializeDerivePolicy::Allow),
                    Just(SerializeDerivePolicy::Forbid),
                ],
                label in proptest::string::string_regex("#\\[verin::[a-z_]{1,12}\\]")
                    .expect("valid pattern"),
            ) {
                let forbids_default = policy != DefaultDerivePolicy::Allow;
                let forbids_serialize = serialize_policy == SerializeDerivePolicy::Forbid;
                let derive_default: Attribute = syn::parse_quote!(#[derive(Debug, Default)]);
                prop_assert_eq!(
                    reject_forbidden_derive(&derive_default, policy, serialize_policy, &label)
                        .is_err(),
                    forbids_default
                );

                for forbidden_ser in [
                    syn::parse_quote!(#[derive(Serialize)]),
                    syn::parse_quote!(#[derive(serde::ser::Serialize)]),
                    syn::parse_quote!(#[derive(::serde_derive::Serialize)]),
                ] {
                    let result =
                        reject_forbidden_derive(&forbidden_ser, policy, serialize_policy, &label);
                    prop_assert_eq!(result.is_err(), forbids_serialize);
                    if let Err(err) = result {
                        let rendered = err.to_string();
                        prop_assert!(rendered.contains(&label));
                        prop_assert!(rendered.contains("rename its import, or use a `self::` path if the import is at module level"));
                    }
                }

                for forbidden in [
                    syn::parse_quote!(#[derive(serde::de::Deserialize)]),
                    syn::parse_quote!(#[derive(::serde_derive::Deserialize)]),
                    syn::parse_quote!(#[derive(JsonSchema)]),
                    syn::parse_quote!(#[derive(schemars::JsonSchema)]),
                    syn::parse_quote!(#[derive(::schemars_derive::JsonSchema)]),
                ] {
                    let err = reject_forbidden_derive(&forbidden, policy, serialize_policy, &label)
                        .unwrap_err()
                        .to_string();
                    prop_assert!(err.contains(&label));
                    prop_assert!(err.contains("rename its import, or use a `self::` path if the import is at module level"));
                }
                let local: Attribute = syn::parse_quote!(
                    #[derive(
                        self::core::default::Default,
                        self::serde::Deserialize,
                        self::serde::Serialize,
                        self::schemars::JsonSchema
                    )]
                );
                prop_assert!(
                    reject_forbidden_derive(&local, policy, serialize_policy, &label).is_ok()
                );

                let cfg_default: Attribute =
                    syn::parse_quote!(#[cfg_attr(all(), derive(Default))]);
                prop_assert_eq!(
                    reject_forbidden_derive(&cfg_default, policy, serialize_policy, &label)
                        .is_err(),
                    forbids_default
                );

                let nested_cfg_deser: Attribute =
                    syn::parse_quote!(#[cfg_attr(a, cfg_attr(b, derive(Deserialize)))]);
                prop_assert!(
                    reject_forbidden_derive(&nested_cfg_deser, policy, serialize_policy, &label)
                        .is_err()
                );

                for ok_attr in [
                    syn::parse_quote!(#[derive(Debug, Clone)]),
                    syn::parse_quote!(#[derive(crate::tags::Default, crate::tags::Deserialize, crate::tags::Serialize, crate::tags::JsonSchema)]),
                    syn::parse_quote!(#[derive(::Default, ::Deserialize, ::Serialize, ::JsonSchema)]),
                    syn::parse_quote!(#[derive(other::Deserialize, serde::other::Deserialize, serde::de::Other, other::de::Deserialize, serde::Other, other::Serialize, serde::other::Serialize, serde::ser::Other, other::ser::Serialize, other::JsonSchema, schemars::Other)]),
                    syn::parse_quote!(#[derive(1 + 2)]),
                    syn::parse_quote!(#[cfg_attr(all(), derive(Debug))]),
                    syn::parse_quote!(#[cfg_attr(1 + 2)]),
                    syn::parse_quote!(#[allow(dead_code)]),
                    syn::parse_quote!(#[doc = "note"]),
                ] {
                    prop_assert!(
                        reject_forbidden_derive(&ok_attr, policy, serialize_policy, &label).is_ok()
                    );
                }
            }
        }
    }
}
