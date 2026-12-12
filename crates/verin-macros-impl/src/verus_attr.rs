//! Implementation of `verin::verus! { ... }`.
//!
//! Under ordinary `cargo` (`#[cfg(not(verus_keep_ghost))]`), parses one or more
//! Verus-annotated `fn` or `impl` items using `syn`'s Rust item/type/`where`
//! grammar, stripping specification clauses (`requires`, `ensures`, `returns`,
//! `default_ensures`, `decreases`, `recommends`, `opens_invariants`,
//! `no_unwind`), named return bindings (`-> (out: T)`), ghost (`spec`/`proof`)
//! functions, and standalone Verus `proof { ... }` statements while preserving
//! all Rust attributes, macro definitions/invocations, type signatures, `where`
//! bounds, and Rust struct literals/patterns named `proof`.
//!
//! Under `cargo verus verify` (`#[cfg(verus_keep_ghost)]`), forwards the token
//! stream verbatim to `::verin::__private::verus! { ... }`.

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use quote::quote;
use syn::Token;
use syn::parse::ParseStream;
use syn::parse::discouraged::Speculative;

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

fn is_verus_clause_peek(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<syn::Ident>().is_ok_and(|id| is_verus_clause(&id.to_string()))
}

fn is_clause_continuation_peek(input: ParseStream<'_>) -> bool {
    if input.peek(syn::token::Brace) {
        return true;
    }
    let fork = input.fork();
    match fork.parse::<TokenTree>() {
        Ok(TokenTree::Punct(p)) => matches!(
            p.as_char(),
            ',' | '=' | '&' | '|' | '!' | '<' | '>' | '+' | '-' | '.' | '*' | '/' | '%'
        ),
        Ok(TokenTree::Ident(id)) => {
            let s = id.to_string();
            s == "else" || s == "as" || s == "matches" || s == "is" || is_verus_clause(&s)
        }
        _ => false,
    }
}

fn try_parse_named_return(input: ParseStream<'_>) -> Option<syn::Type> {
    let fork = input.fork();
    let group: Group = fork.parse().ok()?;
    if group.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let ty = syn::parse::Parser::parse2(
        |inner: ParseStream<'_>| -> syn::Result<syn::Type> {
            let _name: syn::Ident = inner.parse()?;
            if inner.peek(Token![::]) {
                return Err(inner.error("path separator"));
            }
            let _colon: Token![:] = inner.parse()?;
            let ty: syn::Type = inner.parse()?;
            if !inner.is_empty() {
                return Err(inner.error("trailing tokens"));
            }
            Ok(ty)
        },
        group.stream(),
    )
    .ok()?;
    input.advance_to(&fork);
    Some(ty)
}

fn parse_verus_where_clause(input: ParseStream<'_>) -> TokenStream {
    let Ok(where_tok) = input.parse::<Token![where]>() else {
        return TokenStream::new();
    };
    let mut predicates: syn::punctuated::Punctuated<syn::WherePredicate, Token![,]> =
        syn::punctuated::Punctuated::new();
    while !input.peek(syn::token::Brace) {
        let fork = input.fork();
        let Ok(pred) = fork.parse::<syn::WherePredicate>() else {
            break;
        };
        input.advance_to(&fork);
        predicates.push_value(pred);
        if let Ok(comma) = input.parse::<Token![,]>() {
            predicates.push_punct(comma);
        } else {
            break;
        }
    }
    quote!(#where_tok #predicates)
}

fn consume_ghost_remainder(input: ParseStream<'_>) -> syn::Result<()> {
    while let Ok(tt) = input.parse::<TokenTree>() {
        if let TokenTree::Punct(ref p) = tt {
            if p.as_char() == ';' {
                return Err(syn::Error::new(
                    p.span(),
                    "`verin::verus!` requires a `{ ... }` body on ghost functions (bodiless `;` declarations are not allowed)",
                ));
            }
        }
        if let TokenTree::Group(body) = tt {
            if body.delimiter() == Delimiter::Brace && !is_clause_continuation_peek(input) {
                return Ok(());
            }
        }
    }
    Err(syn::Error::new(
        Span::call_site(),
        "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
    ))
}

fn consume_clauses_and_body(input: ParseStream<'_>) -> syn::Result<Group> {
    let fork = input.fork();
    if let Ok(body) = fork.parse::<Group>() {
        if body.delimiter() == Delimiter::Brace {
            input.advance_to(&fork);
            return Ok(body);
        }
    }
    if !is_verus_clause_peek(input) {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
        ));
    }
    while let Ok(tt) = input.parse::<TokenTree>() {
        if let TokenTree::Group(body) = tt {
            if body.delimiter() == Delimiter::Brace && !is_clause_continuation_peek(input) {
                return Ok(body);
            }
        }
    }
    Err(syn::Error::new(
        Span::call_site(),
        "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
    ))
}

fn opaque_attr_len(tokens: &[TokenTree], i: usize) -> Option<usize> {
    let TokenTree::Punct(hash) = &tokens[i] else {
        return None;
    };
    if hash.as_char() != '#' {
        return None;
    }
    match (tokens.get(i + 1), tokens.get(i + 2)) {
        (Some(TokenTree::Group(_)), _) => Some(2),
        (Some(TokenTree::Punct(_)), Some(TokenTree::Group(_))) => Some(3),
        _ => None,
    }
}

fn opaque_macro_len(tokens: &[TokenTree], i: usize) -> Option<usize> {
    let (TokenTree::Ident(id), Some(TokenTree::Punct(bang))) = (&tokens[i], tokens.get(i + 1))
    else {
        return None;
    };
    if bang.as_char() != '!' {
        return None;
    }
    match (tokens.get(i + 2), tokens.get(i + 3)) {
        (Some(TokenTree::Ident(_)), Some(TokenTree::Group(_))) if id == "macro_rules" => Some(4),
        (Some(TokenTree::Group(_)), _)
            if !matches!(
                id.to_string().as_str(),
                "if" | "else" | "while" | "match" | "return" | "break" | "in"
            ) =>
        {
            Some(3)
        }
        _ => None,
    }
}

fn is_rust_struct_lit_or_pat(proof_ident: &TokenTree, group: &Group) -> bool {
    let candidate: TokenStream =
        [proof_ident.clone(), TokenTree::Group(group.clone())].into_iter().collect();
    syn::parse2::<syn::ExprStruct>(candidate.clone()).is_ok()
        || matches!(
            syn::parse::Parser::parse2(syn::Pat::parse_single, candidate),
            Ok(syn::Pat::Struct(_))
        )
}

fn is_verus_proof_block(
    tokens: &[TokenTree],
    i: usize,
    in_brace_block: bool,
    is_unit_tail: bool,
) -> Option<usize> {
    if !in_brace_block {
        return None;
    }
    let (TokenTree::Ident(id), Some(TokenTree::Group(group))) = (&tokens[i], tokens.get(i + 1))
    else {
        return None;
    };
    if id != "proof" || group.delimiter() != Delimiter::Brace {
        return None;
    }
    let prev = i.checked_sub(1).and_then(|idx| tokens.get(idx));
    let allowed_prev = match prev {
        None => true,
        Some(TokenTree::Punct(p)) => p.as_char() == ';',
        Some(TokenTree::Group(g)) => {
            matches!(g.delimiter(), Delimiter::Brace | Delimiter::Bracket)
        }
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => false,
    };
    if !allowed_prev {
        return None;
    }
    if group.stream().is_empty() {
        return match tokens.get(i + 2) {
            None => is_unit_tail.then_some(2),
            Some(TokenTree::Punct(p)) if p.as_char() == ';' => Some(3),
            Some(TokenTree::Punct(p)) if p.as_char() == '#' => Some(2),
            Some(TokenTree::Punct(p))
                if p.as_char() == '!' && p.spacing() == proc_macro2::Spacing::Alone =>
            {
                Some(2)
            }
            Some(TokenTree::Ident(next_id)) if next_id != "as" => Some(2),
            Some(TokenTree::Literal(_)) => Some(2),
            Some(TokenTree::Group(next_g)) if next_g.delimiter() == Delimiter::Brace => Some(2),
            Some(_) => None,
        };
    }
    (!is_rust_struct_lit_or_pat(&tokens[i], group)).then_some(2)
}

fn strip_proof_blocks(
    stream: TokenStream,
    in_brace_block: bool,
    is_unit_tail: bool,
) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if let Some(attr_len) = opaque_attr_len(&tokens, i) {
            out.extend_from_slice(&tokens[i..i + attr_len]);
            i += attr_len;
            continue;
        }
        if let Some(mac_len) = opaque_macro_len(&tokens, i) {
            out.extend_from_slice(&tokens[i..i + mac_len]);
            i += mac_len;
            continue;
        }
        if let Some(proof_len) = is_verus_proof_block(&tokens, i, in_brace_block, is_unit_tail) {
            i += proof_len;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(g) => {
                let inner_is_brace = g.delimiter() == Delimiter::Brace;
                let mut rebuilt = Group::new(
                    g.delimiter(),
                    strip_proof_blocks(g.stream(), inner_is_brace, false),
                );
                rebuilt.set_span(g.span());
                out.push(TokenTree::Group(rebuilt));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

fn parse_impl_item(
    attrs: &[syn::Attribute],
    impl_tok: Token![impl],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let mut generics: syn::Generics = input.parse()?;

    let trait_part = {
        let fork = input.fork();
        let bang = fork.parse::<Token![!]>().ok();
        let trait_res = fork.parse::<syn::Path>().and_then(|path| {
            let for_tok: Token![for] = fork.parse()?;
            Ok((path, for_tok))
        });
        if let Ok((path, for_tok)) = trait_res {
            input.advance_to(&fork);
            quote!(#bang #path #for_tok)
        } else {
            TokenStream::new()
        }
    };

    let self_ty: syn::Type = input.parse()?;
    generics.where_clause = input.parse()?;
    let content;
    let _brace = syn::braced!(content in input);
    let inner_items = parse_items(&content)?;
    let lt = &generics.lt_token;
    let params = &generics.params;
    let gt = &generics.gt_token;
    let where_clause = &generics.where_clause;
    Ok(quote! {
        #(#attrs)*
        #impl_tok #lt #params #gt #trait_part #self_ty #where_clause {
            #(#inner_items)*
        }
    })
}

fn parse_verus_fn(attrs: &[syn::Attribute], input: ParseStream<'_>) -> syn::Result<TokenStream> {
    let vis: syn::Visibility = input.parse()?;
    let mut is_ghost = false;
    let mut rust_quals = Vec::<TokenStream>::new();

    let fn_tok = loop {
        if let Ok(tok) = input.parse::<Token![fn]>() {
            break tok;
        }
        if let Ok(tok) = input.parse::<Token![const]>() {
            rust_quals.push(quote!(#tok));
        } else if let Ok(tok) = input.parse::<Token![async]>() {
            rust_quals.push(quote!(#tok));
        } else if let Ok(tok) = input.parse::<Token![extern]>() {
            if let Ok(abi) = input.parse::<syn::LitStr>() {
                rust_quals.push(quote!(#tok #abi));
            } else {
                rust_quals.push(quote!(#tok));
            }
        } else if let Ok(ident) = input.fork().parse::<syn::Ident>() {
            match ident.to_string().as_str() {
                "spec" | "proof" => {
                    drop(input.parse::<syn::Ident>());
                    is_ghost = true;
                }
                "open" | "closed" | "exec" | "broadcast" => {
                    drop(input.parse::<syn::Ident>());
                }
                _ => {
                    return Err(syn::Error::new(
                        Span::call_site(),
                        "`verin::verus!` currently supports `fn` and `impl` items",
                    ));
                }
            }
        } else {
            return Err(syn::Error::new(
                Span::call_site(),
                "`verin::verus!` currently supports `fn` and `impl` items",
            ));
        }
    };

    let fn_ident: syn::Ident = input.parse()?;
    let generics: syn::Generics = input.parse()?;

    let Ok(params_group) = input.parse::<Group>() else {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    };
    if params_group.delimiter() != Delimiter::Parenthesis {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    }

    if is_ghost {
        consume_ghost_remainder(input)?;
        return Ok(TokenStream::new());
    }

    let ret_tokens = if let Ok(arrow) = input.parse::<Token![->]>() {
        if let Some(named_ty) = try_parse_named_return(input) {
            quote!(#arrow #named_ty)
        } else {
            let ty: syn::Type = input.parse()?;
            quote!(#arrow #ty)
        }
    } else {
        TokenStream::new()
    };

    let where_tokens = parse_verus_where_clause(input);
    let body = consume_clauses_and_body(input)?;

    let plain_body = strip_proof_blocks(body.stream(), true, ret_tokens.is_empty());
    let lt = &generics.lt_token;
    let params = &generics.params;
    let gt = &generics.gt_token;
    Ok(quote! {
        #(#attrs)*
        #vis #(#rust_quals)* #fn_tok #fn_ident #lt #params #gt #params_group #ret_tokens #where_tokens {
            #plain_body
        }
    })
}

fn parse_items(input: ParseStream<'_>) -> syn::Result<Vec<TokenStream>> {
    let mut plain_items = Vec::new();
    while !input.is_empty() {
        let attrs = input.call(syn::Attribute::parse_outer)?;
        if let Ok(impl_tok) = input.parse::<Token![impl]>() {
            plain_items.push(parse_impl_item(&attrs, impl_tok, input)?);
        } else {
            plain_items.push(parse_verus_fn(&attrs, input)?);
        }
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
    if input.is_empty() {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` requires at least one function item",
        ));
    }

    let plain_items = syn::parse::Parser::parse2(parse_items, input.clone())?;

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
        #[allow(clippy::too_many_lines)]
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
                fn plain(a: u64) -> u64 {
                    a
                }
                fn empty_tuple() -> () {}
                fn with_where<T>(x: T) -> T
                    where T: core::fmt::Debug
                {
                    x
                }
                fn with_where_and_clause<K, returns, V>(_k: K, _r: returns, v: V) -> V
                    where K: Copy, returns: Copy, V: Approved,
                    requires true,
                {
                    v
                }
                fn with_where_no_comma<T>(x: T) -> T
                    where T: Copy
                    requires true,
                {
                    x
                }
                fn with_named_abs() -> (result: ::core::option::Option<u8>)
                    ensures result.is_some(),
                {
                    Some(7)
                }
                fn with_const_generic() -> Holder<{ 1 + 2 }> {
                    Holder
                }
                fn with_macro_ret() -> ty! { u8 } {
                    7
                }
                fn with_clause_lifetimes<'requires, 'b>(s: &'requires str) -> &'b str
                    where 'requires: 'b,
                {
                    s
                }
                fn with_hrtb<T>(x: T) -> T
                    where T: for<'a> returns<'a>
                {
                    x
                }
                fn with_fn_trait_generic<F: Fn() -> u8, requires: Copy>(f: F, v: requires) -> (u8, requires) {
                    (f(), v)
                }
                pub const fn const_exec(a: u64) -> u64 {
                    a
                }
                async fn async_exec(a: u64) -> u64 {
                    a
                }
                exec fn explicit_exec(a: u64) -> u64 {
                    a
                }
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
                fn empty_proof_stmt() -> u8 {
                    proof {}
                    7
                }
                fn empty_proof_tail() -> proof {
                    proof {}
                }
                fn empty_proof_punct(x: proof) -> u8 {
                    proof {};
                    match x {
                        proof {} => 1,
                    }
                }
                fn empty_proof_unary(x: u8) -> u8 {
                    proof {}
                    !x
                }
                fn empty_proof_unit() {
                    proof {}
                }
                fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                    let a = { proof {} - 1 };
                    let b = { proof {} * &7 };
                    let c = { proof {}[0] };
                    let d = { proof {} != proof {} };
                    let e = { proof {} as u8 };
                    (a, b, c, d, e)
                }
                fn empty_proof_follow_kinds() -> u8 {
                    proof {}
                    #[allow(unused)]
                    proof {}
                    { let _ = 1; }
                    proof {}
                    let x = 1;
                    x
                }
                proof fn tracked_ret(x: u8) -> (tracked y: u8)
                    ensures y == x,
                {
                    x
                }
                spec fn ho_spec() -> spec_fn(int) -> int {
                    |x: int| x
                }
                spec fn ghost_brace_clause(x: u8) -> bool
                    ensures { x } == x,
                {
                    true
                }
                broadcast proof fn broadcast_lem()
                    ensures true,
                {}
                extern "C" fn ext_c(x: u8) -> u8 {
                    x
                }
                extern fn ext_plain(x: u8) -> u8 {
                    x
                }
                fn bare_hash() {
                    #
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
                    fn plain(a: u64) -> u64 { a }
                    fn empty_tuple() -> () {}
                    fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                    fn with_where_and_clause<K, returns, V>(_k: K, _r: returns, v: V) -> V
                        where K: Copy, returns: Copy, V: Approved,
                    { v }
                    fn with_where_no_comma<T>(x: T) -> T where T: Copy { x }
                    fn with_named_abs() -> ::core::option::Option<u8> { Some(7) }
                    fn with_const_generic() -> Holder<{ 1 + 2 }> { Holder }
                    fn with_macro_ret() -> ty! { u8 } { 7 }
                    fn with_clause_lifetimes<'requires, 'b>(s: &'requires str) -> &'b str
                        where 'requires: 'b,
                    { s }
                    fn with_hrtb<T>(x: T) -> T where T: for<'a> returns<'a> { x }
                    fn with_fn_trait_generic<F: Fn() -> u8, requires: Copy>(f: F, v: requires) -> (u8, requires) {
                        (f(), v)
                    }
                    pub const fn const_exec(a: u64) -> u64 { a }
                    async fn async_exec(a: u64) -> u64 { a }
                    fn explicit_exec(a: u64) -> u64 { a }
                    fn unit_fn(a: u64) { let _ = a; }
                    #[inline]
                    pub(crate) fn attr_named(a: u64) -> (u64, u64) { (a, a) }
                    fn requires(a: u64) -> u64 { a }
                    fn empty_proof_stmt() -> u8 { 7 }
                    fn empty_proof_tail() -> proof { proof {} }
                    fn empty_proof_punct(x: proof) -> u8 {
                        match x {
                            proof {} => 1,
                        }
                    }
                    fn empty_proof_unary(x: u8) -> u8 { !x }
                    fn empty_proof_unit() {}
                    fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                        let a = { proof {} - 1 };
                        let b = { proof {} * &7 };
                        let c = { proof {}[0] };
                        let d = { proof {} != proof {} };
                        let e = { proof {} as u8 };
                        (a, b, c, d, e)
                    }
                    fn empty_proof_follow_kinds() -> u8 {
                        #[allow(unused)]
                        { let _ = 1; }
                        let x = 1;
                        x
                    }
                    extern "C" fn ext_c(x: u8) -> u8 { x }
                    extern fn ext_plain(x: u8) -> u8 { x }
                    fn bare_hash() { # }
                }
            }
            .to_string();
            assert_eq!(plain_part.trim(), expected_plain);
            assert!(verus_part.contains(&input.to_string()));
        }

        #[test]
        fn strips_impl_items_clause_continuations_and_ghost_fns() {
            let input = quote! {
                impl Holder<{ 1 + 2 }> {
                    pub open spec fn s(a: u64) -> bool { a > 0 }
                    closed spec fn c(a: u64) -> bool { a > 0 }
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
                impl Container<fn(u8) -> u8> {
                    pub fn f() -> (out: u8) ensures out == 7, { 7 }
                }
                impl<T> Trait for (T,) where T: Copy {
                    fn t(x: T) -> T { x }
                }
            };
            let rendered = expand(&input).unwrap().to_string();
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            let expected_plain = quote! {
                ::verin::__verin_if_not_verus! {
                    impl Holder<{ 1 + 2 }> {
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
                    impl Container<fn(u8) -> u8> {
                        pub fn f() -> u8 { 7 }
                    }
                    impl<T> Trait for (T,) where T: Copy {
                        fn t(x: T) -> T { x }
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
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn preserves_opaque_attrs_macro_rules_ordinary_rust_proof_and_clause_aliases() {
            let input = quote! {
                fn nested_macros_and_attrs(flag: bool) -> u64 {
                    #![allow(unused)]
                    #[my_attr(proof { 7 })]
                    #[cfg_attr(all(), my_attr(proof { 7 }))]
                    struct Local;
                    macro_rules! output {
                        (proof { 7 }) => { 7 };
                        () => { 0 };
                    }
                    if !(flag) {
                        proof { assert(true); }
                    }
                    if !flag {
                        proof { assert(true); }
                    }
                    let _ = flag != (false);
                    let a = my_mac!(proof { 7 });
                    let b = my_mac![proof { 7 }];
                    let c = my_mac! { proof { 7 } };
                    a + (b) + c + output! {}
                }
                fn ordinary_proof_syntax(proof: bool, base: proof) -> u64 {
                    if proof {
                        #[allow(dead_code)]
                        proof { assert(true); }
                    }
                    proof { ; ; }
                    proof { a + b; }
                    let _ = proof { x: 1 };
                    let _ = [proof {}];
                    drop(proof {});
                    let _ = (proof {});
                    let _ = match base {
                        proof { x: _, .. } => 1,
                    };
                    proof { #[cfg(all())] x: 1 };
                    proof { 0: 1 };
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
            };
            let rendered = expand(&input).unwrap().to_string();
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            let expected_plain = quote! {
                ::verin::__verin_if_not_verus! {
                    fn nested_macros_and_attrs(flag: bool) -> u64 {
                        #![allow(unused)]
                        #[my_attr(proof { 7 })]
                        #[cfg_attr(all(), my_attr(proof { 7 }))]
                        struct Local;
                        macro_rules! output {
                            (proof { 7 }) => { 7 };
                            () => { 0 };
                        }
                        if !(flag) {}
                        if !flag {}
                        let _ = flag != (false);
                        let a = my_mac!(proof { 7 });
                        let b = my_mac![proof { 7 }];
                        let c = my_mac! { proof { 7 } };
                        a + (b) + c + output! {}
                    }
                    fn ordinary_proof_syntax(proof: bool, base: proof) -> u64 {
                        if proof {
                            #[allow(dead_code)]
                        }
                        let _ = proof { x: 1 };
                        let _ = [proof {}];
                        drop(proof {});
                        let _ = (proof {});
                        let _ = match base {
                            proof { x: _, .. } => 1,
                        };
                        proof { #[cfg(all())] x: 1 };
                        proof { 0: 1 };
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
                quote!(#!),
                quote!(
                    struct NotAFn {}
                ),
                quote!(123),
                quote!(
                    impl Foo {
                        struct BadInsideImpl {}
                    }
                ),
                quote!(impl<1> Foo {}),
                quote!(impl 123 {}),
                quote!(impl Foo where 123 {}),
                quote!(impl Foo),
                quote!(pub(in 123) fn bad_vis() {}),
                quote!(fn bad_named_ty() -> (out: 123) {}),
                quote!(fn 123() {}),
                quote!(fn bad_gen<1>() {}),
                quote!(fn bad_ret() -> 123 {}),
                quote!(fn bad_params_eof),
                quote!(fn missing_params {}),
                quote!(fn missing_params_generic<T> {}),
                quote!(pub(crate) fn missing_params_after_vis {}),
                quote!(fn trailing_no_body(x: u64)),
                quote!(fn trailing_paren(x: u64) ()),
                quote!(fn trailing_clause_no_body(x: u64) requires x > 0),
                quote!(fn bad_trailing_clause(x: u64) bogus {}),
                quote!(fn bad_named_ret() -> (out: u64, extra) {}),
                quote!(spec fn ghost_no_body(x: int) -> int),
                "spec fn ghost_semi() -> bool; pub fn kept() -> bool { true }".parse().unwrap(),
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
                    fn plain(a: u64) -> u64 { a }
                    fn empty_ret() -> () {}
                    fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                    fn with_where_clause<K, returns, V>(_k: K, _r: returns, v: V) -> V
                        where K: Copy, returns: Copy, V: Approved,
                        requires true,
                    { v }
                    fn with_where_no_comma<T>(x: T) -> T where T: Copy requires true { x }
                    fn with_named_abs() -> (result: ::core::option::Option<u8>)
                        ensures result.is_some(),
                    { Some(7) }
                    fn with_const_gen() -> Holder<{ 1 + 2 }> { Holder }
                    fn with_mac_ret() -> ty! { u8 } { 7 }
                    fn with_clause_lt<'requires, 'b>(s: &'requires str) -> &'b str
                        where 'requires: 'b,
                    { s }
                    fn with_hrtb<T>(x: T) -> T where T: for<'a> returns<'a> { x }
                    fn with_fn_gen<F: Fn() -> u8, requires: Copy>(f: F, v: requires) -> (u8, requires) {
                        (f(), v)
                    }
                    pub const fn const_exec(a: u64) -> u64 { a }
                    async fn async_exec(a: u64) -> u64 { a }
                    exec fn explicit_exec(a: u64) -> u64 { a }
                    fn unit_fn(a: u64) { let _ = a; }
                    #[inline]
                    pub(crate) fn attr_named(a: u64) -> (out: (u64, u64))
                        requires a > 0,
                    { (a, a) }
                    fn requires(a: u64) -> u64 { a }
                    fn bare_hash() { # }
                    impl #ty_name<{ 1 + 2 }> {
                        pub open spec fn s(a: u64) -> bool { a > 0 }
                        closed spec fn c(a: u64) -> bool { a > 0 }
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
                    impl Container<fn(u8) -> u8> {
                        pub fn f() -> (out: u8) ensures out == 7, { 7 }
                    }
                    impl<T> Trait for (T,) where T: Copy {
                        fn t(x: T) -> T { x }
                    }
                    fn nested_mac(flag: bool) -> u64 {
                        #![allow(unused)]
                        #[my_attr(proof { #bound })]
                        #[cfg_attr(all(), my_attr(proof { #bound }))]
                        struct Local;
                        macro_rules! output {
                            (proof { #bound }) => { #bound };
                            () => { 0 };
                        }
                        if !(flag) { proof { assert(true); } }
                        if !flag { proof { assert(true); } }
                        let _ = flag != (false);
                        let a = my_mac!(proof { #bound });
                        let b = my_mac![proof { #bound }];
                        let c = my_mac! { proof { #bound } };
                        a + (b) + c + output! {}
                    }
                    fn ordinary_proof(proof: bool, base: proof) -> u64 {
                        if proof { #[allow(dead_code)] proof { assert(true); } }
                        proof { ; ; }
                        proof { a + b; }
                        let _ = proof { x: 1 };
                        let _ = [proof {}];
                        drop(proof {});
                        let _ = (proof {});
                        let _ = match base {
                            proof { x: _, .. } => 1,
                        };
                        proof { #[cfg(all())] x: 1 };
                        proof { 0: 1 };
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
                    fn empty_proof_stmt() -> u8 { proof {} 7 }
                    fn empty_proof_tail() -> proof { proof {} }
                    fn empty_proof_punct(x: proof) -> u8 {
                        proof {};
                        match x {
                            proof {} => 1,
                        }
                    }
                    fn empty_proof_unary(x: u8) -> u8 { proof {} !x }
                    fn empty_proof_unit() { proof {} }
                    fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                        let a = { proof {} - 1 };
                        let b = { proof {} * &7 };
                        let c = { proof {}[0] };
                        let d = { proof {} != proof {} };
                        let e = { proof {} as u8 };
                        (a, b, c, d, e)
                    }
                    fn empty_proof_follow_kinds() -> u8 {
                        proof {}
                        #[allow(unused)]
                        proof {}
                        { let _ = 1; }
                        proof {}
                        let x = 1;
                        x
                    }
                    proof fn tracked_ret(x: u8) -> (tracked y: u8) ensures y == x { x }
                    spec fn ho_spec() -> spec_fn(int) -> int { |x: int| x }
                    spec fn ghost_brace_clause(x: u8) -> bool ensures { x } == x { true }
                    broadcast proof fn broadcast_lem() ensures true {}
                    extern "C" fn ext_c(x: u8) -> u8 { x }
                    extern fn ext_plain(x: u8) -> u8 { x }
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
                        fn plain(a: u64) -> u64 { a }
                        fn empty_ret() -> () {}
                        fn with_where<T>(x: T) -> T where T: core::fmt::Debug { x }
                        fn with_where_clause<K, returns, V>(_k: K, _r: returns, v: V) -> V
                            where K: Copy, returns: Copy, V: Approved,
                        { v }
                        fn with_where_no_comma<T>(x: T) -> T where T: Copy { x }
                        fn with_named_abs() -> ::core::option::Option<u8> { Some(7) }
                        fn with_const_gen() -> Holder<{ 1 + 2 }> { Holder }
                        fn with_mac_ret() -> ty! { u8 } { 7 }
                        fn with_clause_lt<'requires, 'b>(s: &'requires str) -> &'b str
                            where 'requires: 'b,
                        { s }
                        fn with_hrtb<T>(x: T) -> T where T: for<'a> returns<'a> { x }
                        fn with_fn_gen<F: Fn() -> u8, requires: Copy>(f: F, v: requires) -> (u8, requires) {
                            (f(), v)
                        }
                        pub const fn const_exec(a: u64) -> u64 { a }
                        async fn async_exec(a: u64) -> u64 { a }
                        fn explicit_exec(a: u64) -> u64 { a }
                        fn unit_fn(a: u64) { let _ = a; }
                        #[inline]
                        pub(crate) fn attr_named(a: u64) -> (u64, u64) { (a, a) }
                        fn requires(a: u64) -> u64 { a }
                        fn bare_hash() { # }
                        impl #ty_name<{ 1 + 2 }> {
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
                        impl Container<fn(u8) -> u8> {
                            pub fn f() -> u8 { 7 }
                        }
                        impl<T> Trait for (T,) where T: Copy {
                            fn t(x: T) -> T { x }
                        }
                        fn nested_mac(flag: bool) -> u64 {
                            #![allow(unused)]
                            #[my_attr(proof { #bound })]
                            #[cfg_attr(all(), my_attr(proof { #bound }))]
                            struct Local;
                            macro_rules! output {
                                (proof { #bound }) => { #bound };
                                () => { 0 };
                            }
                            if !(flag) {}
                            if !flag {}
                            let _ = flag != (false);
                            let a = my_mac!(proof { #bound });
                            let b = my_mac![proof { #bound }];
                            let c = my_mac! { proof { #bound } };
                            a + (b) + c + output! {}
                        }
                        fn ordinary_proof(proof: bool, base: proof) -> u64 {
                            if proof { #[allow(dead_code)] }
                            let _ = proof { x: 1 };
                            let _ = [proof {}];
                            drop(proof {});
                            let _ = (proof {});
                            let _ = match base {
                                proof { x: _, .. } => 1,
                            };
                            proof { #[cfg(all())] x: 1 };
                            proof { 0: 1 };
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
                        fn empty_proof_stmt() -> u8 { 7 }
                        fn empty_proof_tail() -> proof { proof {} }
                        fn empty_proof_punct(x: proof) -> u8 {
                            match x {
                                proof {} => 1,
                            }
                        }
                        fn empty_proof_unary(x: u8) -> u8 { !x }
                        fn empty_proof_unit() {}
                        fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                            let a = { proof {} - 1 };
                            let b = { proof {} * &7 };
                            let c = { proof {}[0] };
                            let d = { proof {} != proof {} };
                            let e = { proof {} as u8 };
                            (a, b, c, d, e)
                        }
                        fn empty_proof_follow_kinds() -> u8 {
                            #[allow(unused)]
                            { let _ = 1; }
                            let x = 1;
                            x
                        }
                        extern "C" fn ext_c(x: u8) -> u8 { x }
                        extern fn ext_plain(x: u8) -> u8 { x }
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

                for bad in [
                    quote!(),
                    quote!(#!),
                    quote!(struct #ty_name {}),
                    quote!(123),
                    quote!(impl #ty_name { struct Bad {} }),
                    quote!(impl<1> #ty_name {}),
                    quote!(impl 123 {}),
                    quote!(impl #ty_name where 123 {}),
                    quote!(impl #ty_name),
                    quote!(pub(in 123) fn #fn_name() {}),
                    quote!(fn #fn_name() -> (out: 123) {}),
                    quote!(fn 123() {}),
                    quote!(fn #fn_name<1>() {}),
                    quote!(fn #fn_name() -> 123 {}),
                    quote!(fn #fn_name),
                    quote!(fn #fn_name {}),
                    quote!(fn #fn_name<T> {}),
                    quote!(pub(crate) fn #fn_name {}),
                    quote!(fn #fn_name(x: u64)),
                    quote!(fn #fn_name(x: u64) ()),
                    quote!(fn #fn_name(x: u64) requires x > 0),
                    quote!(fn #fn_name(x: u64) bogus {}),
                    quote!(fn #fn_name() -> (out: u64, extra) {}),
                    quote!(spec fn #fn_name(x: int) -> int),
                    format!("spec fn {fn_name}() -> bool; pub fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    quote!(requires {}),
                ] {
                    prop_assert!(expand(&bad).is_err());
                }
            }
        }
    }
}
