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

fn is_unexpected_item_boundary(
    prev: Option<&TokenTree>,
    tt: &TokenTree,
    input: ParseStream<'_>,
) -> bool {
    match tt {
        TokenTree::Punct(p) => p.as_char() == ';',
        TokenTree::Ident(id) => match id.to_string().as_str() {
            "pub" | "struct" | "enum" | "union" | "trait" | "mod" | "type" | "use" | "extern"
            | "spec" | "proof" | "exec" | "open" | "closed" | "broadcast" | "uninterp" => true,
            "impl" => !matches!(
                prev,
                Some(TokenTree::Punct(p)) if matches!(p.as_char(), ':' | '>' | '<' | ',')
            ),
            "const" => !matches!(
                prev,
                Some(TokenTree::Punct(p)) if matches!(p.as_char(), '*' | '<' | ',')
            ),
            "static" => !matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '\''),
            "fn" => input.fork().parse::<syn::Ident>().is_ok(),
            _ => false,
        },
        _ => false,
    }
}

fn consume_ghost_remainder(input: ParseStream<'_>) -> syn::Result<()> {
    let mut prev: Option<TokenTree> = None;
    while let Ok(tt) = input.parse::<TokenTree>() {
        if is_unexpected_item_boundary(prev.as_ref(), &tt, input) {
            return Err(syn::Error::new(
                tt.span(),
                "`verin::verus!` requires a `{ ... }` body on ghost functions before any `;` or subsequent item",
            ));
        }
        if let TokenTree::Group(ref body) = tt {
            if body.delimiter() == Delimiter::Brace && !is_clause_continuation_peek(input) {
                return Ok(());
            }
        }
        prev = Some(tt);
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
    let mut prev: Option<TokenTree> = None;
    while let Ok(tt) = input.parse::<TokenTree>() {
        if is_unexpected_item_boundary(prev.as_ref(), &tt, input) {
            return Err(syn::Error::new(
                tt.span(),
                "`verin::verus!` requires a `{ ... }` body on exec functions before any `;` or subsequent item",
            ));
        }
        if let TokenTree::Group(ref body) = tt {
            if body.delimiter() == Delimiter::Brace && !is_clause_continuation_peek(input) {
                return Ok(body.clone());
            }
        }
        prev = Some(tt);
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
    let prev = i.checked_sub(1).and_then(|p| tokens.get(p));
    match (tokens.get(i + 2), tokens.get(i + 3)) {
        (Some(TokenTree::Ident(_)), Some(TokenTree::Group(_))) if id == "macro_rules" => Some(4),
        (Some(TokenTree::Group(g)), _)
            if crate::parse_util::is_macro_invocation_head(prev, id, bang, g) =>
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

#[derive(Clone, Copy)]
enum BraceContext {
    NonBlock,
    Block { unit_tail: bool },
    MatchArms { arms_unit_tail: bool },
}

fn is_fat_arrow_before(tokens: &[TokenTree], idx: usize) -> bool {
    idx >= 2
        && matches!(
            (&tokens[idx - 2], &tokens[idx - 1]),
            (TokenTree::Punct(eq), TokenTree::Punct(gt))
                if eq.as_char() == '=' && gt.as_char() == '>'
        )
}

fn brace_skeleton(tokens: &[TokenTree], start: usize, end: usize) -> TokenStream {
    tokens[start..=end]
        .iter()
        .map(|tt| match tt {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                TokenTree::Group(Group::new(Delimiter::Brace, TokenStream::new()))
            }
            other => other.clone(),
        })
        .collect()
}

fn is_expr_brace_prefix(prev: Option<&TokenTree>) -> bool {
    match prev {
        Some(TokenTree::Punct(p)) => p.as_char() == '=',
        Some(TokenTree::Ident(id)) => {
            matches!(id.to_string().as_str(), "if" | "while" | "in" | "match")
        }
        _ => false,
    }
}

fn find_match_head(tokens: &[TokenTree], brace_idx: usize) -> Option<usize> {
    let mut k = brace_idx;
    while k > 0 {
        if is_fat_arrow_before(tokens, k) {
            return None;
        }
        match &tokens[k - 1] {
            TokenTree::Punct(p) if matches!(p.as_char(), ';' | ',') => return None,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                let before = k.checked_sub(2).and_then(|idx| tokens.get(idx));
                if is_expr_brace_prefix(before) {
                    k -= 1;
                } else {
                    return None;
                }
            }
            TokenTree::Ident(id) if id == "match" => {
                if syn::parse2::<syn::ExprMatch>(brace_skeleton(tokens, k - 1, brace_idx)).is_ok() {
                    return Some(k - 1);
                }
                k -= 1;
            }
            _ => k -= 1,
        }
    }
    None
}

fn is_verus_proof_block(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> Option<usize> {
    let BraceContext::Block { unit_tail } = ctx else {
        return None;
    };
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
            None => unit_tail.then_some(2),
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

fn pop_trailing_outer_attrs(out: &mut Vec<TokenTree>) {
    while let [.., TokenTree::Punct(p), TokenTree::Group(g)] = out.as_slice() {
        if p.as_char() == '#' && g.delimiter() == Delimiter::Bracket {
            out.truncate(out.len() - 2);
        } else {
            break;
        }
    }
}

fn is_unit_following_token(next: Option<&TokenTree>, enclosing_unit_tail: bool) -> bool {
    match next {
        None => enclosing_unit_tail,
        Some(TokenTree::Punct(p)) => p.as_char() == ';' || p.as_char() == '#',
        Some(TokenTree::Ident(id)) => id != "as",
        Some(TokenTree::Literal(_)) => true,
        Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
    }
}

fn find_stmt_head(tokens: &[TokenTree], brace_idx: usize) -> usize {
    let mut k = brace_idx;
    while k > 0 {
        match &tokens[k - 1] {
            TokenTree::Punct(p) if p.as_char() == ';' => break,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                let before = k.checked_sub(2).and_then(|idx| tokens.get(idx));
                if matches!(tokens.get(k), Some(TokenTree::Ident(id)) if id == "else")
                    || is_expr_brace_prefix(before)
                {
                    k -= 1;
                } else {
                    break;
                }
            }
            _ => k -= 1,
        }
    }
    while k < brace_idx {
        if let Some(attr_len) = opaque_attr_len(tokens, k) {
            k += attr_len;
            continue;
        }
        if matches!(
            (tokens.get(k), tokens.get(k + 1), tokens.get(k + 2)),
            (Some(TokenTree::Punct(q)), Some(TokenTree::Ident(_)), Some(TokenTree::Punct(c)))
                if q.as_char() == '\'' && c.as_char() == ':'
        ) {
            k += 3;
            continue;
        }
        break;
    }
    k
}

fn token_after_if_chain(tokens: &[TokenTree], brace_idx: usize) -> Option<&TokenTree> {
    let mut j = brace_idx + 1;
    while matches!(tokens.get(j), Some(TokenTree::Ident(id)) if id == "else") {
        j += 1;
        while let Some(tt) = tokens.get(j) {
            j += 1;
            if matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace) {
                break;
            }
        }
    }
    tokens.get(j)
}

fn classify_nested_brace(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> BraceContext {
    if let BraceContext::MatchArms { arms_unit_tail } = ctx {
        if is_fat_arrow_before(tokens, i) {
            return BraceContext::Block { unit_tail: arms_unit_tail };
        }
    }
    if let Some(match_idx) = find_match_head(tokens, i) {
        let arms_unit_tail = matches!(
            ctx,
            BraceContext::Block { unit_tail }
                if match_idx == find_stmt_head(tokens, i)
                    && is_unit_following_token(tokens.get(i + 1), unit_tail)
        );
        return BraceContext::MatchArms { arms_unit_tail };
    }
    let BraceContext::Block { unit_tail: enclosing_unit_tail } = ctx else {
        return BraceContext::Block { unit_tail: false };
    };
    let head = find_stmt_head(tokens, i);
    if head == i {
        return BraceContext::Block {
            unit_tail: is_unit_following_token(tokens.get(i + 1), enclosing_unit_tail),
        };
    }
    let unit_tail = match &tokens[head] {
        TokenTree::Ident(id) if id == "while" => {
            syn::parse2::<syn::ExprWhile>(brace_skeleton(tokens, head, i)).is_ok()
        }
        TokenTree::Ident(id) if id == "for" => {
            syn::parse2::<syn::ExprForLoop>(brace_skeleton(tokens, head, i)).is_ok()
        }
        TokenTree::Ident(id) if id == "loop" => {
            syn::parse2::<syn::ExprLoop>(brace_skeleton(tokens, head, i)).is_ok()
        }
        TokenTree::Ident(id) if id == "if" => {
            syn::parse2::<syn::ExprIf>(brace_skeleton(tokens, head, i)).is_ok()
                && is_unit_following_token(token_after_if_chain(tokens, i), enclosing_unit_tail)
        }
        _ => false,
    };
    BraceContext::Block { unit_tail }
}

fn strip_proof_blocks(stream: TokenStream, ctx: BraceContext) -> TokenStream {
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
        if let Some(proof_len) = is_verus_proof_block(&tokens, i, ctx) {
            pop_trailing_outer_attrs(&mut out);
            i += proof_len;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                let inner = strip_proof_blocks(g.stream(), BraceContext::NonBlock);
                let delim = if crate::parse_util::none_group_needs_parens(&inner) {
                    Delimiter::Parenthesis
                } else {
                    Delimiter::None
                };
                let mut rebuilt = Group::new(delim, inner);
                rebuilt.set_span(g.span());
                out.push(TokenTree::Group(rebuilt));
            }
            TokenTree::Group(g) => {
                let inner_ctx = if g.delimiter() == Delimiter::Brace {
                    classify_nested_brace(&tokens, i, ctx)
                } else {
                    BraceContext::NonBlock
                };
                let mut rebuilt =
                    Group::new(g.delimiter(), strip_proof_blocks(g.stream(), inner_ctx));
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

    let (ret_tokens, is_unit_ret) = if let Ok(arrow) = input.parse::<Token![->]>() {
        let ty = if let Some(named_ty) = try_parse_named_return(input) {
            named_ty
        } else {
            input.parse::<syn::Type>()?
        };
        let unit =
            matches!(crate::peel_type_wrappers(&ty), syn::Type::Tuple(t) if t.elems.is_empty());
        (quote!(#arrow #ty), unit)
    } else {
        (TokenStream::new(), true)
    };

    let where_tokens = parse_verus_where_clause(input);
    let body = consume_clauses_and_body(input)?;

    let plain_body =
        strip_proof_blocks(body.stream(), BraceContext::Block { unit_tail: is_unit_ret });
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
                        if proof {}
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
        #[allow(clippy::too_many_lines)]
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
                "spec fn ghost_pub() -> bool pub fn kept() -> bool { true }".parse().unwrap(),
                "spec fn ghost_fn() -> bool fn kept() -> bool { true }".parse().unwrap(),
                "spec fn ghost_attr() -> bool #[allow(unused)] fn kept() -> bool { true }"
                    .parse()
                    .unwrap(),
                "fn exec_semi(x: u8) requires x > 0; fn kept() -> bool { true }".parse().unwrap(),
                "fn exec_pub(x: u8) requires x > 0 pub fn kept() -> bool { true }".parse().unwrap(),
                "fn exec_fn(x: u8) requires x > 0 fn kept() -> bool { true }".parse().unwrap(),
                "fn exec_attr(x: u8) requires x > 0 #[allow(unused)] fn kept() -> bool { true }"
                    .parse()
                    .unwrap(),
                "spec fn ghost_static() -> bool static X: u8 = 1;".parse().unwrap(),
                "spec fn ghost_static_punct() -> bool + static X: u8 = 1;".parse().unwrap(),
                "spec fn ghost_impl() -> bool impl S { fn saved() -> bool { true } }"
                    .parse()
                    .unwrap(),
                "spec fn ghost_impl_punct() -> bool + impl S { fn saved() -> bool { true } }"
                    .parse()
                    .unwrap(),
                "spec fn ghost_const() -> bool const X: u8 = 1;".parse().unwrap(),
                "spec fn ghost_const_punct() -> bool + const X: u8 = 1;".parse().unwrap(),
                "spec fn ghost_union() -> bool union U { x: u8 }".parse().unwrap(),
                quote!(requires {}),
            ] {
                assert!(expand(&bad).is_err());
            }

            // Valid `fn(...)` type, `'static` lifetime, `impl Copy`, `*const u8`, and `#[trigger]`
            // inside ghost/exec clauses are NOT item boundaries; explicit `-> ()`, nested
            // unit/value blocks, `if let`/`while let`/`for`/`loop`/`match` scrutinee vs body
            // blocks, guarded match patterns, loop labels, attributed proofs, and forwarded None
            // groups preserve exact Rust semantics.
            let add_none = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(1 + 2),
            ));
            let atom_none = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(x),
            ));
            let rich = quote! {
                spec fn ghost_with_fn_ty(f: fn(u8) -> u8) -> fn(u8) -> u8 { f }
                spec fn ghost_static_ref(x: &'static u8) -> &'static u8 { x }
                spec fn ghost_impl_ret(p: *const u8) -> impl Copy { p }
                fn exec_with_trigger(f: fn(u8) -> u8) -> u8
                    requires true && (f as usize) != 0,
                    ensures forall|k: int| #[trigger] ghost_static_ref(k) == k,
                { f(1) }
                fn explicit_unit() -> () { proof {} }
                fn nested_unit_branches(c: bool, d: bool, xs: [u8; 1]) -> u8 {
                    if c { proof {} } else if (d) { proof {} } else { proof {} }
                    #[allow(unused)]
                    if c { proof {} }
                    'lbl: while c { proof {} }
                    for _ in xs { proof {} }
                    loop { proof {} break; }
                    match c {
                        true => { proof {} },
                        false => {},
                    }
                    match { proof {} } {
                        _ => { proof {} }
                    }
                    { proof {} };
                    { proof {} }
                    #[allow(unused)]
                    { proof {} }
                    { proof {} } 1;
                    { proof {} } let _ = 1;
                    { proof {} } { let _ = 2; }
                    7
                }
                fn nested_value_initializers(c: bool, p_in: proof, slot: &mut proof) -> proof {
                    if let _ = { proof {} } { proof {} }
                    while let _ = { proof {} } { break; }
                    for _ in { proof {}; [0u8] } { proof {} }
                    let _ = { proof {} };
                    let _ = ({ proof {} });
                    let _ = if c { proof {} } else { proof {} };
                    let _ = match p_in {
                        proof {} if c => 1,
                        _ if { proof { assert(true); }; c } => 2,
                        _ => if c { 3 } else { 4 },
                    };
                    let _ = match c {
                        true => match p_in {
                            proof {} => 1,
                        },
                        false => 0,
                    };
                    let _ = match c {
                        true => { proof {} },
                        false => { proof {} },
                    };
                    let p: proof = { proof {} };
                    *slot = { proof {} };
                    p
                }
                fn attr_proof_erased() -> u8 {
                    #![allow(unused)]
                    proof {};
                    let mut n = 0;
                    #[cfg(any())]
                    proof {};
                    n += 1;
                    n
                }
                fn non_attr_before_proof(c: bool) {
                    # {}
                    proof {};
                    'a + { proof {} };
                    if c { proof {} } else
                }
                fn nested_non_unit(c: bool) -> proof {
                    let _ = { proof {} } as u8;
                    if c { proof {} } else { proof {} }
                }
                fn forwarded_none_groups(x: u8) -> u8 {
                    #add_none * 2 + #atom_none
                }
            };
            let out = expand(&rich).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("fn explicit_unit () -> () { }"));
            assert!(plain.contains("if c { } else if (d) { } else { }"));
            assert!(plain.contains("'lbl : while c { }"));
            assert!(plain.contains("for _ in xs { }"));
            assert!(plain.contains("loop { break ; }"));
            assert!(plain.contains("match c { true => { } , false => { } , }"));
            assert!(plain.contains("match { proof { } } { _ => { } }"));
            assert!(plain.contains("if let _ = { proof { } } { }"));
            assert!(plain.contains("while let _ = { proof { } } { break ; }"));
            assert!(plain.contains("proof { } if c => 1"));
            assert!(plain.contains("let _ = { proof { } } ;"));
            assert!(plain.contains("let _ = ({ proof { } }) ;"));
            assert!(plain.contains("let _ = if c { proof { } } else { proof { } } ;"));
            assert!(plain.contains("let p : proof = { proof { } } ;"));
            assert!(plain.contains("* slot = { proof { } } ;"));
            assert!(plain.contains("'a + { proof { } } ;"));
            assert!(!plain.contains("cfg (any ())"));
            assert!(plain.contains("(1 + 2) * 2 + x"));
            assert!(plain.contains("let _ = { proof { } } as u8 ;"));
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
                            if proof {}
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
                    format!("spec fn {fn_name}() -> bool pub fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool #[allow(unused)] fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    format!("fn {fn_name}(x: u8) requires x > 0; fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    format!("fn {fn_name}(x: u8) requires x > 0 fn kept() -> bool {{ true }}")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool static X: u8 = 1;")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool + static X: u8 = 1;")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool impl S {{ fn saved() -> bool {{ true }} }}")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool const X: u8 = 1;")
                        .parse()
                        .unwrap(),
                    format!("spec fn {fn_name}() -> bool union U {{ x: u8 }}")
                        .parse()
                        .unwrap(),
                    quote!(requires {}),
                ] {
                    prop_assert!(expand(&bad).is_err());
                }

                let add_none = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(#bound + 1),
                ));
                let atom_none = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(x),
                ));
                let extra = quote! {
                    spec fn ghost_fn_ty(f: fn(u8) -> u8) -> fn(u8) -> u8 { f }
                    spec fn ghost_static_ref(x: &'static u8) -> &'static u8 { x }
                    spec fn ghost_impl_ret(p: *const u8) -> impl Copy { p }
                    fn exec_fn_ty(f: fn(u8) -> u8) -> u8
                        requires true,
                        ensures forall|k: int| #[trigger] ghost_static_ref(k) == k,
                    { f(1) }
                    fn explicit_unit() -> () { proof {} }
                    fn nested_unit_branches(c: bool, d: bool, xs: [u8; 1]) -> u8 {
                        if c { proof {} } else if (d) { proof {} } else { proof {} }
                        #[allow(unused)]
                        if c { proof {} }
                        'lbl: while c { proof {} }
                        for _ in xs { proof {} }
                        loop { proof {} break; }
                        match c {
                            true => { proof {} },
                            false => {},
                        }
                        match { proof {} } {
                            _ => { proof {} }
                        }
                        { proof {} };
                        { proof {} }
                        #[allow(unused)]
                        { proof {} }
                        { proof {} } 1;
                        { proof {} } let _ = 1;
                        { proof {} } { let _ = 2; }
                        7
                    }
                    fn nested_value_initializers(c: bool, p_in: proof, slot: &mut proof) -> proof {
                        if let _ = { proof {} } { proof {} }
                        while let _ = { proof {} } { break; }
                        for _ in { proof {}; [0u8] } { proof {} }
                        let _ = { proof {} };
                        let _ = ({ proof {} });
                        let _ = if c { proof {} } else { proof {} };
                        let _ = match p_in {
                            proof {} if c => 1,
                            _ if { proof { assert(true); }; c } => 2,
                            _ => if c { 3 } else { 4 },
                        };
                        let _ = match c {
                            true => match p_in {
                                proof {} => 1,
                            },
                            false => 0,
                        };
                        let _ = match c {
                            true => { proof {} },
                            false => { proof {} },
                        };
                        let p: proof = { proof {} };
                        *slot = { proof {} };
                        p
                    }
                    fn attr_proof_erased() -> u8 {
                        #![allow(unused)]
                        proof {};
                        let mut n = 0;
                        #[cfg(any())]
                        proof {};
                        n += 1;
                        n
                    }
                    fn non_attr_before_proof(c: bool) {
                        # {}
                        proof {};
                        'a + { proof {} };
                        if c { proof {} } else
                    }
                    fn nested_non_unit(c: bool) -> proof {
                        let _ = { proof {} } as u8;
                        if c { proof {} } else { proof {} }
                    }
                    fn fwd_none(x: u64) -> u64 {
                        #add_none * 2 + #atom_none
                    }
                };
                let extra_out = expand(&extra).unwrap().to_string();
                let (extra_plain, _) =
                    extra_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected_fwd = format!("({bound}u64 + 1) * 2 + x");
                let needle_unit = "fn explicit_unit () -> () { }";
                let needle_branch = "if c { } else if (d) { } else { }";
                let needle_loop = "'lbl : while c { }";
                let needle_if_let = "if let _ = { proof { } } { }";
                let needle_while_let = "while let _ = { proof { } } { break ; }";
                let needle_match_unit = "match c { true => { } , false => { } , }";
                let needle_match_guard = "proof { } if c => 1";
                let needle_init = "let _ = { proof { } } ;";
                let needle_assign = "* slot = { proof { } } ;";
                let needle_quote = "'a + { proof { } } ;";
                let needle_cast = "let _ = { proof { } } as u8 ;";
                prop_assert!(extra_plain.contains(needle_unit));
                prop_assert!(extra_plain.contains(needle_branch));
                prop_assert!(extra_plain.contains(needle_loop));
                prop_assert!(extra_plain.contains(needle_if_let));
                prop_assert!(extra_plain.contains(needle_while_let));
                prop_assert!(extra_plain.contains(needle_match_unit));
                prop_assert!(extra_plain.contains(needle_match_guard));
                prop_assert!(extra_plain.contains(needle_init));
                prop_assert!(extra_plain.contains(needle_assign));
                prop_assert!(extra_plain.contains(needle_quote));
                prop_assert!(!extra_plain.contains("cfg (any ())"));
                prop_assert!(extra_plain.contains(&expected_fwd));
                prop_assert!(extra_plain.contains(needle_cast));
            }
        }
    }
}
