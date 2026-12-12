//! Shared literal-suffix, `where`-clause, and conditional-attribute validators
//! used across `#[verin::domain]`, `#[verin::model]`, and `#[verin::closed_set]`.

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use syn::spanned::Spanned;

/// Parse attribute arguments after flattening transparent `Delimiter::None`
/// groups while preserving the original attribute delimiter span for
/// end-of-stream diagnostics.
///
/// # Errors
///
/// Returns a [`syn::Error`] if `attr` is not a parenthesized/bracketed/braced
/// attribute list or its arguments fail to parse as `T`.
pub fn parse_attr_args<T: syn::parse::Parse>(attr: &syn::Attribute) -> syn::Result<T> {
    let mut cloned = attr.clone();
    if let syn::Meta::List(ref mut list) = cloned.meta {
        list.tokens = strip_none_groups(list.tokens.clone());
    }
    cloned.parse_args()
}

/// Flatten transparent `Delimiter::None` groups introduced when `macro_rules!`
/// forwards `$x:literal`, `$t:ty`, or `$p:path` fragments into Verin attribute
/// arguments while preserving explicit `(...)`, `[...]`, and `{...}` delimiters.
pub fn strip_none_groups(tokens: TokenStream) -> TokenStream {
    let mut out = TokenStream::new();
    for tt in tokens {
        match tt {
            TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                out.extend(strip_none_groups(group.stream()));
            }
            TokenTree::Group(group) => {
                let mut rebuilt = Group::new(group.delimiter(), strip_none_groups(group.stream()));
                rebuilt.set_span(group.span());
                out.extend(core::iter::once(TokenTree::Group(rebuilt)));
            }
            other => out.extend(core::iter::once(other)),
        }
    }
    out
}

/// Unwrap transparent `syn::Type::Group` layers produced by forwarded
/// `macro_rules!` `$t:ty` fragments before classifying carrier types.
pub fn peel_type_group(mut ty: &syn::Type) -> &syn::Type {
    while let syn::Type::Group(group) = ty {
        ty = &group.elem;
    }
    ty
}

/// Create a hygiene-isolated (`Span::mixed_site()`) identifier for internal
/// macro parameters, locals, and helper items so caller constants, types, and
/// callbacks cannot collide with or be shadowed by generated bindings.
pub fn hygienic_ident(name: &str) -> syn::Ident {
    syn::Ident::new(name, Span::mixed_site())
}

/// Replace every `Self` keyword token inside `tokens` with `replacement` so
/// model field types like `Option<Box<Self>>` and `[u8; Self::SIZE]` remain
/// valid inside free const assertions and generated Serde visitor impls.
pub fn replace_self_tokens(tokens: TokenStream, replacement: &syn::Ident) -> TokenStream {
    tokens
        .into_iter()
        .map(|tt| match tt {
            TokenTree::Ident(ref id) if id == "Self" => {
                let mut rep = replacement.clone();
                rep.set_span(id.span());
                TokenTree::Ident(rep)
            }
            TokenTree::Group(g) => {
                let mut ng =
                    Group::new(g.delimiter(), replace_self_tokens(g.stream(), replacement));
                ng.set_span(g.span());
                TokenTree::Group(ng)
            }
            other => other,
        })
        .collect()
}

/// Returns `true` when `suffix` is a standard Rust primitive integer literal suffix.
pub fn is_rust_int_suffix(suffix: &str) -> bool {
    matches!(
        suffix,
        "i8" | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
    )
}

/// Reject any non-empty literal suffix in macro clauses that expect unsuffixed literals.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `suffix` is non-empty.
pub fn reject_lit_suffix(suffix: &str, span: Span, context: &str) -> syn::Result<()> {
    if suffix.is_empty() {
        Ok(())
    } else {
        Err(syn::Error::new(span, format!("unexpected literal suffix `{suffix}` in {context}")))
    }
}

/// Reject literal suffixes other than empty or standard Rust integer suffixes.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `suffix` is neither empty nor a Rust integer suffix.
pub fn reject_non_rust_int_suffix(suffix: &str, span: Span, context: &str) -> syn::Result<()> {
    if suffix.is_empty() || is_rust_int_suffix(suffix) {
        Ok(())
    } else {
        Err(syn::Error::new(span, format!("unexpected literal suffix `{suffix}` in {context}")))
    }
}

/// Reject literal suffixes other than empty or standard Rust float suffixes (`f32`, `f64`).
///
/// # Errors
///
/// Returns a [`syn::Error`] when `suffix` is not `""`, `"f32"`, or `"f64"`.
pub fn reject_non_rust_float_suffix(suffix: &str, span: Span, context: &str) -> syn::Result<()> {
    if matches!(suffix, "" | "f32" | "f64") {
        Ok(())
    } else {
        Err(syn::Error::new(span, format!("unexpected literal suffix `{suffix}` in {context}")))
    }
}

/// Reject a non-empty `where` clause on macros that do not preserve or support them.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `generics.where_clause` is present.
pub fn reject_where_clause(generics: &syn::Generics, macro_name: &str) -> syn::Result<()> {
    if let Some(where_clause) = &generics.where_clause {
        return Err(syn::Error::new(
            where_clause.span(),
            format!("`{macro_name}` does not support `where` clauses"),
        ));
    }
    Ok(())
}

fn reject_conditional_member_meta(
    meta: &syn::Meta,
    member_kind: &str,
    inside_cfg_attr: bool,
) -> syn::Result<()> {
    let first_ident = meta.path().segments.first().map(|s| s.ident.to_string());
    let last_ident = meta.path().segments.last().map(|s| s.ident.to_string());
    if last_ident.as_deref() == Some("cfg") {
        return Err(syn::Error::new(
            meta.span(),
            format!(
                "`#[cfg(...)]` on {member_kind} is unsupported; apply `#[cfg(...)]` to the whole item instead"
            ),
        ));
    }
    if inside_cfg_attr && first_ident.as_deref() == Some("verin") {
        return Err(syn::Error::new(
            meta.span(),
            format!(
                "conditional `verin` attributes inside `#[cfg_attr(...)]` on {member_kind} are unsupported; apply `#[cfg(...)]` to the whole item instead"
            ),
        ));
    }
    if last_ident.as_deref() == Some("cfg_attr") {
        if let syn::Meta::List(list) = meta {
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            if let Ok(items) = syn::parse::Parser::parse2(parser, list.tokens.clone()) {
                for nested in items.iter().skip(1) {
                    reject_conditional_member_meta(nested, member_kind, true)?;
                }
            }
        }
    }
    Ok(())
}

/// Recursively reject `#[cfg(...)]` and `#[cfg_attr(..., cfg(...)|verin(...))]`
/// on struct fields or enum variants whose generated code assumes unconditional presence.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `attr` conditionally strips or attaches a
/// `cfg` or `verin` attribute on the member.
pub fn reject_conditional_member_attr(attr: &syn::Attribute, member_kind: &str) -> syn::Result<()> {
    reject_conditional_member_meta(&attr.meta, member_kind, false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod hygienic_ident {
        use super::super::hygienic_ident;

        #[test]
        fn preserves_identifier_spelling() {
            assert_eq!(hygienic_ident("__verin_raw").to_string(), "__verin_raw");
            assert_eq!(hygienic_ident("__verin_f").to_string(), "__verin_f");
        }
    }

    mod parse_attr_args {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::parse_attr_args;

        #[test]
        fn parses_plain_and_none_grouped_args_and_rejects_non_list() {
            let plain: syn::Attribute = syn::parse_quote!(#[verin(42)]);
            let parsed: syn::LitInt = parse_attr_args(&plain).unwrap();
            assert_eq!(parsed.base10_digits(), "42");

            let g = Group::new(Delimiter::None, quote!(99));
            let mut list = plain.meta.require_list().unwrap().clone();
            list.tokens = TokenStream::from(TokenTree::Group(g));
            let mut grouped = plain;
            grouped.meta = syn::Meta::List(list);
            let parsed_grouped: syn::LitInt = parse_attr_args(&grouped).unwrap();
            assert_eq!(parsed_grouped.base10_digits(), "99");

            let bare: syn::Attribute = syn::parse_quote!(#[verin]);
            assert!(parse_attr_args::<syn::LitInt>(&bare).is_err());
        }
    }

    mod strip_none_groups {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::strip_none_groups;

        #[test]
        fn flattens_nested_none_groups_and_preserves_explicit_delimiters() {
            let inner = Group::new(Delimiter::None, quote!(42));
            let outer = Group::new(Delimiter::None, TokenStream::from(TokenTree::Group(inner)));
            let paren =
                Group::new(Delimiter::Parenthesis, TokenStream::from(TokenTree::Group(outer)));
            let input: TokenStream =
                [TokenTree::Ident(quote::format_ident!("chars")), TokenTree::Group(paren)]
                    .into_iter()
                    .collect();
            let stripped = strip_none_groups(input);
            assert_eq!(stripped.to_string(), "chars (42)");
            let dbg = format!("{stripped:?}");
            assert!(dbg.contains("Parenthesis"));
            assert!(!dbg.contains("None"));
        }
    }

    mod peel_type_group {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::peel_type_group;

        #[test]
        fn peels_zero_one_and_nested_type_groups() {
            let plain: syn::Type = syn::parse_quote!(f64);
            assert!(matches!(peel_type_group(&plain), syn::Type::Path(_)));

            let g1 = Group::new(Delimiter::None, quote!(f64));
            let g2 = Group::new(Delimiter::None, TokenStream::from(TokenTree::Group(g1)));
            let wrapped: syn::Type = syn::parse2(TokenStream::from(TokenTree::Group(g2))).unwrap();
            assert!(matches!(wrapped, syn::Type::Group(_)));
            let peeled = peel_type_group(&wrapped);
            assert!(matches!(peeled, syn::Type::Path(_)));
            assert_eq!(quote!(#peeled).to_string(), "f64");
        }
    }

    mod replace_self_tokens {
        use quote::{format_ident, quote};

        use super::super::replace_self_tokens;

        #[test]
        fn replaces_nested_and_grouped_self_tokens_without_touching_others() {
            let node = format_ident!("Node");
            assert_eq!(
                replace_self_tokens(quote!(Option<Box<Self>>), &node).to_string(),
                "Option < Box < Node >>"
            );
            assert_eq!(
                replace_self_tokens(quote!([u8; Self::SIZE]), &node).to_string(),
                "[u8 ; Node :: SIZE]"
            );
            assert_eq!(replace_self_tokens(quote!(u8), &node).to_string(), "u8");
        }
    }

    mod is_rust_int_suffix {
        use super::super::is_rust_int_suffix;

        #[test]
        fn accepts_all_twelve_primitive_int_suffixes_and_rejects_others() {
            for ok in [
                "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
                "usize",
            ] {
                assert!(is_rust_int_suffix(ok));
            }
            for bad in ["", "s", "ms", "f32", "f64", "foo"] {
                assert!(!is_rust_int_suffix(bad));
            }
        }
    }

    mod reject_lit_suffix {
        use proc_macro2::Span;

        use super::super::reject_lit_suffix;

        #[test]
        fn accepts_empty_suffix_and_rejects_non_empty() {
            assert!(reject_lit_suffix("", Span::call_site(), "ctx").is_ok());
            let err = reject_lit_suffix("junk", Span::call_site(), "ctx").unwrap_err().to_string();
            assert!(err.contains("junk"));
            assert!(err.contains("ctx"));
        }
    }

    mod reject_non_rust_int_suffix {
        use proc_macro2::Span;

        use super::super::reject_non_rust_int_suffix;

        #[test]
        fn accepts_empty_and_rust_int_suffixes_and_rejects_others() {
            assert!(reject_non_rust_int_suffix("", Span::call_site(), "ctx").is_ok());
            assert!(reject_non_rust_int_suffix("u8", Span::call_site(), "ctx").is_ok());
            assert!(reject_non_rust_int_suffix("usize", Span::call_site(), "ctx").is_ok());
            let err =
                reject_non_rust_int_suffix("s", Span::call_site(), "ctx").unwrap_err().to_string();
            assert!(err.contains("`s`"));
        }
    }

    mod reject_non_rust_float_suffix {
        use proc_macro2::Span;

        use super::super::reject_non_rust_float_suffix;

        #[test]
        fn accepts_empty_f32_f64_and_rejects_others() {
            for ok in ["", "f32", "f64"] {
                assert!(reject_non_rust_float_suffix(ok, Span::call_site(), "ctx").is_ok());
            }
            for bad in ["u8", "foo", "f16"] {
                assert!(reject_non_rust_float_suffix(bad, Span::call_site(), "ctx").is_err());
            }
        }
    }

    mod reject_where_clause {
        use syn::ItemStruct;

        use super::super::reject_where_clause;

        #[test]
        fn accepts_absent_where_clause_and_rejects_present() {
            let plain: ItemStruct = syn::parse_quote!(
                struct A(u8);
            );
            assert!(reject_where_clause(&plain.generics, "#[verin::domain]").is_ok());

            let with_where: ItemStruct = syn::parse_quote!(
                struct B(u8)
                where
                    u8: Copy;
            );
            let err = reject_where_clause(&with_where.generics, "#[verin::domain]")
                .unwrap_err()
                .to_string();
            assert!(err.contains("where"));
        }
    }

    mod reject_conditional_member_attr {
        use syn::Attribute;

        use super::super::reject_conditional_member_attr;

        #[test]
        fn rejects_direct_cfg_and_nested_cfg_attr_and_allows_benign_attrs() {
            for bad in [
                syn::parse_quote!(#[cfg(test)]),
                syn::parse_quote!(#[cfg_attr(all(), cfg(test))]),
                syn::parse_quote!(#[cfg_attr(all(), cfg_attr(any(), cfg(test)))]),
                syn::parse_quote!(#[cfg_attr(all(), verin(1..=5))]),
                syn::parse_quote!(#[cfg_attr(all(), verin::check(A, "a", Self::ok))]),
            ] {
                let attr: Attribute = bad;
                assert!(reject_conditional_member_attr(&attr, "fields").is_err());
            }
            for ok in [
                syn::parse_quote!(#[doc = "hi"]),
                syn::parse_quote!(#[allow(dead_code)]),
                syn::parse_quote!(#[cfg_attr(all(), allow(dead_code))]),
                syn::parse_quote!(#[cfg_attr]),
                syn::parse_quote!(#[cfg_attr(all(), 1 + 2)]),
            ] {
                let attr: Attribute = ok;
                assert!(reject_conditional_member_attr(&attr, "fields").is_ok());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod hygienic_ident {
        use proptest::prelude::*;

        use super::super::hygienic_ident;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_any_generated_identifier_name(n in 0_u32..500_u32) {
                let raw = format!("__verin_{n}");
                prop_assert_eq!(hygienic_ident(&raw).to_string(), raw);
            }
        }
    }

    mod replace_self_tokens {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::replace_self_tokens;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn rewrites_self_in_nested_types_and_arrays(n in 1_u32..500_u32) {
                let name = format_ident!("Rec{n}");
                let rec = replace_self_tokens(quote!(Option<Box<Self>>), &name).to_string();
                let arr = replace_self_tokens(quote!([u8; Self::SIZE]), &name).to_string();
                let plain = replace_self_tokens(quote!(u16), &name).to_string();
                let expected_rec = format!("Option < Box < {name} >>");
                let expected_arr = format!("[u8 ; {name} :: SIZE]");
                prop_assert_eq!(rec, expected_rec);
                prop_assert_eq!(arr, expected_arr);
                prop_assert_eq!(plain, "u16");
            }
        }
    }

    mod parse_attr_args {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::quote;

        use super::super::parse_attr_args;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_wrapped_and_plain_literals_and_rejects_non_list(n in 0_u32..500_u32) {
                let plain: syn::Attribute = syn::parse_quote!(#[verin(#n)]);
                let parsed: syn::LitInt = parse_attr_args(&plain).unwrap();
                prop_assert_eq!(parsed.base10_parse::<u32>().unwrap(), n);

                let g = Group::new(Delimiter::None, quote!(#n));
                let mut list = plain.meta.require_list().unwrap().clone();
                list.tokens = TokenStream::from(TokenTree::Group(g));
                let mut grouped = plain;
                grouped.meta = syn::Meta::List(list);
                let parsed_grouped: syn::LitInt = parse_attr_args(&grouped).unwrap();
                prop_assert_eq!(parsed_grouped.base10_parse::<u32>().unwrap(), n);

                let bare: syn::Attribute = syn::parse_quote!(#[verin]);
                prop_assert!(parse_attr_args::<syn::LitInt>(&bare).is_err());
            }
        }
    }

    mod strip_none_groups {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::quote;

        use super::super::strip_none_groups;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn removes_all_none_groups_inside_parentheses_for_any_int(n in 0_u32..500_u32) {
                let inner = Group::new(Delimiter::None, quote!(#n));
                let outer = Group::new(Delimiter::None, TokenStream::from(TokenTree::Group(inner)));
                let paren =
                    Group::new(Delimiter::Parenthesis, TokenStream::from(TokenTree::Group(outer)));
                let input: TokenStream = [
                    TokenTree::Ident(quote::format_ident!("bytes")),
                    TokenTree::Group(paren),
                ]
                .into_iter()
                .collect();
                let stripped = strip_none_groups(input);
                let expected = format!("bytes ({n}u32)");
                prop_assert_eq!(stripped.to_string(), expected);
                let dbg = format!("{stripped:?}");
                prop_assert!(dbg.contains("Parenthesis"));
                prop_assert!(!dbg.contains("None"));
            }
        }
    }

    mod peel_type_group {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::peel_type_group;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn peels_arbitrary_nesting_depth_to_inner_type(depth in 0_usize..4_usize, n in 1_u32..200_u32) {
                let id = format_ident!("T{n}");
                let mut ts = quote!(#id);
                for _ in 0..depth {
                    let g = Group::new(Delimiter::None, ts);
                    ts = TokenStream::from(TokenTree::Group(g));
                }
                let ty: syn::Type = syn::parse2(ts).unwrap();
                let peeled = peel_type_group(&ty);
                prop_assert!(matches!(peeled, syn::Type::Path(_)));
                prop_assert_eq!(quote!(#peeled).to_string(), id.to_string());
            }
        }
    }

    mod is_rust_int_suffix {
        use proptest::prelude::*;

        use super::super::is_rust_int_suffix;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_exact_rust_integer_suffixes(
                idx in 0_usize..12_usize,
                n in 1_u32..500_u32,
            ) {
                const VALID: [&str; 12] = [
                    "i8", "i16", "i32", "i64", "i128", "isize",
                    "u8", "u16", "u32", "u64", "u128", "usize",
                ];
                prop_assert!(is_rust_int_suffix(VALID[idx]));
                let bad = format!("custom{n}");
                prop_assert!(!is_rust_int_suffix(&bad));
            }
        }
    }

    mod reject_lit_suffix {
        use proc_macro2::Span;
        use proptest::prelude::*;

        use super::super::reject_lit_suffix;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_empty_and_rejects_any_non_empty_suffix(n in 1_u32..500_u32) {
                prop_assert!(reject_lit_suffix("", Span::call_site(), "ctx").is_ok());
                let bad = format!("s{n}");
                prop_assert!(reject_lit_suffix(&bad, Span::call_site(), "ctx").is_err());
            }
        }
    }

    mod reject_non_rust_int_suffix {
        use proc_macro2::Span;
        use proptest::prelude::*;

        use super::super::reject_non_rust_int_suffix;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_empty_or_rust_int_and_rejects_arbitrary_suffix(
                idx in 0_usize..13_usize,
                n in 1_u32..500_u32,
            ) {
                const VALID: [&str; 13] = [
                    "", "i8", "i16", "i32", "i64", "i128", "isize",
                    "u8", "u16", "u32", "u64", "u128", "usize",
                ];
                prop_assert!(reject_non_rust_int_suffix(VALID[idx], Span::call_site(), "ctx").is_ok());
                let bad = format!("bad{n}");
                prop_assert!(reject_non_rust_int_suffix(&bad, Span::call_site(), "ctx").is_err());
            }
        }
    }

    mod reject_non_rust_float_suffix {
        use proc_macro2::Span;
        use proptest::prelude::*;

        use super::super::reject_non_rust_float_suffix;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_empty_f32_f64_and_rejects_arbitrary_suffix(
                idx in 0_usize..3_usize,
                n in 1_u32..500_u32,
            ) {
                const VALID: [&str; 3] = ["", "f32", "f64"];
                prop_assert!(reject_non_rust_float_suffix(VALID[idx], Span::call_site(), "ctx").is_ok());
                let bad = format!("bad{n}");
                prop_assert!(reject_non_rust_float_suffix(&bad, Span::call_site(), "ctx").is_err());
            }
        }
    }

    mod reject_where_clause {
        use proptest::prelude::*;
        use quote::format_ident;
        use syn::ItemStruct;

        use super::super::reject_where_clause;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn rejects_where_clause_for_any_struct_name(n in 1_u32..500_u32) {
                let name = format_ident!("S{n}");
                let plain: ItemStruct = syn::parse_quote!(struct #name(u8););
                let constrained: ItemStruct = syn::parse_quote!(struct #name(u8) where u8: Copy;);
                prop_assert!(reject_where_clause(&plain.generics, "#[verin::domain]").is_ok());
                prop_assert!(reject_where_clause(&constrained.generics, "#[verin::domain]").is_err());
            }
        }
    }

    mod reject_conditional_member_attr {
        use proptest::prelude::*;
        use quote::format_ident;
        use syn::Attribute;

        use super::super::reject_conditional_member_attr;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn rejects_direct_and_nested_cfg_or_verin_for_any_flag(n in 1_u32..500_u32) {
                let flag = format_ident!("flag_{n}");
                let direct: Attribute = syn::parse_quote!(#[cfg(#flag)]);
                let nested_cfg: Attribute = syn::parse_quote!(#[cfg_attr(#flag, cfg(test))]);
                let nested_verin: Attribute = syn::parse_quote!(#[cfg_attr(#flag, verin(1..=5))]);
                let benign: Attribute = syn::parse_quote!(#[cfg_attr(#flag, allow(dead_code))]);
                let bare_cfg_attr: Attribute = syn::parse_quote!(#[cfg_attr]);
                let bad_tokens: Attribute = syn::parse_quote!(#[cfg_attr(#flag, 1 + 2)]);
                prop_assert!(reject_conditional_member_attr(&direct, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&nested_cfg, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&nested_verin, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&benign, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&bare_cfg_attr, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&bad_tokens, "fields").is_ok());
            }
        }
    }
}
