//! String-carrier parsing and codegen for `#[verin::domain(...)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{
    Expr, ExprLit, ExprRange, Ident, Lit, RangeLimits, Token, Type, Visibility, parenthesized,
};

use crate::schema_emit::{
    emit_domain_json_schema, emit_normal_relative_path_arbitrary, emit_str_arbitrary,
    emit_str_arbitrary_with_lens,
};
use crate::serde_emit::emit_string_serde;

pub enum StrNorm {
    Trim,
    AsciiUppercase,
    AsciiLowercase,
}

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

pub enum StrPredSpec {
    Chars(usize, usize),
    Bytes(usize, usize),
    BytesEither(usize, usize),
    NonEmpty,
    EachChar(CharAtom, Vec<CharAtom>),
    PrintableLine,
    NormalRelativePath,
    Custom(Ident, Box<Type>),
}

pub struct StrDomainArgs {
    pub normalizers: Vec<StrNorm>,
    pub predicates: Vec<StrPredSpec>,
    pub borrowed: Option<Ident>,
    pub no_proptest: bool,
    pub error_copy: bool,
}

pub fn parse_normalizers(input: ParseStream<'_>) -> syn::Result<Vec<StrNorm>> {
    let content;
    parenthesized!(content in input);
    let mut norms = Vec::new();
    while !content.is_empty() {
        let id: Ident = content.parse()?;
        let norm = match id.to_string().as_str() {
            "trim" => StrNorm::Trim,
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
    if norms.is_empty() {
        return Err(content.error("`normalize(...)` requires at least one normalizer"));
    }
    Ok(norms)
}

pub fn parse_chars_spec(input: ParseStream<'_>) -> syn::Result<StrPredSpec> {
    let content;
    parenthesized!(content in input);
    if !content.peek2(Token![..]) {
        if let Ok(lit) = content.parse::<syn::LitInt>() {
            let n: usize = lit.base10_parse()?;
            if !content.is_empty() {
                return Err(content.error("unexpected extra tokens inside `chars(...)`"));
            }
            return Ok(StrPredSpec::Chars(n, n));
        }
    }
    let (min, max) = parse_inclusive_range(&content)?;
    Ok(StrPredSpec::Chars(min, max))
}

pub fn parse_bytes_spec(input: ParseStream<'_>) -> syn::Result<StrPredSpec> {
    let content;
    parenthesized!(content in input);
    if !content.peek2(Token![..]) {
        if let Ok(first) = content.parse::<syn::LitInt>() {
            let a: usize = first.base10_parse()?;
            if content.parse::<Token![|]>().is_ok() {
                let second: syn::LitInt = content.parse()?;
                let b: usize = second.base10_parse()?;
                if !content.is_empty() {
                    return Err(content.error("unexpected extra tokens inside `bytes(A | B)`"));
                }
                return Ok(StrPredSpec::BytesEither(a, b));
            }
            if !content.is_empty() {
                return Err(content.error("unexpected extra tokens inside `bytes(...)`"));
            }
            return Ok(StrPredSpec::Bytes(a, a));
        }
    }
    let (min, max) = parse_inclusive_range(&content)?;
    Ok(StrPredSpec::Bytes(min, max))
}

fn parse_inclusive_range(content: ParseStream<'_>) -> syn::Result<(usize, usize)> {
    let range: ExprRange = content.parse()?;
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

pub fn parse_usize_range(input: ParseStream<'_>) -> syn::Result<(usize, usize)> {
    let content;
    parenthesized!(content in input);
    parse_inclusive_range(&content)
}

fn parse_usize_expr(expr: &Expr) -> syn::Result<usize> {
    if let Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) = expr {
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
        if let Ok(lit) = content.parse::<syn::LitChar>() {
            atoms.push(CharAtom::Literal(lit.value()));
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
    let ty: Type = content.parse()?;
    if !content.is_empty() {
        return Err(content.error("unexpected extra tokens inside `predicate(...)`"));
    }
    let mut variant_ident = None;
    if let Type::Path(tp) = &ty {
        for seg in &tp.path.segments {
            variant_ident = Some(seg.ident.clone());
        }
    }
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
        CharAtom::Literal(c) => quote!(::verin::CharLiteral<#c>),
    }
}

fn char_pred_tokens(first: &CharAtom, rest: &[CharAtom]) -> TokenStream {
    rest.iter().fold(char_atom_tokens(first), |acc, next| {
        let next_ty = char_atom_tokens(next);
        quote!(::verin::CharOr<#acc, #next_ty>)
    })
}

fn norm_chain_tokens(norms: &[StrNorm]) -> Option<TokenStream> {
    let mut iter = norms.iter().map(|n| match n {
        StrNorm::Trim => quote!(::verin::Trim),
        StrNorm::AsciiUppercase => quote!(::verin::ToAsciiUppercase),
        StrNorm::AsciiLowercase => quote!(::verin::ToAsciiLowercase),
    });
    let first = iter.next()?;
    Some(iter.fold(first, |acc, next| quote!(::verin::Chain<#acc, #next>)))
}

struct CompiledPred {
    pred_ty: TokenStream,
    gate_assert: TokenStream,
    err_variants: Vec<TokenStream>,
    display_arms: Vec<TokenStream>,
    map_arms: Vec<TokenStream>,
}

fn compile_path_pred(
    err_name: &Ident,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    let p_empty = wrapper(quote!(::verin::PathError::Empty));
    let p_byte = wrapper(quote!(::verin::PathError::ForbiddenByte { byte_offset, byte }));
    let p_abs = wrapper(quote!(::verin::PathError::AbsoluteRoot));
    let p_eseg = wrapper(quote!(::verin::PathError::EmptySegment));
    let p_cur = wrapper(quote!(::verin::PathError::CurrentSegment));
    let p_par = wrapper(quote!(::verin::PathError::ParentSegment));
    CompiledPred {
        pred_ty: quote!(::verin::NormalRelativePath),
        gate_assert: quote! {},
        err_variants: vec![
            quote! { /// Path was empty.
            Empty, },
            quote! { /// Path contained a backslash, NUL, or control byte.
            ForbiddenByte {
                /// Byte offset of the first offending byte.
                byte_offset: usize,
                /// Offending byte value.
                byte: u8,
            }, },
            quote! { /// Path began with an absolute root or drive prefix.
            AbsoluteRoot, },
            quote! { /// Path contained an empty segment.
            EmptySegment, },
            quote! { /// Path contained a `.` segment.
            CurrentSegment, },
            quote! { /// Path contained a `..` traversal segment.
            ParentSegment, },
        ],
        display_arms: vec![
            quote! { Self::Empty => f.write_str("path must not be empty"), },
            quote! { Self::ForbiddenByte { byte_offset, byte } => ::core::write!(f, "forbidden path byte 0x{byte:02x} at offset {byte_offset}"), },
            quote! { Self::AbsoluteRoot => f.write_str("path must be relative, not absolute"), },
            quote! { Self::EmptySegment => f.write_str("path must not contain empty segments"), },
            quote! { Self::CurrentSegment => f.write_str("normalized path must not contain `.` segments"), },
            quote! { Self::ParentSegment => f.write_str("path must not contain `..` parent segments"), },
        ],
        map_arms: vec![
            quote! { #p_empty => #err_name::Empty, },
            quote! { #p_byte => #err_name::ForbiddenByte { byte_offset, byte }, },
            quote! { #p_abs => #err_name::AbsoluteRoot, },
            quote! { #p_eseg => #err_name::EmptySegment, },
            quote! { #p_cur => #err_name::CurrentSegment, },
            quote! { #p_par => #err_name::ParentSegment, },
        ],
    }
}

#[allow(clippy::too_many_lines)]
fn compile_single_pred(
    spec: &StrPredSpec,
    err_name: &Ident,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    match spec {
        StrPredSpec::Chars(min, max) => {
            let pat = wrapper(quote!(::verin::CharLenError { actual }));
            CompiledPred {
                pred_ty: quote!(::verin::LenChars<#min, #max>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>();),
                err_variants: vec![quote! {
                    /// Character count fell outside the allowed range.
                    CharLen {
                        /// Observed Unicode scalar count.
                        actual: usize,
                    },
                }],
                display_arms: vec![quote! {
                    Self::CharLen { actual } => {
                        ::core::write!(f, "character count {actual} is out of allowed range")
                    }
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::CharLen { actual },
                }],
            }
        }
        StrPredSpec::Bytes(min, max) => {
            let pat = wrapper(quote!(::verin::ByteLenError { actual }));
            CompiledPred {
                pred_ty: quote!(::verin::LenBytes<#min, #max>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min, #max>>();),
                err_variants: vec![quote! {
                    /// UTF-8 byte length fell outside the allowed range.
                    ByteLen {
                        /// Observed UTF-8 byte length.
                        actual: usize,
                    },
                }],
                display_arms: vec![quote! {
                    Self::ByteLen { actual } => {
                        ::core::write!(f, "byte length {actual} is out of allowed range")
                    }
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::ByteLen { actual },
                }],
            }
        }
        StrPredSpec::BytesEither(a, b) => {
            let pat = wrapper(quote!(::verin::ByteLenError { actual }));
            CompiledPred {
                pred_ty: quote!(::verin::LenBytesEither<#a, #b>),
                gate_assert: quote!(const _: () = ::verin::__private::force_gate::<::verin::__private::LenEitherGate<#a, #b>>();),
                err_variants: vec![quote! {
                    /// UTF-8 byte length was not one of the allowed lengths.
                    ByteLen {
                        /// Observed UTF-8 byte length.
                        actual: usize,
                    },
                }],
                display_arms: vec![quote! {
                    Self::ByteLen { actual } => {
                        ::core::write!(f, "byte length {actual} is out of allowed range")
                    }
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::ByteLen { actual },
                }],
            }
        }
        StrPredSpec::NonEmpty => {
            let pat = wrapper(quote!(::verin::EmptyError));
            CompiledPred {
                pred_ty: quote!(::verin::NonEmpty),
                gate_assert: quote! {},
                err_variants: vec![quote! {
                    /// String was empty.
                    Empty,
                }],
                display_arms: vec![quote! {
                    Self::Empty => f.write_str("string must not be empty"),
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::Empty,
                }],
            }
        }
        StrPredSpec::EachChar(first, rest) => {
            let char_ty = char_pred_tokens(first, rest);
            let pat = wrapper(quote!(::verin::InvalidCharError { byte_offset, ch }));
            CompiledPred {
                pred_ty: quote!(::verin::EachChar<#char_ty>),
                gate_assert: quote! {},
                err_variants: vec![quote! {
                    /// Character violated the allowed character class.
                    InvalidChar {
                        /// UTF-8 byte offset of the offending character.
                        byte_offset: usize,
                        /// Offending character.
                        ch: char,
                    },
                }],
                display_arms: vec![quote! {
                    Self::InvalidChar { byte_offset, ch } => {
                        ::core::write!(f, "invalid character {ch:?} at byte offset {byte_offset}")
                    }
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::InvalidChar { byte_offset, ch },
                }],
            }
        }
        StrPredSpec::PrintableLine => {
            let pat = wrapper(quote!(::verin::InvalidCharError { byte_offset, ch }));
            CompiledPred {
                pred_ty: quote!(::verin::PrintableLine),
                gate_assert: quote! {},
                err_variants: vec![quote! {
                    /// Character was not single-line printable ASCII.
                    InvalidChar {
                        /// UTF-8 byte offset of the offending character.
                        byte_offset: usize,
                        /// Offending character.
                        ch: char,
                    },
                }],
                display_arms: vec![quote! {
                    Self::InvalidChar { byte_offset, ch } => {
                        ::core::write!(f, "invalid character {ch:?} at byte offset {byte_offset}")
                    }
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::InvalidChar { byte_offset, ch },
                }],
            }
        }
        StrPredSpec::NormalRelativePath => compile_path_pred(err_name, wrapper),
        StrPredSpec::Custom(variant_ident, ty) => {
            let pat = wrapper(quote!(err));
            CompiledPred {
                pred_ty: quote!(#ty),
                gate_assert: quote! {},
                err_variants: vec![quote! {
                    /// Custom domain predicate rejection.
                    #variant_ident(<#ty as ::verin::Predicate<str>>::Error),
                }],
                display_arms: vec![quote! {
                    Self::#variant_ident(err) => ::core::fmt::Display::fmt(err, f),
                }],
                map_arms: vec![quote! {
                    #pat => #err_name::#variant_ident(err),
                }],
            }
        }
    }
}

fn compile_pred_list(
    specs: &[StrPredSpec],
    err_name: &Ident,
    wrapper: &dyn Fn(TokenStream) -> TokenStream,
) -> CompiledPred {
    if let [single] = specs {
        return compile_single_pred(single, err_name, wrapper);
    }
    let (first, rest) = specs.split_at(1);
    let left_wrap = |inner: TokenStream| wrapper(quote!(::verin::Either::Left(#inner)));
    let right_wrap = |inner: TokenStream| wrapper(quote!(::verin::Either::Right(#inner)));

    let left = compile_single_pred(&first[0], err_name, &left_wrap);
    let right = compile_pred_list(rest, err_name, &right_wrap);

    let l_ty = left.pred_ty;
    let r_ty = right.pred_ty;
    let l_gate = left.gate_assert;
    let r_gate = right.gate_assert;

    let mut err_variants = left.err_variants;
    err_variants.extend(right.err_variants);
    let mut display_arms = left.display_arms;
    display_arms.extend(right.display_arms);
    let mut map_arms = left.map_arms;
    map_arms.extend(right.map_arms);

    CompiledPred {
        pred_ty: quote!(::verin::And<#l_ty, #r_ty>),
        gate_assert: quote!(#l_gate #r_gate),
        err_variants,
        display_arms,
        map_arms,
    }
}

#[allow(clippy::too_many_lines)]
pub fn expand_string_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[syn::Attribute],
    args: &StrDomainArgs,
) -> TokenStream {
    let err_name = format_ident!("{name}Error");
    let compiled = compile_pred_list(&args.predicates, &err_name, &|inner| inner);
    let str_pred_ty = compiled.pred_ty;
    let gate_asserts = compiled.gate_assert;
    let err_variants = compiled.err_variants;
    let display_arms = compiled.display_arms;
    let map_arms = compiled.map_arms;

    let rule_ty = quote!(::verin::StrRule<#str_pred_ty>);
    let try_new_call = match norm_chain_tokens(&args.normalizers) {
        Some(norm_ty) => {
            quote!(::verin::Refined::<::verin::__private::String, #rule_ty>::try_new_normalized::<#norm_ty>(raw))
        }
        None => {
            quote!(::verin::Refined::<::verin::__private::String, #rule_ty>::try_new(raw))
        }
    };

    let cap_expr = args.predicates.iter().fold(
        quote!(::verin::__private::CapPolicy::Uncapped),
        |acc, pred| {
            let next = match pred {
                StrPredSpec::Bytes(_, max) => quote!(::verin::__private::CapPolicy::StrBytes(#max)),
                StrPredSpec::BytesEither(a, b) => {
                    let max = (*a).max(*b);
                    quote!(::verin::__private::CapPolicy::StrBytes(#max))
                }
                StrPredSpec::Chars(_, max) => quote!(::verin::__private::CapPolicy::StrChars(#max)),
                _ => return acc,
            };
            quote!((#acc).tightest(#next))
        },
    );
    let serde_impls = emit_string_serde(name, &cap_expr, !args.normalizers.is_empty());
    let schema_impls = emit_domain_json_schema(name);
    let bytes_either_lens = args.predicates.iter().find_map(|p| match *p {
        StrPredSpec::BytesEither(a, b) => Some((a, b)),
        _ => None,
    });
    let is_path_domain =
        args.predicates.iter().any(|p| matches!(p, StrPredSpec::NormalRelativePath));
    let arb_impls = if args.no_proptest {
        TokenStream::new()
    } else if let Some((a, b)) = bytes_either_lens {
        emit_str_arbitrary_with_lens(name, a, b)
    } else if is_path_domain {
        emit_normal_relative_path_arbitrary(name)
    } else {
        emit_str_arbitrary(name)
    };

    let schema_expr = args.predicates.iter().fold(
        quote!(::verin::Schema::Str {
            min_chars: 0,
            max_chars: ::core::option::Option::None,
            min_bytes: 0,
            max_bytes: ::core::option::Option::None,
            charset: ::verin::CharSet::ANY,
            opaque: false,
        }),
        |acc, pred| {
            let next = match pred {
                StrPredSpec::Chars(min, max) => quote!(::verin::Schema::Str {
                    min_chars: #min,
                    max_chars: ::core::option::Option::Some(#max),
                    min_bytes: 0,
                    max_bytes: ::core::option::Option::None,
                    charset: ::verin::CharSet::ANY,
                    opaque: false,
                }),
                StrPredSpec::Bytes(min, max) => quote!(::verin::Schema::Str {
                    min_chars: 0,
                    max_chars: ::core::option::Option::None,
                    min_bytes: #min,
                    max_bytes: ::core::option::Option::Some(#max),
                    charset: ::verin::CharSet::ANY,
                    opaque: false,
                }),
                StrPredSpec::BytesEither(a, b) => {
                    let min = (*a).min(*b);
                    let max = (*a).max(*b);
                    quote!(::verin::Schema::Str {
                        min_chars: 0,
                        max_chars: ::core::option::Option::None,
                        min_bytes: #min,
                        max_bytes: ::core::option::Option::Some(#max),
                        charset: ::verin::CharSet::ANY,
                        opaque: true,
                    })
                }
                StrPredSpec::NonEmpty => quote!(::verin::Schema::Str {
                    min_chars: 1,
                    max_chars: ::core::option::Option::None,
                    min_bytes: 1,
                    max_bytes: ::core::option::Option::None,
                    charset: ::verin::CharSet::ANY,
                    opaque: false,
                }),
                StrPredSpec::EachChar(first, rest) => {
                    let char_ty = char_pred_tokens(first, rest);
                    quote!(::verin::Schema::Str {
                        min_chars: 0,
                        max_chars: ::core::option::Option::None,
                        min_bytes: 0,
                        max_bytes: ::core::option::Option::None,
                        charset: <#char_ty as ::verin::CharSetOf>::CHAR_SET,
                        opaque: false,
                    })
                }
                StrPredSpec::PrintableLine => quote!(::verin::Schema::Str {
                    min_chars: 0,
                    max_chars: ::core::option::Option::None,
                    min_bytes: 0,
                    max_bytes: ::core::option::Option::None,
                    charset: ::verin::CharSet::PRINTABLE_LINE,
                    opaque: false,
                }),
                StrPredSpec::NormalRelativePath => quote!(::verin::Schema::Str {
                    min_chars: 1,
                    max_chars: ::core::option::Option::None,
                    min_bytes: 1,
                    max_bytes: ::core::option::Option::None,
                    charset: ::verin::CharSet::ANY,
                    opaque: true,
                }),
                StrPredSpec::Custom(_, _) => quote!(::verin::Schema::Str {
                    min_chars: 0,
                    max_chars: ::core::option::Option::None,
                    min_bytes: 0,
                    max_bytes: ::core::option::Option::None,
                    charset: ::verin::CharSet::ANY,
                    opaque: true,
                }),
            };
            quote!((#acc).intersect(&(#next)))
        },
    );

    let borrowed_block = if let Some(ref_name) = &args.borrowed {
        quote! {
            /// Zero-allocation, `Copy` borrowed view preserving this domain invariant.
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[repr(transparent)]
            #vis struct #ref_name<'a>(::verin::Refined<&'a str, #rule_ty>);

            impl<'a> #ref_name<'a> {
                /// Validate a borrowed `&str` directly with zero heap allocation.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the domain invariant.
                #[inline]
                #vis fn try_new(raw: &'a str) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<&'a str, #rule_ty>::try_new(raw) {
                        ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                        ::core::result::Result::Err(err) => ::core::result::Result::Err(match err {
                            #(#map_arms)*
                        }),
                    }
                }

                /// Borrow the validated string slice.
                #[inline]
                #[must_use]
                #vis const fn as_str(&self) -> &'a str {
                    *self.0.as_inner()
                }
            }

            impl ::core::convert::AsRef<str> for #ref_name<'_> {
                #[inline]
                fn as_ref(&self) -> &str {
                    self.as_str()
                }
            }

            impl ::core::fmt::Display for #ref_name<'_> {
                #[inline]
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    f.write_str(self.as_str())
                }
            }

            impl #name {
                /// Obtain a zero-cost, proof-carrying borrowed view of `self`.
                #[inline]
                #[must_use]
                #vis fn as_domain_ref(&self) -> #ref_name<'_> {
                    #ref_name(self.0.as_str_refined())
                }
            }
        }
    } else {
        quote! {}
    };

    let has_custom = args.predicates.iter().any(|p| matches!(p, StrPredSpec::Custom(_, _)));
    let err_derives = if has_custom && !args.error_copy {
        quote!(#[derive(Debug, Clone, PartialEq, Eq)])
    } else {
        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)])
    };

    quote! {
        #gate_asserts

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<::verin::__private::String, #rule_ty>);

        /// Domain validation error returned when constructing this type.
        #err_derives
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
            /// Validate `raw` against the domain invariant and construct `Self`.
            ///
            /// # Errors
            ///
            /// Returns an error variant when `raw` violates the domain invariant.
            #[inline]
            #vis fn try_new(raw: ::verin::__private::String) -> ::core::result::Result<Self, #err_name> {
                match #try_new_call {
                    ::core::result::Result::Ok(refined) => ::core::result::Result::Ok(Self(refined)),
                    ::core::result::Result::Err(err) => ::core::result::Result::Err(match err {
                        #(#map_arms)*
                    }),
                }
            }

            /// Zero-cost shared borrow of the underlying `String`.
            #[inline]
            #[must_use]
            #vis const fn as_inner(&self) -> &::verin::__private::String {
                self.0.as_inner()
            }

            /// Consume this domain value and return the underlying `String`.
            #[inline]
            #[must_use]
            #vis fn into_inner(self) -> ::verin::__private::String {
                self.0.into_inner()
            }
        }

        impl ::verin::Value for #name {}

        impl ::verin::DomainType for #name {
            type Raw = ::verin::__private::String;
            type Predicate = #rule_ty;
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
                #schema_expr
            }
        }

        impl ::core::convert::AsRef<str> for #name {
            #[inline]
            fn as_ref(&self) -> &str {
                self.0.as_inner().as_str()
            }
        }

        impl ::core::borrow::Borrow<str> for #name {
            #[inline]
            fn borrow(&self) -> &str {
                self.0.as_inner().as_str()
            }
        }

        impl ::core::fmt::Display for #name {
            #[inline]
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(self.0.as_inner().as_str())
            }
        }

        impl ::core::convert::TryFrom<::verin::__private::String> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: ::verin::__private::String) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(raw)
            }
        }

        impl ::core::convert::TryFrom<&str> for #name {
            type Error = #err_name;

            #[inline]
            fn try_from(raw: &str) -> ::core::result::Result<Self, Self::Error> {
                Self::try_new(::verin::__private::String::from(raw))
            }
        }

        impl ::core::str::FromStr for #name {
            type Err = #err_name;

            #[inline]
            fn from_str(raw: &str) -> ::core::result::Result<Self, Self::Err> {
                Self::try_new(::verin::__private::String::from(raw))
            }
        }

        #borrowed_block
        #serde_impls
        #schema_impls
        #arb_impls
    }
}
