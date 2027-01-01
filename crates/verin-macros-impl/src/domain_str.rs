//! String-carrier parsing and codegen for `#[verin::domain(...)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{
    Expr, ExprLit, ExprRange, Ident, Lit, RangeLimits, Token, Type, Visibility, parenthesized,
};

use crate::bounds::{DistinctPair, OrderedRange, UsizeBound, UsizeRange};
use crate::schema_emit::{
    emit_domain_json_schema, emit_str_arbitrary_from_pred, emit_str_discrete_json_schema,
    emit_str_normalized_json_schema,
};
use crate::serde_emit::{emit_string_serde, emit_wire_injective};
use crate::verus_emit::emit_str_verus;

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub enum StrNorm {
    Trim,
    TrimAscii,
    AsciiUppercase,
    AsciiLowercase,
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
#[derive(Clone)]
pub enum CharAtom {
    AsciiUppercase,
    AsciiLowercase,
    AsciiDigit,
    AsciiAlphabetic,
    AsciiAlphanumeric,
    AsciiHexDigit,
    AsciiHexLower,
    AsciiHexUpper,
    Literal(char),
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
#[derive(Clone)]
pub enum StrPredSpec {
    Chars(UsizeBound, UsizeBound),
    Bytes(UsizeBound, UsizeBound),
    BytesEither(DistinctPair<usize>),
    NonEmpty,
    EachChar(CharAtom, Vec<CharAtom>),
    PrintableLine,
    NormalRelativePath,
    Custom(Ident, Box<Type>),
}

#[cfg(test)]
impl StrPredSpec {
    fn chars_lit(min: usize, max: usize) -> Self {
        Self::Chars(UsizeBound::Lit(min), UsizeBound::Lit(max))
    }

    fn bytes_lit(min: usize, max: usize) -> Self {
        Self::Bytes(UsizeBound::Lit(min), UsizeBound::Lit(max))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum BuiltinVariantKey {
    CharLen,
    ByteLen,
    Empty,
    InvalidChar,
    ForbiddenByte,
    AbsoluteRoot,
    EmptySegment,
    CurrentSegment,
    ParentSegment,
}

impl BuiltinVariantKey {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::CharLen => "CharLen",
            Self::ByteLen => "ByteLen",
            Self::Empty => "Empty",
            Self::InvalidChar => "InvalidChar",
            Self::ForbiddenByte => "ForbiddenByte",
            Self::AbsoluteRoot => "AbsoluteRoot",
            Self::EmptySegment => "EmptySegment",
            Self::CurrentSegment => "CurrentSegment",
            Self::ParentSegment => "ParentSegment",
        }
    }
}

impl StrPredSpec {
    pub(crate) const fn builtin_variant_keys(&self) -> &'static [BuiltinVariantKey] {
        match self {
            Self::Chars(..) => &[BuiltinVariantKey::CharLen],
            Self::Bytes(..) | Self::BytesEither(..) => &[BuiltinVariantKey::ByteLen],
            Self::NonEmpty => &[BuiltinVariantKey::Empty],
            Self::EachChar(..) | Self::PrintableLine => &[BuiltinVariantKey::InvalidChar],
            Self::NormalRelativePath => &[
                BuiltinVariantKey::Empty,
                BuiltinVariantKey::ForbiddenByte,
                BuiltinVariantKey::AbsoluteRoot,
                BuiltinVariantKey::EmptySegment,
                BuiltinVariantKey::CurrentSegment,
                BuiltinVariantKey::ParentSegment,
            ],
            Self::Custom(..) => &[],
        }
    }
}

#[derive(PartialEq, Eq)]
enum VariantKey {
    Builtin(BuiltinVariantKey),
    Custom(String),
}

struct ErrorVariantSpec {
    key: VariantKey,
    def: TokenStream,
    display: TokenStream,
}

pub struct StrDomainArgs {
    pub normalizers: Vec<StrNorm>,
    pub first_pred: StrPredSpec,
    pub rest_preds: Vec<StrPredSpec>,
    pub borrowed: Option<Ident>,
    pub error_copy: bool,
}

impl StrDomainArgs {
    fn predicates(&self) -> impl Iterator<Item = &StrPredSpec> {
        core::iter::once(&self.first_pred).chain(&self.rest_preds)
    }

    /// Rewrite outer `Self` tokens in custom predicates and validate `Self`
    /// usage inside const length bounds, because both are emitted outside
    /// `impl #owner`.
    pub(crate) fn resolve_owner(&mut self, owner: &Ident) -> syn::Result<()> {
        for pred in core::iter::once(&mut self.first_pred).chain(&mut self.rest_preds) {
            match pred {
                StrPredSpec::Custom(_, ty) => {
                    **ty = Type::Verbatim(crate::name_owner(quote!(#ty), owner)?);
                }
                StrPredSpec::Chars(min, max) | StrPredSpec::Bytes(min, max) => {
                    min.check_owner(owner)?;
                    max.check_owner(owner)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub fn parse_normalizers(input: ParseStream<'_>) -> syn::Result<(StrNorm, Vec<StrNorm>)> {
    let content;
    parenthesized!(content in input);
    let mut norms = Vec::new();
    while !content.is_empty() {
        let id: Ident = content.parse()?;
        let norm = match id.to_string().as_str() {
            "trim" => StrNorm::Trim,
            "trim_ascii" => StrNorm::TrimAscii,
            "ascii_uppercase" => StrNorm::AsciiUppercase,
            "ascii_lowercase" => StrNorm::AsciiLowercase,
            other => {
                return Err(syn::Error::new(
                    id.span(),
                    format!("unrecognized normalizer `{other}` in `normalize(...)`"),
                ));
            }
        };
        norms.push(norm);
        if !content.is_empty() {
            let _: Token![,] = content.parse()?;
        }
    }
    let mut iter = norms.into_iter();
    let Some(first) = iter.next() else {
        return Err(content.error("`normalize(...)` requires at least one normalizer"));
    };
    Ok((first, iter.collect()))
}

pub fn parse_chars_spec(input: ParseStream<'_>) -> syn::Result<StrPredSpec> {
    let content;
    parenthesized!(content in input);
    let fork = content.fork();
    if let Ok(range) = fork.parse::<ExprRange>()
        && fork.is_empty()
    {
        syn::parse::discouraged::Speculative::advance_to(&content, &fork);
        let (min, max) = validate_inclusive_bound_range(&range, &content)?.into_parts();
        return Ok(StrPredSpec::Chars(min, max));
    }
    let exact_expr: Expr = content.parse()?;
    if !content.is_empty() {
        return Err(content.error("unexpected extra tokens inside `chars(...)`"));
    }
    let exact = parse_usize_bound_expr(&exact_expr, "`chars(...)`")?;
    Ok(StrPredSpec::Chars(exact.clone(), exact))
}

const BYTES_EITHER_LITERALS: &str =
    "`bytes(A | B)` takes two integer literals; a `const` path is not supported here";

pub fn parse_bytes_spec(input: ParseStream<'_>) -> syn::Result<StrPredSpec> {
    let content;
    parenthesized!(content in input);
    let fork = content.fork();
    if let Ok(first) = fork.parse::<syn::LitInt>()
        && fork.parse::<Token![|]>().is_ok()
    {
        syn::parse::discouraged::Speculative::advance_to(&content, &fork);
        crate::validate_exact_int_suffix(
            first.suffix(),
            crate::IntSuffix::Usize,
            first.span(),
            "`bytes(...)`",
        )?;
        let a: usize = first.base10_parse()?;
        let second: syn::LitInt =
            content.parse().map_err(|err| syn::Error::new(err.span(), BYTES_EITHER_LITERALS))?;
        crate::validate_exact_int_suffix(
            second.suffix(),
            crate::IntSuffix::Usize,
            second.span(),
            "`bytes(...)`",
        )?;
        let b: usize = second.base10_parse()?;
        if !content.is_empty() {
            return Err(content.error("unexpected extra tokens inside `bytes(A | B)`"));
        }
        let pair = DistinctPair::try_new(a, b).ok_or_else(|| {
                syn::Error::new(
                    second.span(),
                    "`bytes(A | B)` requires two distinct lengths; use `bytes(N)` for a single exact length",
                )
            })?;
        return Ok(StrPredSpec::BytesEither(pair));
    }
    let fork_range = content.fork();
    if let Ok(range) = fork_range.parse::<ExprRange>()
        && fork_range.is_empty()
    {
        syn::parse::discouraged::Speculative::advance_to(&content, &fork_range);
        let (min, max) = validate_inclusive_bound_range(&range, &content)?.into_parts();
        return Ok(StrPredSpec::Bytes(min, max));
    }
    let exact_expr: Expr = content.parse()?;
    if !content.is_empty() {
        return Err(content.error("unexpected extra tokens inside `bytes(...)`"));
    }
    if matches!(&exact_expr, Expr::Binary(pair) if matches!(pair.op, syn::BinOp::BitOr(_))) {
        return Err(syn::Error::new(exact_expr.span(), BYTES_EITHER_LITERALS));
    }
    let exact = parse_usize_bound_expr(&exact_expr, "`bytes(...)`")?;
    Ok(StrPredSpec::Bytes(exact.clone(), exact))
}

fn validate_inclusive_bound_range(
    range: &ExprRange,
    content: ParseStream<'_>,
) -> syn::Result<UsizeRange> {
    if !content.is_empty() {
        return Err(content.error("unexpected extra tokens inside length range"));
    }
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            let min = parse_usize_bound_expr(start, "length bound")?;
            let max = parse_usize_bound_expr(end, "length bound")?;
            UsizeRange::try_new(min, max).ok_or_else(|| {
                syn::Error::new(range.span(), "length range minimum must be <= maximum")
            })
        }
        _ => Err(syn::Error::new(
            range.span(),
            "length constraints require an inclusive `MIN..=MAX` range",
        )),
    }
}

fn validate_inclusive_range(
    range: &ExprRange,
    content: ParseStream<'_>,
) -> syn::Result<(usize, usize)> {
    if !content.is_empty() {
        return Err(content.error("unexpected extra tokens inside length range"));
    }
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            Ok((parse_usize_expr(start)?, parse_usize_expr(end)?))
        }
        _ => Err(syn::Error::new(
            range.span(),
            "length constraints require an inclusive `MIN..=MAX` range",
        )),
    }
}

pub fn parse_usize_range(input: ParseStream<'_>) -> syn::Result<OrderedRange<usize>> {
    let content;
    parenthesized!(content in input);
    let span = content.span();
    let fork = content.fork();
    let (min, max) = if let Ok(range) = fork.parse::<ExprRange>() {
        syn::parse::discouraged::Speculative::advance_to(&content, &fork);
        validate_inclusive_range(&range, &content)?
    } else {
        let exact_expr: Expr = content.parse()?;
        if !content.is_empty() {
            return Err(content.error("unexpected extra tokens inside length constraint"));
        }
        let exact = parse_usize_expr(&exact_expr)?;
        (exact, exact)
    };
    OrderedRange::try_new(min, max)
        .ok_or_else(|| syn::Error::new(span, "length range minimum must be <= maximum"))
}

pub(crate) fn parse_usize_bound_range(input: ParseStream<'_>) -> syn::Result<UsizeRange> {
    let content;
    parenthesized!(content in input);
    let fork = content.fork();
    if let Ok(range) = fork.parse::<ExprRange>() {
        syn::parse::discouraged::Speculative::advance_to(&content, &fork);
        validate_inclusive_bound_range(&range, &content)
    } else {
        let exact_expr: Expr = content.parse()?;
        if !content.is_empty() {
            return Err(content.error("unexpected extra tokens inside length constraint"));
        }
        let exact = parse_usize_bound_expr(&exact_expr, "length bound")?;
        Ok(UsizeRange::exact(exact))
    }
}

pub(crate) fn parse_usize_bound_expr<T>(expr: &Expr, ctx: &str) -> syn::Result<UsizeBound<T>>
where
    T: core::str::FromStr<Err: core::fmt::Display>,
{
    crate::reject_literal_attrs(expr)?;
    match crate::peel_expr_group(expr) {
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
            crate::validate_exact_int_suffix(
                lit.suffix(),
                crate::IntSuffix::Usize,
                lit.span(),
                ctx,
            )?;
            Ok(UsizeBound::Lit(lit.base10_parse::<T>()?))
        }
        Expr::Path(path) if path.qself.is_none() && path.attrs.is_empty() => {
            Ok(UsizeBound::Const(Box::new(path.clone())))
        }
        _ => Err(syn::Error::new(
            expr.span(),
            "expected a non-negative integer literal or `const` path",
        )),
    }
}

fn parse_usize_expr(expr: &Expr) -> syn::Result<usize> {
    crate::reject_literal_attrs(expr)?;
    if let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = crate::peel_expr_group(expr) {
        crate::validate_exact_int_suffix(
            lit.suffix(),
            crate::IntSuffix::Usize,
            lit.span(),
            "length bound",
        )?;
        lit.base10_parse::<usize>()
    } else {
        Err(syn::Error::new(expr.span(), "expected a non-negative integer literal"))
    }
}

pub fn parse_each_char(input: ParseStream<'_>) -> syn::Result<(CharAtom, Vec<CharAtom>)> {
    let content;
    parenthesized!(content in input);
    let mut atoms = Vec::new();
    while !content.is_empty() {
        let fork = content.fork();
        if let Ok(lit) = fork.parse::<syn::LitChar>() {
            syn::parse::discouraged::Speculative::advance_to(&content, &fork);
            crate::reject_lit_suffix(lit.suffix(), lit.span(), "`each_char(...)`")?;
            atoms.push(CharAtom::Literal(lit.value()));
        } else if content.peek(syn::LitStr) {
            return Err(content.error(
                "`each_char(...)` expects character literals like `'-'`, not string literals",
            ));
        } else {
            let id: Ident = content.parse()?;
            let atom = match id.to_string().as_str() {
                "ascii_uppercase" => CharAtom::AsciiUppercase,
                "ascii_lowercase" => CharAtom::AsciiLowercase,
                "ascii_digit" => CharAtom::AsciiDigit,
                "ascii_alphabetic" => CharAtom::AsciiAlphabetic,
                "ascii_alphanumeric" => CharAtom::AsciiAlphanumeric,
                "ascii_hexdigit" => CharAtom::AsciiHexDigit,
                "ascii_hexdigit_lower" => CharAtom::AsciiHexLower,
                "ascii_hexdigit_upper" => CharAtom::AsciiHexUpper,
                "printable_line" => {
                    return Err(syn::Error::new(
                        id.span(),
                        "use top-level `printable_line` instead of `each_char(printable_line)`",
                    ));
                }
                other => {
                    return Err(syn::Error::new(
                        id.span(),
                        format!("unrecognized character class `{other}` in `each_char(...)`"),
                    ));
                }
            };
            atoms.push(atom);
        }
        if !content.is_empty() {
            let _: Token![|] = content.parse()?;
        }
    }
    let mut iter = atoms.into_iter();
    let Some(first) = iter.next() else {
        return Err(content.error("`each_char(...)` requires at least one character predicate"));
    };
    Ok((first, iter.collect()))
}

pub fn parse_custom_predicate(input: ParseStream<'_>) -> syn::Result<StrPredSpec> {
    let content;
    parenthesized!(content in input);
    let raw_tokens = crate::drain_tokens(&content);
    let preserved = crate::preserve_expr_none_groups(raw_tokens);
    let ty: Type = syn::parse::Parser::parse2(
        |inner: ParseStream<'_>| -> syn::Result<Type> {
            let parsed: Type = inner.parse()?;
            if !inner.is_empty() {
                return Err(inner.error("unexpected extra tokens inside `predicate(...)`"));
            }
            Ok(parsed)
        },
        preserved,
    )?;
    let variant_ident = match crate::peel_type_group(&ty) {
        Type::Path(tp) => tp.path.segments.last().map(|seg| seg.ident.clone()),
        _ => None,
    };
    let Some(variant_ident) = variant_ident else {
        return Err(syn::Error::new(ty.span(), "expected a named predicate type"));
    };
    Ok(StrPredSpec::Custom(variant_ident, Box::new(ty)))
}

fn char_atom_tokens(atom: &CharAtom) -> TokenStream {
    match atom {
        CharAtom::AsciiUppercase => quote!(::verin::AsciiUppercase),
        CharAtom::AsciiLowercase => quote!(::verin::AsciiLowercase),
        CharAtom::AsciiDigit => quote!(::verin::AsciiDigit),
        CharAtom::AsciiAlphabetic => quote!(::verin::AsciiAlphabetic),
        CharAtom::AsciiAlphanumeric => quote!(::verin::AsciiAlphanumeric),
        CharAtom::AsciiHexDigit => quote!(::verin::AsciiHexDigit),
        CharAtom::AsciiHexLower => quote!(::verin::AsciiHexLower),
        CharAtom::AsciiHexUpper => quote!(::verin::AsciiHexUpper),
        CharAtom::Literal(c) => {
            if c.is_ascii() {
                let b = *c as u8;
                quote!(::verin::AsciiByte<#b>)
            } else {
                quote!(::verin::CharLiteral<#c>)
            }
        }
    }
}

fn char_pred_tokens(first: &CharAtom, rest: &[CharAtom]) -> TokenStream {
    if rest.is_empty() {
        return char_atom_tokens(first);
    }
    let mid = rest.len() / 2;
    let left = char_pred_tokens(first, &rest[..mid]);
    let right = char_pred_tokens(&rest[mid], &rest[mid + 1..]);
    quote!(::verin::CharOr<#left, #right>)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectiveTrim {
    Unicode,
    Ascii,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectiveCase {
    Upper,
    Lower,
}

struct EffectiveNormPlan {
    norm_ty: TokenStream,
    post_pred_ty: TokenStream,
    trim: Option<EffectiveTrim>,
    case: Option<EffectiveCase>,
    verus_fns: Option<Vec<(TokenStream, TokenStream)>>,
}

fn plan_effective_normalizers(norms: &[StrNorm]) -> Option<EffectiveNormPlan> {
    let mut trim: Option<EffectiveTrim> = None;
    let mut case: Option<EffectiveCase> = None;
    for norm in norms {
        match norm {
            StrNorm::Trim => trim = Some(EffectiveTrim::Unicode),
            StrNorm::TrimAscii => {
                if trim.is_none() {
                    trim = Some(EffectiveTrim::Ascii);
                }
            }
            StrNorm::AsciiUppercase => case = Some(EffectiveCase::Upper),
            StrNorm::AsciiLowercase => case = Some(EffectiveCase::Lower),
        }
    }
    let (norm_ty, post_pred_ty, verus_fns) = match (trim, case) {
        (None, None) => return None,
        (Some(EffectiveTrim::Unicode), None) => {
            (quote!(::verin::Trim), quote!(::verin::IsTrimmed), None)
        }
        (Some(EffectiveTrim::Ascii), None) => (
            quote!(::verin::TrimAscii),
            quote!(::verin::IsAsciiTrimmed),
            Some(vec![(
                quote!(::verin::__private::__verus_internal::verus_trim_ascii_string),
                quote!(::verin::__private::__verus_internal::spec_trim_ascii_chars),
            )]),
        ),
        (None, Some(EffectiveCase::Upper)) => (
            quote!(::verin::ToAsciiUppercase),
            quote!(::verin::IsAsciiUppercase),
            Some(vec![(
                quote!(::verin::__private::__verus_internal::verus_ascii_uppercase_string),
                quote!(::verin::__private::__verus_internal::spec_ascii_upper_chars),
            )]),
        ),
        (None, Some(EffectiveCase::Lower)) => (
            quote!(::verin::ToAsciiLowercase),
            quote!(::verin::IsAsciiLowercase),
            Some(vec![(
                quote!(::verin::__private::__verus_internal::verus_ascii_lowercase_string),
                quote!(::verin::__private::__verus_internal::spec_ascii_lower_chars),
            )]),
        ),
        (Some(EffectiveTrim::Unicode), Some(EffectiveCase::Upper)) => (
            quote!(::verin::Chain<::verin::Trim, ::verin::ToAsciiUppercase>),
            quote!(::verin::And<::verin::IsTrimmed, ::verin::IsAsciiUppercase>),
            None,
        ),
        (Some(EffectiveTrim::Unicode), Some(EffectiveCase::Lower)) => (
            quote!(::verin::Chain<::verin::Trim, ::verin::ToAsciiLowercase>),
            quote!(::verin::And<::verin::IsTrimmed, ::verin::IsAsciiLowercase>),
            None,
        ),
        (Some(EffectiveTrim::Ascii), Some(EffectiveCase::Upper)) => (
            quote!(::verin::Chain<::verin::TrimAscii, ::verin::ToAsciiUppercase>),
            quote!(::verin::And<::verin::IsAsciiTrimmed, ::verin::IsAsciiUppercase>),
            Some(vec![
                (
                    quote!(::verin::__private::__verus_internal::verus_trim_ascii_string),
                    quote!(::verin::__private::__verus_internal::spec_trim_ascii_chars),
                ),
                (
                    quote!(::verin::__private::__verus_internal::verus_ascii_uppercase_string),
                    quote!(::verin::__private::__verus_internal::spec_ascii_upper_chars),
                ),
            ]),
        ),
        (Some(EffectiveTrim::Ascii), Some(EffectiveCase::Lower)) => (
            quote!(::verin::Chain<::verin::TrimAscii, ::verin::ToAsciiLowercase>),
            quote!(::verin::And<::verin::IsAsciiTrimmed, ::verin::IsAsciiLowercase>),
            Some(vec![
                (
                    quote!(::verin::__private::__verus_internal::verus_trim_ascii_string),
                    quote!(::verin::__private::__verus_internal::spec_trim_ascii_chars),
                ),
                (
                    quote!(::verin::__private::__verus_internal::verus_ascii_lowercase_string),
                    quote!(::verin::__private::__verus_internal::spec_ascii_lower_chars),
                ),
            ]),
        ),
    };
    Some(EffectiveNormPlan { norm_ty, post_pred_ty, trim, case, verus_fns })
}

struct CompiledPred {
    pred_ty: TokenStream,
    gate_assert: TokenStream,
    variants: Vec<ErrorVariantSpec>,
    map_arms: Vec<TokenStream>,
    map_fn: TokenStream,
}

struct StrBinders<'a> {
    empty: Option<BuiltinVariantKey>,
    fmt: &'a Ident,
    err: &'a Ident,
    actual: &'a Ident,
    byte_offset: &'a Ident,
    byte: &'a Ident,
    ch: &'a Ident,
}

fn compile_path_pred(
    err_name: &Ident,
    binders: &StrBinders<'_>,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    let f_var = binders.fmt;
    let err_var = binders.err;
    let byte_offset_var = binders.byte_offset;
    let byte_var = binders.byte;
    // The kernel predicate still returns PathError; map the unreachable empty
    // arm to the earlier length error for empty input in both Rust and Verus.
    let empty = match binders.empty {
        Some(BuiltinVariantKey::ByteLen) => quote!(#err_name::ByteLen { actual: 0 }),
        Some(BuiltinVariantKey::CharLen) => quote!(#err_name::CharLen { actual: 0 }),
        _ => quote!(#err_name::Empty),
    };
    let p_empty = wrapper(quote!(::verin::PathError::Empty));
    let p_byte = wrapper(
        quote!(::verin::PathError::ForbiddenByte { byte_offset: #byte_offset_var, byte: #byte_var }),
    );
    let p_abs = wrapper(quote!(::verin::PathError::AbsoluteRoot));
    let p_eseg = wrapper(quote!(::verin::PathError::EmptySegment));
    let p_cur = wrapper(quote!(::verin::PathError::CurrentSegment));
    let p_par = wrapper(quote!(::verin::PathError::ParentSegment));
    CompiledPred {
        pred_ty: quote!(::verin::NormalRelativePath),
        gate_assert: quote! {},
        variants: vec![
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::Empty),
                def: quote! { /// Path was empty.
                Empty, },
                display: quote! { Self::Empty => ::core::fmt::Formatter::write_str(#f_var, "path must not be empty"), },
            },
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::ForbiddenByte),
                def: quote! { /// Path contained a backslash, NUL, or control byte.
                ForbiddenByte {
                    /// Byte offset of the first offending byte.
                    byte_offset: ::core::primitive::usize,
                    /// Offending byte value.
                    byte: ::core::primitive::u8,
                }, },
                display: quote! { Self::ForbiddenByte { byte_offset: #byte_offset_var, byte: #byte_var } => ::core::write!(#f_var, "forbidden path byte 0x{:02x} at offset {}", #byte_var, #byte_offset_var), },
            },
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::AbsoluteRoot),
                def: quote! { /// Path began with an absolute root or drive prefix.
                AbsoluteRoot, },
                display: quote! { Self::AbsoluteRoot => ::core::fmt::Formatter::write_str(#f_var, "path must not start with `/` or a Windows drive prefix"), },
            },
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::EmptySegment),
                def: quote! { /// Path contained an empty segment.
                EmptySegment, },
                display: quote! { Self::EmptySegment => ::core::fmt::Formatter::write_str(#f_var, "path must not contain empty segments"), },
            },
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::CurrentSegment),
                def: quote! { /// Path contained a `.` segment.
                CurrentSegment, },
                display: quote! { Self::CurrentSegment => ::core::fmt::Formatter::write_str(#f_var, "normalized path must not contain `.` segments"), },
            },
            ErrorVariantSpec {
                key: VariantKey::Builtin(BuiltinVariantKey::ParentSegment),
                def: quote! { /// Path contained a `..` parent-directory segment.
                ParentSegment, },
                display: quote! { Self::ParentSegment => ::core::fmt::Formatter::write_str(#f_var, "path must not contain `..` parent segments"), },
            },
        ],
        map_arms: vec![
            quote! { #p_empty => #empty, },
            quote! { #p_byte => #err_name::ForbiddenByte { byte_offset: #byte_offset_var, byte: #byte_var }, },
            quote! { #p_abs => #err_name::AbsoluteRoot, },
            quote! { #p_eseg => #err_name::EmptySegment, },
            quote! { #p_cur => #err_name::CurrentSegment, },
            quote! { #p_par => #err_name::ParentSegment, },
        ],
        map_fn: quote! {
            |#err_var| match #err_var {
                ::verin::PathError::Empty => #empty,
                ::verin::PathError::ForbiddenByte { byte_offset: #byte_offset_var, byte: #byte_var } => {
                    #err_name::ForbiddenByte { byte_offset: #byte_offset_var, byte: #byte_var }
                }
                ::verin::PathError::AbsoluteRoot => #err_name::AbsoluteRoot,
                ::verin::PathError::EmptySegment => #err_name::EmptySegment,
                ::verin::PathError::CurrentSegment => #err_name::CurrentSegment,
                ::verin::PathError::ParentSegment => #err_name::ParentSegment,
            }
        },
    }
}

#[allow(clippy::too_many_lines)]
fn compile_single_pred(
    spec: &StrPredSpec,
    owner: &Ident,
    err_name: &Ident,
    binders: &StrBinders<'_>,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    let f_var = binders.fmt;
    let actual_var = binders.actual;
    let byte_offset_var = binders.byte_offset;
    let ch_var = binders.ch;
    let err_var = binders.err;
    match spec {
        StrPredSpec::Chars(min, max) => {
            let min = min.const_usize_arg(owner);
            let max = max.const_usize_arg(owner);
            let pat = wrapper(quote!(::verin::CharLenError { actual: #actual_var }));
            CompiledPred {
                pred_ty: quote!(::verin::LenChars<#min, #max>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>();),
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::CharLen),
                    def: quote! {
                        /// Character count fell outside the allowed range.
                        CharLen {
                            /// Observed Unicode scalar count.
                            actual: ::core::primitive::usize,
                        },
                    },
                    display: quote! {
                        Self::CharLen { actual: #actual_var } => {
                            ::core::write!(#f_var, "character count {} is out of allowed range", #actual_var)
                        }
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::CharLen { actual: #actual_var },
                }],
                map_fn: quote! {
                    |::verin::CharLenError { actual: #actual_var }| #err_name::CharLen { actual: #actual_var }
                },
            }
        }
        StrPredSpec::Bytes(min, max) => {
            let min = min.const_usize_arg(owner);
            let max = max.const_usize_arg(owner);
            let pat = wrapper(quote!(::verin::ByteLenError { actual: #actual_var }));
            CompiledPred {
                pred_ty: quote!(::verin::LenBytes<#min, #max>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>();),
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::ByteLen),
                    def: quote! {
                        /// UTF-8 byte length fell outside the allowed range.
                        ByteLen {
                            /// Observed UTF-8 byte length.
                            actual: ::core::primitive::usize,
                        },
                    },
                    display: quote! {
                        Self::ByteLen { actual: #actual_var } => {
                            ::core::write!(#f_var, "byte length {} is out of allowed range", #actual_var)
                        }
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::ByteLen { actual: #actual_var },
                }],
                map_fn: quote! {
                    |::verin::ByteLenError { actual: #actual_var }| #err_name::ByteLen { actual: #actual_var }
                },
            }
        }
        StrPredSpec::BytesEither(pair) => {
            let (a, b) = (pair.first(), pair.second());
            let pat = wrapper(quote!(::verin::ByteLenError { actual: #actual_var }));
            CompiledPred {
                pred_ty: quote!(::verin::LenBytesEither<#a, #b>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenEitherGate<#a, #b>>();),
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::ByteLen),
                    def: quote! {
                        /// UTF-8 byte length was not one of the allowed lengths.
                        ByteLen {
                            /// Observed UTF-8 byte length.
                            actual: ::core::primitive::usize,
                        },
                    },
                    display: quote! {
                        Self::ByteLen { actual: #actual_var } => {
                            ::core::write!(#f_var, "byte length {} is out of allowed range", #actual_var)
                        }
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::ByteLen { actual: #actual_var },
                }],
                map_fn: quote! {
                    |::verin::ByteLenError { actual: #actual_var }| #err_name::ByteLen { actual: #actual_var }
                },
            }
        }
        StrPredSpec::NonEmpty => {
            let pat = wrapper(quote!(::verin::EmptyError));
            CompiledPred {
                pred_ty: quote!(::verin::NonEmpty),
                gate_assert: quote! {},
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::Empty),
                    def: quote! {
                        /// String was empty.
                        Empty,
                    },
                    display: quote! {
                        Self::Empty => ::core::fmt::Formatter::write_str(#f_var, "string must not be empty"),
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::Empty,
                }],
                map_fn: quote! {
                    |::verin::EmptyError| #err_name::Empty
                },
            }
        }
        StrPredSpec::EachChar(first, rest) => {
            let char_ty = char_pred_tokens(first, rest);
            let pat = wrapper(
                quote!(::verin::InvalidCharError { byte_offset: #byte_offset_var, ch: #ch_var }),
            );
            CompiledPred {
                pred_ty: quote!(::verin::EachChar<#char_ty>),
                gate_assert: quote! {},
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::InvalidChar),
                    def: quote! {
                        /// Character violated the allowed character class.
                        InvalidChar {
                            /// UTF-8 byte offset of the offending character.
                            byte_offset: ::core::primitive::usize,
                            /// Offending character.
                            ch: ::core::primitive::char,
                        },
                    },
                    display: quote! {
                        Self::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var } => {
                            ::core::write!(#f_var, "invalid character {:?} at byte offset {}", #ch_var, #byte_offset_var)
                        }
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var },
                }],
                map_fn: quote! {
                    |::verin::InvalidCharError { byte_offset: #byte_offset_var, ch: #ch_var }| {
                        #err_name::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var }
                    }
                },
            }
        }
        StrPredSpec::PrintableLine => {
            let pat = wrapper(
                quote!(::verin::InvalidCharError { byte_offset: #byte_offset_var, ch: #ch_var }),
            );
            CompiledPred {
                pred_ty: quote!(::verin::PrintableLine),
                gate_assert: quote! {},
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Builtin(BuiltinVariantKey::InvalidChar),
                    def: quote! {
                        /// Character violated the allowed character class.
                        InvalidChar {
                            /// UTF-8 byte offset of the offending character.
                            byte_offset: ::core::primitive::usize,
                            /// Offending character.
                            ch: ::core::primitive::char,
                        },
                    },
                    display: quote! {
                        Self::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var } => {
                            ::core::write!(#f_var, "invalid character {:?} at byte offset {}", #ch_var, #byte_offset_var)
                        }
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var },
                }],
                map_fn: quote! {
                    |::verin::InvalidCharError { byte_offset: #byte_offset_var, ch: #ch_var }| {
                        #err_name::InvalidChar { byte_offset: #byte_offset_var, ch: #ch_var }
                    }
                },
            }
        }
        StrPredSpec::NormalRelativePath => compile_path_pred(err_name, binders, wrapper),
        StrPredSpec::Custom(variant_ident, ty) => {
            let pat = wrapper(quote!(#err_var));
            CompiledPred {
                pred_ty: quote!(#ty),
                gate_assert: quote! {},
                variants: vec![ErrorVariantSpec {
                    key: VariantKey::Custom(variant_ident.to_string()),
                    def: quote! {
                        /// Custom domain predicate rejection.
                        #variant_ident(<#ty as ::verin::Predicate<::core::primitive::str>>::Error),
                    },
                    display: quote! {
                        Self::#variant_ident(#err_var) => ::core::fmt::Display::fmt(#err_var, #f_var),
                    },
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::#variant_ident(#err_var),
                }],
                map_fn: quote!(#err_name::#variant_ident),
            }
        }
    }
}

fn compile_pred_list(
    first: &StrPredSpec,
    rest: &[StrPredSpec],
    owner: &Ident,
    err_name: &Ident,
    binders: &StrBinders<'_>,
    fold_fn: &Ident,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    let [next, tail @ ..] = rest else {
        return compile_single_pred(first, owner, err_name, binders, wrapper);
    };
    let left_wrap = |inner: TokenStream| wrapper(quote!(::verin::Either::Left(#inner)));
    let right_wrap = |inner: TokenStream| wrapper(quote!(::verin::Either::Right(#inner)));

    let left = compile_single_pred(first, owner, err_name, binders, &left_wrap);
    let right = compile_pred_list(next, tail, owner, err_name, binders, fold_fn, &right_wrap);

    let l_ty = left.pred_ty;
    let r_ty = right.pred_ty;
    let l_gate = left.gate_assert;
    let r_gate = right.gate_assert;
    let l_fn = left.map_fn;
    let r_fn = right.map_fn;
    let err_var = binders.err;

    let mut variants = left.variants;
    for spec in right.variants {
        if !variants.iter().any(|existing| existing.key == spec.key) {
            variants.push(spec);
        }
    }
    let mut map_arms = left.map_arms;
    map_arms.extend(right.map_arms);

    CompiledPred {
        pred_ty: quote!(::verin::And<#l_ty, #r_ty>),
        gate_assert: quote!(#l_gate #r_gate),
        variants,
        map_arms,
        map_fn: quote! {
            |#err_var| #fold_fn(#err_var, #l_fn, #r_fn)
        },
    }
}

fn pred_schema_expr(pred: &StrPredSpec, owner: &Ident) -> TokenStream {
    match pred {
        StrPredSpec::Chars(min, max) => {
            let min = min.const_usize_arg(owner);
            let max = max.const_usize_arg(owner);
            quote!(<::verin::LenChars<#min, #max> as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::Bytes(min, max) => {
            let min = min.const_usize_arg(owner);
            let max = max.const_usize_arg(owner);
            quote!(<::verin::LenBytes<#min, #max> as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::BytesEither(pair) => {
            let (a, b) = (pair.first(), pair.second());
            quote!(<::verin::LenBytesEither<#a, #b> as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::NonEmpty => quote!(<::verin::NonEmpty as ::verin::StrSchemaOf>::str_schema()),
        StrPredSpec::EachChar(first, rest) => {
            let char_ty = char_pred_tokens(first, rest);
            quote!(<::verin::EachChar<#char_ty> as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::PrintableLine => {
            quote!(<::verin::PrintableLine as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::NormalRelativePath => {
            quote!(<::verin::NormalRelativePath as ::verin::StrSchemaOf>::str_schema())
        }
        StrPredSpec::Custom(_, _) => quote!(::verin::Schema::Str {
            min_chars: 0,
            max_chars: ::core::option::Option::None,
            min_bytes: 0,
            max_bytes: ::core::option::Option::None,
            charset: ::verin::CharSet::ANY,
            opaque: true,
        }),
    }
}

#[cfg(feature = "proptest")]
fn pred_sample_hint_expr(pred: &StrPredSpec) -> Option<TokenStream> {
    match pred {
        StrPredSpec::BytesEither(pair) => {
            let (a, b) = (pair.first(), pair.second());
            Some(
                quote!(<::verin::LenBytesEither<#a, #b> as ::verin::StrSchemaOf>::__str_sample_hint()),
            )
        }
        StrPredSpec::EachChar(first, rest) => {
            let char_ty = char_pred_tokens(first, rest);
            Some(quote!(<::verin::EachChar<#char_ty> as ::verin::StrSchemaOf>::__str_sample_hint()))
        }
        StrPredSpec::NormalRelativePath => {
            Some(quote!(<::verin::NormalRelativePath as ::verin::StrSchemaOf>::__str_sample_hint()))
        }
        StrPredSpec::Custom(_, ty) => {
            Some(quote!(::verin::__private::PredicateHint::<#ty>::SELECT.__verin_sample_hint()))
        }
        StrPredSpec::Chars(..)
        | StrPredSpec::Bytes(..)
        | StrPredSpec::NonEmpty
        | StrPredSpec::PrintableLine => None,
    }
}

fn char_atom_charset(atom: &CharAtom) -> verin_core::CharSet {
    match atom {
        CharAtom::AsciiUppercase => verin_core::CharSet::ASCII_UPPERCASE,
        CharAtom::AsciiLowercase => verin_core::CharSet::ASCII_LOWERCASE,
        CharAtom::AsciiDigit => verin_core::CharSet::ASCII_DIGIT,
        CharAtom::AsciiAlphabetic => verin_core::CharSet::ASCII_ALPHABETIC,
        CharAtom::AsciiAlphanumeric => verin_core::CharSet::ASCII_ALPHANUMERIC,
        CharAtom::AsciiHexDigit => verin_core::CharSet::ASCII_HEX_DIGIT,
        CharAtom::AsciiHexLower => verin_core::CharSet::ASCII_HEX_LOWER,
        CharAtom::AsciiHexUpper => verin_core::CharSet::ASCII_HEX_UPPER,
        CharAtom::Literal(c) => verin_core::CharSet::literal(*c),
    }
}

fn clause_charset(first: &CharAtom, rest: &[CharAtom]) -> verin_core::CharSet {
    rest.iter().fold(char_atom_charset(first), |set, atom| set.union(char_atom_charset(atom)))
}

const UNSATISFIABLE_STR_LENGTHS_MSG: &str =
    "combined string length constraints leave no valid string";
const SAFE_32BIT_CHAR_LIMIT: usize = (u32::MAX as usize) / 4;

#[derive(Clone)]
enum ExactNonAscii {
    All,
    Only(Vec<char>),
}

#[derive(Clone)]
struct ExactCharset {
    ascii_mask: u128,
    non_ascii: ExactNonAscii,
}

impl ExactCharset {
    fn from_domain(args: &StrDomainArgs, case: Option<EffectiveCase>) -> Self {
        let mut cs = Self { ascii_mask: u128::MAX, non_ascii: ExactNonAscii::All };
        for pred in args.predicates() {
            match pred {
                StrPredSpec::EachChar(first, rest) => {
                    let mut clause_ascii = 0_u128;
                    let mut clause_non_ascii = Vec::new();
                    for atom in core::iter::once(first).chain(rest) {
                        match atom {
                            CharAtom::Literal(ch) if !ch.is_ascii() => {
                                if !clause_non_ascii.contains(ch) {
                                    clause_non_ascii.push(*ch);
                                }
                            }
                            other => clause_ascii |= char_atom_charset(other).ascii_mask,
                        }
                    }
                    cs.ascii_mask &= clause_ascii;
                    cs.non_ascii = match cs.non_ascii {
                        ExactNonAscii::All => ExactNonAscii::Only(clause_non_ascii),
                        ExactNonAscii::Only(prev) => ExactNonAscii::Only(
                            prev.into_iter().filter(|c| clause_non_ascii.contains(c)).collect(),
                        ),
                    };
                }
                StrPredSpec::PrintableLine => {
                    cs.ascii_mask &= verin_core::CharSet::PRINTABLE_LINE.ascii_mask;
                    cs.non_ascii = ExactNonAscii::Only(Vec::new());
                }
                _ => {}
            }
        }
        match case {
            Some(EffectiveCase::Upper) => {
                cs.ascii_mask &= !verin_core::CharSet::ASCII_LOWERCASE.ascii_mask;
            }
            Some(EffectiveCase::Lower) => {
                cs.ascii_mask &= !verin_core::CharSet::ASCII_UPPERCASE.ascii_mask;
            }
            None => {}
        }
        cs
    }

    fn is_empty(&self) -> bool {
        self.ascii_mask == 0
            && matches!(&self.non_ascii, ExactNonAscii::Only(chars) if chars.is_empty())
    }

    fn all_stripped_by(&self, trim: EffectiveTrim) -> bool {
        const ASCII_WS: u128 = (1 << 0x09) | (1 << 0x0a) | (1 << 0x0c) | (1 << 0x0d) | (1 << 0x20);
        const UNICODE_ASCII_WS: u128 = ASCII_WS | (1 << 0x0b);
        match trim {
            EffectiveTrim::Ascii => {
                (self.ascii_mask & !ASCII_WS) == 0
                    && matches!(&self.non_ascii, ExactNonAscii::Only(chars) if chars.is_empty())
            }
            EffectiveTrim::Unicode => {
                (self.ascii_mask & !UNICODE_ASCII_WS) == 0
                    && matches!(
                        &self.non_ascii,
                        ExactNonAscii::Only(chars) if chars.iter().all(|c| c.is_whitespace())
                    )
            }
        }
    }

    fn utf8_width_mask(&self) -> u8 {
        let mut mask = u8::from(self.ascii_mask != 0);
        match &self.non_ascii {
            ExactNonAscii::All => mask |= 0b1110,
            ExactNonAscii::Only(chars) => {
                for &ch in chars {
                    mask |= 1_u8 << (ch.len_utf8() - 1);
                }
            }
        }
        mask
    }
}

fn effective_path_min_and_width_mask(
    exact_charset: &ExactCharset,
    trim: Option<EffectiveTrim>,
    is_path_domain: bool,
) -> (usize, u8) {
    let path_allowed_ascii = verin_core::CharSet::PRINTABLE_LINE.ascii_mask & !(1_u128 << b'\\');
    let path_min_len = if is_path_domain {
        let non_slash_ascii = (exact_charset.ascii_mask & path_allowed_ascii) & !(1_u128 << b'/');
        if non_slash_ascii == (1_u128 << b'.')
            && matches!(&exact_charset.non_ascii, ExactNonAscii::Only(v) if v.is_empty())
        {
            3_usize
        } else {
            1_usize
        }
    } else {
        0_usize
    };
    let mut eff_charset = exact_charset.clone();
    if is_path_domain {
        eff_charset.ascii_mask &= path_allowed_ascii;
    }
    let width_mask = if trim.is_some_and(|t| eff_charset.all_stripped_by(t)) {
        0_u8
    } else {
        eff_charset.utf8_width_mask()
    };
    (path_min_len, width_mask)
}

#[derive(Default)]
struct StrBoundLists {
    lit_mins: Vec<usize>,
    lit_maxs: Vec<usize>,
    const_mins: Vec<TokenStream>,
    const_maxs: Vec<TokenStream>,
}

impl StrBoundLists {
    fn push_range(
        &mut self,
        name: &Ident,
        lo: &UsizeBound,
        hi: &UsizeBound,
        range_order_checks: &mut Vec<TokenStream>,
        has_const_bound: &mut bool,
        has_wide_lit_bound: &mut bool,
    ) {
        let lo_expr = lo.const_usize_arg(name);
        let hi_expr = hi.const_usize_arg(name);
        self.const_mins.push(lo_expr.clone());
        self.const_maxs.push(hi_expr.clone());
        if let (Some(l), Some(h)) = (lo.lit_value(), hi.lit_value()) {
            self.lit_mins.push(l);
            self.lit_maxs.push(h);
            if l > SAFE_32BIT_CHAR_LIMIT || h > SAFE_32BIT_CHAR_LIMIT {
                *has_wide_lit_bound = true;
            }
        } else {
            *has_const_bound = true;
            range_order_checks.push(quote!((#lo_expr) <= (#hi_expr)));
        }
    }

    fn push_min(&mut self, min: usize) {
        self.lit_mins.push(min);
        self.const_mins.push(quote!(#min));
    }
}

fn check_str_length_satisfiability(
    name: &Ident,
    args: &StrDomainArgs,
    discrete: &[usize],
    exact_charset: &ExactCharset,
    trim: Option<EffectiveTrim>,
    is_path_domain: bool,
) -> syn::Result<TokenStream> {
    if exact_charset.is_empty() {
        return Ok(TokenStream::new());
    }
    let single_lit_inverted = args.predicates().any(|p| match p {
        StrPredSpec::Chars(UsizeBound::Lit(lo), UsizeBound::Lit(hi))
        | StrPredSpec::Bytes(UsizeBound::Lit(lo), UsizeBound::Lit(hi)) => lo > hi,
        _ => false,
    });
    if single_lit_inverted {
        return Ok(TokenStream::new());
    }

    let (path_min_len, eff_width_mask) =
        effective_path_min_and_width_mask(exact_charset, trim, is_path_domain);

    let mut char_bounds = StrBoundLists::default();
    let mut byte_bounds = StrBoundLists::default();
    let mut range_order_checks = Vec::new();
    let mut has_const_bound = false;
    let mut has_wide_lit_bound = discrete.iter().any(|&b| b > SAFE_32BIT_CHAR_LIMIT);

    for pred in args.predicates() {
        match pred {
            StrPredSpec::Chars(lo, hi) => char_bounds.push_range(
                name,
                lo,
                hi,
                &mut range_order_checks,
                &mut has_const_bound,
                &mut has_wide_lit_bound,
            ),
            StrPredSpec::Bytes(lo, hi) => byte_bounds.push_range(
                name,
                lo,
                hi,
                &mut range_order_checks,
                &mut has_const_bound,
                &mut has_wide_lit_bound,
            ),
            StrPredSpec::NonEmpty => {
                char_bounds.push_min(1);
                byte_bounds.push_min(1);
            }
            StrPredSpec::NormalRelativePath => {
                char_bounds.push_min(path_min_len);
                byte_bounds.push_min(path_min_len);
            }
            _ => {}
        }
    }

    if has_const_bound || has_wide_lit_bound {
        let char_mins = &char_bounds.const_mins;
        let char_maxs = &char_bounds.const_maxs;
        let byte_mins = &byte_bounds.const_mins;
        let byte_maxs = &byte_bounds.const_maxs;
        let sat_call = quote! {
            ::verin::__private::str_lengths_satisfiable(
                &[#(#char_mins),*],
                &[#(#char_maxs),*],
                &[#(#byte_mins),*],
                &[#(#byte_maxs),*],
                &[#(#discrete),*],
                #eff_width_mask,
            )
        };
        let cond = if range_order_checks.is_empty() {
            sat_call
        } else {
            quote!(!(#(#range_order_checks)&&*) || #sat_call)
        };
        return Ok(quote! {
            const _: () = ::core::assert!(#cond, #UNSATISFIABLE_STR_LENGTHS_MSG);
        });
    }

    if !verin_core::str_lengths_satisfiable(
        &char_bounds.lit_mins,
        &char_bounds.lit_maxs,
        &byte_bounds.lit_mins,
        &byte_bounds.lit_maxs,
        discrete,
        eff_width_mask,
    ) {
        return Err(syn::Error::new(name.span(), UNSATISFIABLE_STR_LENGTHS_MSG));
    }
    Ok(TokenStream::new())
}

/// ASCII characters that can cause a non-empty `NormalRelativePath` to fail:
/// control/DEL bytes, `\`, `/`, `:`, and `.`.
const PATH_SPECIAL: verin_core::CharSet = verin_core::CharSet {
    ascii_mask: 0xffff_ffff | 1 << b'\\' | 1 << 0x7f | 1 << b'/' | 1 << b':' | 1 << b'.',
    allow_non_ascii: false,
};

#[derive(Clone, Copy)]
enum PostAtomKind {
    TrimUnicode,
    TrimAscii,
    AsciiUpper,
    AsciiLower,
}

fn char_atom_implies_post(atom: &CharAtom, post: PostAtomKind) -> bool {
    match (atom, post) {
        (
            CharAtom::AsciiUppercase
            | CharAtom::AsciiLowercase
            | CharAtom::AsciiDigit
            | CharAtom::AsciiAlphabetic
            | CharAtom::AsciiAlphanumeric
            | CharAtom::AsciiHexDigit
            | CharAtom::AsciiHexLower
            | CharAtom::AsciiHexUpper,
            PostAtomKind::TrimUnicode | PostAtomKind::TrimAscii,
        )
        | (
            CharAtom::AsciiUppercase | CharAtom::AsciiDigit | CharAtom::AsciiHexUpper,
            PostAtomKind::AsciiUpper,
        )
        | (
            CharAtom::AsciiLowercase | CharAtom::AsciiDigit | CharAtom::AsciiHexLower,
            PostAtomKind::AsciiLower,
        ) => true,
        (CharAtom::Literal(c), PostAtomKind::TrimUnicode) => !c.is_whitespace(),
        (CharAtom::Literal(c), PostAtomKind::TrimAscii) => !c.is_ascii_whitespace(),
        (CharAtom::Literal(c), PostAtomKind::AsciiUpper) => !c.is_ascii_lowercase(),
        (CharAtom::Literal(c), PostAtomKind::AsciiLower) => !c.is_ascii_uppercase(),
        _ => false,
    }
}

fn single_pred_implies_post(pred: &StrPredSpec, post: PostAtomKind) -> bool {
    match pred {
        StrPredSpec::EachChar(first, rest) => {
            core::iter::once(first).chain(rest).all(|atom| char_atom_implies_post(atom, post))
        }
        StrPredSpec::Chars(_, UsizeBound::Lit(0)) | StrPredSpec::Bytes(_, UsizeBound::Lit(0)) => {
            true
        }
        _ => false,
    }
}

fn witness_for_single_post(
    first: &StrPredSpec,
    rest: &[StrPredSpec],
    post: PostAtomKind,
) -> Option<TokenStream> {
    let [next, tail @ ..] = rest else {
        return single_pred_implies_post(first, post)
            .then(|| quote!(::verin::__private::StrImpliesHere));
    };
    if single_pred_implies_post(first, post) {
        return Some(quote!(
            ::verin::__private::StrImpliesLeft<::verin::__private::StrImpliesHere>
        ));
    }
    let inner = witness_for_single_post(next, tail, post)?;
    Some(quote!(::verin::__private::StrImpliesRight<#inner>))
}

fn plan_implied_post_witness(
    first: &StrPredSpec,
    rest: &[StrPredSpec],
    plan: Option<&EffectiveNormPlan>,
) -> Option<TokenStream> {
    let trim_kind = plan.and_then(|p| p.trim).map(|t| match t {
        EffectiveTrim::Unicode => PostAtomKind::TrimUnicode,
        EffectiveTrim::Ascii => PostAtomKind::TrimAscii,
    });
    let case_kind = plan.and_then(|p| p.case).map(|c| match c {
        EffectiveCase::Upper => PostAtomKind::AsciiUpper,
        EffectiveCase::Lower => PostAtomKind::AsciiLower,
    });
    match (trim_kind, case_kind) {
        (Some(tk), Some(ck)) => {
            let wl = witness_for_single_post(first, rest, tk)?;
            let wr = witness_for_single_post(first, rest, ck)?;
            Some(quote!(::verin::__private::StrImpliesPair<#wl, #wr>))
        }
        (Some(tk), None) => witness_for_single_post(first, rest, tk),
        (None, Some(ck)) => witness_for_single_post(first, rest, ck),
        (None, None) => None,
    }
}

// Track facts established by earlier checks so unreachable later error variants
// are omitted while schemas and deserialization caps still use written clauses.
pub(crate) struct StrPlan {
    pub(crate) rest: Vec<StrPredSpec>,
    empty: Option<BuiltinVariantKey>,
    min_bytes: usize,
    max_bytes: usize,
    min_chars: usize,
    max_chars: usize,
    alphabet: verin_core::CharSet,
}

impl StrPlan {
    fn implied_min_chars(&self) -> usize {
        if self.alphabet.allow_non_ascii {
            self.min_chars
        } else {
            self.min_chars.max(self.min_bytes)
        }
    }

    fn implied_max_bytes(&self) -> usize {
        if self.alphabet.allow_non_ascii {
            self.max_bytes
        } else {
            self.max_bytes.min(self.max_chars)
        }
    }
    // Schema buckets non-ASCII literals together, so compare literals directly.
    fn allows_literal(&self, first: &StrPredSpec, atom: &CharAtom) -> bool {
        let CharAtom::Literal(ch) = atom else {
            return true;
        };
        let mut checks = core::iter::once(first).chain(&self.rest);
        // With at most one scalar, its width must be the entire byte length.
        let single = checks.clone().any(|p| matches!(p, StrPredSpec::Chars(_, UsizeBound::Lit(1))));
        ch.len_utf8() <= self.max_bytes
            && checks.all(|pred| match pred {
                StrPredSpec::PrintableLine => verin_core::CharSet::PRINTABLE_LINE.contains(*ch),
                StrPredSpec::Bytes(lo, _) if single => ch.len_utf8() >= lo.lit_value().unwrap_or(0),
                StrPredSpec::BytesEither(pair) if single => {
                    [pair.first(), pair.second()].contains(&ch.len_utf8())
                }
                StrPredSpec::EachChar(head, tail) => {
                    core::iter::once(head).chain(tail).any(|allowed| match allowed {
                        CharAtom::Literal(c) => c == ch,
                        class => char_atom_charset(class).contains(*ch),
                    })
                }
                _ => true,
            })
    }

    pub(crate) fn new(first: &StrPredSpec, rest: &[StrPredSpec], narrow_literals: bool) -> Self {
        let mut plan = Self {
            rest: Vec::new(),
            empty: None,
            min_bytes: 0,
            max_bytes: usize::MAX,
            min_chars: 0,
            max_chars: usize::MAX,
            alphabet: verin_core::CharSet::ANY,
        };
        plan.record(first);
        for pred in rest {
            // Without path-special characters, any non-empty string is already one normal segment.
            let pred = match pred {
                StrPredSpec::NormalRelativePath
                    if plan.alphabet.intersect(PATH_SPECIAL).is_empty() =>
                {
                    &StrPredSpec::NonEmpty
                }
                _ => pred,
            };
            match pred {
                StrPredSpec::NonEmpty if plan.empty.is_some() => continue,
                StrPredSpec::Bytes(UsizeBound::Lit(lo), UsizeBound::Lit(hi))
                    if lo <= hi && *lo <= plan.min_bytes && *hi >= plan.implied_max_bytes() =>
                {
                    continue;
                }
                // Every UTF-8 scalar occupies 1..=4 bytes (1 byte for ASCII-only alphabets).
                StrPredSpec::Chars(UsizeBound::Lit(lo), UsizeBound::Lit(hi))
                    if lo <= hi
                        && *lo <= plan.implied_min_chars()
                        && *hi >= plan.implied_max_bytes() =>
                {
                    continue;
                }
                _ => {}
            }
            let mut kept = pred.clone();
            // Narrow only the later check so earlier checks and error ordering
            // remain identical to the written specification.
            if let (true, StrPredSpec::EachChar(head, tail)) = (narrow_literals, &mut kept) {
                let mut possible = core::iter::once(&*head)
                    .chain(&*tail)
                    .filter(|atom| plan.allows_literal(first, atom))
                    .cloned();
                if let Some(next) = possible.next() {
                    *tail = possible.collect();
                    *head = next;
                }
            }
            plan.record(&kept);
            plan.rest.push(kept);
        }
        plan
    }

    pub(crate) fn emits_empty(&self) -> bool {
        self.empty == Some(BuiltinVariantKey::Empty)
    }

    fn record(&mut self, pred: &StrPredSpec) {
        match pred {
            StrPredSpec::NormalRelativePath | StrPredSpec::NonEmpty => {
                self.empty.get_or_insert(BuiltinVariantKey::Empty);
                self.min_bytes = self.min_bytes.max(1);
                self.min_chars = self.min_chars.max(1);
            }
            StrPredSpec::Chars(lo, hi) => {
                let min = lo.lit_value().unwrap_or(0);
                self.min_chars = self.min_chars.max(min);
                self.max_chars = self.max_chars.min(hi.lit_value().unwrap_or(usize::MAX));
                self.min_bytes = self.min_bytes.max(min);
                if min > 0 {
                    self.empty.get_or_insert(BuiltinVariantKey::CharLen);
                }
                self.max_bytes =
                    self.max_bytes.min(hi.lit_value().unwrap_or(usize::MAX).saturating_mul(4));
            }
            StrPredSpec::Bytes(lo, hi) => {
                let min = lo.lit_value().unwrap_or(0);
                self.min_bytes = self.min_bytes.max(min);
                self.min_chars = self.min_chars.max(min.div_ceil(4));
                if min > 0 {
                    self.empty.get_or_insert(BuiltinVariantKey::ByteLen);
                }
                self.max_bytes = self.max_bytes.min(hi.lit_value().unwrap_or(usize::MAX));
            }
            StrPredSpec::BytesEither(pair) => {
                let min = pair.first().min(pair.second());
                self.min_bytes = self.min_bytes.max(min);
                self.min_chars = self.min_chars.max(min.div_ceil(4));
                if min > 0 {
                    self.empty.get_or_insert(BuiltinVariantKey::ByteLen);
                }
                self.max_bytes = self.max_bytes.min(pair.first().max(pair.second()));
            }
            StrPredSpec::EachChar(head, tail) => {
                self.alphabet = self.alphabet.intersect(clause_charset(head, tail));
            }
            StrPredSpec::PrintableLine => {
                self.alphabet = self.alphabet.intersect(verin_core::CharSet::PRINTABLE_LINE);
            }
            StrPredSpec::Custom(..) => {}
        }
    }
}

#[cfg(test)]
pub fn expand_string_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    inner_ty: &Type,
    args: &StrDomainArgs,
) -> TokenStream {
    expand_string_domain_with_emit(
        vis,
        name,
        attrs,
        inner_ty,
        args,
        &crate::EmitControls::default(),
    )
}

#[allow(clippy::too_many_lines)]
pub fn expand_string_domain_with_emit(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    inner_ty: &Type,
    args: &StrDomainArgs,
    emit: &crate::EmitControls,
) -> TokenStream {
    let attrs = &crate::relax_deprecated_expect(attrs);
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));
    let mut binder_reserved = std::collections::BTreeSet::new();
    binder_reserved.insert(crate::unraw_ident(name));
    binder_reserved.insert(crate::unraw_ident(&err_name));
    if let Some(ref_name) = &args.borrowed {
        binder_reserved.insert(crate::unraw_ident(ref_name));
        binder_reserved.insert(format!("{}Error", crate::unraw_ident(ref_name)));
    }
    for pred in args.predicates() {
        match pred {
            StrPredSpec::Bytes(lo, hi) | StrPredSpec::Chars(lo, hi) => {
                lo.collect_idents(&mut binder_reserved);
                hi.collect_idents(&mut binder_reserved);
            }
            StrPredSpec::Custom(_, ty) => {
                crate::verus_emit::collect_token_idents(quote!(#ty), &mut binder_reserved);
            }
            StrPredSpec::BytesEither(_)
            | StrPredSpec::NonEmpty
            | StrPredSpec::EachChar(_, _)
            | StrPredSpec::PrintableLine
            | StrPredSpec::NormalRelativePath => {}
        }
    }
    let f_var = crate::fresh_hygienic_ident("__verin_fmt", &binder_reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &binder_reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &binder_reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &binder_reserved);
    let inner_var = crate::fresh_hygienic_ident("__verin_inner", &binder_reserved);
    let actual_mask = crate::fresh_hygienic_ident("__verin_actual", &binder_reserved);
    let byte_offset_mask = crate::fresh_hygienic_ident("__verin_byte_offset", &binder_reserved);
    let byte_mask = crate::fresh_hygienic_ident("__verin_byte", &binder_reserved);
    let ch_mask = crate::fresh_hygienic_ident("__verin_ch", &binder_reserved);
    let local_masks = crate::emit_local_masks(&[
        &f_var,
        &raw_var,
        &refined_var,
        &err_var,
        &inner_var,
        &actual_mask,
        &byte_offset_mask,
        &byte_mask,
        &ch_mask,
    ]);
    let plan = StrPlan::new(
        &args.first_pred,
        &args.rest_preds,
        args.borrowed.is_some() && !args.normalizers.is_empty(),
    );
    let binders = StrBinders {
        empty: plan.empty,
        fmt: &f_var,
        err: &err_var,
        actual: &actual_mask,
        byte_offset: &byte_offset_mask,
        byte: &byte_mask,
        ch: &ch_mask,
    };
    let fold_fn = crate::hygienic_ident("__verin_fold");
    let fold_ref_fn = crate::hygienic_ident("__verin_fold_ref");
    let compiled = compile_pred_list(
        &args.first_pred,
        &plan.rest,
        name,
        &err_name,
        &binders,
        &fold_fn,
        &|inner| inner,
    );
    let fold_helper = if plan.rest.is_empty() {
        TokenStream::new()
    } else {
        let l_ty = crate::hygienic_ident("__VerinL");
        let r_ty = crate::hygienic_ident("__VerinR");
        let o_ty = crate::hygienic_ident("__VerinOut");
        let e_arg = crate::hygienic_ident("__verin_e");
        let l_arg = crate::hygienic_ident("__verin_on_l");
        let r_arg = crate::hygienic_ident("__verin_on_r");
        let x_var = crate::hygienic_ident("__verin_x");
        quote! {
            #[inline]
            fn #fold_fn<#l_ty, #r_ty, #o_ty>(
                #e_arg: ::verin::Either<#l_ty, #r_ty>,
                #l_arg: impl ::core::ops::FnOnce(#l_ty) -> #o_ty,
                #r_arg: impl ::core::ops::FnOnce(#r_ty) -> #o_ty,
            ) -> #o_ty {
                match #e_arg {
                    ::verin::Either::Left(#x_var) => #l_arg(#x_var),
                    ::verin::Either::Right(#x_var) => #r_arg(#x_var),
                }
            }
        }
    };
    let str_pred_ty = compiled.pred_ty;
    let mut gate_asserts = compiled.gate_assert;
    let (err_variants, display_arms): (Vec<TokenStream>, Vec<TokenStream>) = compiled
        .variants
        .into_iter()
        .filter(|spec| {
            spec.key != VariantKey::Builtin(BuiltinVariantKey::Empty) || plan.emits_empty()
        })
        .map(|spec| (spec.def, spec.display))
        .unzip();
    let map_arms = compiled.map_arms;
    let map_fn = compiled.map_fn;

    let norm_plan = plan_effective_normalizers(&args.normalizers);
    let post_pred_ty = norm_plan.as_ref().map(|p| p.post_pred_ty.clone());
    let implied_post_witness =
        plan_implied_post_witness(&args.first_pred, &plan.rest, norm_plan.as_ref());
    let carried_pred_ty = match &post_pred_ty {
        Some(post) => quote!(::verin::And<#str_pred_ty, #post>),
        None => str_pred_ty.clone(),
    };
    let rule_ty = quote!(::verin::StrRule<#carried_pred_ty>);
    let rule_alias = quote!(<#name as ::verin::DomainType>::Predicate);
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let try_new_call = match &norm_plan {
        Some(plan) => {
            let norm_ty = &plan.norm_ty;
            quote!(::verin::Refined::<::verin::__private::String, #rule_alias>::try_new_normalized_post::<#norm_ty>(#raw_var))
        }
        None => {
            quote!(::verin::Refined::<::verin::__private::String, #rule_alias>::try_new(#raw_var))
        }
    };
    let from_str_call = match &norm_plan {
        Some(plan) => {
            let norm_ty = &plan.norm_ty;
            let pre_trim = match plan.trim {
                Some(EffectiveTrim::Unicode) => {
                    quote!(let #raw_var = ::core::primitive::str::trim(#raw_var);)
                }
                Some(EffectiveTrim::Ascii) => {
                    quote!(let #raw_var = ::core::primitive::str::trim_ascii(#raw_var);)
                }
                None => TokenStream::new(),
            };
            // After trimming, ASCII case conversion preserves both lengths.
            // Check only the first predicate, so the order of errors stays.
            let precheck = match (&args.first_pred, plan.case) {
                (
                    StrPredSpec::Chars(..) | StrPredSpec::Bytes(..) | StrPredSpec::BytesEither(..),
                    Some(_),
                ) => {
                    let first = compile_single_pred(
                        &args.first_pred,
                        name,
                        &err_name,
                        &binders,
                        &|inner| inner,
                    );
                    let ty = first.pred_ty;
                    let map = first.map_fn;
                    quote! {
                        ::core::result::Result::map_err(
                            <#ty as ::verin::Predicate<::core::primitive::str>>::check(#raw_var),
                            #map,
                        )?;
                    }
                }
                _ => TokenStream::new(),
            };
            quote! {
                #pre_trim
                #precheck
                ::verin::Refined::<::verin::__private::String, #rule_alias>::try_from_str_normalized_post::<#norm_ty>(#raw_var)
            }
        }
        None => {
            quote!(::verin::Refined::<::verin::__private::String, #rule_alias>::try_from_str(#raw_var))
        }
    };

    #[cfg(feature = "serde")]
    let has_const_len = args.predicates().any(|p| match p {
        StrPredSpec::Bytes(lo, hi) | StrPredSpec::Chars(lo, hi) => {
            lo.lit_value().is_none() || hi.lit_value().is_none()
        }
        _ => false,
    });

    #[cfg(feature = "serde")]
    let cap_expr = if has_const_len {
        let folded = args.predicates().fold(
            quote!(::verin::__private::StrLenCap::Uncapped),
            |acc, pred| match pred {
                StrPredSpec::Bytes(min, max) => {
                    let lo = min.runtime_usize_expr(name);
                    let hi = max.runtime_usize_expr(name);
                    quote!((#acc).intersect(::verin::__private::StrLenCap::BytesRange { min: #lo, max: #hi }))
                }
                StrPredSpec::BytesEither(pair) => {
                    let (a, b) = (pair.first(), pair.second());
                    quote!((#acc).intersect(::verin::__private::StrLenCap::bytes_pair(#a, #b)))
                }
                StrPredSpec::Chars(min, max) => {
                    let lo = min.runtime_usize_expr(name);
                    let hi = max.runtime_usize_expr(name);
                    quote!((#acc).intersect(::verin::__private::StrLenCap::CharsRange { min: #lo, max: #hi }))
                }
                _ => acc,
            },
        );
        quote!((#folded).into_str_cap())
    } else {
        let cap = args
            .predicates()
            .fold(verin_core::StrLenCap::Uncapped, |acc, pred| {
                let next = match pred {
                    StrPredSpec::Bytes(min, max) => verin_core::StrLenCap::BytesRange {
                        min: min.lit_value().unwrap_or(0),
                        max: max.lit_value().unwrap_or(0),
                    },
                    StrPredSpec::BytesEither(pair) => {
                        verin_core::StrLenCap::bytes_pair(pair.first(), pair.second())
                    }
                    StrPredSpec::Chars(min, max) => verin_core::StrLenCap::CharsRange {
                        min: min.lit_value().unwrap_or(0),
                        max: max.lit_value().unwrap_or(0),
                    },
                    _ => return acc,
                };
                acc.intersect(next)
            })
            .into_str_cap();
        match cap {
            verin_core::StrCap::Uncapped => quote!(::verin::__private::StrCap::Uncapped),
            verin_core::StrCap::Bytes(n) => quote!(::verin::__private::StrCap::Bytes(#n)),
            verin_core::StrCap::Chars(n) => quote!(::verin::__private::StrCap::Chars(#n)),
        }
    };
    #[cfg(not(feature = "serde"))]
    let cap_expr = TokenStream::new();
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let serde_impls =
        emit.apply_serde(emit_string_serde(name, &cap_expr, !args.normalizers.is_empty()));
    let manual_serde = emit.apply_manual_serde_check(name);
    let serde_impls = quote! { #wire_impls #serde_impls #manual_serde };
    let bytes_either_lens = args.predicates().fold(None::<Vec<usize>>, |acc, p| match *p {
        StrPredSpec::BytesEither(pair) => {
            let pair_lens = [pair.first(), pair.second()];
            Some(match acc {
                None => pair_lens.to_vec(),
                Some(prev) => prev.into_iter().filter(|l| pair_lens.contains(l)).collect(),
            })
        }
        _ => acc,
    });
    if bytes_either_lens.as_ref().is_some_and(Vec::is_empty) {
        return syn::Error::new(
            name.span(),
            "combined `bytes(a | b)` clauses have no byte length in common",
        )
        .into_compile_error();
    }
    let is_path_domain = args.predicates().any(|p| matches!(p, StrPredSpec::NormalRelativePath));
    let combined_charset =
        args.predicates().fold(verin_core::CharSet::ANY, |acc, pred| match pred {
            StrPredSpec::EachChar(first, rest) => acc.intersect(clause_charset(first, rest)),
            StrPredSpec::PrintableLine => acc.intersect(verin_core::CharSet::PRINTABLE_LINE),
            _ => acc,
        });
    let combined_charset = match norm_plan.as_ref().and_then(|p| p.case) {
        Some(EffectiveCase::Upper) => combined_charset.intersect(verin_core::CharSet {
            ascii_mask: verin_core::CharSet::ANY.ascii_mask
                & !verin_core::CharSet::ASCII_LOWERCASE.ascii_mask,
            allow_non_ascii: true,
        }),
        Some(EffectiveCase::Lower) => combined_charset.intersect(verin_core::CharSet {
            ascii_mask: verin_core::CharSet::ANY.ascii_mask
                & !verin_core::CharSet::ASCII_UPPERCASE.ascii_mask,
            allow_non_ascii: true,
        }),
        None => combined_charset,
    };
    let discrete_ascii_lens: Option<Vec<usize>> = if combined_charset.allow_non_ascii {
        None
    } else {
        bytes_either_lens.as_ref().map(|lens| {
            lens.iter()
                .copied()
                .filter(|&len| {
                    (len == 0 || !combined_charset.is_empty())
                        && args.predicates().all(|p| match p {
                            StrPredSpec::Bytes(lo, hi) | StrPredSpec::Chars(lo, hi) => {
                                len >= lo.lit_value().unwrap_or(0)
                                    && len <= hi.lit_value().unwrap_or(usize::MAX)
                            }
                            StrPredSpec::NonEmpty | StrPredSpec::NormalRelativePath => len >= 1,
                            _ => true,
                        })
                })
                .collect()
        })
    };
    let schema_impls = emit.apply_schemars(if let Some(np) = &norm_plan {
        let discrete = bytes_either_lens.as_deref().unwrap_or(&[]);
        let byte_ranges: Vec<TokenStream> = args
            .predicates()
            .filter_map(|p| match p {
                StrPredSpec::Bytes(lo, hi) => {
                    let lo = lo.runtime_usize_expr(name);
                    let hi = hi.runtime_usize_expr(name);
                    Some(quote!((#lo, #hi)))
                }
                _ => None,
            })
            .collect();
        let char_ranges: Vec<TokenStream> = args
            .predicates()
            .filter_map(|p| match p {
                StrPredSpec::Chars(lo, hi) => {
                    let lo = lo.runtime_usize_expr(name);
                    let hi = hi.runtime_usize_expr(name);
                    Some(quote!((#lo, #hi)))
                }
                _ => None,
            })
            .collect();
        emit_str_normalized_json_schema(
            name,
            &byte_ranges,
            &char_ranges,
            discrete,
            np.trim,
            np.case,
        )
    } else {
        match discrete_ascii_lens.as_deref() {
            Some(lens) => emit_str_discrete_json_schema(name, lens),
            None => emit_domain_json_schema(name),
        }
    });
    let manual_schemars = emit.apply_manual_schemars_check(name);
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let exact_charset = ExactCharset::from_domain(args, norm_plan.as_ref().and_then(|p| p.case));
    if exact_charset.is_empty() {
        let message = "combined `each_char` clauses leave an empty character set for a non-empty string domain";
        let has_lit_inverted = args.predicates().any(|pred| match pred {
            StrPredSpec::Chars(UsizeBound::Lit(lo), UsizeBound::Lit(hi))
            | StrPredSpec::Bytes(UsizeBound::Lit(lo), UsizeBound::Lit(hi)) => lo > hi,
            _ => false,
        });
        if !has_lit_inverted {
            let mut has_const_range = false;
            let mut range_checks = Vec::new();
            for pred in args.predicates() {
                if let StrPredSpec::Chars(lo, hi) | StrPredSpec::Bytes(lo, hi) = pred {
                    if lo.lit_value().is_none() || hi.lit_value().is_none() {
                        has_const_range = true;
                    }
                    let lo_expr = lo.const_usize_arg(name);
                    let hi_expr = hi.const_usize_arg(name);
                    range_checks.push(quote!((#lo_expr) <= (#hi_expr)));
                }
            }
            if !has_const_range {
                if plan.empty.is_some() {
                    return syn::Error::new(name.span(), message).into_compile_error();
                }
            } else if plan.empty.is_some() {
                gate_asserts.extend(quote! {
                    const _: () = ::core::assert!(!(#(#range_checks)&&*), #message);
                });
            } else {
                // Only the empty string can satisfy the alphabet; require every valid named minimum to be zero.
                for pred in args.predicates() {
                    if let StrPredSpec::Chars(min @ UsizeBound::Const(_), _)
                    | StrPredSpec::Bytes(min @ UsizeBound::Const(_), _) = pred
                    {
                        let min = min.const_usize_arg(name);
                        gate_asserts.extend(quote! {
                            const _: () = ::core::assert!(!(#(#range_checks)&&*) || #min == 0, #message);
                        });
                    }
                }
            }
        }
    }
    let path_segment_possible = verin_core::CharSet::PATH_SEGMENT_SAFE
        .union(verin_core::CharSet::literal('.'))
        .union(verin_core::CharSet::literal(':'));
    if is_path_domain
        && matches!(&exact_charset.non_ascii, ExactNonAscii::Only(chars) if chars.is_empty())
        && (exact_charset.ascii_mask & path_segment_possible.ascii_mask) == 0
    {
        return syn::Error::new(
            name.span(),
            "`normal_relative_path` combined with `each_char` leaves no valid path segment characters",
        )
        .into_compile_error();
    }
    match check_str_length_satisfiability(
        name,
        args,
        bytes_either_lens.as_deref().unwrap_or(&[]),
        &exact_charset,
        norm_plan.as_ref().and_then(|p| p.trim),
        is_path_domain,
    ) {
        Ok(sat_assert) => gate_asserts.extend(sat_assert),
        Err(err) => return err.into_compile_error(),
    }
    let has_non_ascii_only_each_char =
        combined_charset.ascii_mask == 0 && combined_charset.allow_non_ascii;
    let has_unsafe_only_path_charset = is_path_domain
        && !combined_charset.allow_non_ascii
        && combined_charset.intersect(verin_core::CharSet::PATH_SEGMENT_SAFE).is_empty();
    let has_custom = args.predicates().any(|p| matches!(p, StrPredSpec::Custom(_, _)));
    let is_trimmed =
        args.normalizers.iter().any(|n| matches!(n, StrNorm::Trim | StrNorm::TrimAscii));
    let implicit_no_proptest =
        has_non_ascii_only_each_char || has_unsafe_only_path_charset || has_custom;
    let (arb_impls, omit_proptest) = match emit.proptest {
        crate::ProptestControl::Manual => (emit.proptest.apply_manual_check(name), false),
        crate::ProptestControl::Never => (TokenStream::new(), true),
        crate::ProptestControl::Default if implicit_no_proptest => (TokenStream::new(), true),
        crate::ProptestControl::Default => (emit_str_arbitrary_from_pred(name, is_trimmed), false),
    };
    let value_flags = emit.value_flags_body(omit_proptest, None);
    let value_json_unique = emit.value_json_unique_body(crate::ValueJsonUnique::Key);

    let base_schema_expr =
        args.rest_preds.iter().fold(pred_schema_expr(&args.first_pred, name), |acc, pred| {
            let next = pred_schema_expr(pred, name);
            quote!(::verin::Schema::intersect(&(#acc), &(#next)))
        });
    let schema_expr = match &post_pred_ty {
        Some(post) => {
            quote!(::verin::Schema::intersect(&(#base_schema_expr), &<#post as ::verin::StrSchemaOf>::str_schema()))
        }
        None => base_schema_expr,
    };

    let verus_norm_fns: Option<Vec<(TokenStream, TokenStream)>> = match &norm_plan {
        Some(plan) => plan.verus_fns.clone(),
        None => Some(Vec::new()),
    };

    let preds_verus_eligible = args.predicates().all(|pred| match pred {
        StrPredSpec::Bytes(_, _)
        | StrPredSpec::BytesEither(_)
        | StrPredSpec::Chars(_, _)
        | StrPredSpec::NonEmpty
        | StrPredSpec::PrintableLine
        | StrPredSpec::NormalRelativePath => true,
        StrPredSpec::EachChar(first, rest) => {
            let is_verus_atom = |atom: &CharAtom| match atom {
                CharAtom::Literal(c) => c.is_ascii(),
                _ => true,
            };
            is_verus_atom(first) && rest.iter().all(is_verus_atom)
        }
        StrPredSpec::Custom(_, _) => false,
    });
    let verus_enabled = verus_norm_fns.is_some() && preds_verus_eligible;

    let (derive_clone, err_clone) = crate::verus_emit::error_clone(&err_name, verus_enabled);
    let err_derives = if has_custom && !args.error_copy {
        quote!(#[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::cmp::PartialEq, ::core::cmp::Eq)])
    } else {
        quote!(#[::core::derive(::core::fmt::Debug, #derive_clone ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)])
    };

    let ref_err_name: Option<Ident> = if post_pred_ty.is_some() {
        args.borrowed
            .as_ref()
            .map(|ref_name| format_ident!("{}Error", crate::unraw_ident(ref_name)))
    } else {
        None
    };

    let allow_dep = crate::domain_allow(attrs);
    let borrowed_block = if let Some(ref_name) = &args.borrowed {
        let (ref_err_def, ref_err_ty, ref_fold_helper, ref_try_new_call, ref_map_fn) = if let Some(
            ref_err,
        ) =
            &ref_err_name
        {
            let (_, ref_err_clone) = crate::verus_emit::error_clone(ref_err, verus_enabled);
            if let Some(witness) = &implied_post_witness {
                (
                    quote! {
                        /// Borrowed view validation error returned when constructing this view.
                        #err_derives
                        #[allow(clippy::exhaustive_enums)]
                        #vis enum #ref_err {
                            /// Borrowed input violated a domain predicate.
                            Domain(#err_name),
                        }
                        #ref_err_clone
                    },
                    quote!(#ref_err),
                    TokenStream::new(),
                    quote!(::verin::Refined::<&'a ::core::primitive::str, #rule_alias>::try_new_implied_post::<#witness>(#raw_var)),
                    quote! { |#err_var| #ref_err::Domain((#map_fn)(#err_var)) },
                )
            } else {
                let l_ty = crate::hygienic_ident("__VerinL");
                let r_ty = crate::hygienic_ident("__VerinR");
                let m_ty = crate::hygienic_ident("__VerinMid");
                let o_ty = crate::hygienic_ident("__VerinOut");
                let e_arg = crate::hygienic_ident("__verin_e");
                let map_arg = crate::hygienic_ident("__verin_map");
                let wrap_arg = crate::hygienic_ident("__verin_wrap");
                let r_arg = crate::hygienic_ident("__verin_on_r");
                let x_var = crate::hygienic_ident("__verin_x");
                (
                    quote! {
                        /// Borrowed view validation error returned when constructing this view.
                        #err_derives
                        #[allow(clippy::exhaustive_enums)]
                        #vis enum #ref_err {
                            /// Borrowed input was not already in canonical normalized form.
                            NotNormalized,
                            /// Borrowed input violated a domain predicate.
                            Domain(#err_name),
                        }
                        #ref_err_clone
                    },
                    quote!(#ref_err),
                    quote! {
                        #[inline]
                        fn #fold_ref_fn<#l_ty, #r_ty, #m_ty, #o_ty>(
                            #e_arg: ::verin::Either<#l_ty, #r_ty>,
                            #map_arg: impl ::core::ops::FnOnce(#l_ty) -> #m_ty,
                            #wrap_arg: impl ::core::ops::FnOnce(#m_ty) -> #o_ty,
                            #r_arg: impl ::core::ops::FnOnce(#r_ty) -> #o_ty,
                        ) -> #o_ty {
                            match #e_arg {
                                ::verin::Either::Left(#x_var) => #wrap_arg(#map_arg(#x_var)),
                                ::verin::Either::Right(#x_var) => #r_arg(#x_var),
                            }
                        }
                    },
                    quote!(::verin::Refined::<&'a ::core::primitive::str, #rule_alias>::try_new(#raw_var)),
                    quote! {
                        |#err_var| #fold_ref_fn(
                            #err_var,
                            #map_fn,
                            #ref_err::Domain,
                            |_| #ref_err::NotNormalized,
                        )
                    },
                )
            }
        } else {
            (
                TokenStream::new(),
                quote!(#err_name),
                TokenStream::new(),
                quote!(::verin::Refined::<&'a ::core::primitive::str, #rule_alias>::try_new(#raw_var)),
                map_fn.clone(),
            )
        };
        let plain_borrowed_struct_and_impl = quote! {
            /// Zero-allocation, `Copy` borrowed view preserving this domain invariant.
            #allow_dep
            #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::cmp::PartialOrd, ::core::cmp::Ord, ::core::hash::Hash)]
            #[repr(transparent)]
            #vis struct #ref_name<'a>(::verin::Refined<&'a ::core::primitive::str, #rule_ty>);

            #allow_dep
            const _: () = {
                const _: () = {
                    #local_masks

                    impl<'a> #ref_name<'a> {
                        /// Validate a borrowed `&str` without copying the text.
                        ///
                        /// Predicates themselves may still allocate (for example, for an error).
                        ///
                        /// # Errors
                        ///
                        /// Returns an error variant when `raw` violates the domain invariant.
                        #[inline]
                        #vis fn try_new(#raw_var: &'a ::core::primitive::str) -> ::core::result::Result<Self, #ref_err_ty> {
                            #fold_helper
                            #ref_fold_helper
                            ::core::result::Result::map_err(
                                ::core::result::Result::map(
                                    #ref_try_new_call,
                                    Self,
                                ),
                                #ref_map_fn,
                            )
                        }

                        /// Borrow the validated string slice.
                        #[inline]
                        #[must_use]
                        #vis const fn as_str(&self) -> &'a ::core::primitive::str {
                            *::verin::Refined::as_inner(&self.0)
                        }
                    }

                    impl #name {
                        /// Obtain a zero-cost, proof-carrying borrowed view of `self`.
                        #[inline]
                        #[must_use]
                        #vis fn as_domain_ref(&self) -> #ref_name<'_> {
                            #ref_name(::verin::Refined::as_str_refined(&self.0))
                        }
                    }
                };
            };
        };
        let gated_borrowed = if verus_enabled {
            quote! { ::verin::__verin_if_not_verus! { #plain_borrowed_struct_and_impl } }
        } else {
            plain_borrowed_struct_and_impl
        };
        let ref_err_trait_impls = if let Some(ref_err) = &ref_err_name {
            let not_norm_arm = if implied_post_witness.is_some() {
                TokenStream::new()
            } else {
                quote! {
                    Self::NotNormalized => ::core::fmt::Formatter::write_str(
                        #f_var,
                        "string is not in canonical normalized form",
                    ),
                }
            };
            quote! {
                impl ::core::fmt::Display for #ref_err {
                    fn fmt(&self, #f_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        match self {
                            #not_norm_arm
                            Self::Domain(#inner_var) => ::core::fmt::Display::fmt(#inner_var, #f_var),
                        }
                    }
                }

                impl ::core::error::Error for #ref_err {}

                impl ::core::convert::From<#err_name> for #ref_err {
                    #[inline]
                    fn from(#err_var: #err_name) -> Self {
                        Self::Domain(#err_var)
                    }
                }
            }
        } else {
            TokenStream::new()
        };
        quote! {
            #ref_err_def
            #gated_borrowed

            #allow_dep
            const _: () = {
                #local_masks

                #ref_err_trait_impls

                impl ::verin::__private::ValueSeal for #ref_name<'_> {}

                impl ::verin::Value for #ref_name<'_> {
                    const __VERIN_BOUNDARY_FLAGS: ::core::primitive::u8 =
                        ::verin::__private::VALUE_FLAG_BORROWED
                            | ::verin::__private::VALUE_FLAG_NO_SCHEMARS;
                }

                impl ::core::convert::AsRef<::core::primitive::str> for #ref_name<'_> {
                    #[inline]
                    fn as_ref(&self) -> &::core::primitive::str {
                        Self::as_str(self)
                    }
                }

                impl ::core::borrow::Borrow<::core::primitive::str> for #ref_name<'_> {
                    #[inline]
                    fn borrow(&self) -> &::core::primitive::str {
                        Self::as_str(self)
                    }
                }

                impl ::core::fmt::Display for #ref_name<'_> {
                    #[inline]
                    fn fmt(&self, #f_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        ::core::fmt::Formatter::write_str(#f_var, Self::as_str(self))
                    }
                }

                #[allow(clippy::infallible_try_from)]
                impl<'a> ::core::convert::TryFrom<&'a ::core::primitive::str> for #ref_name<'a> {
                    type Error = #ref_err_ty;

                    #[inline]
                    fn try_from(#raw_var: &'a ::core::primitive::str) -> ::core::result::Result<Self, Self::Error> {
                        Self::try_new(#raw_var)
                    }
                }
            };
        }
    } else {
        quote! {}
    };

    let plain_struct_and_impl = quote! {
        #allow_dep
        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<::verin::__private::String, #rule_ty>);

        #allow_dep
        const _: () = {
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
                    #vis fn try_new(#raw_var: ::verin::__private::String) -> ::core::result::Result<Self, #err_name> {
                        #fold_helper
                        ::core::result::Result::map_err(
                            ::core::result::Result::map(#try_new_call, Self),
                            #map_fn,
                        )
                    }

                    /// Zero-cost shared `&str` borrow of the validated string.
                    #[inline]
                    #[must_use]
                    #vis fn as_str(&self) -> &::core::primitive::str {
                        ::verin::__private::String::as_str(::verin::Refined::as_inner(&self.0))
                    }

                    /// Zero-cost shared borrow of the underlying `String`.
                    #[inline]
                    #[must_use]
                    #vis const fn as_inner(&self) -> &::verin::__private::String {
                        ::verin::Refined::as_inner(&self.0)
                    }

                    /// Consume this domain value and return the underlying `String`.
                    #[inline]
                    #[must_use]
                    #vis fn into_inner(self) -> ::verin::__private::String {
                        ::verin::Refined::into_inner(self.0)
                    }
                }
            };
        };
    };

    let plain_from_str_impl = quote! {
        impl ::core::str::FromStr for #name {
            type Err = #err_name;

            #[inline]
            fn from_str(#raw_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                #fold_helper
                ::core::result::Result::map_err(
                    ::core::result::Result::map({ #from_str_call }, Self),
                    #map_fn,
                )
            }
        }
    };
    let (struct_and_impl, verus_block, from_str_impl) = if let Some(norm_fns) =
        verus_norm_fns.filter(|_| preds_verus_eligible)
    {
        let verus_tokens = emit_str_verus(
            vis,
            name,
            attrs,
            &str_pred_ty,
            post_pred_ty.as_ref(),
            &err_name,
            ref_err_name.as_ref(),
            implied_post_witness.as_ref(),
            &map_arms,
            &norm_fns,
            args.borrowed.as_ref(),
        );
        let gated_from_str = quote! {
            ::verin::__verin_if_not_verus! { #plain_from_str_impl }
            ::verin::__verin_if_verus! {
                impl ::core::str::FromStr for #name {
                    type Err = #err_name;

                    #[inline]
                    fn from_str(#raw_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                        Self::try_new(
                            <::verin::__private::String as ::core::convert::From<&::core::primitive::str>>::from(#raw_var),
                        )
                    }
                }
            }
        };
        (
            quote! { ::verin::__verin_if_not_verus! { #plain_struct_and_impl } },
            verus_tokens,
            gated_from_str,
        )
    } else {
        let opaque_main = crate::verus_emit::emit_opaque_ex_type_spec(name, None, None, &allow_dep);
        let opaque_ref = args.borrowed.as_ref().map(|ref_name| {
            let ref_gen: syn::Generics = syn::parse_quote!(<'a>);
            crate::verus_emit::emit_opaque_ex_type_spec(ref_name, Some(&ref_gen), None, &allow_dep)
        });
        (plain_struct_and_impl, quote! { #opaque_main #opaque_ref }, plain_from_str_impl)
    };

    #[cfg(feature = "proptest")]
    let sample_hint_method = if has_custom {
        let mut hint_exprs: Vec<TokenStream> =
            args.predicates().filter_map(pred_sample_hint_expr).collect();
        if let Some(post) = &post_pred_ty
            && is_trimmed
        {
            hint_exprs.push(quote!(<#post as ::verin::StrSchemaOf>::__str_sample_hint()));
        }
        hint_exprs
            .into_iter()
            .reduce(|acc, next| quote!(::verin::__private::intersect_str_sample_hints(#acc, #next)))
            .map_or_default(|hint_body| {
                quote! { ::verin::__verin_if_proptest! {
                    #[inline]
                    fn __str_sample_hint() -> ::verin::__private::StrSampleHint { #hint_body }
                } }
            })
    } else {
        quote! { ::verin::__verin_if_proptest! {
            #[inline]
            fn __str_sample_hint() -> ::verin::__private::StrSampleHint {
                <Self::Predicate as ::verin::PredicateSchema<::verin::__private::String>>::__str_sample_hint()
            }
        } }
    };
    #[cfg(not(feature = "proptest"))]
    let sample_hint_method = TokenStream::new();

    let v_mask_ident = syn::Ident::new("__verin_v", proc_macro2::Span::call_site());
    let v_mask = crate::emit_local_masks(&[&v_mask_ident]);
    let identity_closure = quote::quote_spanned! { inner_ty.span() => |__verin_v| __verin_v };
    let carrier_check = quote! {
        #allow_dep
        const _: fn(::verin::__private::String) -> #inner_ty = {
            #v_mask
            #identity_closure
        };
    };

    let gate_asserts = crate::wrap_with_attrs(&allow_dep, gate_asserts);
    let serde_impls = crate::wrap_with_attrs(&allow_dep, serde_impls);
    let schema_impls = crate::wrap_with_attrs(&allow_dep, schema_impls);
    let arb_impls = crate::wrap_with_attrs(&allow_dep, arb_impls);

    quote! {
        #carrier_check
        #gate_asserts

        /// Domain validation error returned when constructing this type.
        #err_derives
        #allow_dep
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #(#err_variants)*
        }
        #err_clone

        #struct_and_impl
        #verus_block

        #allow_dep
        const _: () = {
            const _: () = {
                #local_masks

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
                    #value_json_unique
                }
            };

            const _: () = {
                #owner_mask

                impl ::verin::DomainType for #name {
                    type Raw = ::verin::__private::String;
                    type Predicate = #rule_ty;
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
                    fn from_refined(#owner: ::verin::Refined<Self::Raw, Self::Predicate>) -> Self {
                        Self(#owner)
                    }

                    #[inline]
                    fn schema() -> ::verin::Schema {
                        #schema_expr
                    }
                    #sample_hint_method
                }
            };

            const _: () = {
                #local_masks

                impl ::core::convert::AsRef<::core::primitive::str> for #name {
                    #[inline]
                    fn as_ref(&self) -> &::core::primitive::str {
                        ::verin::__private::String::as_str(::verin::Refined::as_inner(&self.0))
                    }
                }

                impl ::core::borrow::Borrow<::core::primitive::str> for #name {
                    #[inline]
                    fn borrow(&self) -> &::core::primitive::str {
                        ::verin::__private::String::as_str(::verin::Refined::as_inner(&self.0))
                    }
                }

                impl ::core::fmt::Display for #name {
                    #[inline]
                    fn fmt(&self, #f_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        ::core::fmt::Formatter::write_str(
                            #f_var,
                            ::verin::__private::String::as_str(::verin::Refined::as_inner(&self.0)),
                        )
                    }
                }

                #[allow(clippy::infallible_try_from)]
                impl ::core::convert::TryFrom<::verin::__private::String> for #name {
                    type Error = #err_name;

                    #[inline]
                    fn try_from(#raw_var: ::verin::__private::String) -> ::core::result::Result<Self, Self::Error> {
                        Self::try_new(#raw_var)
                    }
                }

                #[allow(clippy::infallible_try_from)]
                impl ::core::convert::TryFrom<&::core::primitive::str> for #name {
                    type Error = #err_name;

                    #[inline]
                    fn try_from(#raw_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Error> {
                        <Self as ::core::str::FromStr>::from_str(#raw_var)
                    }
                }

                #from_str_impl
            };
        };

        #borrowed_block
        #serde_impls
        #schema_impls
        #arb_impls
    }
}

#[cfg(test)]
fn check_named_minima(ch: char) {
    let name = format_ident!("Label");
    let min = UsizeBound::Const(Box::new(syn::parse_quote!(Self::MIN)));
    let args = StrDomainArgs {
        normalizers: vec![StrNorm::AsciiUppercase],
        first_pred: StrPredSpec::Chars(min.clone(), UsizeBound::Lit(4)),
        rest_preds: vec![
            StrPredSpec::EachChar(CharAtom::Literal(ch), vec![]),
            StrPredSpec::Bytes(min, UsizeBound::Lit(8)),
        ],
        borrowed: None,
        error_copy: false,
    };
    let out = expand_string_domain(
        &syn::Visibility::Inherited,
        &name,
        &[],
        &syn::parse_quote!(String),
        &args,
    )
    .to_string();
    let possible = (0..=127u8).any(|byte| char::from(byte).to_ascii_uppercase() == ch);
    assert_eq!(out.matches("{ Label :: MIN } == 0").count(), if possible { 0 } else { 2 });
}

#[cfg(test)]
fn check_path_special() {
    use verin_core::Predicate as _;

    for byte in 0..=127_u8 {
        let ch = char::from(byte);
        let fails = [format!("{ch}"), format!("a{ch}"), format!("{ch}a"), format!("a{ch}a")]
            .iter()
            .any(|path| verin_core::NormalRelativePath::check(path).is_err());
        assert_eq!(fails, PATH_SPECIAL.contains(ch), "{ch:?}");
        let alphabet = StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![CharAtom::Literal(ch)]);
        let plan = StrPlan::new(&alphabet, &[StrPredSpec::NormalRelativePath], false);
        let expected = if fails { StrPredSpec::NormalRelativePath } else { StrPredSpec::NonEmpty };
        assert_eq!(plan.rest, [expected]);
    }
    for first in [StrPredSpec::PrintableLine, StrPredSpec::chars_lit(1, 2)] {
        let plan = StrPlan::new(&first, &[StrPredSpec::NormalRelativePath], false);
        assert_eq!(plan.rest, [StrPredSpec::NormalRelativePath]);
    }
}

/// Every UTF-8 string of `len` bytes contains `len.div_ceil(4)..=len` chars.
#[cfg(test)]
fn check_counts_in_bytes(n: usize) {
    let (long, short) = (4 * n, 4 * n - 1);
    let ranges = [(1, long), (n, long), (n + 1, long), (n, short), (2, 1)];
    for (lo, hi) in ranges.into_iter().chain([(n, long + 1), (n + 1, long + 1)]) {
        let chars = [StrPredSpec::chars_lit(lo, hi)];
        let fits = |len: usize| (len.div_ceil(4)..=len).all(|count| (lo..=hi).contains(&count));
        let exact = StrPlan::new(&StrPredSpec::bytes_lit(long, long), &chars, false);
        assert_eq!(exact.rest.is_empty(), fits(long));
        for other in [short, long + 1] {
            let pair = crate::bounds::DistinctPair::try_new(long, other).unwrap();
            let either = StrPlan::new(&StrPredSpec::BytesEither(pair), &chars, false);
            assert_eq!(either.rest.is_empty(), fits(long) && fits(other));
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
fn check_string_errors(n: usize, extra: char) {
    use CharAtom::{AsciiDigit, Literal};
    use StrPredSpec::{EachChar, NormalRelativePath};

    let chars = StrPredSpec::chars_lit(n, n);
    let samples = ["a", "é", "猫", "🦀"].map(|s| s.repeat(n));
    let widest = samples[3].len();
    for (min, max) in [(n, widest), (n, widest - 1), (n + 1, widest), (2, 1)] {
        let plan = StrPlan::new(&chars, &[StrPredSpec::bytes_lit(min, max)], false);
        assert_eq!(plan.rest.is_empty(), samples.iter().all(|s| (min..=max).contains(&s.len())));
    }

    check_counts_in_bytes(n);
    for (min, empty) in [(0, true), (n, false)] {
        let bytes = StrPredSpec::bytes_lit(min, widest);
        assert_eq!(StrPlan::new(&bytes, &[NormalRelativePath], false).emits_empty(), empty);
    }
    for (attrs, conflict) in [
        (quote!(chars(#n), normal_relative_path, predicate(Empty)), false),
        (quote!(bytes(1 | 2), normal_relative_path, predicate(Empty)), false),
        (quote!(normal_relative_path, chars(#n), predicate(Empty)), true),
        (quote!(bytes(0..=#n), normal_relative_path, predicate(Empty)), true),
        (quote!(chars(#n), bytes(#n..=#widest), predicate(ByteLen)), false),
        (quote!(chars(#n), bytes(#n..=#n), predicate(ByteLen)), true),
        (quote!(bytes(#n), each_char(ascii_digit), chars(#n), predicate(CharLen)), false),
        (quote!(each_char(ascii_digit), bytes(#n), chars(#n), predicate(CharLen)), false),
        (quote!(each_char(ascii_digit), chars(#n), bytes(#n), predicate(ByteLen)), false),
        (quote!(bytes(#n), chars(#n), each_char(ascii_digit), predicate(CharLen)), n > 1),
    ] {
        assert_eq!(
            crate::domain::expand(
                attrs,
                quote!(
                    struct Code(String);
                )
            )
            .is_err(),
            conflict
        );
    }

    let implied = |first: StrPredSpec, next: StrPredSpec, norm| {
        let plan = StrPlan::new(&first, &[next], true);
        let post = plan_effective_normalizers(&[norm]);
        plan_implied_post_witness(&first, &plan.rest, post.as_ref()).is_some()
    };
    for zero in [StrPredSpec::chars_lit(0, 0), StrPredSpec::bytes_lit(0, 0)] {
        assert!(implied(zero, EachChar(Literal(' '), vec![]), StrNorm::Trim));
    }
    for ch in ['é', '\u{a0}', '\u{b}', extra] {
        let only = EachChar(Literal(ch), vec![]);
        assert_eq!(
            implied(only, StrPredSpec::chars_lit(1, 1), StrNorm::Trim),
            ch.encode_utf8(&mut [0; 4]).trim().len() == ch.len_utf8()
        );
    }
    for (x, y) in [('a', 'a'), ('a', 'b'), (extra, extra), ('a', extra)] {
        let left = EachChar(Literal('A'), vec![Literal(x)]);
        let right = EachChar(Literal(y), vec![Literal('A')]);
        let canonical = ["A".to_owned(), x.to_string()]
            .iter()
            .filter(|s| s.starts_with('A') || s.starts_with(y))
            .all(|s| s.to_ascii_uppercase() == *s);
        assert_eq!(implied(left, right, StrNorm::AsciiUppercase), canonical);
    }
    for cap in [1, 2] {
        for ch in ['\u{a0}', '\u{b}', ' '] {
            let first = StrPredSpec::bytes_lit(1, cap);
            let second = EachChar(Literal('A'), vec![Literal(ch)]);
            let canonical = ["A".to_owned(), ch.to_string()]
                .iter()
                .filter(|s| s.len() <= cap)
                .all(|s| s.trim() == s);
            assert_eq!(implied(first, second, StrNorm::Trim), canonical);
        }
    }
    for cap in [1, 2] {
        let chars = StrPredSpec::chars_lit(1, cap);
        for bytes in [
            StrPredSpec::bytes_lit(2, 2),
            StrPredSpec::BytesEither(crate::bounds::DistinctPair::try_new(2, 4).unwrap()),
        ] {
            let alphabet = EachChar(Literal('é'), vec![Literal('\u{3000}'), Literal(' ')]);
            let plan = StrPlan::new(&chars, &[bytes, alphabet], true);
            let norm = plan_effective_normalizers(&[StrNorm::Trim]);
            let canonical = ["é", "  ", "éé"]
                .iter()
                .filter(|s| s.chars().count() <= cap)
                .all(|s| s.trim() == *s);
            assert_eq!(
                plan_implied_post_witness(&chars, &plan.rest, norm.as_ref()).is_some(),
                canonical
            );
        }
    }
    for ch in [' ', '\u{a0}'] {
        let alphabet = EachChar(Literal('A'), vec![Literal(ch)]);
        assert_eq!(implied(StrPredSpec::PrintableLine, alphabet, StrNorm::Trim), !ch.is_ascii());
    }
    let digits = EachChar(AsciiDigit, vec![Literal('é')]);
    let subset = EachChar(AsciiDigit, vec![Literal('0'), Literal('\u{a0}')]);
    assert!(implied(digits, subset, StrNorm::Trim));
    let disjoint = EachChar(Literal('b'), vec![]);
    let plan = StrPlan::new(&EachChar(Literal('a'), vec![]), std::slice::from_ref(&disjoint), true);
    assert_eq!(plan.rest, [disjoint]);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn check_length_order(n: usize) {
    for (attrs, early) in [
        (quote!(normalize(trim, ascii_uppercase), chars(1..=#n), each_char(ascii_uppercase)), true),
        (quote!(normalize(trim_ascii, ascii_lowercase), bytes(1..=#n)), true),
        (quote!(normalize(ascii_lowercase), bytes(1 | #n)), true),
        (quote!(normalize(trim), chars(#n)), false),
        (quote!(normalize(ascii_uppercase), each_char(ascii_uppercase), chars(#n)), false),
    ] {
        let out = crate::domain::expand(
            attrs,
            quote!(
                struct Code(String);
            ),
        )
        .unwrap()
        .to_string();
        let before = out
            .split_once("fn from_str")
            .unwrap()
            .1
            .split_once("try_from_str_normalized_post")
            .unwrap()
            .0;
        assert_eq!(before.contains(":: check ("), early);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod builtin_variant_key {
        mod as_str {
            use super::super::super::BuiltinVariantKey;

            #[test]
            fn maps_all_builtin_keys_to_pascal_names() {
                assert_eq!(BuiltinVariantKey::CharLen.as_str(), "CharLen");
                assert_eq!(BuiltinVariantKey::ByteLen.as_str(), "ByteLen");
                assert_eq!(BuiltinVariantKey::Empty.as_str(), "Empty");
                assert_eq!(BuiltinVariantKey::InvalidChar.as_str(), "InvalidChar");
                assert_eq!(BuiltinVariantKey::ForbiddenByte.as_str(), "ForbiddenByte");
                assert_eq!(BuiltinVariantKey::AbsoluteRoot.as_str(), "AbsoluteRoot");
                assert_eq!(BuiltinVariantKey::EmptySegment.as_str(), "EmptySegment");
                assert_eq!(BuiltinVariantKey::CurrentSegment.as_str(), "CurrentSegment");
                assert_eq!(BuiltinVariantKey::ParentSegment.as_str(), "ParentSegment");
            }
        }
    }

    mod str_pred_spec {
        mod builtin_variant_keys {
            use quote::format_ident;

            use super::super::super::{BuiltinVariantKey, CharAtom, StrPredSpec};
            use crate::bounds::DistinctPair;

            #[test]
            fn returns_expected_keys_for_every_predicate_variant() {
                assert_eq!(
                    StrPredSpec::chars_lit(1, 8).builtin_variant_keys(),
                    &[BuiltinVariantKey::CharLen]
                );
                assert_eq!(
                    StrPredSpec::bytes_lit(1, 8).builtin_variant_keys(),
                    &[BuiltinVariantKey::ByteLen]
                );
                assert_eq!(
                    StrPredSpec::BytesEither(DistinctPair::try_new(4, 8).unwrap())
                        .builtin_variant_keys(),
                    &[BuiltinVariantKey::ByteLen]
                );
                assert_eq!(
                    StrPredSpec::NonEmpty.builtin_variant_keys(),
                    &[BuiltinVariantKey::Empty]
                );
                assert_eq!(
                    StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]).builtin_variant_keys(),
                    &[BuiltinVariantKey::InvalidChar]
                );
                assert_eq!(
                    StrPredSpec::PrintableLine.builtin_variant_keys(),
                    &[BuiltinVariantKey::InvalidChar]
                );
                assert_eq!(
                    StrPredSpec::NormalRelativePath.builtin_variant_keys(),
                    &[
                        BuiltinVariantKey::Empty,
                        BuiltinVariantKey::ForbiddenByte,
                        BuiltinVariantKey::AbsoluteRoot,
                        BuiltinVariantKey::EmptySegment,
                        BuiltinVariantKey::CurrentSegment,
                        BuiltinVariantKey::ParentSegment,
                    ]
                );
                assert_eq!(
                    StrPredSpec::Custom(
                        format_ident!("CustomErr"),
                        Box::new(syn::parse_quote!(MyPred)),
                    )
                    .builtin_variant_keys(),
                    &[]
                );
            }
        }
    }

    mod parse_normalizers {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrNorm, parse_normalizers};

        #[test]
        fn parses_valid_normalizers_and_rejects_malformed_inputs() {
            let expected = (
                StrNorm::Trim,
                vec![StrNorm::TrimAscii, StrNorm::AsciiUppercase, StrNorm::AsciiLowercase],
            );
            let trailing = parse_normalizers
                .parse2(quote!((trim, trim_ascii, ascii_uppercase, ascii_lowercase,)))
                .unwrap();
            assert_eq!(trailing, expected);

            let no_trailing = parse_normalizers
                .parse2(quote!((trim, trim_ascii, ascii_uppercase, ascii_lowercase)))
                .unwrap();
            assert_eq!(no_trailing, expected);

            for bad in [
                quote!(trim),
                quote!(()),
                quote!((bad_norm)),
                quote!((trim, bad_norm)),
                quote!((123)),
                quote!((trim ascii_uppercase)),
            ] {
                assert!(parse_normalizers.parse2(bad).is_err());
            }
        }
    }

    mod parse_chars_spec {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_chars_spec};

        #[test]
        fn parses_exact_and_range_chars_and_rejects_invalid_inputs() {
            assert!(parse_chars_spec.parse2(quote!((MIN_N..=MAX_N))).is_ok());
            assert_eq!(parse_chars_spec.parse2(quote!((3))).unwrap(), StrPredSpec::chars_lit(3, 3));
            assert_eq!(
                parse_chars_spec.parse2(quote!((3..=8))).unwrap(),
                StrPredSpec::chars_lit(3, 8)
            );

            for bad in [
                quote!(3),
                quote!((999999999999999999999999999999999999)),
                quote!((42 extra)),
                quote!(()),
                quote!((1..8)),
                quote!(("a"..=8)),
                quote!((1..="b")),
                quote!((1..=8 9)),
                quote!(("x")),
                quote!((3foo)),
                quote!((1foo..=8)),
            ] {
                assert!(parse_chars_spec.parse2(bad).is_err());
            }
        }
    }

    mod parse_bytes_spec {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_bytes_spec};
        use crate::bounds::DistinctPair;

        #[test]
        fn explains_that_two_lengths_have_to_be_literals() {
            for named in [quote!((SHA1 | SHA256)), quote!((20 | SHA256)), quote!((SHA1 | 32))] {
                let error = parse_bytes_spec.parse2(named).unwrap_err().to_string();
                assert!(error.starts_with("`bytes(A | B)` takes two integer literals"), "{error}");
            }
            let error = parse_bytes_spec.parse2(quote!((SHA1 + 4))).unwrap_err().to_string();
            assert!(error.contains("integer literal or `const` path"), "{error}");
        }

        #[test]
        fn parses_exact_either_and_range_bytes_and_rejects_invalid_inputs() {
            assert!(parse_bytes_spec.parse2(quote!((MIN_N..=MAX_N))).is_ok());
            assert_eq!(
                parse_bytes_spec.parse2(quote!((40))).unwrap(),
                StrPredSpec::bytes_lit(40, 40)
            );
            assert_eq!(
                parse_bytes_spec.parse2(quote!((40 | 64))).unwrap(),
                StrPredSpec::BytesEither(DistinctPair::try_new(40, 64).unwrap())
            );
            assert_eq!(
                parse_bytes_spec.parse2(quote!((1..=16))).unwrap(),
                StrPredSpec::bytes_lit(1, 16)
            );

            for bad in [
                quote!(40),
                quote!(("x")),
                quote!((40 extra)),
                quote!((40 | 40)),
                quote!((40 | 64 extra)),
                quote!((40 | "x")),
                quote!((999999999999999999999999999999999999)),
                quote!((40 | 999999999999999999999999999999999999)),
                quote!((1..16)),
                quote!((5..=1)),
                quote!((1..=16 extra)),
                quote!(()),
                quote!((40foo)),
                quote!((40foo | 64)),
                quote!((999999999999999999999999999999999999 | 64)),
                quote!((40 | 64foo)),
                quote!((1foo..=16)),
                quote!((40u8)),
                quote!((40u8 | 64)),
                quote!((40 | 64u8)),
                quote!((1u8..=16)),
            ] {
                assert!(parse_bytes_spec.parse2(bad).is_err());
            }
        }
    }

    mod parse_usize_bound_expr {
        use super::super::{UsizeBound, parse_usize_bound_expr};

        #[test]
        fn reads_an_index_bound_without_the_width_of_the_compiler() {
            for (text, value) in
                [("4294967296", 1_u64 << 32), ("18446744073709551615usize", u64::MAX)]
            {
                let expr = syn::parse_str(text).unwrap();
                assert_eq!(parse_usize_bound_expr(&expr, "bound").unwrap(), UsizeBound::Lit(value));
            }
            let wide = syn::parse_str("18446744073709551616").unwrap();
            assert!(parse_usize_bound_expr::<u64>(&wide, "bound").is_err());
        }
    }

    mod parse_usize_range {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::parse_usize_range;
        use crate::bounds::OrderedRange;

        #[test]
        fn parses_inclusive_usize_ranges_and_rejects_invalid_ranges() {
            assert_eq!(
                parse_usize_range.parse2(quote!((0..=10))).unwrap(),
                OrderedRange::try_new(0, 10).unwrap()
            );
            assert_eq!(
                parse_usize_range.parse2(quote!((1..=64))).unwrap(),
                OrderedRange::try_new(1, 64).unwrap()
            );
            assert_eq!(
                parse_usize_range.parse2(quote!((3))).unwrap(),
                OrderedRange::try_new(3, 3).unwrap()
            );
            let exact_lit = super::super::parse_usize_bound_range.parse2(quote!((3))).unwrap();
            assert!(matches!(exact_lit.min(), crate::bounds::UsizeBound::Lit(3)));
            assert!(matches!(exact_lit.max(), crate::bounds::UsizeBound::Lit(3)));
            let exact_const =
                super::super::parse_usize_bound_range.parse2(quote!((EXACT))).unwrap();
            assert!(matches!(exact_const.min(), crate::bounds::UsizeBound::Const(_)));
            assert!(matches!(exact_const.max(), crate::bounds::UsizeBound::Const(_)));

            for bad in [
                quote!(1..=10),
                quote!(()),
                quote!((3 extra)),
                quote!((10..=1)),
                quote!((1..10)),
                quote!((..)),
                quote!(("a"..=10)),
                quote!((1..="b")),
                quote!((999999999999999999999999999999999999..=1)),
                quote!((1..=10 extra)),
                quote!(("bad")),
                quote!((1foo..=10)),
                quote!((1u8..=10)),
                quote!((3u8)),
            ] {
                assert!(parse_usize_range.parse2(bad).is_err());
            }

            for bad in [
                quote!(()),
                quote!((3 extra)),
                quote!(("bad")),
                quote!((10..=1)),
                quote!((1..=10 extra)),
                quote!((<u8 as Trait>::MAX..=10)),
                quote!(
                    (#[allow(dead_code)]
                    MAX..=10)
                ),
            ] {
                assert!(super::super::parse_usize_bound_range.parse2(bad).is_err());
            }
        }
    }

    mod parse_each_char {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{CharAtom, parse_each_char};

        #[test]
        fn parses_all_char_classes_and_literals_and_rejects_invalid_inputs() {
            let (first, rest) = parse_each_char
                .parse2(quote!(
                    (ascii_uppercase
                        | ascii_lowercase
                        | ascii_digit
                        | ascii_alphabetic
                        | ascii_alphanumeric
                        | ascii_hexdigit
                        | ascii_hexdigit_lower
                        | ascii_hexdigit_upper
                        | '-')
                ))
                .unwrap();
            assert_eq!(first, CharAtom::AsciiUppercase);
            assert_eq!(
                rest,
                [
                    CharAtom::AsciiLowercase,
                    CharAtom::AsciiDigit,
                    CharAtom::AsciiAlphabetic,
                    CharAtom::AsciiAlphanumeric,
                    CharAtom::AsciiHexDigit,
                    CharAtom::AsciiHexLower,
                    CharAtom::AsciiHexUpper,
                    CharAtom::Literal('-'),
                ]
            );

            let (lit_first, lit_rest) = parse_each_char.parse2(quote!(('_'|))).unwrap();
            assert_eq!(lit_first, CharAtom::Literal('_'));
            assert_eq!(lit_rest, []);

            let pl_err = parse_each_char.parse2(quote!((printable_line))).unwrap_err().to_string();
            assert!(
                pl_err.contains(
                    "use top-level `printable_line` instead of `each_char(printable_line)`"
                )
            );

            let str_err =
                parse_each_char.parse2(quote!(("-" ascii_digit))).unwrap_err().to_string();
            assert!(str_err.contains(
                "`each_char(...)` expects character literals like `'-'`, not string literals"
            ));

            for bad in [
                quote!(ascii_digit),
                quote!(()),
                quote!((bogus)),
                quote!(("-")),
                quote!(("-" ascii_digit)),
                quote!((123)),
                quote!((123 ascii_digit)),
                quote!((ascii_digit ascii_uppercase)),
                quote!(('X'unknown)),
            ] {
                assert!(parse_each_char.parse2(bad).is_err());
            }
        }
    }

    mod parse_custom_predicate {
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_custom_predicate};

        #[test]
        fn parses_named_and_qualified_predicate_types_and_rejects_invalid_inputs() {
            let expected_simple = StrPredSpec::Custom(
                quote::format_ident!("MyCheck"),
                Box::new(syn::parse_quote!(MyCheck)),
            );
            assert_eq!(parse_custom_predicate.parse2(quote!((MyCheck))).unwrap(), expected_simple);

            let expected_qual = StrPredSpec::Custom(
                quote::format_ident!("IbanCheck"),
                Box::new(syn::parse_quote!(crate::checks::IbanCheck)),
            );
            assert_eq!(
                parse_custom_predicate.parse2(quote!((crate::checks::IbanCheck))).unwrap(),
                expected_qual
            );

            for bad in [quote!(MyCheck), quote!((123)), quote!((A B)), quote!(((u8, u8)))] {
                assert!(parse_custom_predicate.parse2(bad).is_err());
            }
        }
    }

    mod expand_string_domain_with_emit {
        use quote::format_ident;

        use super::super::{CharAtom, StrDomainArgs, StrNorm, StrPredSpec, expand_string_domain};

        #[test]
        fn checks_leading_length_before_owning() {
            super::super::check_length_order(8);
        }

        #[test]
        fn checks_named_minima_only_for_empty_alphabets() {
            super::super::check_named_minima('x');
            super::super::check_named_minima('X');
        }

        #[test]
        fn keeps_only_reachable_string_error_variants() {
            super::super::check_path_special();
            super::super::check_string_errors(1, 'é');
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_all_string_predicates_normalizers_borrowed_and_flags() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Code");
            let str_ty: syn::Type = syn::parse_quote!(String);
            let custom_ty: syn::Type = syn::parse_quote!(MyCheck);
            let expected_char_pred = concat!(
                ":: verin :: CharOr < ",
                ":: verin :: CharOr < ",
                ":: verin :: CharOr < ",
                ":: verin :: CharOr < :: verin :: AsciiUppercase , :: verin :: AsciiLowercase > , ",
                ":: verin :: AsciiDigit > , ",
                ":: verin :: CharOr < :: verin :: AsciiAlphabetic , :: verin :: AsciiAlphanumeric > > , ",
                ":: verin :: CharOr < ",
                ":: verin :: CharOr < ",
                ":: verin :: CharOr < :: verin :: AsciiHexDigit , :: verin :: AsciiHexLower > , ",
                ":: verin :: AsciiHexUpper > , ",
                ":: verin :: CharOr < :: verin :: AsciiByte < 45u8 > , :: verin :: CharLiteral < 'é' > > > >"
            );
            let expected_each_char = format!(":: verin :: EachChar < {expected_char_pred} >");
            let expected_str_schema = format!(
                "< :: verin :: EachChar < {expected_char_pred} > as :: verin :: StrSchemaOf > :: str_schema ()"
            );

            let full = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![
                        StrNorm::Trim,
                        StrNorm::AsciiUppercase,
                        StrNorm::AsciiLowercase,
                    ],
                    first_pred: StrPredSpec::chars_lit(3, 8),
                    rest_preds: vec![
                        StrPredSpec::bytes_lit(1, 16),
                        StrPredSpec::NonEmpty,
                        StrPredSpec::EachChar(
                            CharAtom::AsciiUppercase,
                            vec![
                                CharAtom::AsciiLowercase,
                                CharAtom::AsciiDigit,
                                CharAtom::AsciiAlphabetic,
                                CharAtom::AsciiAlphanumeric,
                                CharAtom::AsciiHexDigit,
                                CharAtom::AsciiHexLower,
                                CharAtom::AsciiHexUpper,
                                CharAtom::Literal('-'),
                                CharAtom::Literal('é'),
                            ],
                        ),
                        StrPredSpec::PrintableLine,
                        StrPredSpec::NormalRelativePath,
                        StrPredSpec::Custom(format_ident!("MyCheck"), Box::new(custom_ty.clone())),
                    ],
                    borrowed: Some(format_ident!("CodeRef")),
                    error_copy: false,
                },
            )
            .to_string();
            assert!(full.contains(
                "const _ : fn (:: verin :: __private :: String) -> String = { fn __verin_v () { }"
            ));
            assert!(full.contains("} ; | __verin_v | __verin_v } ;"));
            assert!(full.contains(
                "try_new_normalized_post :: < :: verin :: Chain < :: verin :: Trim , :: verin :: ToAsciiLowercase > > (__verin_raw)"
            ));
            assert!(full.contains("pub enum CodeRefError"));
            assert!(full.contains("LenChars < 3usize , 8usize >"));
            assert!(full.contains("LenBytes < 1usize , 16usize >"));
            assert!(full.contains(&expected_each_char));
            assert!(full.contains(&expected_str_schema));
            assert!(full.contains("PrintableLine"));
            assert!(full.contains("NormalRelativePath"));
            assert!(full.contains("pub struct CodeRef < 'a >"));
            assert!(full.contains("pub fn as_domain_ref"));
            assert!(full.contains(
                "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: clone :: Clone , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq)] # [allow (clippy :: exhaustive_enums)] pub enum CodeError"
            ));
            #[cfg(feature = "serde")]
            {
                assert!(full.contains(":: verin :: __private :: StrCap :: Bytes (16usize)"));
                assert!(!full.contains("tightest"));
                assert!(full.contains("with_normalization_slack ("));
            }
            #[cfg(feature = "proptest")]
            assert!(
                !full.contains("impl :: verin :: __private :: proptest :: arbitrary :: Arbitrary")
            );

            let path_only = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(path_only.contains("NormalRelativePath"));
            #[cfg(feature = "proptest")]
            assert!(path_only.contains("str_domain_strategy_from_pred :: < Self > (false)"));

            let path_either = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(8, 16).unwrap(),
                        ),
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(16, 32).unwrap(),
                        ),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(path_either.contains("LenBytesEither"));
            #[cfg(feature = "proptest")]
            assert!(path_either.contains("str_domain_strategy_from_pred :: < Self > (false)"));

            // Custom predicate still preserves non-custom sample hints (single and intersected).
            let custom_hint_multi = expand_string_domain(
                &vis,
                &format_ident!("CustomHintMulti"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::TrimAscii],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(8, 16).unwrap(),
                        ),
                        StrPredSpec::EachChar(
                            CharAtom::Literal('x'),
                            vec![CharAtom::Literal('猫')],
                        ),
                        StrPredSpec::chars_lit(1, 16),
                        StrPredSpec::Custom(
                            format_ident!("Extra"),
                            Box::new(syn::parse_quote!(MyPred)),
                        ),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!custom_hint_multi.contains("compile_error"));
            #[cfg(feature = "proptest")]
            {
                assert!(custom_hint_multi.contains("fn __str_sample_hint"));
                assert!(custom_hint_multi.contains("intersect_str_sample_hints"));
                assert!(custom_hint_multi.contains("IsAsciiTrimmed"));
                assert!(custom_hint_multi.contains(":: SELECT . __verin_sample_hint ()"));
            }

            let custom_hint_none = expand_string_domain(
                &vis,
                &format_ident!("CustomHintNone"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 8),
                    rest_preds: vec![StrPredSpec::Custom(
                        format_ident!("Extra"),
                        Box::new(syn::parse_quote!(MyPred)),
                    )],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!custom_hint_none.contains("compile_error"));
            #[cfg(feature = "proptest")]
            assert!(custom_hint_none.contains("fn __str_sample_hint"));

            let dot_path = expand_string_domain(
                &vis,
                &format_ident!("DotPath"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![
                        StrPredSpec::chars_lit(3, 3),
                        StrPredSpec::EachChar(CharAtom::Literal('.'), vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!dot_path.contains("compile_error"));
            assert!(!dot_path.contains("Arbitrary for DotPath"));

            let colon_path = expand_string_domain(
                &vis,
                &format_ident!("ColonPath"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![
                        StrPredSpec::chars_lit(1, 1),
                        StrPredSpec::EachChar(CharAtom::Literal(':'), vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!colon_path.contains("compile_error"));
            assert!(!colon_path.contains("Arbitrary for ColonPath"));

            let disjoint_either = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(4, 8).unwrap(),
                    ),
                    rest_preds: vec![StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(12, 16).unwrap(),
                    )],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(disjoint_either.contains("no byte length in common"));

            let const_bound_min =
                crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MIN_B)));
            let const_bound_max =
                crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MAX_C)));
            let const_len = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::Bytes(
                        const_bound_min,
                        crate::bounds::UsizeBound::Lit(16),
                    ),
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(2, 4).unwrap(),
                        ),
                        StrPredSpec::Chars(crate::bounds::UsizeBound::Lit(1), const_bound_max),
                        StrPredSpec::NonEmpty,
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(const_len.contains("MIN_B"));
            assert!(const_len.contains("MAX_C"));
            #[cfg(feature = "serde")]
            assert!(const_len.contains("into_str_cap"));

            let const_hi_len = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::Bytes(
                        crate::bounds::UsizeBound::Lit(1),
                        crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MAX_B))),
                    ),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(const_hi_len.contains("MAX_B"));

            let trimmed = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::Trim],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(trimmed.contains("Trim"));
            #[cfg(feature = "proptest")]
            assert!(trimmed.contains("str_domain_strategy_from_pred :: < Self > (true)"));

            let either = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(40, 64).unwrap(),
                    ),
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(either.contains("LenBytesEither < 40usize , 64usize >"));
            assert!(either.contains(":: try_new (__verin_raw)"));
            assert!(!either.contains("try_new_normalized"));
            assert!(!either.contains("as_domain_ref"));
            assert!(either.contains(
                "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: marker :: Copy , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq , :: core :: hash :: Hash)] # [allow (clippy :: exhaustive_enums)] pub enum CodeError"
            ));
            #[cfg(feature = "serde")]
            {
                assert!(either.contains(":: verin :: __private :: StrCap :: Bytes (64usize)"));
                assert!(!either.contains("with_normalization_slack"));
            }
            #[cfg(feature = "proptest")]
            assert!(either.contains("str_domain_strategy_from_pred :: < Self > (false)"));

            let no_prop_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(no_proptest), "#[m]")
                    .unwrap();
            let no_prop = super::super::expand_string_domain_with_emit(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![StrPredSpec::Custom(
                        format_ident!("MyCheck"),
                        Box::new(custom_ty),
                    )],
                    borrowed: None,
                    error_copy: true,
                },
                &no_prop_emit,
            )
            .to_string();
            assert!(!no_prop.contains("Arbitrary for Code"));
            let manual_prop_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(manual_proptest), "#[m]")
                    .unwrap();
            let manual_prop = super::super::expand_string_domain_with_emit(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
                &manual_prop_emit,
            )
            .to_string();
            assert!(manual_prop.contains("__verin_if_proptest"));
            assert!(manual_prop.contains("Arbitrary"));
            assert!(!no_prop.contains("try_new_normalized"));
            assert!(no_prop.contains(
                "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: clone :: Clone , :: core :: marker :: Copy , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq , :: core :: hash :: Hash)] # [allow (clippy :: exhaustive_enums)] pub enum CodeError"
            ));

            let plain_arb = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(plain_arb.contains("StrRule < :: verin :: NonEmpty >"));
            assert!(plain_arb.contains(":: try_new (__verin_raw)"));
            assert!(!plain_arb.contains("try_new_normalized"));
            assert!(!plain_arb.contains("as_domain_ref"));
            assert!(plain_arb.contains(
                "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: marker :: Copy , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq , :: core :: hash :: Hash)] # [allow (clippy :: exhaustive_enums)] pub enum CodeError"
            ));
            #[cfg(feature = "serde")]
            {
                assert!(plain_arb.contains(":: verin :: __private :: StrCap :: Uncapped"));
                assert!(!plain_arb.contains("with_normalization_slack"));
                assert!(!plain_arb.contains("tightest"));
            }
            #[cfg(feature = "proptest")]
            assert!(plain_arb.contains("str_domain_strategy_from_pred :: < Self > (false)"));
            #[cfg(feature = "schemars")]
            assert!(plain_arb.contains("JsonSchema for Code"));

            // Redundant trailing `non_empty` after an earlier non-empty guarantee is pruned.
            for (first_pred, rest_preds, expect_empty_variant, expect_non_empty_pred) in [
                (StrPredSpec::chars_lit(1, 2), vec![StrPredSpec::NonEmpty], false, false),
                (StrPredSpec::bytes_lit(1, 4), vec![StrPredSpec::NonEmpty], false, false),
                (
                    StrPredSpec::BytesEither(crate::bounds::DistinctPair::try_new(40, 64).unwrap()),
                    vec![StrPredSpec::NonEmpty],
                    false,
                    false,
                ),
                (StrPredSpec::NormalRelativePath, vec![StrPredSpec::NonEmpty], true, false),
                (StrPredSpec::chars_lit(0, 2), vec![StrPredSpec::NonEmpty], true, true),
                (
                    StrPredSpec::BytesEither(crate::bounds::DistinctPair::try_new(0, 4).unwrap()),
                    vec![StrPredSpec::NonEmpty],
                    true,
                    true,
                ),
                (StrPredSpec::NonEmpty, vec![StrPredSpec::chars_lit(1, 2)], true, true),
            ] {
                let rendered = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred,
                        rest_preds,
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                assert_eq!(rendered.contains("Empty ,"), expect_empty_variant, "got: {rendered}");
                assert_eq!(
                    rendered.contains("StrRule < :: verin :: And <"),
                    expect_non_empty_pred,
                    "got: {rendered}",
                );
            }

            // Implied normalization postconditions omit dead `NotNormalized` on borrowed error enums.
            let implied_cases = [
                (
                    vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                    StrPredSpec::EachChar(
                        CharAtom::AsciiUppercase,
                        vec![CharAtom::AsciiDigit, CharAtom::Literal('-')],
                    ),
                    vec![],
                    true,
                ),
                (
                    vec![StrNorm::TrimAscii, StrNorm::AsciiLowercase],
                    StrPredSpec::NonEmpty,
                    vec![StrPredSpec::EachChar(
                        CharAtom::AsciiLowercase,
                        vec![CharAtom::AsciiHexLower, CharAtom::Literal('é')],
                    )],
                    true,
                ),
                (
                    vec![StrNorm::Trim],
                    StrPredSpec::EachChar(CharAtom::AsciiAlphanumeric, vec![]),
                    vec![StrPredSpec::NonEmpty],
                    true,
                ),
                (
                    vec![StrNorm::AsciiUppercase],
                    StrPredSpec::EachChar(CharAtom::AsciiHexUpper, vec![]),
                    vec![],
                    true,
                ),
                (
                    vec![StrNorm::AsciiLowercase],
                    StrPredSpec::EachChar(CharAtom::Literal('-'), vec![]),
                    vec![],
                    true,
                ),
                (
                    vec![StrNorm::Trim],
                    StrPredSpec::EachChar(CharAtom::Literal('\x0b'), vec![]),
                    vec![],
                    false,
                ),
                (
                    vec![StrNorm::TrimAscii],
                    StrPredSpec::EachChar(CharAtom::Literal('\x0b'), vec![]),
                    vec![],
                    true,
                ),
                (
                    vec![StrNorm::Trim],
                    StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                    vec![],
                    true,
                ),
                (
                    vec![StrNorm::TrimAscii],
                    StrPredSpec::EachChar(CharAtom::Literal(' '), vec![]),
                    vec![],
                    false,
                ),
                (
                    vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                    StrPredSpec::EachChar(CharAtom::AsciiAlphabetic, vec![]),
                    vec![],
                    false,
                ),
                (
                    vec![StrNorm::Trim, StrNorm::AsciiLowercase],
                    StrPredSpec::EachChar(CharAtom::Literal('A'), vec![]),
                    vec![],
                    false,
                ),
                (
                    vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                    StrPredSpec::EachChar(CharAtom::Literal('a'), vec![]),
                    vec![],
                    false,
                ),
            ];
            for (normalizers, first_pred, rest_preds, expect_implied) in implied_cases {
                let rendered = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers,
                        first_pred,
                        rest_preds,
                        borrowed: Some(format_ident!("CodeRef")),
                        error_copy: false,
                    },
                )
                .to_string();
                assert_eq!(rendered.contains("try_new_implied_post"), expect_implied);
                assert_eq!(!rendered.contains("NotNormalized"), expect_implied);
            }
        }

        #[test]
        fn suppresses_arbitrary_and_marks_opaque_for_non_ascii_literal_only_each_char() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Accent");
            let str_ty: syn::Type = syn::parse_quote!(String);
            let non_ascii_only = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::Literal('é'), vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(non_ascii_only.contains("StrSchemaOf > :: str_schema ()"));
            assert!(!non_ascii_only.contains("Arbitrary for Accent"));

            let mixed = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(
                        CharAtom::Literal('a'),
                        vec![CharAtom::Literal('é')],
                    )],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(mixed.contains("StrSchemaOf > :: str_schema ()"));
            #[cfg(feature = "proptest")]
            assert!(mixed.contains("Arbitrary for Accent"));

            let disjoint_ascii_with_non_ascii = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![
                        StrPredSpec::EachChar(CharAtom::Literal('a'), vec![CharAtom::Literal('é')]),
                        StrPredSpec::EachChar(CharAtom::Literal('b'), vec![CharAtom::Literal('é')]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!disjoint_ascii_with_non_ascii.contains("Arbitrary for Accent"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn enforces_caps_case_intersection_printable_path_verus_and_sample_hint_invariants() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Check");
            let str_ty: syn::Type = syn::parse_quote!(String);
            let custom_ty: syn::Type = syn::parse_quote!(MyCheck);

            // Chars-only cap emits StrCap::Chars and __str_sample_hint.
            let chars_only = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 8),
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!chars_only.contains("compile_error !"));
            #[cfg(feature = "serde")]
            assert!(chars_only.contains("StrCap :: Chars (8usize)"));
            #[cfg(feature = "proptest")]
            assert!(chars_only.contains("fn __str_sample_hint"));

            // Custom predicate suppresses verus gating on borrowed view.
            let custom_borrowed = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::AsciiUppercase],
                    first_pred: StrPredSpec::Custom(format_ident!("MyCheck"), Box::new(custom_ty)),
                    rest_preds: vec![],
                    borrowed: Some(format_ident!("CheckRef")),
                    error_copy: false,
                },
            )
            .to_string();
            assert_eq!(
                custom_borrowed.contains("fn __str_sample_hint"),
                cfg!(feature = "proptest")
            );
            assert!(!custom_borrowed.contains("__verin_if_not_verus"));

            // Unicode Trim disables Verus gating even when predicates are Verus-eligible.
            let trim_borrowed = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::Trim],
                    first_pred: StrPredSpec::chars_lit(1, 8),
                    rest_preds: vec![],
                    borrowed: Some(format_ident!("CheckRef")),
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!trim_borrowed.contains("__verin_if_not_verus"));

            // PrintableLine + non-printable EachChar => compile_error.
            let printable_conflict = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![
                        StrPredSpec::PrintableLine,
                        StrPredSpec::EachChar(CharAtom::Literal('\n'), vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(printable_conflict.contains("compile_error !"));

            // EffectiveCase::Upper rejects lowercase-only, admits uppercase-only.
            let upper_conflict = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::AsciiUppercase],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(upper_conflict.contains("compile_error !"));
            let upper_ok = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::AsciiUppercase],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!upper_ok.contains("compile_error !"));

            // EffectiveCase::Lower rejects uppercase-only, admits lowercase-only.
            let lower_conflict = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::AsciiLowercase],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(lower_conflict.contains("compile_error !"));
            let lower_ok = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![StrNorm::AsciiLowercase],
                    first_pred: StrPredSpec::chars_lit(1, 4),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!lower_ok.contains("compile_error !"));

            // NormalRelativePath with '.' | 'é' has allow_non_ascii=true so Arbitrary stays enabled.
            let dot_plus_unicode_path = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![StrPredSpec::EachChar(
                        CharAtom::Literal('.'),
                        vec![CharAtom::Literal('é')],
                    )],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!dot_plus_unicode_path.contains("compile_error !"));
            #[cfg(feature = "proptest")]
            assert!(dot_plus_unicode_path.contains("Arbitrary for Check"));

            // Unsatisfiable discrete lengths are rejected at compile time, while
            // satisfiable filtered discrete lengths emit `str_discrete_lens_schemars`.
            let discrete_unsat = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(0, 4).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::chars_lit(2, 3),
                        StrPredSpec::bytes_lit(1, 3),
                        StrPredSpec::NonEmpty,
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(discrete_unsat.contains("compile_error !"));

            let discrete_filtered = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(0, 3).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::chars_lit(2, 3),
                        StrPredSpec::bytes_lit(1, 3),
                        StrPredSpec::NonEmpty,
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!discrete_filtered.contains("compile_error !"));
            #[cfg(feature = "schemars")]
            assert!(discrete_filtered.contains("str_discrete_lens_schemars"));

            let discrete_non_empty = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(0, 2).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::NonEmpty,
                        StrPredSpec::chars_lit(1, 3),
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!discrete_non_empty.contains("compile_error !"));
            #[cfg(feature = "schemars")]
            assert!(discrete_non_empty.contains("& [2usize]"));

            let discrete_empty_cs = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(0, 4).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!discrete_empty_cs.contains("compile_error !"));
            #[cfg(feature = "schemars")]
            assert!(discrete_empty_cs.contains("& [0usize]"));
        }

        #[test]
        fn rejects_uninhabited_each_char_and_path_domains() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let str_ty: syn::Type = syn::parse_quote!(String);

            let uninhabited_disjoint = expand_string_domain(
                &vis,
                &format_ident!("EmptyBad"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::chars_lit(1, 5),
                    rest_preds: vec![
                        StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                        StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(uninhabited_disjoint.contains("compile_error"));

            let uninhabited_either = expand_string_domain(
                &vis,
                &format_ident!("EmptyEither"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(2, 4).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                        StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(uninhabited_either.contains("compile_error"));

            let uninhabited_path = expand_string_domain(
                &vis,
                &format_ident!("SlashOnlyPath"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::Literal('/'), vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(uninhabited_path.contains("compile_error"));

            let empty_allowed = expand_string_domain(
                &vis,
                &format_ident!("EmptyOnly"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::bytes_lit(0, 5),
                    rest_preds: vec![
                        StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                        StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!empty_allowed.contains("compile_error"));

            let plain_path = expand_string_domain(
                &vis,
                &format_ident!("PlainRelPath"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!plain_path.contains("compile_error"));
        }

        #[test]
        fn accepts_normal_relative_path_across_all_valid_ascii_bands() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let str_ty: syn::Type = syn::parse_quote!(String);

            for atom in [
                CharAtom::Literal('-'),
                CharAtom::AsciiDigit,
                CharAtom::AsciiUppercase,
                CharAtom::AsciiLowercase,
            ] {
                let valid_band_path = expand_string_domain(
                    &vis,
                    &format_ident!("BandRelPath"),
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![StrPredSpec::EachChar(atom, vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                assert!(!valid_band_path.contains("compile_error"));
            }

            // `normal_relative_path` alone filters out length 0 from discrete ASCII byte lengths:
            let path_zero_or_two = expand_string_domain(
                &vis,
                &format_ident!("PathZeroOrTwo"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NormalRelativePath,
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::domain_str::DistinctPair::try_new(0, 2).unwrap(),
                        ),
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!path_zero_or_two.contains("compile_error"));
            #[cfg(feature = "schemars")]
            {
                assert!(path_zero_or_two.contains("str_discrete_lens_schemars"));
                assert!(path_zero_or_two.contains("& [2usize]"));
            }

            // `bytes(1..=3)` alone filters out length 0 and 4 from discrete ASCII byte lengths:
            let bytes_zero_or_two = expand_string_domain(
                &vis,
                &format_ident!("BytesZeroOrTwo"),
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::bytes_lit(1, 3),
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::domain_str::DistinctPair::try_new(0, 2).unwrap(),
                        ),
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!bytes_zero_or_two.contains("compile_error"));
            #[cfg(feature = "schemars")]
            {
                assert!(bytes_zero_or_two.contains("str_discrete_lens_schemars"));
                assert!(bytes_zero_or_two.contains("& [2usize]"));
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn emits_verus_block_only_for_verus_eligible_string_domains() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Token");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let eligible = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![
                        StrNorm::TrimAscii,
                        StrNorm::AsciiUppercase,
                        StrNorm::AsciiLowercase,
                    ],
                    first_pred: StrPredSpec::bytes_lit(1, 8),
                    rest_preds: vec![
                        StrPredSpec::chars_lit(1, 8),
                        StrPredSpec::NonEmpty,
                        StrPredSpec::PrintableLine,
                        StrPredSpec::NormalRelativePath,
                        StrPredSpec::EachChar(
                            CharAtom::AsciiUppercase,
                            vec![CharAtom::AsciiDigit, CharAtom::Literal('-')],
                        ),
                    ],
                    borrowed: Some(format_ident!("TokenRef")),
                    error_copy: false,
                },
            )
            .to_string();
            assert!(eligible.contains(":: verin :: __private :: verus !"));
            assert!(!eligible.contains("mod __verin_verus_"));
            assert!(eligible.contains("verus_trim_ascii_string"));
            assert!(!eligible.contains("verus_ascii_uppercase_string"));
            assert!(eligible.contains("verus_ascii_lowercase_string"));
            assert!(eligible.contains(":: verin :: TrimAscii"));
            assert!(eligible.contains("verus_as_str_refined"));

            for norm_combo in [
                vec![StrNorm::Trim, StrNorm::TrimAscii],
                vec![StrNorm::TrimAscii],
                vec![StrNorm::AsciiUppercase],
                vec![StrNorm::AsciiLowercase],
                vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                vec![StrNorm::TrimAscii, StrNorm::AsciiUppercase],
            ] {
                let out = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: norm_combo,
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                assert!(out.contains("try_new_normalized_post"));
            }

            let unnorm_borrowed = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![],
                    borrowed: Some(format_ident!("TokenRef")),
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!unnorm_borrowed.contains("TokenRefError"));
            assert!(unnorm_borrowed.contains("pub struct TokenRef < 'a >"));

            for ineligible_args in [
                StrDomainArgs {
                    normalizers: vec![StrNorm::Trim],
                    first_pred: StrPredSpec::NonEmpty,
                    rest_preds: vec![],
                    borrowed: Some(format_ident!("TokenRef")),
                    error_copy: false,
                },
                StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
                StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::EachChar(
                        CharAtom::AsciiUppercase,
                        vec![CharAtom::Literal('é')],
                    ),
                    rest_preds: vec![],
                    borrowed: None,
                    error_copy: false,
                },
            ] {
                let rendered =
                    expand_string_domain(&vis, &name, &[], &str_ty, &ineligible_args).to_string();
                assert!(!rendered.contains("type_invariant"));
                assert!(rendered.contains("__VerinExOpaque"));
            }
        }

        #[test]
        fn rejects_disjoint_non_ascii_each_char_literals() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Token");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_one = |first_pred: StrPredSpec, rest_preds: Vec<StrPredSpec>| {
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred,
                        rest_preds,
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            let dup_non_ascii_disjoint = expand_one(
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![CharAtom::Literal('é')]),
                vec![StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]), StrPredSpec::NonEmpty],
            );
            assert!(dup_non_ascii_disjoint.contains("compile_error !"));

            let overlapping_non_ascii = expand_one(
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![CharAtom::Literal('猫')]),
                vec![StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]), StrPredSpec::NonEmpty],
            );
            assert!(!overlapping_non_ascii.contains("compile_error !"));

            let empty_allowed = expand_one(
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                vec![
                    StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]),
                    StrPredSpec::chars_lit(0, 2),
                ],
            );
            assert!(!empty_allowed.contains("compile_error !"));

            let named_non_empty = expand_one(
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                vec![
                    StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]),
                    StrPredSpec::Chars(
                        crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(ONE))),
                        crate::bounds::UsizeBound::Lit(2),
                    ),
                ],
            );
            assert!(!named_non_empty.contains("compile_error !"));
            assert!(named_non_empty.contains("<="));

            let named_bytes_non_empty = expand_one(
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                vec![
                    StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]),
                    StrPredSpec::Bytes(
                        crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(ONE))),
                        crate::bounds::UsizeBound::Lit(2),
                    ),
                ],
            );
            assert!(!named_bytes_non_empty.contains("compile_error !"));
            assert!(named_bytes_non_empty.contains("<="));
        }

        #[test]
        fn defers_empty_alphabet_for_inverted_ranges() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Token");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_disjoint = |extra_pred: StrPredSpec| {
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                        rest_preds: vec![
                            StrPredSpec::EachChar(CharAtom::Literal('猫'), vec![]),
                            extra_pred,
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            let lit_inverted_chars = expand_disjoint(StrPredSpec::chars_lit(1, 0));
            assert!(!lit_inverted_chars.contains("compile_error !"));
            assert!(!lit_inverted_chars.contains("empty character set"));

            let lit_inverted_bytes = expand_disjoint(StrPredSpec::bytes_lit(1, 0));
            assert!(!lit_inverted_bytes.contains("compile_error !"));
            assert!(!lit_inverted_bytes.contains("empty character set"));

            let named_upper_chars = expand_disjoint(StrPredSpec::Chars(
                crate::bounds::UsizeBound::Lit(1),
                crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(ZERO))),
            ));
            assert!(!named_upper_chars.contains("compile_error !"));
            assert!(named_upper_chars.contains("<="));

            let named_upper_bytes = expand_disjoint(StrPredSpec::Bytes(
                crate::bounds::UsizeBound::Lit(1),
                crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(ZERO))),
            ));
            assert!(!named_upper_bytes.contains("compile_error !"));
            assert!(named_upper_bytes.contains("<="));
        }

        #[test]
        fn rejects_disjoint_non_ascii_path_segment_chars() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("PathToken");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_path = |rest_preds: Vec<StrPredSpec>| {
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds,
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            let disjoint_path_slash = expand_path(vec![
                StrPredSpec::EachChar(CharAtom::Literal('/'), vec![CharAtom::Literal('é')]),
                StrPredSpec::EachChar(CharAtom::Literal('/'), vec![CharAtom::Literal('猫')]),
            ]);
            assert!(
                disjoint_path_slash.contains("leaves no valid path segment characters"),
                "{disjoint_path_slash}"
            );

            let overlapping_path_non_ascii = expand_path(vec![
                StrPredSpec::EachChar(CharAtom::Literal('/'), vec![CharAtom::Literal('é')]),
                StrPredSpec::EachChar(CharAtom::Literal('/'), vec![CharAtom::Literal('é')]),
            ]);
            assert!(!overlapping_path_non_ascii.contains("compile_error !"));
        }

        #[test]
        fn checks_unsatisfiable_and_const_stacked_str_lengths() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Token");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_one = |normalizers: Vec<StrNorm>,
                              first_pred: StrPredSpec,
                              rest_preds: Vec<StrPredSpec>| {
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers,
                        first_pred,
                        rest_preds,
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            // Exact UTF-8 width mismatch (2-byte literal vs 3 bytes).
            let width_mismatch = expand_one(
                vec![],
                StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                vec![StrPredSpec::chars_lit(1, 1), StrPredSpec::bytes_lit(3, 3)],
            );
            assert!(width_mismatch.contains("compile_error !"));

            // All-whitespace trimmed non-empty domain (Unicode and ASCII).
            let trim_ws = expand_one(
                vec![StrNorm::Trim],
                StrPredSpec::EachChar(CharAtom::Literal('\u{3000}'), vec![]),
                vec![StrPredSpec::NonEmpty],
            );
            assert!(trim_ws.contains("compile_error !"));

            let trim_ascii_ws = expand_one(
                vec![StrNorm::TrimAscii],
                StrPredSpec::EachChar(CharAtom::Literal('\t'), vec![]),
                vec![StrPredSpec::chars_lit(1, 1)],
            );
            assert!(trim_ascii_ws.contains("compile_error !"));

            let trim_ascii_with_non_ascii = expand_one(
                vec![StrNorm::TrimAscii],
                StrPredSpec::EachChar(CharAtom::Literal(' '), vec![CharAtom::Literal('é')]),
                vec![StrPredSpec::chars_lit(1, 1)],
            );
            assert!(!trim_ascii_with_non_ascii.contains("compile_error !"));

            // Trimmed path where the only non-whitespace ASCII char is forbidden `\`.
            let trim_path_backslash = expand_one(
                vec![StrNorm::Trim],
                StrPredSpec::NormalRelativePath,
                vec![StrPredSpec::EachChar(CharAtom::Literal(' '), vec![CharAtom::Literal('\\')])],
            );
            assert!(trim_path_backslash.contains("compile_error !"));

            // Path restricted to `.` with max < 3 is rejected; max == 3 is accepted.
            let short_dot_path = expand_one(
                vec![],
                StrPredSpec::NormalRelativePath,
                vec![
                    StrPredSpec::EachChar(CharAtom::Literal('.'), vec![]),
                    StrPredSpec::chars_lit(1, 2),
                ],
            );
            assert!(short_dot_path.contains("compile_error !"));

            let ok_dot_path = expand_one(
                vec![],
                StrPredSpec::NormalRelativePath,
                vec![
                    StrPredSpec::EachChar(CharAtom::Literal('.'), vec![]),
                    StrPredSpec::chars_lit(3, 3),
                ],
            );
            assert!(!ok_dot_path.contains("compile_error !"));
        }

        #[test]
        fn defers_wide_and_const_stacked_str_lengths() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Token");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_one = |first_pred: StrPredSpec, rest_preds: Vec<StrPredSpec>| {
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred,
                        rest_preds,
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            // Wide literals (> u32::MAX / 4) defer to a target-side const assert.
            let wide_chars = expand_one(
                StrPredSpec::chars_lit(1_500_000_000, 1_500_000_000),
                vec![StrPredSpec::bytes_lit(1, 2_000_000_000)],
            );
            assert!(!wide_chars.contains("compile_error !"));
            assert!(wide_chars.contains("str_lengths_satisfiable"));

            let wide_bytes =
                expand_one(StrPredSpec::bytes_lit(1, 1_500_000_000), vec![StrPredSpec::NonEmpty]);
            assert!(wide_bytes.contains("str_lengths_satisfiable"));

            // Single literal inverted range defers to LenGate without duplicate compile_error.
            let lit_inv = expand_one(StrPredSpec::chars_lit(5, 2), vec![]);
            assert!(!lit_inv.contains("compile_error !"));

            // Named-const bounds emit order-gated str_lengths_satisfiable assert.
            let const_bound = expand_one(
                StrPredSpec::Chars(
                    crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(FIVE))),
                    crate::bounds::UsizeBound::Lit(3),
                ),
                vec![StrPredSpec::bytes_lit(1, 9)],
            );
            assert!(const_bound.contains("str_lengths_satisfiable"));
            assert!(const_bound.contains("<="));
        }

        #[test]
        fn emits_balanced_char_or_trees_for_wide_each_char() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("WideChar");
            let str_ty: syn::Type = syn::parse_quote!(String);

            let expand_chars = |atoms: &[CharAtom]| {
                let (first, rest) = atoms.split_first().unwrap();
                expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::EachChar(first.clone(), rest.to_vec()),
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string()
            };

            let one = expand_chars(&[CharAtom::Literal('a')]);
            assert!(one.contains(":: verin :: EachChar < :: verin :: AsciiByte < 97u8 > >"));

            let two = expand_chars(&[CharAtom::Literal('a'), CharAtom::Literal('b')]);
            assert!(two.contains(
                ":: verin :: EachChar < :: verin :: CharOr < :: verin :: AsciiByte < 97u8 > , :: verin :: AsciiByte < 98u8 > > >"
            ));

            let three = expand_chars(&[
                CharAtom::Literal('a'),
                CharAtom::Literal('b'),
                CharAtom::Literal('c'),
            ]);
            assert!(three.contains(concat!(
                ":: verin :: EachChar < :: verin :: CharOr < ",
                ":: verin :: CharOr < :: verin :: AsciiByte < 97u8 > , :: verin :: AsciiByte < 98u8 > > , ",
                ":: verin :: AsciiByte < 99u8 > > >"
            )));

            let four = expand_chars(&[
                CharAtom::Literal('a'),
                CharAtom::Literal('b'),
                CharAtom::Literal('c'),
                CharAtom::Literal('d'),
            ]);
            assert!(four.contains(concat!(
                ":: verin :: EachChar < :: verin :: CharOr < ",
                ":: verin :: CharOr < :: verin :: AsciiByte < 97u8 > , :: verin :: AsciiByte < 98u8 > > , ",
                ":: verin :: CharOr < :: verin :: AsciiByte < 99u8 > , :: verin :: AsciiByte < 100u8 > > > >"
            )));

            let five = expand_chars(&[
                CharAtom::Literal('a'),
                CharAtom::Literal('b'),
                CharAtom::Literal('c'),
                CharAtom::Literal('d'),
                CharAtom::Literal('e'),
            ]);
            assert!(five.contains(concat!(
                ":: verin :: EachChar < :: verin :: CharOr < ",
                ":: verin :: CharOr < :: verin :: CharOr < :: verin :: AsciiByte < 97u8 > , :: verin :: AsciiByte < 98u8 > > , :: verin :: AsciiByte < 99u8 > > , ",
                ":: verin :: CharOr < :: verin :: AsciiByte < 100u8 > , :: verin :: AsciiByte < 101u8 > > > >"
            )));

            let wide_atoms: Vec<CharAtom> =
                (0u8..128).map(|b| CharAtom::Literal(char::from(b))).collect();
            let wide = expand_chars(&wide_atoms);
            let (max_depth, leaves) = super::inspect_char_or_tree(&wide);
            // 128 leaves form a balanced binary tree of 7 CharOr levels.
            assert_eq!(max_depth, 7);
            let expected_leaves: Vec<String> =
                (0u8..128).map(|b| format!(":: verin :: AsciiByte < {b}u8 >")).collect();
            assert_eq!(leaves, expected_leaves);
        }
    }

    pub(super) fn inspect_char_or_tree(rendered: &str) -> (usize, Vec<&str>) {
        let start = rendered
            .find(":: verin :: EachChar < ")
            .expect("expanded domain must contain EachChar<...>")
            + ":: verin :: EachChar < ".len();
        let tail = &rendered[start..];
        let mut angle_depth = 0_usize;
        let mut end = 0_usize;
        for (idx, ch) in tail.char_indices() {
            if ch == '<' {
                angle_depth += 1;
            } else if ch == '>' {
                if angle_depth == 0 {
                    end = idx;
                    break;
                }
                angle_depth -= 1;
            }
        }
        let inner = tail[..end].trim();
        let mut cur_depth = 0_usize;
        let mut max_depth = 0_usize;
        let mut leaves = Vec::new();
        for mut piece in inner.split(" , ") {
            while let Some(rest) = piece.strip_prefix(":: verin :: CharOr < ") {
                piece = rest;
                cur_depth += 1;
                max_depth = max_depth.max(cur_depth);
            }
            let closes = piece.matches('>').count() - 1;
            for _ in 0..closes {
                piece = piece.strip_suffix(" >").expect("CharOr leaf must end with closing ` >`");
                cur_depth -= 1;
            }
            leaves.push(piece);
        }
        assert_eq!(cur_depth, 0);
        (max_depth, leaves)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    fn parser_runner() -> proptest::test_runner::TestRunner {
        use proptest::test_runner::{Config, TestRunner};
        TestRunner::new(Config {
            cases: 32,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    mod builtin_variant_key {
        mod as_str {
            use proptest::prelude::*;

            use super::super::super::BuiltinVariantKey;

            const ALL_KEYS: [BuiltinVariantKey; 9] = [
                BuiltinVariantKey::CharLen,
                BuiltinVariantKey::ByteLen,
                BuiltinVariantKey::Empty,
                BuiltinVariantKey::InvalidChar,
                BuiltinVariantKey::ForbiddenByte,
                BuiltinVariantKey::AbsoluteRoot,
                BuiltinVariantKey::EmptySegment,
                BuiltinVariantKey::CurrentSegment,
                BuiltinVariantKey::ParentSegment,
            ];

            impl Arbitrary for BuiltinVariantKey {
                type Parameters = ();
                type Strategy = BoxedStrategy<Self>;

                fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                    proptest::sample::select(ALL_KEYS.to_vec()).boxed()
                }
            }

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn all_keys_produce_unique_non_empty_pascal_names(
                    ka in any::<BuiltinVariantKey>(),
                    kb in any::<BuiltinVariantKey>(),
                ) {
                    let a = ka.as_str();
                    let b = kb.as_str();
                    prop_assert!(!a.is_empty());
                    prop_assert!(a.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
                    prop_assert_eq!(a == b, ka == kb);
                }
            }
        }
    }

    mod str_pred_spec {
        mod builtin_variant_keys {
            use proptest::prelude::*;
            use quote::format_ident;

            use super::super::super::{BuiltinVariantKey, CharAtom, StrPredSpec};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn every_predicate_returns_exact_expected_key_set(
                    min in 0usize..16usize,
                    span in 0usize..16usize,
                    suffix in 1u32..500u32,
                ) {
                    let max = min + span;
                    prop_assert_eq!(
                        StrPredSpec::chars_lit(min, max).builtin_variant_keys(),
                        &[BuiltinVariantKey::CharLen]
                    );
                    prop_assert_eq!(
                        StrPredSpec::bytes_lit(min, max).builtin_variant_keys(),
                        &[BuiltinVariantKey::ByteLen]
                    );
                    prop_assert_eq!(
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(min, max + 1).unwrap()
                        )
                        .builtin_variant_keys(),
                        &[BuiltinVariantKey::ByteLen]
                    );
                    prop_assert_eq!(
                        StrPredSpec::NonEmpty.builtin_variant_keys(),
                        &[BuiltinVariantKey::Empty]
                    );
                    prop_assert_eq!(
                        StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]).builtin_variant_keys(),
                        &[BuiltinVariantKey::InvalidChar]
                    );
                    prop_assert_eq!(
                        StrPredSpec::PrintableLine.builtin_variant_keys(),
                        &[BuiltinVariantKey::InvalidChar]
                    );
                    prop_assert_eq!(
                        StrPredSpec::NormalRelativePath.builtin_variant_keys().len(),
                        6
                    );
                    let id = format_ident!("Custom{suffix}");
                    prop_assert!(
                        StrPredSpec::Custom(id, Box::new(syn::parse_quote!(MyPred)))
                            .builtin_variant_keys()
                            .is_empty()
                    );
                }
            }
        }
    }

    mod parse_normalizers {
        use proptest::prelude::*;
        use quote::{format_ident, quote};
        use syn::parse::Parser;

        use super::super::parse_normalizers;

        #[test]
        fn accepts_valid_normalizers_and_rejects_unknown_ones() {
            super::parser_runner()
                .run(&(1u32..500u32, 1usize..=8), |(suffix, count)| {
                    let bad_id = format_ident!("norm_{suffix}");
                    let norms = vec![quote!(trim); count];
                    let (first, rest) = parse_normalizers.parse2(quote!((#(#norms),*))).unwrap();
                    prop_assert_eq!(first, super::super::StrNorm::Trim);
                    prop_assert_eq!(rest.len(), count - 1);
                    prop_assert!(parse_normalizers.parse2(quote!((#bad_id))).is_err());
                    prop_assert!(parse_normalizers.parse2(quote!((#(#norms),*, #bad_id))).is_err());
                    Ok(())
                })
                .unwrap();
        }
    }

    mod parse_chars_spec {
        use proptest::prelude::*;
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_chars_spec};

        #[test]
        fn parses_exact_and_inclusive_char_bounds() {
            super::parser_runner()
                .run(&(0usize..200usize, 0usize..200usize), |(a, span)| {
                    let b = a + span;
                    let exact = parse_chars_spec.parse2(quote!((#a))).unwrap();
                    prop_assert_eq!(exact, StrPredSpec::chars_lit(a, a));

                    let range = parse_chars_spec.parse2(quote!((#a..=#b))).unwrap();
                    prop_assert_eq!(range, StrPredSpec::chars_lit(a, b));

                    for bad in [
                        quote!(#a),
                        quote!((#a extra)),
                        quote!((#a..#b)),
                        quote!(("a"..=#b)),
                        quote!((#a..="b")),
                        quote!((#a..=#b extra)),
                        quote!((1foo..=#b)),
                    ] {
                        prop_assert!(parse_chars_spec.parse2(bad).is_err());
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod parse_bytes_spec {
        use proptest::prelude::*;
        use quote::quote;
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_bytes_spec};
        use crate::bounds::DistinctPair;

        #[test]
        fn parses_exact_either_and_range_byte_bounds() {
            super::parser_runner()
                .run(&(0usize..200usize, 0usize..200usize), |(a, span)| {
                    let b = a + span;
                    let b_distinct = a + span + 1;
                    let exact = parse_bytes_spec.parse2(quote!((#a))).unwrap();
                    prop_assert_eq!(exact, StrPredSpec::bytes_lit(a, a));

                    let either = parse_bytes_spec.parse2(quote!((#a | #b_distinct))).unwrap();
                    let pair = DistinctPair::try_new(a, b_distinct).unwrap();
                    prop_assert_eq!((pair.first(), pair.second()), (a, b_distinct));
                    prop_assert_eq!(either, StrPredSpec::BytesEither(pair));

                    let range = parse_bytes_spec.parse2(quote!((#a..=#b))).unwrap();
                    prop_assert_eq!(range, StrPredSpec::bytes_lit(a, b));

                    for bad in [
                        quote!(#a),
                        quote!((#a extra)),
                        quote!((#a | #a)),
                        quote!((#a | #b_distinct extra)),
                        quote!((#a | "x")),
                        quote!((#a | 999999999999999999999999999999999999)),
                        quote!((#a..#b)),
                        quote!((#a..=#b extra)),
                        quote!((1foo..=#b)),
                    ] {
                        prop_assert!(parse_bytes_spec.parse2(bad).is_err());
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod parse_usize_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::parse::Parser;

        use super::super::parse_usize_range;
        use crate::bounds::OrderedRange;

        #[test]
        fn round_trips_inclusive_usize_bounds_and_rejects_bad_ranges() {
            super::parser_runner()
                .run(&(0usize..200usize, 0usize..200usize), |(a, span)| {
                    let b = a + span;
                    let b_gt = b + 1;
                    let range = parse_usize_range.parse2(quote!((#a..=#b))).unwrap();
                    prop_assert_eq!((range.min(), range.max()), (a, b));
                    prop_assert_eq!(range, OrderedRange::try_new(a, b).unwrap());
                    for bad in [
                        quote!(#a..=#b),
                        quote!((#b_gt..=#a)),
                        quote!((#a..#b)),
                        quote!(("a"..=#b)),
                        quote!((#a..="b")),
                        quote!((999999999999999999999999999999999999..=#b)),
                        quote!((#a..=#b extra)),
                        quote!((1foo..=#b)),
                    ] {
                        prop_assert!(parse_usize_range.parse2(bad).is_err());
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod parse_each_char {
        use proptest::prelude::*;
        use quote::{format_ident, quote};
        use syn::parse::Parser;

        use super::super::parse_each_char;

        #[test]
        fn parses_all_classes_plus_arbitrary_char_literal() {
            super::parser_runner()
                .run(&(proptest::char::range('a', 'z'), 1u32..500u32), |(ch, suffix)| {
                    let (_, rest) = parse_each_char
                        .parse2(quote!((
                            ascii_uppercase
                                | ascii_lowercase
                                | ascii_digit
                                | ascii_alphabetic
                                | ascii_alphanumeric
                                | ascii_hexdigit
                                | ascii_hexdigit_lower
                                | ascii_hexdigit_upper
                                | #ch
                        )))
                        .unwrap();
                    prop_assert_eq!(rest.len(), 8);

                    let bad_id = format_ident!("class_{suffix}");
                    let bad_str = ch.to_string();
                    prop_assert!(parse_each_char.parse2(quote!((#bad_id))).is_err());
                    prop_assert!(parse_each_char.parse2(quote!((#ch | #bad_id))).is_err());
                    prop_assert!(parse_each_char.parse2(quote!((#bad_str ascii_digit))).is_err());
                    prop_assert!(parse_each_char.parse2(quote!((#suffix ascii_digit))).is_err());
                    Ok(())
                })
                .unwrap();
        }
    }

    mod parse_custom_predicate {
        use proptest::prelude::*;
        use quote::{format_ident, quote};
        use syn::parse::Parser;

        use super::super::{StrPredSpec, parse_custom_predicate};

        #[test]
        fn extracts_final_segment_ident_and_rejects_non_paths() {
            super::parser_runner()
                .run(&(1u32..500u32), |suffix| {
                    let pred = format_ident!("Pred{suffix}");
                    let expected = StrPredSpec::Custom(
                        pred.clone(),
                        Box::new(syn::parse_quote!(mod_a::#pred)),
                    );
                    prop_assert_eq!(
                        parse_custom_predicate.parse2(quote!((mod_a::#pred))).unwrap(),
                        expected
                    );

                    for bad in [quote!(#pred), quote!((#pred Extra))] {
                        prop_assert!(parse_custom_predicate.parse2(bad).is_err());
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    mod expand_string_domain_with_emit {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::{CharAtom, StrDomainArgs, StrNorm, StrPredSpec, expand_string_domain};

        #[test]
        fn checks_leading_length_before_owning() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(2..64usize), |n| {
                super::super::check_length_order(n);
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn checks_named_minima_against_ascii_uppercase_outputs() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(b'a'..=b'z'), |letter| {
                    super::super::check_named_minima(char::from(letter));
                    super::super::check_named_minima(char::from(letter.to_ascii_uppercase()));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn string_error_pruning_agrees_with_rust_strings() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(1usize..=8, any::<char>()), |(n, ch)| {
                    super::super::check_string_errors(n, ch);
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
            fn expands_all_predicate_and_flag_combinations_for_arbitrary_names(
                suffix in 1u32..500u32,
                min in 1usize..=8usize,
                extra in 0usize..=16usize,
            ) {
                let max_chars = min + extra;
                let max_bytes = max_chars + 1;
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("StrDom{suffix}");
                let ref_name = format_ident!("StrDom{suffix}Ref");
                let str_ty: syn::Type = syn::parse_quote!(String);
                let custom_ty: syn::Type = syn::parse_quote!(MyCheck);
                let expected_char_pred = concat!(
                    ":: verin :: CharOr < ",
                    ":: verin :: CharOr < ",
                    ":: verin :: CharOr < ",
                    ":: verin :: CharOr < :: verin :: AsciiUppercase , :: verin :: AsciiLowercase > , ",
                    ":: verin :: AsciiDigit > , ",
                    ":: verin :: CharOr < :: verin :: AsciiAlphabetic , :: verin :: AsciiAlphanumeric > > , ",
                    ":: verin :: CharOr < ",
                    ":: verin :: CharOr < ",
                    ":: verin :: CharOr < :: verin :: AsciiHexDigit , :: verin :: AsciiHexLower > , ",
                    ":: verin :: AsciiHexUpper > , ",
                    ":: verin :: CharOr < :: verin :: AsciiByte < 45u8 > , :: verin :: CharLiteral < 'é' > > > >"
                );
                let expected_each_char = format!(":: verin :: EachChar < {expected_char_pred} >");
                let expected_each_char_schema =
                    format!("< {expected_each_char} as :: verin :: StrSchemaOf > :: str_schema ()");
                let non_copy_err = format!(
                    "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: clone :: Clone , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq)] # [allow (clippy :: exhaustive_enums)] pub enum {name}Error"
                );
                let copy_err = format!(
                    "# [:: core :: derive (:: core :: fmt :: Debug , :: core :: clone :: Clone , :: core :: marker :: Copy , :: core :: cmp :: PartialEq , :: core :: cmp :: Eq , :: core :: hash :: Hash)] # [allow (clippy :: exhaustive_enums)] pub enum {name}Error"
                );
                let verus_err = copy_err.replacen(":: core :: clone :: Clone , ", "", 1);

                let expected_len_chars = format!("LenChars < {min}usize , {max_chars}usize >");
                let expected_len_bytes = format!("LenBytes < {min}usize , {max_bytes}usize >");
                let expected_ref_struct = format!("pub struct {ref_name} < 'a >");
                let expected_len_either =
                    format!("LenBytesEither < {min}usize , {max_bytes}usize >");
                #[cfg(feature = "serde")]
                let expected_full_cap = match verin_core::StrCap::Chars(max_chars)
                    .tightest(verin_core::StrCap::Bytes(max_bytes))
                {
                    verin_core::StrCap::Uncapped => {
                        ":: verin :: __private :: StrCap :: Uncapped".to_owned()
                    }
                    verin_core::StrCap::Bytes(n) => {
                        format!(":: verin :: __private :: StrCap :: Bytes ({n}usize)")
                    }
                    verin_core::StrCap::Chars(n) => {
                        format!(":: verin :: __private :: StrCap :: Chars ({n}usize)")
                    }
                };
                #[cfg(feature = "serde")]
                let expected_cap_bytes =
                    format!(":: verin :: __private :: StrCap :: Bytes ({max_bytes}usize)");
                #[cfg(feature = "proptest")]
                let expected_lens_strat = "str_domain_strategy_from_pred :: < Self > (false)";
                #[cfg(feature = "schemars")]
                let expected_json_schema = format!("JsonSchema for {name}");

                let full = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![
                            StrNorm::Trim,
                            StrNorm::AsciiUppercase,
                            StrNorm::AsciiLowercase,
                        ],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![
                            StrPredSpec::bytes_lit(min, max_bytes),
                            StrPredSpec::NonEmpty,
                            StrPredSpec::EachChar(
                                CharAtom::AsciiUppercase,
                                vec![
                                    CharAtom::AsciiLowercase,
                                    CharAtom::AsciiDigit,
                                    CharAtom::AsciiAlphabetic,
                                    CharAtom::AsciiAlphanumeric,
                                    CharAtom::AsciiHexDigit,
                                    CharAtom::AsciiHexLower,
                                    CharAtom::AsciiHexUpper,
                                    CharAtom::Literal('-'),
                                    CharAtom::Literal('é'),
                                ],
                            ),
                            StrPredSpec::PrintableLine,
                            StrPredSpec::NormalRelativePath,
                            StrPredSpec::Custom(
                                format_ident!("MyCheck"),
                                Box::new(custom_ty.clone()),
                            ),
                        ],
                        borrowed: Some(ref_name),
                        error_copy: false,
                    },
                )
                .to_string();
                let opening = "const _ : fn (:: verin :: __private :: String) -> String = { fn __verin_v () { }";
                let closure = "} ; | __verin_v | __verin_v } ;";
                prop_assert!(full.contains(opening));
                prop_assert!(full.contains(closure));
                prop_assert!(full.contains(
                    "try_new_normalized_post :: < :: verin :: Chain < :: verin :: Trim , :: verin :: ToAsciiLowercase > > (__verin_raw)"
                ));
                prop_assert!(full.contains(&expected_len_chars));
                prop_assert!(full.contains(&expected_len_bytes));
                prop_assert!(full.contains(&expected_each_char));
                prop_assert!(full.contains(&expected_each_char_schema));
                prop_assert!(full.contains("PrintableLine"));
                prop_assert!(full.contains("NormalRelativePath"));
                prop_assert!(full.contains(&expected_ref_struct));
                prop_assert!(full.contains("pub fn as_domain_ref"));
                prop_assert!(full.contains(&non_copy_err));
                #[cfg(feature = "serde")]
                {
                    prop_assert!(full.contains(&expected_full_cap));
                    prop_assert!(!full.contains("tightest"));
                    prop_assert!(full.contains("with_normalization_slack ("));
                }
                #[cfg(feature = "proptest")]
                prop_assert!(
                    !full.contains("impl :: verin :: __private :: proptest :: arbitrary :: Arbitrary")
                );

                let path_only = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(path_only.contains("NormalRelativePath"));
                #[cfg(feature = "proptest")]
                prop_assert!(path_only.contains("str_domain_strategy_from_pred :: < Self > (false)"));

                let path_either = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![
                            StrPredSpec::BytesEither(
                                crate::bounds::DistinctPair::try_new(min, max_bytes).unwrap(),
                            ),
                            StrPredSpec::BytesEither(
                                crate::bounds::DistinctPair::try_new(max_bytes, max_bytes + 4)
                                    .unwrap(),
                            ),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(path_either.contains("LenBytesEither"));
                #[cfg(feature = "proptest")]
                prop_assert!(path_either.contains("str_domain_strategy_from_pred :: < Self > (false)"));

                let dot_path = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![
                            StrPredSpec::chars_lit(3, 3),
                            StrPredSpec::EachChar(CharAtom::Literal('.'), vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!dot_path.contains("compile_error"));
                prop_assert!(!dot_path.contains("Arbitrary for"));

                let discrete_unsat = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(0, 4).unwrap(),
                        ),
                        rest_preds: vec![
                            StrPredSpec::chars_lit(2, 3),
                            StrPredSpec::bytes_lit(1, 3),
                            StrPredSpec::NonEmpty,
                            StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(discrete_unsat.contains("compile_error !"));

                let discrete_filtered = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(0, 3).unwrap(),
                        ),
                        rest_preds: vec![
                            StrPredSpec::chars_lit(2, 3),
                            StrPredSpec::bytes_lit(1, 3),
                            StrPredSpec::NonEmpty,
                            StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!discrete_filtered.contains("compile_error !"));
                #[cfg(feature = "schemars")]
                prop_assert!(discrete_filtered.contains("str_discrete_lens_schemars"));

                let discrete_non_empty = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::BytesEither(
                        crate::bounds::DistinctPair::try_new(0, 2).unwrap(),
                    ),
                    rest_preds: vec![
                        StrPredSpec::NonEmpty,
                        StrPredSpec::chars_lit(1, 3),
                        StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            assert!(!discrete_non_empty.contains("compile_error !"));
            #[cfg(feature = "schemars")]
            assert!(discrete_non_empty.contains("& [2usize]"));

            let const_len = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::Bytes(
                        crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MIN_B))),
                        crate::bounds::UsizeBound::Lit(max_bytes),
                    ),
                    rest_preds: vec![
                        StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(2, 4).unwrap(),
                        ),
                        StrPredSpec::Chars(
                            crate::bounds::UsizeBound::Lit(min),
                            crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MAX_C))),
                        ),
                        StrPredSpec::NonEmpty,
                    ],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            prop_assert!(const_len.contains("MIN_B"));
            prop_assert!(const_len.contains("MAX_C"));
            #[cfg(feature = "serde")]
            prop_assert!(const_len.contains("into_str_cap"));

            let const_hi_len = expand_string_domain(
                &vis,
                &name,
                &[],
                &str_ty,
                &StrDomainArgs {
                    normalizers: vec![],
                    first_pred: StrPredSpec::Bytes(
                        crate::bounds::UsizeBound::Lit(min),
                        crate::bounds::UsizeBound::Const(Box::new(syn::parse_quote!(MAX_B))),
                    ),
                    rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                    borrowed: None,
                    error_copy: false,
                },
            )
            .to_string();
            prop_assert!(const_hi_len.contains("MAX_B"));

            let discrete_empty_cs = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(0, 4).unwrap(),
                        ),
                        rest_preds: vec![
                            StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                            StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!discrete_empty_cs.contains("compile_error !"));
                #[cfg(feature = "schemars")]
                prop_assert!(discrete_empty_cs.contains("& [0usize]"));

                let disjoint_either = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(min, max_bytes).unwrap(),
                        ),
                        rest_preds: vec![StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(max_bytes + 2, max_bytes + 6)
                                .unwrap(),
                        )],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(disjoint_either.contains("no byte length in common"));

                let trimmed = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::TrimAscii],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(trimmed.contains("TrimAscii"));
                #[cfg(feature = "proptest")]
                prop_assert!(trimmed.contains("str_domain_strategy_from_pred :: < Self > (true)"));

                let either = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(min, max_bytes).unwrap(),
                        ),
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(either.contains(&expected_len_either));
                prop_assert!(either.contains(":: try_new (__verin_raw)"));
                prop_assert!(!either.contains("try_new_normalized"));
                prop_assert!(!either.contains("as_domain_ref"));
                prop_assert!(either.contains(&verus_err));
                #[cfg(feature = "serde")]
                {
                    prop_assert!(either.contains(&expected_cap_bytes));
                    prop_assert!(!either.contains("with_normalization_slack"));
                }
                #[cfg(feature = "proptest")]
                prop_assert!(either.contains(expected_lens_strat));

                let no_prop_emit =
                    crate::EmitControls::parse_attr_options(&quote::quote!(no_proptest), "#[m]")
                        .unwrap();
                let no_prop = super::super::expand_string_domain_with_emit(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![StrPredSpec::Custom(
                            format_ident!("MyCheck"),
                            Box::new(custom_ty.clone()),
                        )],
                        borrowed: None,
                        error_copy: true,
                    },
                    &no_prop_emit,
                )
                .to_string();
                prop_assert!(!no_prop.contains("Arbitrary for"));
                prop_assert!(!no_prop.contains("try_new_normalized"));
                prop_assert!(no_prop.contains(&copy_err));

                let plain = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(plain.contains("StrRule < :: verin :: NonEmpty >"));
                prop_assert!(plain.contains(":: try_new (__verin_raw)"));
                prop_assert!(!plain.contains("try_new_normalized"));

                let plain_borrowed = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![],
                        borrowed: Some(format_ident!("PlainRef{suffix}")),
                        error_copy: false,
                    },
                )
                .to_string();
                let expected_plain_ref = format!("pub struct PlainRef{suffix}");
                prop_assert!(plain_borrowed.contains(&expected_plain_ref));
                prop_assert!(!plain_borrowed.contains("NotNormalized"));

                let upper_only = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::AsciiUppercase],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![StrPredSpec::EachChar(
                            CharAtom::AsciiUppercase,
                            vec![CharAtom::AsciiDigit],
                        )],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(upper_only.contains("ToAsciiUppercase"));
                prop_assert!(!upper_only.contains("compile_error !"));
                #[cfg(feature = "serde")]
                {
                    let expected_chars_cap = format!("StrCap :: Chars ({max_chars}usize)");
                    prop_assert!(upper_only.contains(&expected_chars_cap));
                }
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(upper_only.contains("fn __str_sample_hint"));
                    prop_assert!(full.contains("fn __str_sample_hint"));
                }

                let upper_conflict = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::AsciiUppercase],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(upper_conflict.contains("compile_error !"));

                let lower_ok = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::AsciiLowercase],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!lower_ok.contains("compile_error !"));

                let lower_conflict = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::AsciiLowercase],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(lower_conflict.contains("compile_error !"));

                let printable_conflict = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![
                            StrPredSpec::PrintableLine,
                            StrPredSpec::EachChar(CharAtom::Literal('\n'), vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(printable_conflict.contains("compile_error !"));

                let custom_borrowed = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::AsciiUppercase],
                        first_pred: StrPredSpec::Custom(
                            format_ident!("MyCheck"),
                            Box::new(custom_ty.clone()),
                        ),
                        rest_preds: vec![],
                        borrowed: Some(format_ident!("CustomRef{suffix}")),
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!custom_borrowed.contains("__verin_if_not_verus"));

                let trim_borrowed = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::Trim],
                        first_pred: StrPredSpec::chars_lit(min, max_chars),
                        rest_preds: vec![],
                        borrowed: Some(format_ident!("TrimRef{suffix}")),
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!trim_borrowed.contains("__verin_if_not_verus"));

                let dot_unicode_path = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![StrPredSpec::EachChar(
                            CharAtom::Literal('.'),
                            vec![CharAtom::Literal('é')],
                        )],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!dot_unicode_path.contains("compile_error !"));
                #[cfg(feature = "proptest")]
                prop_assert!(dot_unicode_path.contains("Arbitrary for"));

                let pruned = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(1, 2),
                        rest_preds: vec![StrPredSpec::NonEmpty],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!pruned.contains("Empty ,"));

                let kept = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(0, 2),
                        rest_preds: vec![StrPredSpec::NonEmpty],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(kept.contains("Empty ,"));

                let non_ascii_only = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(1, 4),
                        rest_preds: vec![StrPredSpec::EachChar(CharAtom::Literal('é'), vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(non_ascii_only.contains("StrSchemaOf > :: str_schema ()"));
                prop_assert!(!non_ascii_only.contains("Arbitrary for"));

                let mixed_lit = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(1, 4),
                        rest_preds: vec![StrPredSpec::EachChar(
                            CharAtom::Literal('a'),
                            vec![CharAtom::Literal('é')],
                        )],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(mixed_lit.contains("StrSchemaOf > :: str_schema ()"));
                #[cfg(feature = "proptest")]
                prop_assert!(mixed_lit.contains("Arbitrary for"));

                let disjoint_ascii = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(1, 4),
                        rest_preds: vec![
                            StrPredSpec::EachChar(
                                CharAtom::Literal('a'),
                                vec![CharAtom::Literal('é')],
                            ),
                            StrPredSpec::EachChar(
                                CharAtom::Literal('b'),
                                vec![CharAtom::Literal('é')],
                            ),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!disjoint_ascii.contains("Arbitrary for"));
                prop_assert!(!plain.contains("as_domain_ref"));
                prop_assert!(plain.contains(&verus_err));
                #[cfg(feature = "serde")]
                {
                    prop_assert!(plain.contains(":: verin :: __private :: StrCap :: Uncapped"));
                    prop_assert!(!plain.contains("with_normalization_slack"));
                    prop_assert!(!plain.contains("tightest"));
                }
                #[cfg(feature = "proptest")]
                prop_assert!(plain.contains("str_domain_strategy_from_pred :: < Self > (false)"));
                #[cfg(feature = "schemars")]
                prop_assert!(plain.contains(&expected_json_schema));

                let expected_verus_block = ":: verin :: __private :: verus !";
                let verus_ok = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::bytes_lit(1, max_bytes),
                        rest_preds: vec![
                            StrPredSpec::NonEmpty,
                            StrPredSpec::PrintableLine,
                            StrPredSpec::NormalRelativePath,
                            StrPredSpec::EachChar(
                                CharAtom::AsciiUppercase,
                                vec![CharAtom::AsciiDigit],
                            ),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(verus_ok.contains(expected_verus_block));
                prop_assert!(!verus_ok.contains("mod __verin_verus_"));

                let normalized_verus = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![
                            StrNorm::TrimAscii,
                            StrNorm::AsciiUppercase,
                            StrNorm::AsciiLowercase,
                        ],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![
                            StrPredSpec::chars_lit(min, max_bytes),
                            StrPredSpec::EachChar(
                                CharAtom::AsciiUppercase,
                                vec![CharAtom::Literal('-')],
                            ),
                        ],
                        borrowed: Some(format_ident!("Tok{suffix}Ref")),
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(normalized_verus.contains(expected_verus_block));
                prop_assert!(normalized_verus.contains(":: verin :: TrimAscii"));

                for ineligible in [
                    StrDomainArgs {
                        normalizers: vec![StrNorm::Trim],
                        first_pred: StrPredSpec::NonEmpty,
                        rest_preds: vec![],
                        borrowed: Some(format_ident!("Tok{suffix}Ref")),
                        error_copy: false,
                    },
                    StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                    StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::EachChar(
                            CharAtom::AsciiUppercase,
                            vec![CharAtom::Literal('é')],
                        ),
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                ] {
                    let out =
                        expand_string_domain(&vis, &name, &[], &str_ty, &ineligible).to_string();
                    prop_assert!(!out.contains("type_invariant"));
                    prop_assert!(out.contains("__VerinExOpaque"));
                }

                for bad_uninhabited in [
                    StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::chars_lit(min, max_bytes),
                        rest_preds: vec![
                            StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                            StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                    StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::BytesEither(
                            crate::bounds::DistinctPair::try_new(min, max_bytes).unwrap(),
                        ),
                        rest_preds: vec![
                            StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                            StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                    StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![StrPredSpec::EachChar(CharAtom::Literal('/'), vec![])],
                        borrowed: None,
                        error_copy: false,
                    },
                ] {
                    let out =
                        expand_string_domain(&vis, &name, &[], &str_ty, &bad_uninhabited)
                            .to_string();
                    prop_assert!(out.contains("compile_error"));
                }
                let empty_ok = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::bytes_lit(0, max_bytes),
                        rest_preds: vec![
                            StrPredSpec::EachChar(CharAtom::AsciiDigit, vec![]),
                            StrPredSpec::EachChar(CharAtom::AsciiUppercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!empty_ok.contains("compile_error"));

                let plain_path = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!plain_path.contains("compile_error"));

                for atom in [
                    CharAtom::Literal('-'),
                    CharAtom::AsciiDigit,
                    CharAtom::AsciiUppercase,
                    CharAtom::AsciiLowercase,
                ] {
                    let valid_band_path = expand_string_domain(
                        &vis,
                        &name,
                        &[],
                        &str_ty,
                        &StrDomainArgs {
                            normalizers: vec![],
                            first_pred: StrPredSpec::NormalRelativePath,
                            rest_preds: vec![StrPredSpec::EachChar(atom, vec![])],
                            borrowed: None,
                            error_copy: false,
                        },
                    )
                    .to_string();
                    prop_assert!(!valid_band_path.contains("compile_error"));
                }

                let path_zero_or_two = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![
                            StrPredSpec::BytesEither(
                                crate::domain_str::DistinctPair::try_new(0, 2).unwrap(),
                            ),
                            StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!path_zero_or_two.contains("compile_error"));
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(path_zero_or_two.contains("str_discrete_lens_schemars"));
                    prop_assert!(path_zero_or_two.contains("& [2usize]"));
                }

                let bytes_zero_or_two = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![],
                        first_pred: StrPredSpec::bytes_lit(1, 3),
                        rest_preds: vec![
                            StrPredSpec::BytesEither(
                                crate::domain_str::DistinctPair::try_new(0, 2).unwrap(),
                            ),
                            StrPredSpec::EachChar(CharAtom::AsciiLowercase, vec![]),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!bytes_zero_or_two.contains("compile_error"));
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(bytes_zero_or_two.contains("str_discrete_lens_schemars"));
                    prop_assert!(bytes_zero_or_two.contains("& [2usize]"));
                }

                let custom_hints = expand_string_domain(
                    &vis,
                    &name,
                    &[],
                    &str_ty,
                    &StrDomainArgs {
                        normalizers: vec![StrNorm::TrimAscii],
                        first_pred: StrPredSpec::NormalRelativePath,
                        rest_preds: vec![
                            StrPredSpec::BytesEither(
                                crate::domain_str::DistinctPair::try_new(8, 16).unwrap(),
                            ),
                            StrPredSpec::EachChar(
                                CharAtom::Literal('x'),
                                vec![CharAtom::Literal('猫')],
                            ),
                            StrPredSpec::Custom(
                                format_ident!("Extra"),
                                Box::new(syn::parse_quote!(MyPred)),
                            ),
                        ],
                        borrowed: None,
                        error_copy: false,
                    },
                )
                .to_string();
                prop_assert!(!custom_hints.contains("compile_error"));
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(custom_hints.contains("fn __str_sample_hint"));
                    prop_assert!(custom_hints.contains("intersect_str_sample_hints"));
                    prop_assert!(custom_hints.contains("IsAsciiTrimmed"));
                }

                let implied_ref = format_ident!("Dom{suffix}Ref");
                for (normalizers, first_pred, rest_preds, expect_implied) in [
                    (
                        vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                        StrPredSpec::EachChar(
                            CharAtom::AsciiUppercase,
                            vec![CharAtom::AsciiDigit, CharAtom::Literal('-')],
                        ),
                        vec![],
                        true,
                    ),
                    (
                        vec![StrNorm::TrimAscii, StrNorm::AsciiLowercase],
                        StrPredSpec::NonEmpty,
                        vec![StrPredSpec::EachChar(
                            CharAtom::AsciiLowercase,
                            vec![CharAtom::AsciiHexLower, CharAtom::Literal('é')],
                        )],
                        true,
                    ),
                    (
                        vec![StrNorm::Trim],
                        StrPredSpec::EachChar(CharAtom::AsciiAlphanumeric, vec![]),
                        vec![StrPredSpec::NonEmpty],
                        true,
                    ),
                    (
                        vec![StrNorm::AsciiUppercase],
                        StrPredSpec::EachChar(CharAtom::AsciiHexUpper, vec![]),
                        vec![],
                        true,
                    ),
                    (
                        vec![StrNorm::AsciiLowercase],
                        StrPredSpec::EachChar(CharAtom::Literal('-'), vec![]),
                        vec![],
                        true,
                    ),
                    (
                        vec![StrNorm::Trim],
                        StrPredSpec::EachChar(CharAtom::Literal('\x0b'), vec![]),
                        vec![],
                        false,
                    ),
                    (
                        vec![StrNorm::TrimAscii],
                        StrPredSpec::EachChar(CharAtom::Literal('\x0b'), vec![]),
                        vec![],
                        true,
                    ),
                    (
                        vec![StrNorm::Trim],
                        StrPredSpec::EachChar(CharAtom::Literal('é'), vec![]),
                        vec![],
                        true,
                    ),
                    (
                        vec![StrNorm::TrimAscii],
                        StrPredSpec::EachChar(CharAtom::Literal(' '), vec![]),
                        vec![],
                        false,
                    ),
                    (
                        vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                        StrPredSpec::EachChar(CharAtom::AsciiAlphabetic, vec![]),
                        vec![],
                        false,
                    ),
                    (
                        vec![StrNorm::Trim, StrNorm::AsciiLowercase],
                        StrPredSpec::EachChar(CharAtom::Literal('A'), vec![]),
                        vec![],
                        false,
                    ),
                    (
                        vec![StrNorm::Trim, StrNorm::AsciiUppercase],
                        StrPredSpec::EachChar(CharAtom::Literal('a'), vec![]),
                        vec![],
                        false,
                    ),
                ] {
                    let rendered = expand_string_domain(
                        &vis,
                        &name,
                        &[],
                        &str_ty,
                        &StrDomainArgs {
                            normalizers,
                            first_pred,
                            rest_preds,
                            borrowed: Some(implied_ref.clone()),
                            error_copy: false,
                        },
                    )
                    .to_string();
                    prop_assert_eq!(rendered.contains("try_new_implied_post"), expect_implied);
                    prop_assert_eq!(!rendered.contains("NotNormalized"), expect_implied);
                }
            }

            #[test]
            fn emits_balanced_char_or_trees_preserving_order_and_depth(
                small in 2usize..=128usize,
                wide in 129usize..=260usize,
                offset in 0u32..16u32,
            ) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("WideCharProp");
                let str_ty: syn::Type = syn::parse_quote!(String);

                for count in [1_usize, small, wide] {
                    let chars: Vec<char> = (0..count)
                        .map(|idx| {
                            let code = if idx % 2 == 0 {
                                u32::try_from(idx % 128).unwrap()
                            } else {
                                0x0180 + offset - u32::try_from(idx % 128).unwrap()
                            };
                            char::from_u32(code).unwrap()
                        })
                        .collect();
                    let atoms: Vec<CharAtom> = chars.iter().copied().map(CharAtom::Literal).collect();
                    let (first, rest) = atoms.split_first().unwrap();
                    let rendered = expand_string_domain(
                        &vis,
                        &name,
                        &[],
                        &str_ty,
                        &StrDomainArgs {
                            normalizers: vec![],
                            first_pred: StrPredSpec::EachChar(first.clone(), rest.to_vec()),
                            rest_preds: vec![],
                            borrowed: None,
                            error_copy: false,
                        },
                    )
                    .to_string();

                    let (depth, leaves) = super::super::tests::inspect_char_or_tree(&rendered);
                    let expected_depth = (count - 1).bit_width() as usize;
                    prop_assert_eq!(depth, expected_depth);
                    prop_assert_eq!(leaves.len(), count);

                    let expected_leaves: Vec<String> = chars
                        .iter()
                        .map(|&ch| {
                            if ch.is_ascii() {
                                let b = ch as u8;
                                format!(":: verin :: AsciiByte < {b}u8 >")
                            } else {
                                format!(":: verin :: CharLiteral < {ch:?} >")
                            }
                        })
                        .collect();
                    prop_assert_eq!(leaves, expected_leaves);
                }
            }
        }
    }
}
