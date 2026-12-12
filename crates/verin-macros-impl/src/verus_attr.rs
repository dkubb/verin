//! Implementation of `verin::verus! { ... }`.
//!
//! Under ordinary `cargo` (`#[cfg(not(verus_keep_ghost))]`), parses one or more
//! Verus-annotated `fn` items, stripping specification clauses (`requires`,
//! `ensures`, `decreases`, `recommends`, `opens_invariants`, `no_unwind`),
//! named return bindings (`-> (out: T)`), and `proof { ... }` blocks so the
//! functions compile with zero Verus dependency and zero runtime overhead.
//!
//! Under `cargo verus verify` (`#[cfg(verus_keep_ghost)]`), forwards the token
//! stream verbatim to `::verin::__private::verus! { ... }`.

use proc_macro2::{Delimiter, Group, Spacing, Span, TokenStream, TokenTree};
use quote::quote;

fn is_verus_clause(ident: &str) -> bool {
    matches!(
        ident,
        "requires"
            | "ensures"
            | "returns"
            | "default_ensures"
            | "decreases"
            | "recommends"
            | "opens_invariants"
            | "no_unwind"
    )
}

fn is_arrow(tokens: &[TokenTree], i: usize) -> bool {
    matches!(
        (tokens.get(i), tokens.get(i + 1)),
        (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)))
            if a.as_char() == '-' && a.spacing() == Spacing::Joint && b.as_char() == '>'
    )
}

fn unwrap_named_return(group: &Group) -> Option<Vec<TokenTree>> {
    if group.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    match inner.as_slice() {
        [TokenTree::Ident(_), TokenTree::Punct(colon), rest @ ..]
            if colon.as_char() == ':'
                && !rest.is_empty()
                && !matches!(rest.first(), Some(TokenTree::Punct(p)) if p.as_char() == ':') =>
        {
            Some(rest.to_vec())
        }
        _ => None,
    }
}

fn is_macro_invocation(tokens: &[TokenTree], i: usize) -> bool {
    matches!(
        (tokens.get(i), tokens.get(i + 1), tokens.get(i + 2)),
        (Some(TokenTree::Ident(id)), Some(TokenTree::Punct(bang)), Some(TokenTree::Group(_)))
            if bang.as_char() == '!'
                && !matches!(
                    id.to_string().as_str(),
                    "if" | "else" | "while" | "match" | "return" | "break" | "in"
                )
    )
}

fn is_struct_literal_body(group: &Group) -> bool {
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    match inner.as_slice() {
        [TokenTree::Punct(a), TokenTree::Punct(b), ..] => (a.as_char(), b.as_char()) == ('.', '.'),
        [TokenTree::Ident(_), TokenTree::Punct(p), rest @ ..] => {
            p.as_char() == ','
                || (p.as_char() == ':'
                    && !matches!(rest.first(), Some(TokenTree::Punct(q)) if q.as_char() == ':'))
        }
        [TokenTree::Ident(_)] => true,
        _ => false,
    }
}

fn is_verus_proof_block(prev: Option<&TokenTree>, group: &Group) -> bool {
    let allowed_prev = match prev {
        None => true,
        Some(TokenTree::Punct(p)) => p.as_char() == ';',
        Some(TokenTree::Group(g)) => {
            matches!(g.delimiter(), Delimiter::Brace | Delimiter::Bracket)
        }
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => false,
    };
    allowed_prev && !is_struct_literal_body(group)
}

fn strip_proof_blocks(stream: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if is_macro_invocation(&tokens, i) {
            out.push(tokens[i].clone());
            out.push(tokens[i + 1].clone());
            out.push(tokens[i + 2].clone());
            i += 3;
            continue;
        }
        let prev = i.checked_sub(1).and_then(|idx| tokens.get(idx));
        let is_proof_block = matches!(
            (&tokens[i], tokens.get(i + 1)),
            (TokenTree::Ident(id), Some(TokenTree::Group(g)))
                if id == "proof"
                    && g.delimiter() == Delimiter::Brace
                    && is_verus_proof_block(prev, g)
        );
        if is_proof_block {
            i += 2;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(g) => {
                let mut rebuilt = Group::new(g.delimiter(), strip_proof_blocks(g.stream()));
                rebuilt.set_span(g.span());
                out.push(TokenTree::Group(rebuilt));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

fn is_type_prefix(tokens: &[TokenTree], i: usize) -> bool {
    if let Some(prev2) = i.checked_sub(2) {
        if is_arrow(tokens, prev2)
            || matches!(
                (tokens.get(prev2), tokens.get(prev2 + 1)),
                (Some(TokenTree::Punct(q)), Some(TokenTree::Ident(_))) if q.as_char() == '\''
            )
        {
            return true;
        }
    }
    match tokens.get(i.wrapping_sub(1)) {
        Some(TokenTree::Punct(p)) => matches!(p.as_char(), ':' | '&' | '+' | '=' | '*'),
        Some(TokenTree::Ident(id)) => {
            matches!(id.to_string().as_str(), "mut" | "const" | "dyn" | "impl" | "where")
        }
        _ => false,
    }
}

fn update_angle_depth(tokens: &[TokenTree], i: usize, angle_depth: &mut usize) {
    if let TokenTree::Punct(p) = &tokens[i] {
        if p.as_char() == '<' {
            *angle_depth += 1;
        } else if p.as_char() == '>' && *angle_depth > 0 && !is_arrow(tokens, i - 1) {
            *angle_depth -= 1;
        }
    }
}

fn is_clause_start(tokens: &[TokenTree], i: usize, angle_depth: usize) -> bool {
    angle_depth == 0
        && matches!(&tokens[i], TokenTree::Ident(id) if is_verus_clause(&id.to_string()))
        && !is_type_prefix(tokens, i)
}

fn is_ghost_fn(header: &[TokenTree], fn_pos: usize) -> bool {
    header[..fn_pos]
        .iter()
        .any(|t| matches!(t, TokenTree::Ident(id) if id == "spec" || id == "proof"))
}

fn strip_single_fn(header: &[TokenTree], body: &Group) -> syn::Result<TokenStream> {
    let Some(fn_pos) = header.iter().position(|t| matches!(t, TokenTree::Ident(id) if id == "fn"))
    else {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` currently supports `fn` and `impl` items",
        ));
    };

    if is_ghost_fn(header, fn_pos) {
        return Ok(TokenStream::new());
    }

    let Some(params_pos) = header.iter().enumerate().skip(fn_pos).find_map(|(idx, t)| {
        matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis).then_some(idx)
    }) else {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    };

    let mut plain_header: Vec<TokenTree> = header[..params_pos].to_vec();
    let mut i = params_pos;
    let mut angle_depth = 0_usize;
    while i < header.len() {
        if is_clause_start(header, i, angle_depth) {
            break;
        }
        if is_arrow(header, i) {
            plain_header.push(header[i].clone());
            plain_header.push(header[i + 1].clone());
            i += 2;
            if let Some(TokenTree::Group(g)) = header.get(i) {
                if let Some(ret_ty) = unwrap_named_return(g) {
                    plain_header.extend(ret_ty);
                    i += 1;
                }
            }
            continue;
        }
        update_angle_depth(header, i, &mut angle_depth);
        plain_header.push(header[i].clone());
        i += 1;
    }

    let plain_body = strip_proof_blocks(body.stream());
    let plain_header_ts: TokenStream = plain_header.into_iter().collect();
    Ok(quote! { #plain_header_ts { #plain_body } })
}

fn is_clause_continuation(next: Option<&TokenTree>) -> bool {
    match next {
        Some(TokenTree::Punct(p)) => {
            matches!(
                p.as_char(),
                ',' | '=' | '&' | '|' | '!' | '<' | '>' | '+' | '-' | '.' | '*' | '/' | '%'
            )
        }
        Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
        Some(TokenTree::Ident(id)) => {
            let s = id.to_string();
            s == "else" || s == "as" || s == "matches" || s == "is" || is_verus_clause(&s)
        }
        _ => false,
    }
}

fn is_impl_header(header: &[TokenTree]) -> bool {
    header.iter().all(|t| !matches!(t, TokenTree::Ident(id) if id == "fn"))
        && header.iter().any(|t| matches!(t, TokenTree::Ident(id) if id == "impl"))
}

fn strip_items(tokens: &[TokenTree]) -> syn::Result<Vec<TokenStream>> {
    let mut plain_items = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut in_clause = false;
    let mut angle_depth = 0_usize;
    while i < tokens.len() {
        update_angle_depth(tokens, i, &mut angle_depth);
        if is_clause_start(tokens, i, angle_depth) {
            let header = &tokens[start..i];
            let has_fn_params = header
                .iter()
                .position(|t| matches!(t, TokenTree::Ident(id) if id == "fn"))
                .is_some_and(|fn_pos| {
                    header[fn_pos..].iter().any(|t| {
                        matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)
                    })
                });
            if has_fn_params {
                in_clause = true;
            }
        }
        if let TokenTree::Group(g) = &tokens[i] {
            if g.delimiter() == Delimiter::Brace {
                if in_clause && is_clause_continuation(tokens.get(i + 1)) {
                    i += 1;
                    continue;
                }
                let header = &tokens[start..i];
                if is_impl_header(header) {
                    let inner_tokens: Vec<TokenTree> = g.stream().into_iter().collect();
                    let inner_items = strip_items(&inner_tokens)?;
                    let header_ts: TokenStream = header.iter().cloned().collect();
                    plain_items.push(quote! { #header_ts { #(#inner_items)* } });
                } else {
                    plain_items.push(strip_single_fn(header, g)?);
                }
                start = i + 1;
                in_clause = false;
                angle_depth = 0;
            }
        }
        i += 1;
    }

    if start < tokens.len() {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
        ));
    }

    Ok(plain_items)
}

/// Expand `verin::verus! { ... }` into dual plain-Rust and Verus-verified items.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the input is empty or contains malformed Verus
/// specification clauses.
pub fn expand(input: &TokenStream) -> syn::Result<TokenStream> {
    let tokens: Vec<TokenTree> = input.clone().into_iter().collect();
    if tokens.is_empty() {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` requires at least one function item",
        ));
    }

    let plain_items = strip_items(&tokens)?;

    Ok(quote! {
        ::verin::__verin_if_not_verus! {
            #(#plain_items)*
        }

        ::verin::__verin_if_verus! {
            #[allow(unused_imports)]
            use ::verin::__private::vstd::array::ArrayAdditionalSpecFns as _;

            #[allow(unused_imports)]
            use ::verin::__private::vstd::prelude::{
                SpecAdd as _, SpecEuclideanMod as _, SpecEuclideanOrRealDiv as _, SpecMul as _,
                SpecOrd as _, SpecSub as _, View as _,
            };

            ::verin::__private::verus! {
                #input
            }
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn strips_free_fn_specs_named_returns_and_proof_blocks() {
            let input = quote! {
                fn f(a: u64) -> (out: u64)
                    requires a < 100,
                    ensures out <= 100,
                {
                    ;
                    proof { assert(a < 100); }
                    let _ = other_fn(a);
                    proof(a)
                }
                fn g(a: u64) -> (u64, u64)
                    ensures true,
                {
                    (a, a)
                }
                fn h(a: u64) -> [u64; 1] {
                    [a]
                }
                fn bracket_colon() -> [a: u64] {}
                fn plain(a: u64) -> u64 {
                    a
                }
                fn empty_tuple() -> () {}
                fn with_where<T>(x: T) -> T
                    where T: core::fmt::Debug
                {
                    x
                }
                fn with_bracket_gen<[u8; 1]>(a: u64) -> u64 {
                    a
                }
                fn dash_not_arrow() -= {}
                fn unit_fn(a: u64) {
                    let _ = a;
                }
                #[inline]
                pub(crate) fn attr_named(a: u64) -> (out: (u64, u64))
                    requires a > 0,
                {
                    (a, a)
                }
                fn requires(a: u64) -> u64 {
                    a
                }
            };
            let rendered = expand(&input).unwrap().to_string();
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            let expected_plain = quote! {
                ::verin::__verin_if_not_verus! {
                    fn f(a: u64) -> u64 {
                        ;
                        let _ = other_fn(a);
                        proof(a)
                    }
                    fn g(a: u64) -> (u64, u64) { (a, a) }
                    fn h(a: u64) -> [u64; 1] { [a] }
                    fn bracket_colon() -> [a: u64] {}
                    fn plain(a: u64) -> u64 { a }
                    fn empty_tuple() -> () {}
                    fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                    fn with_bracket_gen<[u8; 1]>(a: u64) -> u64 { a }
                    fn dash_not_arrow() -= {}
                    fn unit_fn(a: u64) { let _ = a; }
                    #[inline]
                    pub(crate) fn attr_named(a: u64) -> (u64, u64) { (a, a) }
                    fn requires(a: u64) -> u64 { a }
                }
            }
            .to_string();
            assert_eq!(plain_part.trim(), expected_plain);
            let spaced_ts: proc_macro2::TokenStream =
                "fn spaced_arrow() - > (out: u64) {}".parse().unwrap();
            let spaced_out = expand(&spaced_ts).unwrap().to_string();
            assert!(spaced_out.contains("- > (out : u64)"));
            assert!(verus_part.contains(&input.to_string()));
        }

        #[test]
        fn strips_impl_items_clause_continuations_and_ghost_fns() {
            let input = quote! {
                impl Foo {
                    pub open spec fn s(a: u64) -> bool { a > 0 }
                    proof fn p(a: u64) {}
                    pub fn with_match_comma(a: u64) -> (out: u64)
                        ensures match out { 0 => true, _ => true },
                    { a }
                    pub fn with_match_brace(a: u64) -> (out: u64)
                        ensures match out { 0 => true, _ => true }
                    { a }
                    pub fn with_match_clause(a: u64) -> (out: u64)
                        ensures match out { 0 => true, _ => true }
                        decreases a
                    { a }
                    pub fn with_if_else_clause(a: u64) -> (out: u64)
                        recommends a < 50,
                        opens_invariants none,
                        no_unwind,
                        ensures if a > 0 { out > 0 } else { out == 0 } == true
                    {
                        if a > 0 {
                            ;
                            proof { assert(a > 0); }
                            a
                        } else {
                            0
                        }
                    }
                    #[inline]
                    pub fn with_path_tuple() -> (core::option::Option<u8>, bool) { (None, true) }
                    pub fn with_impl_ret() -> impl Copy { 0u8 }
                    pub fn with_ensures_eof(a: u64) -> (out: u64)
                        ensures true
                    { a }
                    pub fn with_clause_arith_and_cast(a: u64) -> (out: u64)
                        ensures { out }.wrapping_add(0) == { out } as u64 && { out } * 1 == { out } / 1 && { out } % 2 == 0
                    { a }
                    pub fn with_matches_is_and_returns(a: Option<u64>) -> (out: Option<u64>)
                        returns a,
                        default_ensures { out } is Some || { out } matches None,
                    { a }
                }
            };
            let rendered = expand(&input).unwrap().to_string();
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            let expected_plain = quote! {
                ::verin::__verin_if_not_verus! {
                    impl Foo {
                        pub fn with_match_comma(a: u64) -> u64 { a }
                        pub fn with_match_brace(a: u64) -> u64 { a }
                        pub fn with_match_clause(a: u64) -> u64 { a }
                        pub fn with_if_else_clause(a: u64) -> u64 {
                            if a > 0 { ; a } else { 0 }
                        }
                        #[inline]
                        pub fn with_path_tuple() -> (core::option::Option<u8>, bool) { (None, true) }
                        pub fn with_impl_ret() -> impl Copy { 0u8 }
                        pub fn with_ensures_eof(a: u64) -> u64 { a }
                        pub fn with_clause_arith_and_cast(a: u64) -> u64 { a }
                        pub fn with_matches_is_and_returns(a: Option<u64>) -> Option<u64> { a }
                    }
                }
            }
            .to_string();
            assert_eq!(plain_part.trim(), expected_plain);
            assert!(verus_part.contains(&input.to_string()));

            let tight_ref: proc_macro2::TokenStream =
                "pub fn tight(x: &u64) -> (out:&u64) { x }".parse().unwrap();
            let tight_out = expand(&tight_ref).unwrap().to_string();
            assert!(tight_out.contains("pub fn tight (x : & u64) -> & u64 { x }"));
            let degenerate_colon: proc_macro2::TokenStream =
                "pub fn degen() -> (out:) {}".parse().unwrap();
            let degen_out = expand(&degenerate_colon).unwrap().to_string();
            assert!(degen_out.contains("-> (out :)"));
        }

        #[test]
        fn preserves_nested_macros_ordinary_rust_proof_and_clause_named_return_types() {
            let input = quote! {
                fn nested_macros(flag: bool) -> u64 {
                    if !(flag) {
                        proof { assert(true); }
                    }
                    let _ = flag != (false);
                    let a = my_mac!(proof { 7 });
                    let b = my_mac![proof { 7 }];
                    let c = my_mac! { proof { 7 } };
                    a + (b) + c
                }
                fn ordinary_proof_syntax(proof: bool, base: proof) -> u64 {
                    if proof {
                        #[allow(dead_code)]
                        proof { assert(true); }
                    }
                    proof { ; ; }
                    proof { a + b; }
                    let _ = proof { x: 1 };
                    proof { x: !proof };
                    proof { x };
                    proof { x, y };
                    proof { ..base };
                    proof { core::mem::drop(()); }
                    0
                }
                fn ret_alias_direct() -> returns { 0 }
                fn ret_alias_with_clause() -> returns ensures true { 0 }
                fn ret_alias_generic() -> Option<fn() -> returns> requires true { None }
                fn ret_alias_path() -> crate::requires { 0 }
                fn ret_alias_ref<'a>(x: &'a ensures) -> &'a ensures { x }
                fn ret_alias_mut(x: &mut no_unwind) -> &mut no_unwind { x }
                fn with_bracket_clause<[u8; 1]>(a: u64) -> u64 requires a > 0 { a }
            };
            let rendered = expand(&input).unwrap().to_string();
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            let expected_plain = quote! {
                ::verin::__verin_if_not_verus! {
                    fn nested_macros(flag: bool) -> u64 {
                        if !(flag) {}
                        let _ = flag != (false);
                        let a = my_mac!(proof { 7 });
                        let b = my_mac![proof { 7 }];
                        let c = my_mac! { proof { 7 } };
                        a + (b) + c
                    }
                    fn ordinary_proof_syntax(proof: bool, base: proof) -> u64 {
                        if proof {
                            #[allow(dead_code)]
                        }
                        let _ = proof { x: 1 };
                        proof { x: !proof };
                        proof { x };
                        proof { x, y };
                        proof { ..base };
                        0
                    }
                    fn ret_alias_direct() -> returns { 0 }
                    fn ret_alias_with_clause() -> returns { 0 }
                    fn ret_alias_generic() -> Option<fn() -> returns> { None }
                    fn ret_alias_path() -> crate::requires { 0 }
                    fn ret_alias_ref<'a>(x: &'a ensures) -> &'a ensures { x }
                    fn ret_alias_mut(x: &mut no_unwind) -> &mut no_unwind { x }
                    fn with_bracket_clause<[u8; 1]>(a: u64) -> u64 { a }
                }
            }
            .to_string();
            assert_eq!(plain_part.trim(), expected_plain);
            assert!(verus_part.contains(&input.to_string()));
        }

        #[test]
        fn rejects_empty_unsupported_and_incomplete_items() {
            for bad in [
                quote!(),
                quote!(
                    struct NotAFn {}
                ),
                quote!(
                    impl Foo {
                        struct BadInsideImpl {}
                    }
                ),
                quote!(fn missing_params {}),
                quote!(fn missing_params_bracket<[u8; 1]> {}),
                quote!(pub(crate) fn missing_params_after_vis {}),
                quote!(fn trailing_no_body(x: u64)),
                quote!(requires {}),
            ] {
                assert!(expand(&bad).is_err());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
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
            fn strips_specs_and_validates_errors_for_arbitrary_names(
                suffix in 1u32..500u32,
                bound in 1u64..1000u64,
            ) {
                let fn_name = format_ident!("fn_{suffix}");
                let ty_name = format_ident!("Ty{suffix}");
                let input = quote! {
                    fn #fn_name(a: u64) -> (out: u64)
                        requires a < #bound,
                        ensures out <= #bound,
                    {
                        ;
                        proof { assert(a < #bound); }
                        let _ = other_fn(a);
                        proof(a)
                    }
                    fn tup(a: u64) -> (u64, u64)
                        ensures true,
                    { (a, a) }
                    fn arr(a: u64) -> [u64; 1] { [a] }
                    fn bracket_colon() -> [a: u64] {}
                    fn plain(a: u64) -> u64 { a }
                    fn empty_ret() -> () {}
                    fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                    fn with_bracket<[u8; 1]>(a: u64) -> u64 { a }
                    fn dash_non_arrow() -= {}
                    fn unit_fn(a: u64) { let _ = a; }
                    #[inline]
                    pub(crate) fn attr_named(a: u64) -> (out: (u64, u64))
                        requires a > 0,
                    { (a, a) }
                    fn requires(a: u64) -> u64 { a }
                    impl #ty_name {
                        pub open spec fn s(a: u64) -> bool { a > 0 }
                        proof fn p(a: u64) {}
                        pub fn m_comma(a: u64) -> (out: u64)
                            ensures match out { 0 => true, _ => true },
                        { a }
                        pub fn m_brace(a: u64) -> (out: u64)
                            ensures match out { 0 => true, _ => true }
                        { a }
                        pub fn m_clause(a: u64) -> (out: u64)
                            ensures match out { 0 => true, _ => true }
                            decreases a
                        { a }
                        pub fn if_else(a: u64) -> (out: u64)
                            recommends a < #bound,
                            opens_invariants none,
                            no_unwind,
                            ensures if a > 0 { out > 0 } else { out == 0 } == true
                        {
                            if a > 0 { ; proof { assert(a > 0); } a } else { 0 }
                        }
                        #[inline]
                        pub fn path_tuple() -> (core::option::Option<u8>, bool) { (None, true) }
                        pub fn impl_ret() -> impl Copy { 0u8 }
                        pub fn ensures_eof(a: u64) -> (out: u64) ensures true { a }
                        pub fn clause_arith_and_cast(a: u64) -> (out: u64)
                            ensures { out }.wrapping_add(0) == { out } as u64 && { out } * 1 == { out } / 1 && { out } % 2 == 0
                        { a }
                        pub fn matches_is_returns(a: Option<u64>) -> (out: Option<u64>)
                            returns a,
                            default_ensures { out } is Some || { out } matches None,
                        { a }
                    }
                    fn nested_mac(flag: bool) -> u64 {
                        if !(flag) { proof { assert(true); } }
                        let _ = flag != (false);
                        let a = my_mac!(proof { #bound });
                        let b = my_mac![proof { #bound }];
                        let c = my_mac! { proof { #bound } };
                        a + (b) + c
                    }
                    fn ordinary_proof(proof: bool, base: proof) -> u64 {
                        if proof { #[allow(dead_code)] proof { assert(true); } }
                        proof { ; ; }
                        proof { a + b; }
                        let _ = proof { x: 1 };
                        proof { x: !proof };
                        proof { x };
                        proof { x, y };
                        proof { ..base };
                        proof { core::mem::drop(()); }
                        0
                    }
                    fn ret_alias_direct() -> returns { 0 }
                    fn ret_alias_with_clause() -> returns ensures true { 0 }
                    fn ret_alias_generic() -> Option<fn() -> returns> requires true { None }
                    fn ret_alias_path() -> crate::requires { 0 }
                    fn ret_alias_ref<'a>(x: &'a ensures) -> &'a ensures { x }
                    fn ret_alias_mut(x: &mut no_unwind) -> &mut no_unwind { x }
                    fn with_bracket_clause<[u8; 1]>(a: u64) -> u64 requires a > 0 { a }
                };
                let rendered = expand(&input).unwrap().to_string();

                let (plain_part, verus_part) =
                    rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected_plain = quote! {
                    ::verin::__verin_if_not_verus! {
                        fn #fn_name(a: u64) -> u64 {
                            ;
                            let _ = other_fn(a);
                            proof(a)
                        }
                        fn tup(a: u64) -> (u64, u64) { (a, a) }
                        fn arr(a: u64) -> [u64; 1] { [a] }
                        fn bracket_colon() -> [a: u64] {}
                        fn plain(a: u64) -> u64 { a }
                        fn empty_ret() -> () {}
                        fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                        fn with_bracket<[u8; 1]>(a: u64) -> u64 { a }
                        fn dash_non_arrow() -= {}
                        fn unit_fn(a: u64) { let _ = a; }
                        #[inline]
                        pub(crate) fn attr_named(a: u64) -> (u64, u64) { (a, a) }
                        fn requires(a: u64) -> u64 { a }
                        impl #ty_name {
                            pub fn m_comma(a: u64) -> u64 { a }
                            pub fn m_brace(a: u64) -> u64 { a }
                            pub fn m_clause(a: u64) -> u64 { a }
                            pub fn if_else(a: u64) -> u64 {
                                if a > 0 { ; a } else { 0 }
                            }
                            #[inline]
                            pub fn path_tuple() -> (core::option::Option<u8>, bool) { (None, true) }
                            pub fn impl_ret() -> impl Copy { 0u8 }
                            pub fn ensures_eof(a: u64) -> u64 { a }
                            pub fn clause_arith_and_cast(a: u64) -> u64 { a }
                            pub fn matches_is_returns(a: Option<u64>) -> Option<u64> { a }
                        }
                        fn nested_mac(flag: bool) -> u64 {
                            if !(flag) {}
                            let _ = flag != (false);
                            let a = my_mac!(proof { #bound });
                            let b = my_mac![proof { #bound }];
                            let c = my_mac! { proof { #bound } };
                            a + (b) + c
                        }
                        fn ordinary_proof(proof: bool, base: proof) -> u64 {
                            if proof { #[allow(dead_code)] }
                            let _ = proof { x: 1 };
                            proof { x: !proof };
                            proof { x };
                            proof { x, y };
                            proof { ..base };
                            0
                        }
                        fn ret_alias_direct() -> returns { 0 }
                        fn ret_alias_with_clause() -> returns { 0 }
                        fn ret_alias_generic() -> Option<fn() -> returns> { None }
                        fn ret_alias_path() -> crate::requires { 0 }
                        fn ret_alias_ref<'a>(x: &'a ensures) -> &'a ensures { x }
                        fn ret_alias_mut(x: &mut no_unwind) -> &mut no_unwind { x }
                        fn with_bracket_clause<[u8; 1]>(a: u64) -> u64 { a }
                    }
                }
                .to_string();
                prop_assert_eq!(plain_part.trim(), expected_plain);
                prop_assert!(verus_part.contains(&input.to_string()));

                let tight_src = format!("pub fn tight_{suffix}(x: &u64) -> (out:&u64) {{ x }}");
                let tight_ts: proc_macro2::TokenStream = tight_src.parse().unwrap();
                let expected_tight = format!("pub fn tight_{suffix} (x : & u64) -> & u64 {{ x }}");
                let tight_out = expand(&tight_ts).unwrap().to_string();
                prop_assert!(tight_out.contains(&expected_tight));
                let degen_src = format!("pub fn degen_{suffix}() -> (out:) {{}}");
                let degen_ts: proc_macro2::TokenStream = degen_src.parse().unwrap();
                let degen_out = expand(&degen_ts).unwrap().to_string();
                prop_assert!(degen_out.contains("-> (out :)"));
                let spaced_src = format!("fn spaced_{suffix}() - > (out: u64) {{}}");
                let spaced_ts: proc_macro2::TokenStream = spaced_src.parse().unwrap();
                let spaced_out = expand(&spaced_ts).unwrap().to_string();
                prop_assert!(spaced_out.contains("- > (out : u64)"));

                for bad in [
                    quote!(),
                    quote!(struct #ty_name {}),
                    quote!(impl #ty_name { struct Bad {} }),
                    quote!(fn #fn_name {}),
                    quote!(fn #fn_name<[u8; 1]> {}),
                    quote!(pub(crate) fn #fn_name {}),
                    quote!(fn #fn_name(x: u64)),
                    quote!(requires {}),
                ] {
                    prop_assert!(expand(&bad).is_err());
                }
            }
        }
    }
}
