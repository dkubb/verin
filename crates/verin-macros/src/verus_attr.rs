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
        "requires" | "ensures" | "decreases" | "recommends" | "opens_invariants" | "no_unwind"
    )
}

fn is_arrow(tokens: &[TokenTree], i: usize) -> bool {
    matches!(
        (tokens.get(i), tokens.get(i + 1)),
        (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)))
            if a.as_char() == '-' && b.as_char() == '>'
    )
}

fn unwrap_named_return(group: &Group) -> Option<Vec<TokenTree>> {
    if group.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    match (inner.first(), inner.get(1)) {
        (Some(TokenTree::Ident(_)), Some(TokenTree::Punct(colon)))
            if colon.as_char() == ':' && colon.spacing() == Spacing::Alone =>
        {
            Some(inner[2..].to_vec())
        }
        _ => None,
    }
}

fn strip_proof_blocks(stream: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let is_proof_block = matches!(
            (&tokens[i], tokens.get(i + 1)),
            (TokenTree::Ident(id), Some(TokenTree::Group(g)))
                if id == "proof" && g.delimiter() == Delimiter::Brace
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

    let Some(params_rel) = header[fn_pos..]
        .iter()
        .position(|t| matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis))
    else {
        return Err(syn::Error::new(
            Span::call_site(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    };
    let after_params = fn_pos + params_rel + 1;

    let mut plain_header: Vec<TokenTree> = header[..after_params].to_vec();
    let mut i = after_params;
    while i < header.len() {
        if matches!(&header[i], TokenTree::Ident(id) if is_verus_clause(&id.to_string())) {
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
            matches!(p.as_char(), ',' | '=' | '&' | '|' | '!' | '<' | '>' | '+' | '-')
        }
        Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
        Some(TokenTree::Ident(id)) => {
            let s = id.to_string();
            s == "else" || is_verus_clause(&s)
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
    while i < tokens.len() {
        if let TokenTree::Ident(id) = &tokens[i] {
            if is_verus_clause(&id.to_string()) {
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
