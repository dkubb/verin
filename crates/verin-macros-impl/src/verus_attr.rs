//! Implementation of `verin::verus! { ... }`.
//!
//! Under ordinary `cargo` (`#[cfg(not(verus_keep_ghost))]`), parses one or more
//! Verus-annotated `fn`, `impl`, `struct`, `enum`, `const`, or `ghost struct`
//! items using `syn`'s Rust item/type/`where` grammar, stripping specification
//! clauses (`requires`, `ensures`, `returns`, `default_ensures`, `decreases`,
//! `recommends`, `opens_invariants`, `no_unwind`), loop clauses (`invariant`,
//! `invariant_except_break`, `invariant_ensures`, `ensures`, `decreases`),
//! named return bindings (`-> (out: T)`), ghost (`spec`/`proof`/`ghost`/`tracked`)
//! items, `#[verifier::...]` attributes, standalone Verus
//! `proof { ... }` statements, and `let ghost`, `let tracked`, `assert(...)`,
//! `assert forall`, `assume(...)`, `reveal(...)`, `reveal_with_fuel(...)`,
//! `hide(...)`, and `broadcast use` statements while preserving all Rust attributes,
//! macro definitions/invocations, type signatures, `where` bounds, and Rust struct
//! patterns named `proof`. Use `r#proof {}` for an empty struct literal.
//! `ghost` and `tracked` field modifiers on exec `struct` / `enum` definitions are
//! rejected with a compile error; use `Ghost<T>` / `Tracked<T>` fields or a
//! `ghost struct` / `ghost enum` instead. Verus `matches`, `&&&`, and `|||`
//! operators in exec code are likewise rejected with a compile error pointing
//! to `core::matches!(...)`, `&&`, and `||`.
//!
//! Under `cargo verus verify` (`#[cfg(verus_keep_ghost)]`), forwards the token
//! stream to `::verin::__private::verus! { ... }`, attaching `#[doc(hidden)]`
//! to top-level `pub enum` items on the Verus branch so Verus-synthesized
//! `is_*`/`arrow_*` helpers stay clean under `#![deny(missing_docs)]` and
//! `#![forbid(missing_docs)]` while plain builds still check and document them.

use proc_macro2::{Delimiter, Group, Punct, Spacing, Span, TokenStream, TokenTree};
use quote::quote;
use syn::Token;
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::parse::discouraged::Speculative;
use syn::spanned::Spanned;

const PREFIX_WINDOW_START: usize = 16;
const PREFIX_LOOKAHEAD_MARGIN: usize = 4;

#[cfg(test)]
std::thread_local! {
    static WORK_TOKENS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
fn record_work(tokens: usize) {
    WORK_TOKENS.with(|c| c.set(c.get().saturating_add(tokens)));
}

#[cfg(not(test))]
#[inline]
fn record_work(_tokens: usize) {}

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

fn is_verus_loop_clause(ident: &str) -> bool {
    matches!(
        ident,
        "invariant" | "invariant_except_break" | "invariant_ensures" | "ensures" | "decreases"
    )
}

fn is_verifier_path(path: &syn::Path) -> bool {
    path.segments.first().is_some_and(|seg| crate::unraw_ident(&seg.ident) == "verifier")
}

fn is_cfg_attr_path(path: &syn::Path) -> bool {
    crate::parse_util::classify_builtin_attr(path) == crate::parse_util::BuiltinAttr::CfgAttr
}

fn split_top_level_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let mut parts = Vec::new();
    let mut cur = TokenStream::new();
    for tt in tokens {
        if matches!(&tt, TokenTree::Punct(p) if p.as_char() == ',') {
            parts.push(cur);
            cur = TokenStream::new();
        } else {
            cur.extend(core::iter::once(tt));
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

enum FilteredMeta {
    Drop,
    Unchanged,
    Rewritten(TokenStream),
}

fn filter_cfg_attr_list(list: &syn::MetaList) -> FilteredMeta {
    let parts = split_top_level_commas(list.tokens.clone());
    let Some((cond, rest)) = parts.split_first() else {
        return FilteredMeta::Unchanged;
    };
    let mut changed = false;
    let mut kept = Vec::new();
    for part in rest {
        match filter_plain_meta_tokens(part.clone()) {
            FilteredMeta::Drop => changed = true,
            FilteredMeta::Unchanged => kept.push(part.clone()),
            FilteredMeta::Rewritten(rewritten) => {
                changed = true;
                kept.push(rewritten);
            }
        }
    }
    if !changed {
        return FilteredMeta::Unchanged;
    }
    if kept.is_empty() {
        return FilteredMeta::Drop;
    }
    FilteredMeta::Rewritten(quote!(#cond, #(#kept),*))
}

fn filter_plain_meta_tokens(raw: TokenStream) -> FilteredMeta {
    let Ok(meta) = syn::parse2::<syn::Meta>(raw) else {
        return FilteredMeta::Unchanged;
    };
    if is_verifier_path(meta.path()) {
        return FilteredMeta::Drop;
    }
    if is_cfg_attr_path(meta.path())
        && let syn::Meta::List(list) = &meta
    {
        return match filter_cfg_attr_list(list) {
            FilteredMeta::Drop => FilteredMeta::Drop,
            FilteredMeta::Unchanged => FilteredMeta::Unchanged,
            FilteredMeta::Rewritten(tokens) => {
                let rebuilt = syn::MetaList {
                    path: list.path.clone(),
                    delimiter: list.delimiter.clone(),
                    tokens,
                };
                FilteredMeta::Rewritten(quote!(#rebuilt))
            }
        };
    }
    FilteredMeta::Unchanged
}

fn filter_plain_attr(attr: &syn::Attribute) -> Option<syn::Attribute> {
    let path = attr.path();
    if is_verifier_path(path) {
        return None;
    }
    if is_cfg_attr_path(path)
        && let syn::Meta::List(list) = &attr.meta
    {
        return match filter_cfg_attr_list(list) {
            FilteredMeta::Drop => None,
            FilteredMeta::Unchanged => Some(attr.clone()),
            FilteredMeta::Rewritten(tokens) => {
                let mut rebuilt = attr.clone();
                rebuilt.meta = syn::Meta::List(syn::MetaList {
                    path: list.path.clone(),
                    delimiter: list.delimiter.clone(),
                    tokens,
                });
                Some(rebuilt)
            }
        };
    }
    Some(attr.clone())
}

fn filter_plain_attrs(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    attrs.iter().filter_map(filter_plain_attr).collect()
}

fn unwrap_brace_group(tt: &TokenTree) -> Option<Group> {
    match tt {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g.clone()),
        TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
            let mut iter = g.stream().into_iter();
            match (iter.next(), iter.next()) {
                (Some(inner), None) => unwrap_brace_group(&inner),
                _ => None,
            }
        }
        _ => None,
    }
}

fn try_parse_brace_group(input: ParseStream<'_>) -> Option<Group> {
    let fork = input.fork();
    let tt: TokenTree = fork.parse().ok()?;
    let body = unwrap_brace_group(&tt)?;
    input.advance_to(&fork);
    Some(body)
}

fn is_verus_clause_peek(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<syn::Ident>().is_ok_and(|id| is_verus_clause(&id.to_string()))
}

fn is_associated_macro_item(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<syn::ImplItemMacro>().is_ok() && try_parse_brace_group(&fork).is_none()
}

fn is_clause_continuation_peek(input: ParseStream<'_>) -> bool {
    if try_parse_brace_group(&input.fork()).is_some() {
        return true;
    }
    let fork = input.fork();
    match fork.parse::<TokenTree>() {
        Ok(TokenTree::Punct(p)) => matches!(
            p.as_char(),
            ',' | '=' | '&' | '|' | '!' | '<' | '>' | '+' | '-' | '.' | '*' | '/' | '%' | '@' | '^'
        ),
        // Postfix index or call continuation; no Rust item begins with `[` or `(`.
        Ok(TokenTree::Group(g)) => {
            matches!(g.delimiter(), Delimiter::Bracket | Delimiter::Parenthesis)
        }
        Ok(TokenTree::Ident(id)) => {
            let s = id.to_string();
            // Do not mistake an associated macro item (e.g. `has! { .. }`, `ensures! { .. }`)
            // for a clause operator or a following Verus clause.
            (matches!(
                s.as_str(),
                "else" | "as" | "matches" | "is" | "isnt" | "has" | "hasnt" | "when" | "via"
            ) || is_verus_clause(&s))
                && !is_associated_macro_item(input)
        }
        _ => false,
    }
}

fn is_single_colon_at(tokens: &[TokenTree], idx: usize) -> bool {
    let Some(TokenTree::Punct(p1)) = tokens.get(idx) else {
        return false;
    };
    if p1.as_char() != ':' {
        return false;
    }
    !(p1.spacing() == Spacing::Joint
        && matches!(tokens.get(idx + 1), Some(TokenTree::Punct(p2)) if p2.as_char() == ':'))
}

fn rewrite_single_spec_fn_param(param: &[TokenTree]) -> TokenStream {
    let ty_tokens =
        if matches!(param.first(), Some(TokenTree::Ident(_))) && is_single_colon_at(param, 1) {
            &param[2..]
        } else {
            param
        };
    strip_proof_blocks(ty_tokens.iter().cloned().collect(), BraceContext::Type)
}

fn rewrite_spec_fn_params(stream: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut param_tys = Vec::new();
    let mut start = 0;
    let mut angle_depth: usize = 0;
    let mut prev_dash = false;
    for (idx, tt) in tokens.iter().enumerate() {
        match tt {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                angle_depth += 1;
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !prev_dash {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '-' => {
                prev_dash = true;
            }
            TokenTree::Punct(p) if p.as_char() == ',' && angle_depth == 0 => {
                prev_dash = false;
                param_tys.push(rewrite_single_spec_fn_param(&tokens[start..idx]));
                start = idx + 1;
            }
            _ => {
                prev_dash = false;
            }
        }
    }
    if start < tokens.len() {
        param_tys.push(rewrite_single_spec_fn_param(&tokens[start..]));
    }
    quote!((#(#param_tys ,)*))
}

fn rewrite_spec_fn_type(
    tokens: &[TokenTree],
    start: usize,
    require_arrow: bool,
) -> Option<(TokenStream, usize)> {
    let TokenTree::Ident(id) = &tokens[start] else {
        return None;
    };
    if id != "spec_fn" {
        return None;
    }
    if let Some(prev_idx) = start.checked_sub(1) {
        let prev = &tokens[prev_idx];
        let is_path_sep = matches!(
            (prev_idx.checked_sub(1).and_then(|k| tokens.get(k)), prev),
            (Some(TokenTree::Punct(p1)), TokenTree::Punct(p2))
                if p1.as_char() == ':' && p2.as_char() == ':'
        );
        if is_word(Some(prev), "fn")
            || matches!(prev, TokenTree::Punct(p) if p.as_char() == '.')
            || is_path_sep
        {
            return None;
        }
    }
    let Some(TokenTree::Group(paren)) = tokens.get(start + 1) else {
        return None;
    };
    if paren.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let has_arrow = matches!(
        (tokens.get(start + 2), tokens.get(start + 3)),
        (Some(TokenTree::Punct(dash)), Some(TokenTree::Punct(gt)))
            if dash.as_char() == '-' && dash.spacing() == Spacing::Joint && gt.as_char() == '>'
    );
    let span = id.span();
    if !has_arrow {
        if require_arrow || is_single_colon_at(tokens, start + 2) {
            return None;
        }
        let args = rewrite_spec_fn_params(paren.stream());
        return Some((
            quote::quote_spanned!(span => ::verin::__private::FnSpec<#args, ()>),
            start + 2,
        ));
    }
    let ret_start = start + 4;
    let limit = tokens[ret_start..]
        .iter()
        .position(|t| is_semi(Some(t)))
        .map_or(tokens.len(), |pos| ret_start + pos);
    let ret_end = prefix_end(&tokens[..limit], ret_start, consume_verus_spec_type)?;
    let ret_ty = strip_proof_blocks(
        tokens[ret_start..ret_end].iter().cloned().collect(),
        BraceContext::Type,
    );
    let args = rewrite_spec_fn_params(paren.stream());
    Some((quote::quote_spanned!(span => ::verin::__private::FnSpec<#args, #ret_ty>), ret_end))
}

fn sanitize_type_brace_prefix(
    input: ParseStream<'_>,
    stop_at_top_brace: bool,
) -> (TokenStream, Vec<usize>) {
    let fork = input.fork();
    let mut raw = Vec::new();
    let mut angle_depth: usize = 0;
    let mut prev_dash = false;
    let mut prev_bang = false;
    while !(stop_at_top_brace && angle_depth == 0 && !prev_bang && fork.peek(syn::token::Brace)) {
        let Ok(tt) = fork.parse::<TokenTree>() else {
            break;
        };
        let is_semi = matches!(&tt, TokenTree::Punct(p) if p.as_char() == ';');
        prev_bang = matches!(&tt, TokenTree::Punct(p) if p.as_char() == '!');
        match &tt {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                angle_depth += 1;
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !prev_dash {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '-' => {
                prev_dash = true;
            }
            _ => {
                prev_dash = false;
            }
        }
        raw.push(tt);
        if is_semi {
            break;
        }
    }

    let mut sanitized = Vec::with_capacity(raw.len());
    let mut orig_offsets = Vec::with_capacity(raw.len() + 1);
    let mut prev_bang = false;
    let mut i = 0;
    while i < raw.len() {
        let was_bang = prev_bang;
        prev_bang = matches!(&raw[i], TokenTree::Punct(p) if p.as_char() == '!');
        if !was_bang && let Some((rewritten, next)) = rewrite_spec_fn_type(&raw, i, false) {
            for tt in rewritten {
                orig_offsets.push(i);
                sanitized.push(tt);
            }
            prev_bang = false;
            i = next;
            continue;
        }
        match &raw[i] {
            TokenTree::Group(g) if !was_bang => {
                let (inner, inner_erased) = match g.delimiter() {
                    Delimiter::Bracket => (strip_type_bracket_group(g.stream()), false),
                    Delimiter::Brace => strip_proof_blocks_inner(g.stream(), BraceContext::Block),
                    _ => (strip_proof_blocks(g.stream(), BraceContext::Type), false),
                };
                let mut rebuilt = Group::new(g.delimiter(), inner);
                rebuilt.set_span(if inner_erased { Span::mixed_site() } else { g.span() });
                orig_offsets.push(i);
                sanitized.push(TokenTree::Group(rebuilt));
            }
            other => {
                orig_offsets.push(i);
                sanitized.push(other.clone());
            }
        }
        i += 1;
    }
    orig_offsets.push(raw.len());
    (sanitized.into_iter().collect(), orig_offsets)
}

fn parse_with_stripped_type_braces<T: syn::parse::Parse>(
    input: ParseStream<'_>,
    stop_at_top_brace: bool,
) -> syn::Result<T> {
    let (stream, orig_offsets) = sanitize_type_brace_prefix(input, stop_at_top_brace);
    let emitted_len = orig_offsets.len() - 1;
    let (val, leftover) = syn::parse::Parser::parse2(
        |s: ParseStream<'_>| -> syn::Result<(T, usize)> {
            let val: T = s.parse()?;
            let rem = s.parse::<TokenStream>().unwrap_or_default();
            Ok((val, rem.into_iter().count()))
        },
        stream,
    )?;
    let raw_consumed = orig_offsets[emitted_len - leftover];
    for _ in 0..raw_consumed {
        drop(input.parse::<TokenTree>());
    }
    Ok(val)
}

fn try_parse_named_return(input: ParseStream<'_>) -> Option<syn::Type> {
    let fork = input.fork();
    let group: Group = fork.parse().ok()?;
    if group.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    let stripped = strip_proof_blocks(group.stream(), BraceContext::Type);
    let ty = syn::parse::Parser::parse2(
        |inner: ParseStream<'_>| -> syn::Result<syn::Type> {
            syn::Pat::parse_single(inner)?;
            let _colon: Token![:] = inner.parse()?;
            let ty: syn::Type = inner.parse()?;
            if !inner.is_empty() {
                return Err(inner.error("trailing tokens"));
            }
            Ok(ty)
        },
        stripped,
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
        let Ok(pred) = parse_with_stripped_type_braces::<syn::WherePredicate>(&fork, true) else {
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

fn consume_balanced_angles(input: ParseStream<'_>) -> syn::Result<()> {
    let _: Token![<] = input.parse()?;
    let mut depth: usize = 1;
    let mut prev_dash = false;
    let mut prev = None;
    while depth > 0 {
        let tt: TokenTree = input.parse()?;
        // Stop before a `;` or a following item boundary so a later `>` cannot
        // close these angles. `extern`, `impl`, and `use<..>` may appear inside
        // types and therefore do not indicate an item boundary.
        let allowed_in_type = matches!(
            &tt,
            TokenTree::Ident(id)
                if id == "extern" || id == "impl" || (id == "use" && input.peek(Token![<]))
        );
        if !allowed_in_type && is_unexpected_item_boundary(prev.as_ref(), &tt, input) {
            return Err(syn::Error::new(tt.span(), "expected `>` before this token"));
        }
        prev = Some(tt.clone());
        match tt {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                depth += 1;
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !prev_dash {
                    depth -= 1;
                }
                prev_dash = false;
            }
            TokenTree::Punct(p) if p.as_char() == '-' => {
                prev_dash = true;
            }
            _ => {
                prev_dash = false;
            }
        }
    }
    Ok(())
}

fn try_parse_keyword(input: ParseStream<'_>, kw: &str) -> Option<syn::Ident> {
    let fork = input.fork();
    let ident = fork.call(syn::Ident::parse_any).ok()?;
    if ident == kw {
        input.advance_to(&fork);
        Some(ident)
    } else {
        None
    }
}

fn try_parse_path_keyword(input: ParseStream<'_>) -> Option<syn::Ident> {
    let fork = input.fork();
    let ident = fork.call(syn::Ident::parse_any).ok()?;
    if matches!(ident.to_string().as_str(), "Self" | "self" | "super" | "crate") {
        input.advance_to(&fork);
        Some(ident)
    } else {
        None
    }
}

fn peek_turbofish_angles(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<Token![::]>().is_ok() && fork.peek(Token![<])
}

fn consume_verus_spec_path(input: ParseStream<'_>) -> syn::Result<()> {
    if input.peek(Token![<]) {
        consume_balanced_angles(input)?;
        let _: Token![::] = input.parse()?;
    } else {
        drop(input.parse::<Token![::]>());
    }
    loop {
        let seg = if let Ok(id) = input.parse::<syn::Ident>() {
            id
        } else if let Some(kw) = try_parse_path_keyword(input) {
            kw
        } else {
            return Err(input.error("expected identifier or path keyword in specification type"));
        };
        // Only `!` followed by a group forms a macro invocation; `x as int != y` is a comparison.
        let mac = input.fork();
        if mac.parse::<Token![!]>().is_ok() && mac.parse::<Group>().is_ok() {
            input.advance_to(&mac);
            return Ok(());
        }
        // In `x as int <= y`, `<` starts the operator rather than generic arguments.
        if input.peek(Token![<]) && !input.peek(Token![<=]) {
            consume_balanced_angles(input)?;
        } else if peek_turbofish_angles(input) {
            drop(input.parse::<Token![::]>());
            consume_balanced_angles(input)?;
        }
        if seg == "proof_fn" && input.peek(syn::token::Bracket) {
            drop(input.parse::<Group>());
        }
        if input.peek(syn::token::Paren)
            && matches!(
                seg.to_string().as_str(),
                "spec_fn" | "FnSpec" | "proof_fn" | "Fn" | "FnMut" | "FnOnce"
            )
        {
            // After any other name (e.g. `x as int (y)`), parentheses are not part of the type.
            drop(input.parse::<Group>());
            if input.parse::<Token![->]>().is_ok() {
                drop(try_parse_keyword(input, "tracked"));
                consume_verus_spec_type(input)?;
            }
        } else if seg == "spec_fn" {
            return Err(syn::Error::new(seg.span(), "expected `(...)` after `spec_fn`"));
        }
        if input.parse::<Token![::]>().is_err() {
            return Ok(());
        }
    }
}

fn consume_verus_spec_type(input: ParseStream<'_>) -> syn::Result<()> {
    let group_fork = input.fork();
    if let Ok(TokenTree::Group(group)) = group_fork.parse::<TokenTree>()
        && group.delimiter() == Delimiter::None
    {
        input.advance_to(&group_fork);
        return syn::parse::Parser::parse2(
            |inner: ParseStream<'_>| {
                consume_verus_spec_type(inner)?;
                if !inner.is_empty() {
                    return Err(syn::Error::new(
                        inner.span(),
                        "unexpected trailing tokens in specification type",
                    ));
                }
                Ok(())
            },
            group.stream(),
        );
    }
    let mut is_trait_type = false;
    loop {
        if input.parse::<Token![&&]>().is_ok() || input.parse::<Token![&]>().is_ok() {
            drop(input.parse::<syn::Lifetime>());
            drop(input.parse::<Token![mut]>());
            return consume_verus_spec_type(input);
        } else if input.parse::<Token![*]>().is_ok() {
            if input.parse::<Token![const]>().is_err() {
                let _: Token![mut] = input.parse()?;
            }
            return consume_verus_spec_type(input);
        } else if input.parse::<Token![for]>().is_ok() {
            consume_balanced_angles(input)?;
        } else if input.parse::<Token![dyn]>().is_ok() || input.parse::<Token![impl]>().is_ok() {
            is_trait_type = true;
        } else if try_parse_keyword(input, "unsafe").is_some() {
            // Bare fn pointer safety prefix.
        } else if input.parse::<Token![extern]>().is_ok() {
            let abi_fork = input.fork();
            if abi_fork.parse::<syn::LitStr>().is_ok() {
                input.advance_to(&abi_fork);
            }
        } else {
            break;
        }
    }

    if input.peek(syn::token::Paren) || input.peek(syn::token::Bracket) {
        drop(input.parse::<Group>());
    } else if input.parse::<Token![!]>().is_ok() || input.parse::<Token![_]>().is_ok() {
        // Never type or inferred type.
    } else if input.parse::<Token![fn]>().is_ok() {
        let group: Group = input.parse()?;
        if group.delimiter() != Delimiter::Parenthesis {
            return Err(syn::Error::new(
                group.span(),
                "expected parameter list `(...)` in `fn` type",
            ));
        }
        if input.parse::<Token![->]>().is_ok() {
            consume_verus_spec_type(input)?;
        }
    } else {
        consume_verus_spec_path(input)?;
    }

    if is_trait_type {
        while input.parse::<Token![+]>().is_ok() {
            if input.parse::<syn::Lifetime>().is_ok() {
                continue;
            }
            consume_verus_spec_type(input)?;
        }
    }
    Ok(())
}

/// Consume the optional `(checked)` qualifier after `spec`.
fn consume_checked(input: ParseStream<'_>) {
    let fork = input.fork();
    if fork.parse::<Group>().is_ok_and(|group| {
        group.delimiter() == Delimiter::Parenthesis && group.stream().to_string() == "checked"
    }) {
        input.advance_to(&fork);
    }
}

fn is_verus_item_starter_after_modifier(modifier: &str, input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    if modifier == "open" && fork.peek(syn::token::Paren) {
        drop(fork.parse::<Group>());
    }
    if modifier == "spec" {
        consume_checked(&fork);
    }
    let Ok(next) = fork.call(syn::Ident::parse_any) else {
        return false;
    };
    let s = next.to_string();
    if modifier == "broadcast" && matches!(s.as_str(), "group" | "use") {
        return true;
    }
    matches!(
        s.as_str(),
        "fn" | "const"
            | "struct"
            | "enum"
            | "trait"
            | "type"
            | "unsafe"
            | "extern"
            | "async"
            | "default"
            | "spec"
            | "proof"
            | "exec"
            | "open"
            | "closed"
            | "broadcast"
            | "uninterp"
            | "ghost"
            | "tracked"
    )
}

fn is_const_item_or_fn_after_const(input: ParseStream<'_>) -> bool {
    if is_const_fn_modifier_peek(input) {
        return true;
    }
    let fork = input.fork();
    let has_name = fork.parse::<Token![_]>().is_ok() || fork.call(syn::Ident::parse_any).is_ok();
    has_name && fork.peek(Token![:])
}

fn is_union_item_after_union(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    let Ok(name) = fork.parse::<syn::Ident>() else {
        return false;
    };
    !is_verus_clause(&name.to_string())
        && (fork.peek(Token![<]) || fork.peek(Token![where]) || fork.peek(syn::token::Brace))
}

fn is_unexpected_item_boundary(
    prev: Option<&TokenTree>,
    tt: &TokenTree,
    input: ParseStream<'_>,
) -> bool {
    match tt {
        TokenTree::Punct(p) => p.as_char() == ';',
        TokenTree::Ident(id) => {
            let s = id.to_string();
            match s.as_str() {
                "pub" | "struct" | "enum" | "trait" | "mod" | "type" | "use" | "extern"
                | "impl" => true,
                "spec" | "proof" | "exec" | "open" | "closed" | "broadcast" | "uninterp" => {
                    !matches!(prev, Some(TokenTree::Punct(p)) if matches!(p.as_char(), '.' | ':'))
                        && is_verus_item_starter_after_modifier(&s, input)
                }
                "union" => {
                    !matches!(prev, Some(TokenTree::Punct(p)) if matches!(p.as_char(), '.' | ':'))
                        && is_union_item_after_union(input)
                }
                "fn" => input.fork().parse::<syn::Ident>().is_ok(),
                "const" => {
                    !matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '*')
                        && is_const_item_or_fn_after_const(input)
                }
                "static" => !matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '\''),
                _ => false,
            }
        }
        _ => false,
    }
}

fn consume_optional_by_prover(input: ParseStream<'_>) {
    let fork = input.fork();
    if fork.parse::<syn::Ident>().is_ok_and(|id| id == "by")
        && fork.parse::<Group>().is_ok_and(|g| g.delimiter() == Delimiter::Parenthesis)
    {
        input.advance_to(&fork);
    }
}

fn consume_optional_return_mode(input: ParseStream<'_>) {
    let fork = input.fork();
    if fork.parse::<syn::Ident>().is_ok_and(|id| id == "tracked" || id == "ghost")
        && !is_verus_clause_peek(&fork)
        && !fork.peek(Token![where])
        && consume_verus_spec_type(&fork.fork()).is_ok()
    {
        input.advance_to(&fork);
    }
}

fn is_fn_clause_token(token: &TokenTree) -> bool {
    matches!(
        token,
        TokenTree::Ident(id)
            if is_verus_clause(&id.to_string()) || matches!(id.to_string().as_str(), "when" | "via")
    )
}

/// Locate the body brace `{ ... }` of a nested contracted function or closure
/// by scanning its Verus signature clauses forward using the
/// `verus_syn::SignatureSpec` grammar instead of inspecting tokens after the body.
fn nested_fn_body_index(
    tokens: &[TokenTree],
    allow_braced_clauses: bool,
) -> Option<(usize, Group)> {
    let is_comma =
        |t: Option<&TokenTree>| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == ',');
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some(body) = unwrap_brace_group(token) {
            return Some((i, body));
        }
        let TokenTree::Ident(id) = token else {
            return None;
        };
        let kw = id.to_string();
        match kw.as_str() {
            "no_unwind" => {
                i += 1;
                if is_word(tokens.get(i), "when") {
                    i = spec_expr_end(tokens, i + 1, ExprPart::FnClause)?;
                }
            }
            "opens_invariants" => {
                i += 1;
                if is_word(tokens.get(i), "none") {
                    i += 1;
                } else if is_word(tokens.get(i), "any") {
                    i += 1;
                    if matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == '/') {
                        i = spec_expr_end(tokens, i + 1, ExprPart::FnClause)?;
                    }
                } else {
                    i = spec_expr_end(tokens, i, ExprPart::FnClause)?;
                }
                if is_comma(tokens.get(i)) {
                    i += 1;
                }
            }
            "requires" | "recommends" | "ensures" | "default_ensures" | "returns" | "decreases" => {
                i += 1;
                loop {
                    if tokens.get(i).is_none_or(|t| {
                        is_comma(Some(t))
                            || (is_fn_clause_token(t)
                                && !is_word(Some(t), "requires")
                                && !is_word(Some(t), "recommends"))
                    }) {
                        break;
                    }
                    if unwrap_brace_group(&tokens[i]).is_some() {
                        if allow_braced_clauses && is_comma(tokens.get(i + 1)) {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i = spec_expr_end(tokens, i, ExprPart::FnClause)?;
                    if is_comma(tokens.get(i)) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                if kw == "decreases" && is_word(tokens.get(i), "when") {
                    i = spec_expr_end(tokens, i + 1, ExprPart::FnClause)?;
                }
                if matches!(kw.as_str(), "decreases" | "recommends")
                    && is_word(tokens.get(i), "via")
                {
                    i = spec_expr_end(tokens, i + 1, ExprPart::FnClause)?;
                }
            }
            _ => return None,
        }
    }
    None
}

fn consume_nested_clauses_and_body(input: ParseStream<'_>) -> syn::Result<Group> {
    if let Some(body) = try_parse_brace_group(input) {
        return Ok(body);
    }
    if !is_verus_clause_peek(input) {
        return Err(syn::Error::new(
            input.span(),
            "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
        ));
    }
    let tokens: Vec<TokenTree> =
        input.fork().parse::<TokenStream>().unwrap_or_default().into_iter().collect();
    let Some((body_idx, body)) = nested_fn_body_index(&tokens, true) else {
        return Err(syn::Error::new(
            input.span(),
            "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
        ));
    };
    for _ in 0..=body_idx {
        drop(input.parse::<TokenTree>());
    }
    Ok(body)
}

fn consume_ghost_remainder(
    input: ParseStream<'_>,
    allow_semi: bool,
    nested: bool,
) -> syn::Result<()> {
    if input.parse::<Token![->]>().is_ok() {
        consume_optional_return_mode(input);
        consume_verus_spec_type(input)?;
    }
    drop(parse_verus_where_clause(input));
    consume_optional_by_prover(input);
    if allow_semi && input.parse::<Token![;]>().is_ok() {
        return Ok(());
    }
    if !allow_semi && nested {
        return consume_nested_clauses_and_body(input).map(|_| ());
    }
    if !allow_semi && try_parse_brace_group(input).is_some() {
        return Ok(());
    }
    if !is_verus_clause_peek(input) {
        return Err(syn::Error::new(
            input.span(),
            "`verin::verus!` requires a `{ ... }` body on ghost functions before any `;` or subsequent item",
        ));
    }
    let mut prev: Option<TokenTree> = None;
    while let Ok(tt) = input.parse::<TokenTree>() {
        if allow_semi && matches!(&tt, TokenTree::Punct(p) if p.as_char() == ';') {
            return Ok(());
        }
        if is_unexpected_item_boundary(prev.as_ref(), &tt, input) {
            return Err(syn::Error::new(
                tt.span(),
                "`verin::verus!` requires a `{ ... }` body on ghost functions before any `;` or subsequent item",
            ));
        }
        if !allow_semi && unwrap_brace_group(&tt).is_some() && !is_clause_continuation_peek(input) {
            return Ok(());
        }
        prev = Some(tt);
    }
    Err(syn::Error::new(
        input.span(),
        "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
    ))
}

fn consume_clauses_and_body(input: ParseStream<'_>, nested: bool) -> syn::Result<Group> {
    if nested {
        return consume_nested_clauses_and_body(input);
    }
    if let Some(body) = try_parse_brace_group(input) {
        return Ok(body);
    }
    if !is_verus_clause_peek(input) {
        return Err(syn::Error::new(
            input.span(),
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
        if let Some(body) = unwrap_brace_group(&tt)
            && !is_clause_continuation_peek(input)
        {
            return Ok(body);
        }
        prev = Some(tt);
    }
    Err(syn::Error::new(
        input.span(),
        "`verin::verus!` encountered trailing tokens without a function body `{ ... }`",
    ))
}

fn opaque_attr_len(tokens: &[TokenTree], i: usize) -> Option<(usize, Option<TokenStream>)> {
    let TokenTree::Punct(hash) = &tokens[i] else {
        return None;
    };
    if hash.as_char() != '#' {
        return None;
    }
    let (len, is_inner, group) = match (tokens.get(i + 1), tokens.get(i + 2)) {
        (Some(TokenTree::Group(g)), _) if g.delimiter() == Delimiter::Bracket => (2, false, g),
        (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g)))
            if bang.as_char() == '!' && g.delimiter() == Delimiter::Bracket =>
        {
            (3, true, g)
        }
        _ => return None,
    };
    let filtered = match filter_plain_meta_tokens(group.stream()) {
        FilteredMeta::Drop => None,
        FilteredMeta::Unchanged => Some(tokens[i..i + len].iter().cloned().collect()),
        FilteredMeta::Rewritten(kept) => {
            let bracket = spanned_group(Delimiter::Bracket, kept, group.span());
            let mut ts = TokenStream::new();
            ts.extend(core::iter::once(tokens[i].clone()));
            if is_inner {
                ts.extend(core::iter::once(tokens[i + 1].clone()));
            }
            ts.extend(core::iter::once(TokenTree::Group(bracket)));
            Some(ts)
        }
    };
    Some((len, filtered))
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceContext {
    NonBlock,
    Match,
    Pattern,
    Type,
    Block,
}

fn is_fat_arrow_before(tokens: &[TokenTree], idx: usize) -> bool {
    idx >= 2
        && matches!(
            (&tokens[idx - 2], &tokens[idx - 1]),
            (TokenTree::Punct(eq), TokenTree::Punct(gt))
                if eq.as_char() == '=' && gt.as_char() == '>'
        )
}

fn skeletonize_token(tt: &TokenTree) -> TokenTree {
    if unwrap_brace_group(tt).is_some() {
        return TokenTree::Group(Group::new(Delimiter::Brace, TokenStream::new()));
    }
    match tt {
        TokenTree::Group(g) => {
            let inner: TokenStream =
                g.stream().into_iter().map(|t| skeletonize_token(&t)).collect();
            TokenTree::Group(Group::new(g.delimiter(), inner))
        }
        other => other.clone(),
    }
}

fn brace_skeleton(tokens: &[TokenTree], start: usize, end: usize) -> TokenStream {
    tokens[start..=end].iter().map(skeletonize_token).collect()
}

fn has_match_head(tokens: &[TokenTree], brace_idx: usize, open_matches: &mut Vec<usize>) -> bool {
    let Some(&oldest) = open_matches.first() else {
        return false;
    };
    let mut floor = 0usize;
    let mut k = brace_idx;
    let mut angle_depth: usize = 0;
    while k > oldest {
        record_work(1);
        if is_fat_arrow_before(tokens, k) {
            floor = k;
            break;
        }
        match &tokens[k - 1] {
            TokenTree::Punct(p) if p.as_char() == '>' => {
                let after_dash = matches!(
                    k.checked_sub(2).and_then(|idx| tokens.get(idx)),
                    Some(TokenTree::Punct(q)) if q.as_char() == '-'
                );
                if !after_dash {
                    angle_depth += 1;
                }
                k -= 1;
            }
            TokenTree::Punct(p) if p.as_char() == '<' => {
                angle_depth = angle_depth.saturating_sub(1);
                k -= 1;
            }
            TokenTree::Punct(p) if p.as_char() == ',' && angle_depth == 0 => {
                floor = k;
                break;
            }
            _ => k -= 1,
        }
    }
    for pos in (0..open_matches.len()).rev() {
        let m = open_matches[pos];
        if m < floor {
            break;
        }
        record_work(brace_idx - m + 1);
        if syn::parse2::<syn::ExprMatch>(brace_skeleton(tokens, m, brace_idx)).is_ok() {
            open_matches.truncate(pos);
            return true;
        }
    }
    false
}

/// Whether a statement can start after `prev` in a block (brackets can end an attribute).
fn can_start_statement(prev: Option<&TokenTree>) -> bool {
    match prev {
        None => true,
        Some(TokenTree::Punct(p)) => p.as_char() == ';',
        Some(tt) if unwrap_brace_group(tt).is_some() => true,
        Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Bracket,
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => false,
    }
}

fn is_group(token: Option<&TokenTree>, delimiter: Delimiter) -> bool {
    token.is_some_and(|tt| {
        if delimiter == Delimiter::Brace {
            unwrap_brace_group(tt).is_some()
        } else {
            matches!(tt, TokenTree::Group(g) if g.delimiter() == delimiter)
        }
    })
}

fn is_word(token: Option<&TokenTree>, word: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(id)) if id == word)
}

fn is_semi(token: Option<&TokenTree>) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == ';')
}

/// Whether `tokens` contains an assignment operator (which cannot occur in specs
/// and therefore indicates a following statement after a missing semicolon).
fn has_assignment(tokens: &[TokenTree]) -> bool {
    let lets = tokens.iter().filter(|token| is_word(Some(token), "let")).count();
    let joint = |k: usize, chars: &str| {
        matches!(tokens.get(k), Some(TokenTree::Punct(p))
            if p.spacing() == Spacing::Joint && chars.contains(p.as_char()))
    };
    let assigns = (1..tokens.len()).filter(|&k| {
        let TokenTree::Punct(p) = &tokens[k] else { return false };
        // Adjacent punctuation can make `=` part of `<=`, `..=`, `=~=`, `=>`, etc.
        let continues = joint(k, "=")
            && matches!(&tokens.get(k + 1), Some(TokenTree::Punct(p)) if "=~>".contains(p.as_char()));
        p.as_char() == '=' && !joint(k - 1, "=<>!~.") && !continues
    });
    assigns.count() > lets
}

/// Whether `tokens[start..end]` is a complete Verus expression (`start >= 1`).
fn is_verus_expr(tokens: &[TokenTree], start: usize, end: usize) -> bool {
    if has_assignment(&tokens[start..end]) {
        return false;
    }
    let mut slice = tokens[start - 1..end].to_vec();
    slice.push(TokenTree::Punct(Punct::new(',', Spacing::Alone)));
    spec_expr_end(&slice, 1, ExprPart::Value) == Some(slice.len() - 1)
}

/// Length of `let ghost|tracked pat[: Type][ = expr];` including its semicolon.
/// `let ... else { ... }` is left intact so any diverging control flow is never dropped.
fn ghost_let_len(words: &[TokenTree]) -> Option<usize> {
    let semi = words.iter().position(|token| is_semi(Some(token)))?;
    let stmt = &words[..=semi];
    let is_punct =
        |k: usize, c| matches!(stmt.get(k), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let mut end = prefix_end(stmt, 2, syn::Pat::parse_single)?;
    if is_punct(end, ':') {
        end = prefix_end(stmt, end + 1, consume_verus_spec_type)?;
    }
    (semi == end || is_punct(end, '=') && is_verus_expr(stmt, end + 1, semi)).then_some(semi + 1)
}

fn is_eof_error(err: &syn::Error) -> bool {
    err.to_string().contains("unexpected end of input")
}

/// Length of `assert forall|...| p [implies q] by { ... }`.
fn assert_forall_len(words: &[TokenTree]) -> Option<usize> {
    let positions =
        |word: &'static str, end: usize| (2..end).filter(move |k| is_word(words.get(*k), word));
    let by = (2..words.len())
        .take_while(|&k| !is_semi(words.get(k)))
        .filter(|&k| is_word(words.get(k), "by"))
        .find(|by| {
            is_group(words.get(by + 1), Delimiter::Brace)
                && (is_verus_expr(words, 1, *by)
                    || positions("implies", *by).any(|implies| {
                        is_verus_expr(words, 1, implies) && is_verus_expr(words, implies + 1, *by)
                    }))
        })?;
    Some(by + 2)
}

/// Index at the end of `assert(...) by (...) requires ...` conditions.
fn assert_requires_end(words: &[TokenTree], start: usize) -> Option<usize> {
    let semi = words.iter().position(|token| is_semi(Some(token))).unwrap_or(words.len());
    let mut slice = words[..semi].to_vec();
    slice.push(TokenTree::Punct(Punct::new(',', Spacing::Alone)));
    let mut next = start;
    while next < semi && !is_group(words.get(next), Delimiter::Brace) {
        let end = spec_expr_end(&slice, next, ExprPart::Condition)?;
        if has_assignment(&slice[next..end]) {
            return None;
        }
        if is_group(slice.get(end), Delimiter::Brace) {
            return Some(end);
        }
        if is_loop_clause_token(&slice[end]) {
            return None;
        }
        next = end + 1;
    }
    Some(next.min(semi))
}

fn is_match_arm_ghost_end(token: Option<&TokenTree>) -> bool {
    token.is_none() || matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == ',')
}

/// Returns `true` when `args` matches `reveal(path)`, `hide(path)`, or
/// `reveal_with_fuel(path, fuel)`. Arbitrary expressions such as
/// `hide(&mut a)` return `false` so ordinary Rust functions with those names
/// stay intact.
fn is_reveal_or_hide_args(name: &str, stream: TokenStream) -> bool {
    let with_fuel = name == "reveal_with_fuel";
    syn::parse::Parser::parse2(
        |input: ParseStream<'_>| -> syn::Result<()> {
            let path: syn::ExprPath = input.parse()?;
            if path.qself.is_some() {
                return Err(input.error("not a plain path"));
            }
            if with_fuel {
                let _: Token![,] = input.parse()?;
                let _fuel: syn::Expr = input.parse()?;
            }
            drop(input.parse::<Token![,]>());
            if !input.is_empty() {
                return Err(input.error("trailing tokens"));
            }
            Ok(())
        },
        stream,
    )
    .is_ok()
}

/// Length of an `assert(...)`, `assert forall ... by { ... }`, `assume(...)`,
/// `reveal(...)`, `reveal_with_fuel(...)`, or `hide(...)` directive at
/// `words[0]`. In match-arm position (`in_match_arm`), a trailing `,` is left
/// unconsumed so the caller can substitute `{}`.
fn ghost_directive_len(words: &[TokenTree], in_match_arm: bool) -> Option<usize> {
    let at = |k: usize| words.get(k);
    let assert = is_word(at(0), "assert");
    let reveal_or_hide = match at(0) {
        Some(TokenTree::Ident(id)) => {
            let s = id.to_string();
            matches!(s.as_str(), "reveal" | "reveal_with_fuel" | "hide").then_some(s)
        }
        _ => None,
    };
    let directive = assert || is_word(at(0), "assume") || reveal_or_hide.is_some();
    let at_end = |tok: Option<&TokenTree>| {
        if in_match_arm { is_match_arm_ghost_end(tok) } else { is_semi(tok) || tok.is_none() }
    };
    let len = if assert && is_word(at(1), "forall") {
        assert_forall_len(words)?
    } else if !directive {
        return None;
    } else {
        let Some(TokenTree::Group(g)) = at(1) else {
            return None;
        };
        if g.delimiter() != Delimiter::Parenthesis {
            return None;
        }
        if let Some(name) = reveal_or_hide {
            if !is_reveal_or_hide_args(&name, g.stream()) || !at_end(at(2)) {
                return None;
            }
            2
        } else if assert && is_word(at(2), "by") {
            let prover = is_group(at(3), Delimiter::Parenthesis);
            let mut end = if prover { 4 } else { 3 };
            if is_word(at(end), "requires") {
                end = assert_requires_end(words, end + 1)?;
            }
            if is_group(at(end), Delimiter::Brace) {
                end + 1
            } else if prover && at_end(at(end)) {
                end
            } else {
                return None;
            }
        } else if at_end(at(2)) {
            2
        } else {
            return None;
        }
    };
    Some(if in_match_arm { len } else { len + usize::from(is_semi(at(len))) })
}

/// Consume one `broadcast use` path or braced group (`a::b`, `a::<T>::b`,
/// `{ a, b }`, or `a::{ b, c }`).
fn consume_broadcast_use_entry(input: ParseStream<'_>) -> syn::Result<()> {
    drop(input.parse::<Token![::]>());
    loop {
        if try_parse_brace_group(input).is_some() {
            return Ok(());
        }
        let _seg = input.call(syn::Ident::parse_any)?;
        if peek_turbofish_angles(input) {
            drop(input.parse::<Token![::]>());
            consume_balanced_angles(input)?;
        }
        if input.parse::<Token![::]>().is_err() {
            return Ok(());
        }
    }
}

/// Consume the body and trailing `;` of a `broadcast use ...;` item or statement.
fn consume_broadcast_use(input: ParseStream<'_>) -> syn::Result<()> {
    loop {
        if input.peek(Token![;]) {
            break;
        }
        consume_broadcast_use_entry(input)?;
        if input.parse::<Token![,]>().is_err() {
            break;
        }
    }
    input.parse::<Token![;]>().map(|_| ()).map_err(|_| {
        syn::Error::new(input.span(), "`verin::verus!` expected `;` at end of `broadcast use`")
    })
}

/// Length of a Verus ghost statement (`let ghost`, `let tracked`, `broadcast use`,
/// `assert(...)`, `assert forall`, `assume(...)`, `reveal(...)`,
/// `reveal_with_fuel(...)`, or `hide(...)`) at `tokens[i]`, or `None` to leave intact.
fn ghost_statement_len(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> Option<usize> {
    if ctx != BraceContext::Block
        || !can_start_statement(i.checked_sub(1).and_then(|idx| tokens.get(idx)))
    {
        return None;
    }
    let words = &tokens[i..];
    if is_word(words.first(), "let")
        && (is_word(words.get(1), "ghost") || is_word(words.get(1), "tracked"))
    {
        return ghost_let_len(words);
    }
    if is_word(words.first(), "broadcast") && is_word(words.get(1), "use") {
        let semi = words.iter().position(|t| is_semi(Some(t)))?;
        return prefix_end(&words[..=semi], 2, consume_broadcast_use);
    }
    ghost_directive_len(words, false)
}

/// Length of a match-arm Verus ghost directive (`pat => assert(...)`,
/// `pat => assume(...)`, `pat => reveal(...)`, etc.) at `tokens[i]`.
fn ghost_match_arm_len(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> Option<usize> {
    if ctx == BraceContext::Type || !is_fat_arrow_before(tokens, i) {
        return None;
    }
    ghost_directive_len(&tokens[i..], true)
}

fn is_verus_proof_expr(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> bool {
    if ctx == BraceContext::Type {
        return false;
    }
    let (TokenTree::Ident(id), Some(group)) =
        (&tokens[i], tokens.get(i + 1).and_then(unwrap_brace_group))
    else {
        return false;
    };
    if id != "proof" || group.stream().is_empty() {
        return false;
    }
    let prev2 = i.checked_sub(2).and_then(|idx| tokens.get(idx)).map(ToString::to_string);
    let starts_expr = is_fat_arrow_before(tokens, i)
        || match i.checked_sub(1).and_then(|idx| tokens.get(idx)) {
            None => ctx == BraceContext::NonBlock,
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => {
                !matches!(prev2.as_deref(), Some("=" | "<" | ">" | "!"))
            }
            Some(TokenTree::Punct(p)) if p.as_char() == ':' => prev2.as_deref() != Some(":"),
            Some(TokenTree::Punct(p)) => matches!(p.as_char(), '|' | ','),
            Some(TokenTree::Ident(kw)) => kw == "return" || kw == "break",
            _ => false,
        };
    starts_expr && !is_rust_struct_lit_or_pat(&tokens[i], &group)
}

fn is_verus_proof_block(tokens: &[TokenTree], i: usize, ctx: BraceContext) -> Option<usize> {
    if ctx != BraceContext::Block {
        return None;
    }
    let (TokenTree::Ident(id), Some(group)) =
        (&tokens[i], tokens.get(i + 1).and_then(unwrap_brace_group))
    else {
        return None;
    };
    if id != "proof" {
        return None;
    }
    if !can_start_statement(i.checked_sub(1).and_then(|idx| tokens.get(idx))) {
        return None;
    }
    // At a statement boundary Verus treats `proof {}` as a proof statement,
    // so whatever follows starts a fresh expression rather than indexing it.
    if !group.stream().is_empty() && is_rust_struct_lit_or_pat(&tokens[i], &group) {
        return None;
    }
    let has_semi = matches!(tokens.get(i + 2), Some(TokenTree::Punct(p)) if p.as_char() == ';');
    Some(if has_semi { 3 } else { 2 })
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

fn is_loop_clause_token(token: &TokenTree) -> bool {
    matches!(token, TokenTree::Ident(id) if is_verus_loop_clause(&id.to_string()))
}

// Prefer recognizing a following statement after a block over absorbing it into
// a legacy braced invariant expression.
fn starts_statement(tokens: &[TokenTree]) -> bool {
    // After a block, an identifier that is neither `as`, a loop clause, nor a
    // Verus operator starts a new statement (which may itself contain Verus syntax).
    if let Some(token @ TokenTree::Ident(id)) = tokens.first()
        && id != "as"
        && !is_loop_clause_token(token)
        && clause_operator_len(tokens) == 0
    {
        return true;
    }
    let avail = tokens.len();
    if avail == 0 {
        return false;
    }
    let mut window = PREFIX_WINDOW_START.min(avail);
    loop {
        let is_full = window == avail;
        record_work(window);
        let slice: TokenStream = tokens[..window].iter().map(skeletonize_token).collect();
        match syn::parse::Parser::parse2(
            |input: ParseStream<'_>| {
                input.parse::<syn::Stmt>()?;
                Ok(input.parse::<TokenStream>().unwrap_or_default().into_iter().count())
            },
            slice,
        ) {
            Ok(rem) if is_full || rem >= PREFIX_LOOKAHEAD_MARGIN => return true,
            Err(err) if !is_eof_error(&err) => return false,
            _ if is_full => return false,
            _ => window = window.saturating_mul(2).min(avail),
        }
    }
}

fn flat_none_len(tokens: &[TokenTree]) -> usize {
    tokens
        .iter()
        .map(|token| match token {
            TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                flat_none_len(&g.stream().into_iter().collect::<Vec<_>>())
            }
            _ => 1,
        })
        .sum()
}

// Return the token index immediately after the prefix matched by `parser`,
// rejecting underflow, non-progress, or partial consumption of a `None` group.
// Uses exponential window doubling so each call is linear in the matched prefix
// rather than the remaining function body.
fn prefix_end<T>(
    tokens: &[TokenTree],
    start: usize,
    parser: fn(ParseStream<'_>) -> syn::Result<T>,
) -> Option<usize> {
    let avail = tokens.len().saturating_sub(start);
    if avail == 0 {
        return None;
    }
    let mut window = PREFIX_WINDOW_START.min(avail);
    loop {
        let slice_end = start + window;
        let is_full = slice_end == tokens.len();
        record_work(window);
        let parse = |input: ParseStream<'_>| {
            parser(input)?;
            Ok(input.parse::<TokenStream>().unwrap_or_default().into_iter().collect::<Vec<_>>())
        };
        match syn::parse::Parser::parse2(parse, tokens[start..slice_end].iter().cloned().collect())
        {
            Ok(rem) => {
                if let Some(end) = slice_end.checked_sub(rem.len()).filter(|&end| end > start)
                    && (is_full || end + PREFIX_LOOKAHEAD_MARGIN <= slice_end)
                    && flat_none_len(&rem) == flat_none_len(&tokens[end..slice_end])
                {
                    return Some(end);
                }
            }
            Err(err) if !is_eof_error(&err) => return None,
            Err(_) => {}
        }
        if is_full {
            return None;
        }
        window = window.saturating_mul(2).min(avail);
    }
}

// Match a Rust or Verus binary/spec operator starting at `tokens[0]`, returning
// its token length (0 if none). Called only after a complete operand so generic
// angle brackets stay attached to paths.
fn clause_operator_len(tokens: &[TokenTree]) -> usize {
    match tokens {
        [TokenTree::Ident(id), ..]
            if matches!(id.to_string().as_str(), "is" | "isnt" | "has" | "hasnt" | "matches") =>
        {
            1
        }
        [TokenTree::Punct(p), TokenTree::Ident(id), ..]
            if p.as_char() == '!' && matches!(id.to_string().as_str(), "is" | "has") =>
        {
            2
        }
        [TokenTree::Punct(first), ..] => {
            // Multi-char operators that collide with spaced unary/closure tokens
            // (`i < <T>::MAX`, `a & &mut b`, `|| |x| x`, `& & &mut x`) require `Spacing::Joint`.
            let joint0 = first.spacing() == Spacing::Joint;
            let joint1 =
                matches!(tokens.get(1), Some(TokenTree::Punct(p)) if p.spacing() == Spacing::Joint);
            let mut punct = String::new();
            for token in tokens.iter().take(4) {
                let TokenTree::Punct(p) = token else { break };
                punct.push(p.as_char());
            }
            [
                "<==>", "=~~=", "!~~=", "==>", "<==", "=~=", "!~=", "===", "!==", "&&&", "|||",
                "<<=", ">>=", "->", ":+", "<=", ">=", "==", "!=", "<<", ">>", "&&", "||", "+=",
                "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<", ">", "+", "-", "*", "/", "%", "&",
                "|", "^",
            ]
            .iter()
            .find(|op| {
                punct.starts_with(**op)
                    && match **op {
                        "&&&" | "|||" | "<<=" | ">>=" => joint0 && joint1,
                        "&&" | "||" | "<<" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|="
                        | "^=" => joint0,
                        _ => true,
                    }
            })
            .map_or(0, |op| op.len())
        }
        _ => 0,
    }
}

fn clause_expr_end(tokens: &[TokenTree], start: usize) -> Option<usize> {
    spec_expr_end(tokens, start, ExprPart::LoopClause)
}

// Whether the trailing operand is a path, so braces can hold struct literal fields.
fn ends_in_path(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(_) => true,
        syn::Expr::Reference(reference) => ends_in_path(&reference.expr),
        syn::Expr::RawAddr(raw) => ends_in_path(&raw.expr),
        syn::Expr::Unary(unary) => ends_in_path(&unary.expr),
        syn::Expr::Closure(closure) => ends_in_path(&closure.body),
        syn::Expr::Range(range) => range.end.as_deref().is_some_and(ends_in_path),
        syn::Expr::Group(group) => matches!(*group.expr, syn::Expr::Path(_)),
        _ => false,
    }
}

// Whether a brace group begins like struct fields rather than a block.
fn holds_fields(group: &Group) -> bool {
    let is_punct = |token: &TokenTree, c| matches!(token, TokenTree::Punct(p) if p.as_char() == c);
    let tokens: Vec<TokenTree> = group.stream().into_iter().take(3).collect();
    let Some((first, rest)) = tokens.split_first() else { return true };
    if is_punct(first, '.') {
        return true;
    }
    syn::parse2::<syn::Member>(first.clone().into()).is_ok()
        && match rest {
            [] => true,
            [next, after @ ..] => {
                let path = matches!(next, TokenTree::Punct(p) if p.spacing() == Spacing::Joint)
                    && after.first().is_some_and(|token| is_punct(token, ':'));
                is_punct(next, ',') || (is_punct(next, ':') && !path)
            }
        }
}

/// Context in which [`spec_expr_end`] scans a Verus specification expression.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExprPart {
    /// Loop specification clause where a brace after a path opens the loop body.
    LoopClause,
    /// Nested function specification clause (`requires`, `ensures`, `decreases`, etc.).
    FnClause,
    /// `assert(...) by (...) requires` condition where a brace opens the proof block.
    Condition,
    /// Complete ghost statement value where a brace after a path is a struct literal.
    Value,
}

// Whether a bracket group holds a single Verus index expression.
fn is_index(group: &Group) -> bool {
    let mut tokens = vec![TokenTree::Punct(Punct::new(',', Spacing::Alone))];
    tokens.extend(group.stream());
    is_verus_expr(&tokens, 1, tokens.len())
}

/// Prefix that may only appear before an operand (attribute, quantifier binders,
/// or `proof_fn` closure marker), returning the next index and placeholder tokens.
fn operand_prefix(
    tokens: &[TokenTree],
    i: usize,
    in_closure_params: bool,
    operand_empty: bool,
) -> Option<(usize, TokenStream)> {
    let is_punct =
        |k: usize, c| matches!(tokens.get(k), Some(TokenTree::Punct(p)) if p.as_char() == c);
    if is_punct(i, '#') {
        let group = i + 1 + usize::from(is_punct(i + 1, '!'));
        let complete = matches!(tokens.get(group), Some(TokenTree::Group(_)));
        return Some((if complete { group + 1 } else { tokens.len() }, TokenStream::new()));
    }
    if in_closure_params {
        return None;
    }
    let TokenTree::Ident(id) = &tokens[i] else { return None };
    let is_pair = |a, b| i >= 2 && is_punct(i - 2, a) && is_punct(i - 1, b);
    let is_field = is_punct(i - 1, '.') && !is_pair('.', '.');
    if is_field || is_pair(':', ':') || is_pair('-', '>') {
        return None;
    }
    if id == "proof" && tokens.get(i + 1).and_then(unwrap_brace_group).is_some() {
        return Some((i + 1, TokenStream::new()));
    }
    let proof_fn_placeholder = || if operand_empty { quote!(move) } else { TokenStream::new() };
    if id == "proof_fn" && is_group(tokens.get(i + 1), Delimiter::Bracket) && is_punct(i + 2, '|') {
        return Some((i + 2, proof_fn_placeholder()));
    }
    if !is_punct(i + 1, '|') {
        return None;
    }
    match id.to_string().as_str() {
        "forall" | "choose" | "exists" => {
            let close = (i + 2..tokens.len()).find(|k| is_punct(*k, '|'));
            Some((close.map_or(tokens.len(), |close| close + 1), quote!(||)))
        }
        "proof_fn" => Some((i + 1, proof_fn_placeholder())),
        _ => None,
    }
}

fn is_spec_expr_terminator(token: &TokenTree, part: ExprPart) -> bool {
    unwrap_brace_group(token).is_some()
        || match part {
            ExprPart::FnClause => is_fn_clause_token(token),
            _ => is_loop_clause_token(token) || is_word(Some(token), "opens_invariants"),
        }
        || matches!(
            token,
            TokenTree::Punct(p)
                if p.as_char() == ',' || (part == ExprPart::FnClause && p.as_char() == ';')
        )
}

/// Return the type start index and plain-Rust placeholder when `tokens[i]`
/// introduces a Verus specification type (`as T`, closure param `: T`, or
/// closure return `-> T`).
fn spec_type_introducer(
    tokens: &[TokenTree],
    i: usize,
    operand_non_empty: bool,
) -> Option<(usize, TokenStream)> {
    let is_punct =
        |k: usize, c| matches!(tokens.get(k), Some(TokenTree::Punct(p)) if p.as_char() == c);
    match &tokens[i] {
        TokenTree::Ident(id) if id == "as" => Some((i + 1, quote!(as u8))),
        TokenTree::Punct(p)
            if operand_non_empty
                && p.as_char() == ':'
                && !is_punct(i - 1, ':')
                && !is_punct(i + 1, ':')
                && !is_punct(i - 2, '\'') =>
        {
            Some((i + 1, quote!(: u8)))
        }
        TokenTree::Punct(p)
            if operand_non_empty
                && p.as_char() == '-'
                && p.spacing() == Spacing::Joint
                && is_punct(i + 1, '>') =>
        {
            Some((i + 2 + usize::from(is_word(tokens.get(i + 2), "tracked")), quote!(-> u8)))
        }
        _ => None,
    }
}

/// Whether `operand` just finished an optional-tail prefix (`..`, `return`,
/// `break`, or `break 'label`), returning whether a following `{ ... }` block
/// continues the expression (matching `verus_syn`'s `ExprReturn::parse`,
/// `expr_break`, and `parse_range_end`). Inspecting `operand` rather than raw
/// source tokens ensures a `.` inside a consumed `matches 1..` pattern is never
/// mistaken for an open range expression.
fn optional_expr_tail_allow_brace(operand: &TokenStream, allow_struct: bool) -> Option<bool> {
    let tokens: Vec<TokenTree> = operand.clone().into_iter().collect();
    let last = tokens.last()?;
    if is_word(Some(last), "return") {
        Some(true)
    } else if matches!(last, TokenTree::Punct(p) if p.as_char() == '.')
        || is_word(Some(last), "break")
        || (tokens.len() >= 3
            && is_word(tokens.get(tokens.len() - 3), "break")
            && tokens[tokens.len() - 2].to_string() == "'")
    {
        Some(allow_struct)
    } else {
        None
    }
}

/// Whether `tokens[i]` starts an optional trailing expression after `..`,
/// `return`, or `break ['label]` (matching `verus_syn`'s `Expr::peek` and
/// `parse_range_end`).
fn continues_expr_tail(tokens: &[TokenTree], i: usize, allow_brace: bool) -> bool {
    let next_punct = match tokens.get(i + 1) {
        Some(TokenTree::Punct(p)) => Some(p.as_char()),
        _ => None,
    };
    match &tokens[i] {
        TokenTree::Ident(id) => id != "as",
        TokenTree::Literal(_) => true,
        TokenTree::Group(_) => unwrap_brace_group(&tokens[i]).is_none() || allow_brace,
        TokenTree::Punct(p) => match p.as_char() {
            '#' => true,
            '-' => !matches!(next_punct, Some('=' | '>')),
            '&' | '*' | '|' => next_punct != Some('='),
            '<' => {
                next_punct != Some('=')
                    && !(next_punct == Some('<')
                        && tokens.get(i + 2).is_some_and(|t| t.to_string() == "="))
            }
            '\'' => !is_word(Some(&tokens[i - 1]), "break"),
            ':' => next_punct == Some(':'),
            '!' => !matches!(next_punct, Some('=' | '~')),
            '.' => next_punct == Some('.'),
            _ => false,
        },
    }
}

/// Position relative to an unparenthesized closure header while scanning a
/// specification expression in [`spec_expr_end`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClosureState {
    None,
    Params,
    AfterHeader,
    AfterRet,
}

fn next_bar_closure_state(state: ClosureState) -> ClosureState {
    if state == ClosureState::Params { ClosureState::AfterHeader } else { ClosureState::Params }
}

fn is_closure_contract_start(state: ClosureState, token: &TokenTree) -> bool {
    matches!(state, ClosureState::AfterHeader | ClosureState::AfterRet)
        && (is_word(Some(token), "requires")
            || is_word(Some(token), "ensures")
            || (state == ClosureState::AfterRet && is_word(Some(token), "opens_invariants")))
}

fn is_ident_token(token: Option<&TokenTree>) -> bool {
    match token {
        Some(TokenTree::Ident(_)) => true,
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::None => {
            syn::parse2::<syn::Ident>(g.stream()).is_ok()
        }
        _ => false,
    }
}

fn matches_or_fragment_end(tokens: &[TokenTree], next: usize) -> Option<usize> {
    let limit = (next + PREFIX_WINDOW_START).min(tokens.len());
    record_work(limit.saturating_sub(next));
    let mut changed = false;
    let normalized: Vec<TokenTree> = tokens[next..limit]
        .iter()
        .map(|token| match token {
            TokenTree::Group(g)
                if g.delimiter() == Delimiter::None
                    && matches!(
                        syn::parse::Parser::parse2(
                            syn::Pat::parse_multi_with_leading_vert,
                            g.stream(),
                        ),
                        Ok(syn::Pat::Or(_))
                    ) =>
            {
                changed = true;
                TokenTree::Group(Group::new(Delimiter::Parenthesis, g.stream()))
            }
            other => other.clone(),
        })
        .collect();
    changed
        .then(|| prefix_end(&normalized, 0, syn::Pat::parse_single))
        .flatten()
        .map(|len| next + len)
}

fn advance_clause_operator(
    tokens: &[TokenTree],
    i: usize,
    op: usize,
    operand: &mut TokenStream,
) -> Option<usize> {
    let next = i + op;
    // Model Verus `e->field` projection as a field access so a following brace
    // is never misread as a struct literal when `allow_struct` is active.
    *operand = if matches!(&tokens[i], TokenTree::Punct(p) if p.as_char() == '-')
        && op == 2
        && tokens[i + 1].to_string() == ">"
    {
        quote!(x.)
    } else {
        TokenStream::new()
    };
    let end = match &tokens[next - 1] {
        TokenTree::Ident(id) if id == "matches" => prefix_end(tokens, next, syn::Pat::parse_single)
            .or_else(|| matches_or_fragment_end(tokens, next))?,
        TokenTree::Ident(id) if id == "is" || id == "isnt" => {
            is_ident_token(tokens.get(next)).then_some(next + 1)?
        }
        _ => return Some(next),
    };
    if is_group(tokens.get(end), Delimiter::Parenthesis)
        || is_group(tokens.get(end), Delimiter::Bracket)
    {
        return None;
    }
    operand.extend(quote!(()));
    Some(end)
}

fn push_spec_expr_token(
    tokens: &[TokenTree],
    i: usize,
    part: ExprPart,
    operand: &mut TokenStream,
    closure: &mut ClosureState,
) -> Option<usize> {
    let token = &tokens[i];
    match token {
        // A `<` outside binary operator position opens qualified, turbofish, or `for<'a>` angles.
        TokenTree::Punct(p) if p.as_char() == '<' => {
            let end = prefix_end(tokens, i, consume_balanced_angles)?;
            let placeholder =
                if is_word(tokens.get(i - 1), "for") { quote!(<'a>) } else { quote!(<()>) };
            operand.extend(placeholder);
            return Some(end);
        }
        // Track unparenthesized closure headers `|...|` and `||`.
        TokenTree::Punct(p) if p.as_char() == '|' => {
            *closure = next_bar_closure_state(*closure);
            operand.extend([skeletonize_token(token)]);
        }
        // Substitute reserved keyword `final` (`final(x)`) with a plain identifier for `syn`.
        TokenTree::Ident(id) if id == "final" => operand.extend(quote!(last)),
        // Strip `tracked` parameter mode inside `proof_fn |tracked pat: T| ...` closures.
        TokenTree::Ident(id)
            if id == "tracked"
                && *closure == ClosureState::Params
                && matches!(&tokens[i - 1], TokenTree::Punct(p) if matches!(p.as_char(), '|' | ','))
                && !matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if matches!(p.as_char(), ':' | ',' | '|')) =>
            {}
        // Consume `let <pat>` patterns (`if let a @ Some(_) = opt`, or-patterns)
        // so `@` and `|` inside patterns are never rewritten as view/closure tokens.
        TokenTree::Ident(id) if id == "let" => {
            let end = prefix_end(tokens, i + 1, syn::Pat::parse_multi_with_leading_vert)?;
            operand.extend(quote!(let _));
            return Some(end);
        }
        // `if` / `match` / `while` / `loop` / `for` conditions and loop clauses may contain Verus syntax.
        TokenTree::Ident(id) if id == "if" || id == "match" || id == "while" => {
            let mut end = clause_expr_end(tokens, i + 1)?;
            if id == "while" && tokens.get(end).is_some_and(is_loop_clause_token) {
                end = find_loop_body_brace(tokens, end, BraceContext::NonBlock)?.0;
            }
            operand.extend(quote!(#id true));
            return Some(end);
        }
        TokenTree::Ident(id)
            if id == "loop" && tokens.get(i + 1).is_some_and(is_loop_clause_token) =>
        {
            operand.extend(quote!(loop));
            return Some(find_loop_body_brace(tokens, i + 1, BraceContext::NonBlock)?.0);
        }
        TokenTree::Ident(id)
            if id == "for"
                && !matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '<') =>
        {
            let (_, mut end) = for_header(tokens, i, BraceContext::NonBlock)?;
            if tokens.get(end).is_some_and(is_loop_clause_token) {
                end = find_loop_body_brace(tokens, end, BraceContext::NonBlock)?.0;
            }
            operand.extend(quote!(for _ in x));
            return Some(end);
        }
        // Replace parenthesized/bracketed groups with plain Rust placeholders.
        TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => {
            operand.extend(quote!(()));
        }
        TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket => {
            // After a complete operand, a bracket group must be a single index expression.
            if !matches!(part, ExprPart::LoopClause | ExprPart::FnClause)
                && expr_remainder(operand.clone()) == Some(0)
                && !is_index(g)
            {
                return None;
            }
            operand.extend(quote!([u8]));
        }
        // Model Verus postfix `@` view as postfix `?` for expression-end detection.
        TokenTree::Punct(p) if p.as_char() == '@' && *closure != ClosureState::Params => {
            operand.extend(quote!(?));
        }
        _ => operand.extend([skeletonize_token(token)]),
    }
    Some(i + 1)
}

fn spec_expr_end(tokens: &[TokenTree], start: usize, part: ExprPart) -> Option<usize> {
    let mut i = start;
    let mut operand = TokenStream::new();
    let mut closure = ClosureState::None;
    let mut allow_struct = part == ExprPart::Value;
    while let Some(token) = tokens.get(i) {
        if allow_struct
            && unwrap_brace_group(token).is_some_and(|group| holds_fields(&group))
            && syn::parse2(operand.clone()).is_ok_and(|operand| ends_in_path(&operand))
        {
            operand.extend(quote!(()));
            i += 1;
            continue;
        }
        if let Some(allow_brace) = optional_expr_tail_allow_brace(&operand, allow_struct)
            && expr_remainder(operand.clone()) == Some(0)
            && continues_expr_tail(tokens, i, allow_brace)
        {
            allow_struct |= !matches!(&tokens[i - 1], TokenTree::Punct(_));
            operand = TokenStream::new();
            closure = ClosureState::None;
            continue;
        }
        if let Some((end, seen)) =
            operand_prefix(tokens, i, closure == ClosureState::Params, operand.is_empty())
        {
            if expr_remainder(operand.clone()) == Some(0) {
                return None;
            }
            operand.extend(seen);
            if closure != ClosureState::Params {
                closure = ClosureState::None;
            }
            i = end;
            continue;
        }
        let op = clause_operator_len(&tokens[i..]);
        if operand.is_empty() {
            if op == 3 && matches!(token, TokenTree::Punct(p) if matches!(p.as_char(), '&' | '|')) {
                i += op;
                continue;
            }
        } else if (op > 0 || is_spec_expr_terminator(token, part))
            && expr_remainder(operand.clone()) == Some(0)
        {
            if op == 0 {
                return Some(i);
            }
            i = advance_clause_operator(tokens, i, op, &mut operand)?;
            closure = ClosureState::None;
            continue;
        }
        if let Some((type_start, placeholder)) =
            spec_type_introducer(tokens, i, !operand.is_empty())
        {
            if closure == ClosureState::AfterHeader {
                closure = ClosureState::AfterRet;
            }
            i = prefix_end(tokens, type_start, consume_verus_spec_type)?;
            operand.extend(placeholder);
            continue;
        }
        if is_closure_contract_start(closure, token) {
            i += nested_fn_body_index(&tokens[i..], false)?.0;
            closure = ClosureState::None;
            continue;
        }
        if matches!(closure, ClosureState::AfterHeader | ClosureState::AfterRet) {
            closure = ClosureState::None;
        }
        i = push_spec_expr_token(tokens, i, part, &mut operand, &mut closure)?;
    }
    None
}

// Return `true` when a brace block is empty or terminates with `;`.
fn lacks_value(block: &Group) -> bool {
    let last = block.stream().into_iter().last();
    last.is_none_or(|token| matches!(token, TokenTree::Punct(p) if p.as_char() == ';'))
}

// Locate the loop body brace following a loop clause starting at `clause_start`.
// Never infer a block's type from its tail expression (a path, call, or match
// can evaluate to `()`). When a block follows a comma inside a block context
// and is itself followed by a comma, record it as a fallback body in case the
// loop sits inside a struct literal field list rather than continuing a clause.
fn find_loop_body_brace(
    tokens: &[TokenTree],
    clause_start: usize,
    ctx: BraceContext,
) -> Option<(usize, Group)> {
    let mut start = clause_start;
    let mut fallback = None;
    loop {
        // Clauses may be empty before the next clause keyword.
        while tokens.get(start).is_some_and(is_loop_clause_token) {
            start += 1;
        }
        if let Some(body) = tokens.get(start).and_then(unwrap_brace_group) {
            let next = tokens.get(start + 1);
            if next.is_none()
                || (!matches!(ctx, BraceContext::Block)
                    && matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == ','))
                // Empty/semicolon-terminated blocks cannot be conditions; otherwise
                // a block directly followed by another block is treated as a legacy
                // braced condition unless a following statement starts right after it.
                || lacks_value(&body)
                || (next.and_then(unwrap_brace_group).is_none()
                    && starts_statement(&tokens[start + 1..]))
            {
                return Some((start, body));
            }
            if matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == ',') {
                fallback.get_or_insert((start, body));
            }
        }
        let Some(end) = clause_expr_end(tokens, start) else { return fallback };
        let token = &tokens[end];
        if let Some(body) = unwrap_brace_group(token) {
            return Some((end, body));
        }
        start = end + 1;
        if !is_loop_clause_token(token) {
            let Some(next) = tokens.get(start) else { return fallback };
            // Struct functional update (`..base`) cannot be a clause operand.
            if matches!(next, TokenTree::Punct(p) if p.as_char() == '.') {
                return fallback;
            }
            if let Some(body) = unwrap_brace_group(next) {
                if matches!(ctx, BraceContext::Block)
                    && matches!(tokens.get(start + 1), Some(TokenTree::Punct(p)) if p.as_char() == ',')
                {
                    fallback.get_or_insert((start, body));
                    continue;
                }
                return Some((start, body));
            }
        }
    }
}

fn parse_expr_prefix_end(tokens: &[TokenTree], start: usize) -> Option<usize> {
    let avail = tokens.len().saturating_sub(start);
    if avail == 0 {
        return None;
    }
    let mut window = PREFIX_WINDOW_START.min(avail);
    loop {
        let slice_end = start + window;
        let is_full = slice_end == tokens.len();
        record_work(window);
        let slice = tokens[start..slice_end].iter().map(skeletonize_token).collect();
        match expr_remainder_res(slice) {
            Ok(rem) => {
                let end = slice_end - rem;
                if is_full || end + PREFIX_LOOKAHEAD_MARGIN <= slice_end {
                    return Some(end);
                }
            }
            Err(err) if !is_eof_error(&err) => return None,
            Err(_) => {}
        }
        if is_full {
            return None;
        }
        window = window.saturating_mul(2).min(avail);
    }
}

fn expr_remainder_res(slice: TokenStream) -> syn::Result<usize> {
    syn::parse::Parser::parse2(
        |input: ParseStream<'_>| {
            syn::Expr::parse_without_eager_brace(input)?;
            Ok(input.parse::<TokenStream>().unwrap_or_default().into_iter().count())
        },
        slice,
    )
}

fn expr_remainder(slice: TokenStream) -> Option<usize> {
    expr_remainder_res(slice).ok()
}

fn for_header(
    tokens: &[TokenTree],
    head: usize,
    ctx: BraceContext,
) -> Option<(Option<usize>, usize)> {
    let start = prefix_end(tokens, head + 1, |input| {
        syn::Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Token![in]>()
    })?;
    let strip = match (tokens.get(start), tokens.get(start + 1)) {
        (Some(TokenTree::Ident(_)), Some(TokenTree::Punct(p)))
            if p.as_char() == ':'
                && !matches!(tokens.get(start + 2), Some(TokenTree::Punct(p)) if p.as_char() == ':') =>
        {
            Some(start)
        }
        _ => None,
    };
    let expr = strip.map_or(start, |i| i + 2);
    let mut complete = None;
    if let Some(end) = parse_expr_prefix_end(tokens, expr) {
        let next = tokens.get(end)?;
        if is_loop_clause_token(next) {
            return Some((strip, end));
        }
        // Prefer a complete range expression even if its upper bound shares a
        // clause name, unless followed by `{ ... },` in block context where a
        // legacy `0.. invariant { cond }, { body }` could appear.
        if unwrap_brace_group(next).is_some()
            && !(matches!(ctx, BraceContext::Block)
                && matches!(tokens.get(end + 1), Some(TokenTree::Punct(p)) if p.as_char() == ','))
        {
            return Some((strip, end));
        }
        complete = Some((strip, end));
    }

    // Retry only when the prefix before a clause keyword parses as an open range.
    let retry_limit =
        tokens[expr..].iter().position(|t| is_semi(Some(t))).map_or(tokens.len(), |pos| expr + pos);
    (expr..retry_limit)
        .filter(|clause| is_loop_clause_token(&tokens[*clause]))
        .find(|clause| {
            let prefix = tokens[expr..*clause].iter().cloned().collect();
            let range = syn::parse2::<syn::Expr>(prefix);
            matches!(range, Ok(syn::Expr::Range(syn::ExprRange { end: None, .. })))
        })
        .filter(|clause| {
            complete.is_none_or(|(_, end)| {
                find_loop_body_brace(tokens, *clause, ctx).is_some_and(|(body, _)| body > end)
            })
        })
        .map(|clause| (strip, clause))
        .or(complete)
}

fn rewrite_loop(
    tokens: &[TokenTree],
    i: usize,
    ctx: BraceContext,
    out: &mut Vec<TokenTree>,
) -> Option<usize> {
    let TokenTree::Ident(id) = &tokens[i] else {
        return None;
    };
    let (strip_iter_name, end) = match id.to_string().as_str() {
        "loop" => (None, i + 1),
        "while" => (None, parse_expr_prefix_end(tokens, i + 1)?),
        "for" => for_header(tokens, i, ctx)?,
        _ => return None,
    };
    let token = tokens.get(end)?;
    let (body_idx, body) = if is_loop_clause_token(token) {
        let Some(found) = find_loop_body_brace(tokens, end, ctx) else {
            let error = syn::Error::new(
                token.span(),
                "cannot determine loop body; parenthesize the clause expression and add a trailing comma",
            );
            out.extend(error.into_compile_error());
            return Some(i + 1);
        };
        found
    } else {
        let body = unwrap_brace_group(token)?;
        strip_iter_name?;
        (end, body)
    };
    out.push(tokens[i].clone());

    let header = if let Some(name) = strip_iter_name {
        tokens[i + 1..name].iter().chain(&tokens[name + 2..end]).cloned().collect()
    } else {
        tokens[i + 1..end].iter().cloned().collect()
    };
    out.extend(strip_proof_blocks(header, BraceContext::NonBlock));
    let mut rebuilt =
        Group::new(Delimiter::Brace, strip_proof_blocks(body.stream(), BraceContext::Block));
    rebuilt.set_span(body.span());
    out.push(TokenTree::Group(rebuilt));
    Some(body_idx + 1)
}

/// Returns whether the plain Rust tokens emitted since `stmt_start` end with a
/// statement that does not require a trailing semicolon (e.g. `if`, `match`,
/// item, or macro block), so the following token starts a new statement.
fn ends_block_statement(tokens: &[TokenTree], stmt_start: usize) -> bool {
    tokens.last().is_some_and(|last| unwrap_brace_group(last).is_some()) && {
        let slice = &tokens[stmt_start..];
        record_work(slice.len());
        syn::parse::Parser::parse2(
            |input: ParseStream<'_>| {
                drop(input.call(syn::Attribute::parse_inner));
                syn::Block::parse_within(input)
            },
            slice.iter().map(skeletonize_token).collect(),
        )
        .is_ok_and(|statements| {
            matches!(
                statements.last(),
                Some(
                    syn::Stmt::Expr(
                        syn::Expr::Block(_)
                            | syn::Expr::Const(_)
                            | syn::Expr::ForLoop(_)
                            | syn::Expr::If(_)
                            | syn::Expr::Loop(_)
                            | syn::Expr::Match(_)
                            | syn::Expr::Unsafe(_)
                            | syn::Expr::While(_),
                        None
                    ) | syn::Stmt::Item(_)
                        | syn::Stmt::Macro(_)
                )
            )
        })
    }
}

fn is_angle_arrow(out: &[TokenTree], k: usize) -> bool {
    matches!(out.get(k.wrapping_sub(1)), Some(t) if matches!(t.to_string().as_str(), "=" | "-"))
}

fn matching_angle_open(out: &[TokenTree]) -> Option<usize> {
    let mut depth = 0usize;
    for k in (0..out.len()).rev() {
        match &out[k] {
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !is_angle_arrow(out, k) {
                    depth += 1;
                } else if depth == 0 {
                    return None;
                }
            }
            TokenTree::Punct(p) if p.as_char() == '<' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            TokenTree::Punct(p) if matches!(p.as_char(), ';' | '|') => return None,
            _ => {}
        }
    }
    None
}

/// Whether `out` (ending in `>`) ends with a turbofish (`f::<T>`), cast
/// (`x as Id<bool>`), or type annotation (`v: Vec<u8>`) rather than a
/// comparison or arrow.
fn ends_angle_operand(out: &[TokenTree]) -> bool {
    let Some(lt) = matching_angle_open(out) else {
        return false;
    };
    if lt >= 2 && out[lt - 1].to_string() == ":" && out[lt - 2].to_string() == ":" {
        return true;
    }
    let mut depth = 0usize;
    for k in (1..lt).rev() {
        match &out[k] {
            TokenTree::Punct(p) if p.as_char() == '>' && !is_angle_arrow(out, k) => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '<' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            TokenTree::Punct(p) if matches!(p.as_char(), ';' | ',' | '|' | '=') => return false,
            TokenTree::Ident(id) if id == "as" => {
                return syn::parse2::<syn::Type>(out[k + 1..].iter().cloned().collect()).is_ok();
            }
            TokenTree::Punct(p)
                if p.as_char() == ':'
                    && out[k - 1].to_string() != ":"
                    && out[k + 1].to_string() != ":" =>
            {
                return syn::parse2::<syn::Type>(out[k + 1..].iter().cloned().collect()).is_ok();
            }
            _ => {}
        }
    }
    false
}

/// Whether `out[k]` (`for`) belongs to an `impl ... for ...` header rather
/// than a `for`-loop pattern.
fn is_impl_for(out: &[TokenTree], k: usize) -> bool {
    let mut depth = 0usize;
    for j in (0..k).rev() {
        match &out[j] {
            TokenTree::Punct(p) if p.as_char() == '>' && !is_angle_arrow(out, j) => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '<' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            TokenTree::Ident(id) if id == "impl" => return true,
            TokenTree::Punct(p)
                if matches!(p.as_char(), ';' | '|') || is_fat_arrow_before(out, j + 1) =>
            {
                return false;
            }
            t if unwrap_brace_group(t).is_some() => return false,
            _ => {}
        }
    }
    false
}

/// Whether `out[k]` (`,`) ends a `match` arm: the tokens since `=>` parse as a
/// complete expression, so the comma is not inside a generic argument list.
fn ends_arm_at_comma(out: &[TokenTree], k: usize) -> bool {
    let start = (0..k).rev().find(|&j| is_fat_arrow_before(out, j + 1)).map_or(0, |j| j + 1);
    syn::parse2::<syn::Expr>(out[start..k].iter().map(skeletonize_token).collect()).is_ok()
}

/// Whether the block `out[k]` ends a `match` arm rather than continuing via a
/// postfix `.` or `?` or forming a brace macro call (`m! { ... } + ...`).
fn ends_block_arm(out: &[TokenTree], k: usize, stmt_start: usize) -> bool {
    if unwrap_brace_group(&out[k]).is_none() {
        return false;
    }
    let is = |j: usize, s: &str| out.get(j).map(ToString::to_string).as_deref() == Some(s);
    let continues = is(k + 1, "?") || (is(k + 1, ".") && !is(k + 2, "."));
    let is_macro = is(k.wrapping_sub(1), "!");
    !continues && !is_macro && ends_block_statement(&out[..=k], stmt_start)
}

/// Incremental bar scanner across `out` so each token is inspected at most
/// once per block/group, tracking whether a following `|` closes an open
/// closure header, finishes a binary `||` operator, or separates alternatives
/// in a `let`, `for`, or `match` arm pattern.
#[derive(Default, PartialEq, Eq)]
enum BarPhase {
    #[default]
    Idle,
    AfterClosedBar,
    OpenClosure,
    HalfOr,
    InPattern,
}

struct BarState {
    scanned: usize,
    stmt_start: usize,
    phase: BarPhase,
}

impl BarState {
    fn new(ctx: BraceContext) -> Self {
        Self {
            scanned: 0,
            stmt_start: 0,
            phase: if ctx == BraceContext::Match { BarPhase::InPattern } else { BarPhase::Idle },
        }
    }

    fn advance(&mut self, out: &[TokenTree], ctx: BraceContext) {
        for k in self.scanned..out.len() {
            record_work(1);
            if is_semi(Some(&out[k])) || is_fat_arrow_before(out, k + 1) {
                self.stmt_start = k + 1;
                self.phase = BarPhase::Idle;
                continue;
            }
            if k > 0
                && ctx == BraceContext::Block
                && self.phase != BarPhase::OpenClosure
                && unwrap_brace_group(&out[k - 1]).is_some()
                && !is_word(Some(&out[k]), "else")
                && !is_word(Some(&out[k]), "as")
                && !matches!(
                    &out[k],
                    TokenTree::Punct(p)
                        if matches!(
                            p.as_char(),
                            '.' | '?' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '=' | '<'
                                | '>' | '!'
                        )
                )
                && ends_block_statement(&out[..k], self.stmt_start)
            {
                self.stmt_start = k;
            }
            if is_word(Some(&out[k]), "if") || is_word(Some(&out[k]), "else") {
                self.phase = BarPhase::Idle;
                continue;
            }
            if self.phase == BarPhase::InPattern {
                let ends_pat = is_word(Some(&out[k]), "in")
                    || (out[k].to_string() == ":"
                        && out.get(k.wrapping_sub(1)).map(ToString::to_string).as_deref()
                            != Some(":")
                        && out.get(k + 1).map(ToString::to_string).as_deref() != Some(":"))
                    || (out[k].to_string() == "="
                        && !out.get(k.wrapping_sub(1)).is_some_and(|t| {
                            matches!(
                                t,
                                TokenTree::Punct(p)
                                    if p.as_char() == '.' && p.spacing() == Spacing::Joint
                            )
                        }));
                if ends_pat {
                    self.phase = BarPhase::Idle;
                }
                continue;
            }
            if self.phase != BarPhase::OpenClosure {
                if ctx == BraceContext::Match
                    && ((out[k].to_string() == "," && ends_arm_at_comma(out, k))
                        || ends_block_arm(out, k, self.stmt_start))
                {
                    self.phase = BarPhase::InPattern;
                    continue;
                }
                if is_word(Some(&out[k]), "let") {
                    self.phase = BarPhase::InPattern;
                    continue;
                }
                if is_word(Some(&out[k]), "for") {
                    let non_pattern = is_impl_for(out, k)
                        || (out.get(k + 1).map(ToString::to_string).as_deref() == Some("<")
                            && prefix_end(
                                out,
                                k,
                                <syn::BoundLifetimes as syn::parse::Parse>::parse,
                            )
                            .is_some());
                    self.phase = if non_pattern { BarPhase::Idle } else { BarPhase::InPattern };
                    continue;
                }
            }
            let bar = match &out[k] {
                TokenTree::Punct(p) if p.as_char() == '|' => Some(p),
                _ => None,
            };
            let Some(p) = bar else {
                if self.phase != BarPhase::OpenClosure {
                    self.phase = BarPhase::Idle;
                }
                continue;
            };
            self.phase = match self.phase {
                BarPhase::OpenClosure | BarPhase::HalfOr => BarPhase::AfterClosedBar,
                BarPhase::Idle if is_non_bar_operand(&out[..k], ctx, self.stmt_start) => {
                    if p.spacing() == Spacing::Joint {
                        BarPhase::HalfOr
                    } else {
                        BarPhase::AfterClosedBar
                    }
                }
                _ => BarPhase::OpenClosure,
            };
        }
        self.scanned = out.len();
    }

    fn blocks_closure(&mut self, out: &[TokenTree], ctx: BraceContext) -> bool {
        self.advance(out, ctx);
        matches!(self.phase, BarPhase::OpenClosure | BarPhase::HalfOr | BarPhase::InPattern)
    }
}

fn is_non_bar_operand(out: &[TokenTree], ctx: BraceContext, stmt_start: usize) -> bool {
    let is_operand = match out.last() {
        None => false,
        Some(TokenTree::Punct(p)) => match p.as_char() {
            '>' => ends_angle_operand(out),
            '!' => out.last_chunk::<3>().is_some_and(|[a, b, _]| format!("{a}{b}") == "->"),
            c => c == '?',
        },
        Some(TokenTree::Ident(id)) => {
            let is_break_label = out.len() >= 3
                && is_word(out.get(out.len() - 3), "break")
                && out[out.len() - 2].to_string() == "'";
            !is_break_label
                && !matches!(
                    id.to_string().as_str(),
                    "move"
                        | "return"
                        | "break"
                        | "async"
                        | "static"
                        | "const"
                        | "mut"
                        | "match"
                        | "if"
                        | "while"
                        | "in"
                )
        }
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => {
            let is_attr = (out.len() >= 2 && out[out.len() - 2].to_string() == "#")
                || (out.len() >= 3
                    && out[out.len() - 2].to_string() == "!"
                    && out[out.len() - 3].to_string() == "#");
            !is_attr
        }
        Some(_) => true,
    };
    is_operand && !(ctx == BraceContext::Block && ends_block_statement(out, stmt_start))
}

fn is_operand_before_bar(out: &[TokenTree], ctx: BraceContext, bar_state: &mut BarState) -> bool {
    bar_state.blocks_closure(out, ctx) || is_non_bar_operand(out, ctx, bar_state.stmt_start)
}

/// Strips a Verus closure contract (`|x: u8| -> (y: u8) requires ..., { .. }`)
/// down to plain Rust (`|x: u8| -> u8 { .. }`). Plain closures and malformed
/// contracts are left untouched for the Rust compiler to handle.
fn rewrite_closure(
    tokens: &[TokenTree],
    i: usize,
    ctx: BraceContext,
    out: &mut Vec<TokenTree>,
    bar_state: &mut BarState,
) -> Option<usize> {
    let is_punct =
        |k: usize, c| matches!(tokens.get(k), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let is_clause = |k: usize| {
        ["requires", "ensures", "opens_invariants"].iter().any(|word| is_word(tokens.get(k), word))
    };
    if !is_punct(i, '|') || is_operand_before_bar(out, ctx, bar_state) {
        return None;
    }
    let param_limit = tokens[i + 1..]
        .iter()
        .position(|t| is_semi(Some(t)) || unwrap_brace_group(t).is_some())
        .map_or(tokens.len(), |pos| i + 1 + pos);
    let params_end = 1 + (i + 1..param_limit).find(|k| is_punct(*k, '|'))?;
    let mut next = params_end;
    let mut result = TokenStream::new();
    let mut named = None;
    if is_punct(next, '-') && is_punct(next + 1, '>') {
        next += 2;
        named = tokens.get(next).and_then(|name| {
            let parse = |input: ParseStream<'_>| Ok(try_parse_named_return(input));
            syn::parse::Parser::parse2(parse, name.clone().into()).ok().flatten()
        });
        result.extend(quote!(->));
        if let Some(ty) = &named {
            result.extend(sanitize_plain_type(ty));
            next += 1;
        } else {
            let end = prefix_end(tokens, next, |input| {
                parse_with_stripped_type_braces::<syn::Type>(input, true)
            })?;
            let ty = tokens[next..end].iter().cloned().collect();
            result.extend(strip_proof_blocks(ty, BraceContext::Type));
            next = end;
        }
    }
    let has_contract =
        is_clause(next) && (!result.is_empty() || !is_word(tokens.get(next), "opens_invariants"));
    let only_named =
        named.is_some() && tokens.get(next).is_some_and(|t| unwrap_brace_group(t).is_some());
    if !only_named && !has_contract {
        return None;
    }
    let params =
        strip_proof_blocks(tokens[i..params_end].iter().cloned().collect(), BraceContext::NonBlock);
    let header: TokenStream = params.clone().into_iter().chain(quote!(())).collect();
    syn::parse2::<syn::ExprClosure>(header).ok()?;
    let (body_offset, body) = nested_fn_body_index(&tokens[next..], false)?;
    next += body_offset;
    if result.is_empty()
        && tokens.get(next + 1).is_some_and(|t| !matches!(t.to_string().as_str(), "," | ";"))
    {
        result.extend(quote!(-> _));
    }
    out.extend(params);
    out.extend(result);
    let mut rebuilt =
        Group::new(Delimiter::Brace, strip_proof_blocks(body.stream(), BraceContext::Block));
    rebuilt.set_span(body.span());
    out.push(TokenTree::Group(rebuilt));
    Some(next + 1)
}

fn strip_type_bracket_group(stream: TokenStream) -> TokenStream {
    let items: Vec<TokenTree> = stream.into_iter().collect();
    if let Some(semi_idx) =
        items.iter().position(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ';'))
    {
        let ty_part: TokenStream = items[..semi_idx].iter().cloned().collect();
        let len_part: TokenStream = items[semi_idx + 1..].iter().cloned().collect();
        let mut out = strip_proof_blocks(ty_part, BraceContext::Type);
        out.extend(core::iter::once(items[semi_idx].clone()));
        out.extend(strip_proof_blocks(len_part, BraceContext::NonBlock));
        out
    } else {
        strip_proof_blocks(items.into_iter().collect(), BraceContext::Type)
    }
}

fn strip_proof_blocks(stream: TokenStream, ctx: BraceContext) -> TokenStream {
    strip_proof_blocks_inner(stream, ctx).0
}

fn next_continues_nested_fn_clause(tok: Option<&TokenTree>) -> bool {
    match tok {
        Some(TokenTree::Punct(p)) => p.as_char() != ';' && p.as_char() != '#',
        Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Ident(id)) => matches!(
            id.to_string().as_str(),
            "else"
                | "requires"
                | "ensures"
                | "default_ensures"
                | "decreases"
                | "recommends"
                | "opens_invariants"
                | "no_unwind"
                | "returns"
                | "when"
                | "via"
                | "as"
                | "is"
                | "isnt"
                | "has"
                | "hasnt"
                | "matches"
                | "implies"
                | "by"
        ),
        _ => false,
    }
}

/// Fast O(1) prefix check and bounded end index for a nested `fn`, `spec fn`,
/// `proof fn`, `spec const`, `ghost struct`, `ghost enum`, or `broadcast group`
/// at `tokens[start]`, avoiding quadratic copying of the rest of the body.
fn nested_item_slice_end(tokens: &[TokenTree], start: usize) -> Option<usize> {
    let mut j = start;
    if is_word(tokens.get(j), "pub") {
        j += 1;
        if is_group(tokens.get(j), Delimiter::Parenthesis) {
            j += 1;
        }
    }
    let mut has_ghost_mod = false;
    let mut is_broadcast = false;
    let mut is_uninterp = false;
    loop {
        let Some(TokenTree::Ident(id)) = tokens.get(j) else {
            return None;
        };
        match id.to_string().as_str() {
            "fn" => {
                let mut last = None;
                let mut k = j + 1;
                while k < tokens.len() {
                    if is_semi(Some(&tokens[k])) {
                        return last.or_else(|| has_ghost_mod.then_some(k + 1));
                    }
                    if !is_uninterp && unwrap_brace_group(&tokens[k]).is_some() {
                        last = Some(k + 1);
                        if !next_continues_nested_fn_clause(tokens.get(k + 1)) {
                            return last;
                        }
                    }
                    k += 1;
                }
                return last;
            }
            "const" if is_const_fn_modifier_token(tokens, j + 1) => {
                j += 1;
            }
            "const" if has_ghost_mod => {
                let semi = tokens[j + 1..].iter().position(|t| is_semi(Some(t)))?;
                return Some(j + 1 + semi + 1);
            }
            "struct" | "enum" if has_ghost_mod => {
                let mut angle = 0usize;
                for (offset, tok) in tokens[j + 1..].iter().enumerate() {
                    match tok {
                        TokenTree::Punct(p) if p.as_char() == '<' => angle += 1,
                        TokenTree::Punct(p)
                            if p.as_char() == '>' && !is_angle_arrow(tokens, j + 1 + offset) =>
                        {
                            angle = angle.saturating_sub(1);
                        }
                        _ if angle == 0
                            && (is_semi(Some(tok)) || unwrap_brace_group(tok).is_some()) =>
                        {
                            return Some(j + 1 + offset + 1);
                        }
                        _ => {}
                    }
                }
                return None;
            }
            "group" if is_broadcast => {
                let brace = tokens[j + 1..].iter().position(|t| unwrap_brace_group(t).is_some())?;
                return Some(j + 1 + brace + 1);
            }
            "async" | "unsafe" | "exec" => j += 1,
            "extern" => {
                j += 1;
                if matches!(tokens.get(j), Some(TokenTree::Literal(_))) {
                    j += 1;
                }
            }
            "spec" | "open" => {
                has_ghost_mod = true;
                j += 1;
                if is_group(tokens.get(j), Delimiter::Parenthesis) {
                    j += 1;
                }
            }
            "proof" | "closed" | "ghost" | "tracked" => {
                has_ghost_mod = true;
                j += 1;
            }
            "uninterp" => {
                has_ghost_mod = true;
                is_uninterp = true;
                j += 1;
            }
            "broadcast" => {
                has_ghost_mod = true;
                is_broadcast = true;
                j += 1;
            }
            _ => return None,
        }
    }
}

/// Rewrites or erases a nested Verus `fn`, `spec fn`, `proof fn`, `spec const`,
/// `ghost struct`, `ghost enum`, or `broadcast group` declared at statement
/// position inside an exec body.
fn rewrite_nested_fn(
    tokens: &[TokenTree],
    i: usize,
    ctx: BraceContext,
    out: &mut Vec<TokenTree>,
) -> Option<(usize, bool)> {
    if ctx != BraceContext::Block
        || !can_start_statement(i.checked_sub(1).and_then(|idx| tokens.get(idx)))
    {
        return None;
    }
    let end = nested_item_slice_end(tokens, i)?;
    let slice: TokenStream = tokens[i..end].iter().cloned().collect();
    let (plain_fn, is_ghost, leftover) = syn::parse::Parser::parse2(
        |input: ParseStream<'_>| -> syn::Result<(TokenStream, bool, usize)> {
            let vis: syn::Visibility = input.parse()?;
            let mut is_ghost = false;
            let mut is_uninterp = false;
            let mut rust_quals = Vec::<TokenStream>::new();
            loop {
                if let Ok(fn_tok) = input.parse::<Token![fn]>() {
                    let plain = parse_verus_fn_body(
                        &[],
                        &vis,
                        is_ghost,
                        is_uninterp,
                        true,
                        &rust_quals,
                        fn_tok,
                        input,
                    )?;
                    let rem = input.parse::<TokenStream>().unwrap_or_default().into_iter().count();
                    return Ok((plain, is_ghost, rem));
                }
                if let Ok(const_tok) = input.parse::<Token![const]>() {
                    if is_const_fn_modifier_peek(input) {
                        rust_quals.push(quote!(#const_tok));
                    } else {
                        consume_ghost_const(input)?;
                        let rem =
                            input.parse::<TokenStream>().unwrap_or_default().into_iter().count();
                        return Ok((TokenStream::new(), true, rem));
                    }
                } else if input.parse::<Token![struct]>().is_ok()
                    || input.parse::<Token![enum]>().is_ok()
                {
                    consume_ghost_type_item(input)?;
                    let rem = input.parse::<TokenStream>().unwrap_or_default().into_iter().count();
                    return Ok((TokenStream::new(), true, rem));
                } else if let Ok(tok) = input.parse::<Token![async]>() {
                    rust_quals.push(quote!(#tok));
                } else if let Some(tok) = try_parse_keyword(input, "unsafe") {
                    rust_quals.push(quote!(#tok));
                } else if let Ok(tok) = input.parse::<Token![extern]>() {
                    let abi_fork = input.fork();
                    if let Ok(abi) = abi_fork.parse::<syn::LitStr>() {
                        input.advance_to(&abi_fork);
                        rust_quals.push(quote!(#tok #abi));
                    } else {
                        rust_quals.push(quote!(#tok));
                    }
                } else {
                    match consume_verus_modifier(input, &mut is_ghost, &mut is_uninterp)? {
                        VerusModifier::Continue => {}
                        VerusModifier::ErasedItem => {
                            let rem = input
                                .parse::<TokenStream>()
                                .unwrap_or_default()
                                .into_iter()
                                .count();
                            return Ok((TokenStream::new(), true, rem));
                        }
                    }
                }
            }
        },
        slice,
    )
    .ok()?;
    if is_ghost {
        pop_trailing_outer_attrs(out);
    } else {
        out.extend(plain_fn);
    }
    Some((end - leftover, is_ghost))
}

/// If `tokens[start..]` starts with `::<...>(...)`, returns `(paren_idx, end)`
/// without copying the rest of the enclosing body.
fn turbofish_call_end(tokens: &[TokenTree], start: usize) -> Option<(usize, usize)> {
    let (Some(TokenTree::Punct(c1)), Some(TokenTree::Punct(c2)), Some(TokenTree::Punct(lt))) =
        (tokens.get(start), tokens.get(start + 1), tokens.get(start + 2))
    else {
        return None;
    };
    if c1.as_char() != ':' || c2.as_char() != ':' || lt.as_char() != '<' {
        return None;
    }
    let mut depth = 1_usize;
    let mut j = start + 3;
    while j < tokens.len() && depth > 0 {
        match &tokens[j] {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => {
                let arrow = matches!(
                    tokens.get(j - 1),
                    Some(TokenTree::Punct(prev)) if prev.as_char() == '-'
                );
                if !arrow {
                    depth -= 1;
                }
            }
            TokenTree::Punct(p) if p.as_char() == ';' => return None,
            _ => {}
        }
        j += 1;
    }
    if depth != 0 {
        return None;
    }
    matches!(tokens.get(j), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
        .then_some((j, j + 1))
}

/// Rewrites `Ghost::<T>(...)` / `Tracked::<T>(...)` and non-pattern
/// `Ghost(expr)` / `Tracked(expr)` calls to `Ghost::assume_new()` /
/// `Tracked::assume_new()` before `syn::Item` parsing so arbitrary Verus spec
/// expressions inside the wrapper never reach `syn`. Any `Ghost(...)` /
/// `Tracked(...)` whose inner tokens parse as a Rust pattern stays intact for
/// AST disambiguation in [`erase_proof_expressions`].
fn rewrite_ghost_wrapper_call(
    tokens: &[TokenTree],
    i: usize,
    ctx: BraceContext,
    out: &mut Vec<TokenTree>,
) -> Option<usize> {
    if ctx == BraceContext::Type {
        return None;
    }
    let TokenTree::Ident(id) = &tokens[i] else {
        return None;
    };
    if id != "Ghost" && id != "Tracked" {
        return None;
    }
    let prev = i.checked_sub(1).and_then(|idx| tokens.get(idx));
    if matches!(prev, Some(TokenTree::Punct(p)) if matches!(p.as_char(), '.' | ':'))
        || matches!(
            prev,
            Some(TokenTree::Ident(kw))
                if matches!(
                    kw.to_string().as_str(),
                    "fn" | "struct" | "enum" | "trait" | "type" | "mod" | "impl"
                )
        )
    {
        return None;
    }
    if let Some(TokenTree::Group(g)) = tokens.get(i + 1)
        && g.delimiter() == Delimiter::Parenthesis
    {
        let candidate: TokenStream =
            [tokens[i].clone(), TokenTree::Group(g.clone())].into_iter().collect();
        if syn::parse::Parser::parse2(syn::Pat::parse_single, candidate).is_ok() {
            return None;
        }
        out.extend(quote!(#id::assume_new()));
        return Some(i + 2);
    }
    let (paren_idx, end) = turbofish_call_end(tokens, i + 1)?;
    let turbofish =
        strip_proof_blocks(tokens[i + 1..paren_idx].iter().cloned().collect(), BraceContext::Type);
    out.extend(quote!(#id #turbofish ::assume_new()));
    Some(end)
}

fn is_exec_matches_op(prev: Option<&TokenTree>, next: &TokenTree) -> bool {
    let after_operand = match prev {
        Some(TokenTree::Literal(_)) => true,
        Some(TokenTree::Ident(p)) => !matches!(
            p.to_string().as_str(),
            "if" | "while"
                | "match"
                | "return"
                | "break"
                | "let"
                | "mut"
                | "ref"
                | "in"
                | "else"
                | "as"
                | "move"
                | "const"
                | "static"
                | "unsafe"
                | "async"
                | "pub"
                | "fn"
                | "struct"
                | "enum"
                | "trait"
                | "impl"
                | "type"
                | "mod"
                | "use"
                | "for"
                | "loop"
        ),
        Some(TokenTree::Group(g)) => g.delimiter() != Delimiter::Brace,
        _ => false,
    };
    let starts_pat = matches!(next, TokenTree::Ident(_) | TokenTree::Literal(_))
        || matches!(
            next,
            TokenTree::Group(g) if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket)
        )
        || matches!(next, TokenTree::Punct(p) if matches!(p.as_char(), '&' | ':'));
    after_operand && starts_pat
}

/// Rejects unsupported Verus exec-mode operators (`&&&`, `|||`, and infix
/// `matches`) remaining in a stripped exec body so callers get a direct
/// diagnostic pointing to plain Rust equivalents.
fn reject_unsupported_exec_ops(stream: TokenStream) -> syn::Result<()> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut in_unstripped_ghost_let = false;
    let mut prev_non_attr: Option<&TokenTree> = None;
    let mut i = 0;
    while i < tokens.len() {
        if let Some((attr_len, _)) = opaque_attr_len(&tokens, i) {
            i += attr_len;
            continue;
        }
        if let Some(mac_len) = opaque_macro_len(&tokens, i) {
            prev_non_attr = tokens.get(i + mac_len - 1);
            i += mac_len;
            continue;
        }
        if is_semi(tokens.get(i)) {
            in_unstripped_ghost_let = false;
            prev_non_attr = tokens.get(i);
            i += 1;
            continue;
        }
        if is_word(tokens.get(i), "let")
            && (is_word(tokens.get(i + 1), "ghost") || is_word(tokens.get(i + 1), "tracked"))
        {
            in_unstripped_ghost_let = true;
        }
        let prev = prev_non_attr;
        match &tokens[i..] {
            [TokenTree::Punct(a), TokenTree::Punct(b), TokenTree::Punct(c), ..]
                if matches!((a.as_char(), b.as_char(), c.as_char()), ('&', '&', '&'))
                    && a.spacing() == Spacing::Joint
                    && b.spacing() == Spacing::Joint
                    && !matches!(prev, Some(TokenTree::Punct(p)) if matches!(p.as_char(), ':' | '>')) =>
            {
                return Err(syn::Error::new(
                    a.span(),
                    "`verin::verus!` does not support Verus `&&&` conjunctions in exec code; use `&&` instead (or `& & &` for nested references)",
                ));
            }
            [TokenTree::Punct(a), TokenTree::Punct(b), TokenTree::Punct(c), ..]
                if matches!((a.as_char(), b.as_char(), c.as_char()), ('|', '|', '|'))
                    && a.spacing() == Spacing::Joint
                    && b.spacing() == Spacing::Joint =>
            {
                return Err(syn::Error::new(
                    a.span(),
                    "`verin::verus!` does not support Verus `|||` disjunctions in exec code; use `||` instead (or `|| |...|` for nested closures)",
                ));
            }
            [TokenTree::Ident(id), next, ..]
                if !in_unstripped_ghost_let
                    && id == "matches"
                    && is_exec_matches_op(prev, next) =>
            {
                return Err(syn::Error::new(
                    id.span(),
                    "`verin::verus!` does not support Verus `matches` in exec code; use `core::matches!(...)` or `if let` instead",
                ));
            }
            [TokenTree::Group(g), ..] => {
                reject_unsupported_exec_ops(g.stream())?;
            }
            _ => {}
        }
        prev_non_attr = tokens.get(i);
        i += 1;
    }
    Ok(())
}

fn rebuild_stripped_group(
    tokens: &[TokenTree],
    i: usize,
    g: &Group,
    ctx: BraceContext,
    in_pattern: bool,
    open_matches: &mut Vec<usize>,
) -> Group {
    if g.delimiter() == Delimiter::None {
        let (delim, inner) = if ctx == BraceContext::Type {
            (Delimiter::None, strip_proof_blocks(g.stream(), BraceContext::Type))
        } else {
            let inner_ctx = if in_pattern { BraceContext::Pattern } else { BraceContext::NonBlock };
            let inner = strip_proof_blocks(g.stream(), inner_ctx);
            let delim = if crate::parse_util::none_group_needs_parens(&inner, &tokens[i + 1..]) {
                Delimiter::Parenthesis
            } else {
                Delimiter::None
            };
            (delim, inner)
        };
        let mut rebuilt = Group::new(delim, inner);
        rebuilt.set_span(g.span());
        return rebuilt;
    }
    let (inner, inner_erased) = if ctx == BraceContext::Type {
        match g.delimiter() {
            Delimiter::Bracket => (strip_type_bracket_group(g.stream()), false),
            Delimiter::Brace => strip_proof_blocks_inner(g.stream(), BraceContext::Block),
            _ => (strip_proof_blocks(g.stream(), BraceContext::Type), false),
        }
    } else {
        let inner_ctx = if g.delimiter() == Delimiter::Brace {
            if in_pattern && !is_word(i.checked_sub(1).and_then(|k| tokens.get(k)), "const") {
                BraceContext::Pattern
            } else if has_match_head(tokens, i, open_matches) {
                BraceContext::Match
            } else {
                BraceContext::Block
            }
        } else if in_pattern {
            BraceContext::Pattern
        } else {
            BraceContext::NonBlock
        };
        strip_proof_blocks_inner(g.stream(), inner_ctx)
    };
    let mut rebuilt = Group::new(g.delimiter(), inner);
    rebuilt.set_span(if g.delimiter() == Delimiter::Brace && inner_erased {
        Span::mixed_site()
    } else {
        g.span()
    });
    rebuilt
}

fn strip_proof_blocks_inner(stream: TokenStream, ctx: BraceContext) -> (TokenStream, bool) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut bar_state = BarState::new(ctx);
    let mut open_matches = Vec::new();
    let mut erased_proof = false;
    let mut i = 0;
    while i < tokens.len() {
        record_work(1);
        if let Some((attr_len, kept_attr)) = opaque_attr_len(&tokens, i) {
            if let Some(attr_tokens) = kept_attr {
                out.extend(attr_tokens);
            }
            i += attr_len;
            continue;
        }
        if let Some(mac_len) = opaque_macro_len(&tokens, i) {
            out.extend_from_slice(&tokens[i..i + mac_len]);
            i += mac_len;
            continue;
        }
        let ghost_len =
            is_verus_proof_block(&tokens, i, ctx).or_else(|| ghost_statement_len(&tokens, i, ctx));
        if let Some(proof_len) = ghost_len {
            pop_trailing_outer_attrs(&mut out);
            erased_proof = true;
            i += proof_len;
            continue;
        }
        if let Some(arm_len) = ghost_match_arm_len(&tokens, i, ctx)
            .or_else(|| is_verus_proof_expr(&tokens, i, ctx).then_some(2))
        {
            pop_trailing_outer_attrs(&mut out);
            let mut unit = Group::new(Delimiter::Brace, TokenStream::new());
            unit.set_span(Span::mixed_site());
            out.push(TokenTree::Group(unit));
            erased_proof = true;
            i += arm_len;
            continue;
        }
        if let Some((next, ghost_fn)) = rewrite_nested_fn(&tokens, i, ctx, &mut out) {
            erased_proof |= ghost_fn;
            i = next;
            continue;
        }
        if let Some((rewritten, next)) = rewrite_spec_fn_type(&tokens, i, ctx != BraceContext::Type)
        {
            out.extend(rewritten);
            i = next;
            continue;
        }
        if let Some(next) = rewrite_ghost_wrapper_call(&tokens, i, ctx, &mut out) {
            erased_proof = true;
            i = next;
            continue;
        }
        if !matches!(ctx, BraceContext::Type | BraceContext::Pattern)
            && let Some(next) = rewrite_loop(&tokens, i, ctx, &mut out)
                .or_else(|| rewrite_closure(&tokens, i, ctx, &mut out, &mut bar_state))
        {
            i = next;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(g) => {
                let in_pattern = ctx == BraceContext::Pattern || {
                    bar_state.advance(&out, ctx);
                    bar_state.phase == BarPhase::InPattern
                };
                out.push(TokenTree::Group(rebuild_stripped_group(
                    &tokens,
                    i,
                    g,
                    ctx,
                    in_pattern,
                    &mut open_matches,
                )));
            }
            other => {
                if is_semi(Some(other)) {
                    open_matches.clear();
                } else if is_word(Some(other), "match") {
                    open_matches.push(i);
                }
                out.push(other.clone());
            }
        }
        i += 1;
    }
    (out.into_iter().collect(), erased_proof)
}

fn sanitize_plain_type(ty: &syn::Type) -> TokenStream {
    strip_proof_blocks(quote!(#ty), BraceContext::Type)
}

fn sanitize_plain_generics(generics: &syn::Generics) -> TokenStream {
    let Some(lt) = &generics.lt_token else {
        return TokenStream::new();
    };
    let gt = &generics.gt_token;
    let params: Vec<TokenStream> = generics
        .params
        .iter()
        .map(|param| match param {
            syn::GenericParam::Const(cp) => {
                let attrs = filter_plain_attrs(&cp.attrs);
                let const_tok = &cp.const_token;
                let ident = &cp.ident;
                let colon = &cp.colon_token;
                let ty = sanitize_plain_type(&cp.ty);
                let default = cp.default.as_ref().map(|(eq, expr)| {
                    let plain = strip_proof_blocks(quote!(#expr), BraceContext::NonBlock);
                    quote!(#eq #plain)
                });
                quote!(#(#attrs)* #const_tok #ident #colon #ty #default)
            }
            other => strip_proof_blocks(quote!(#other), BraceContext::Type),
        })
        .collect();
    quote!(#lt #(#params),* #gt)
}

fn sanitize_plain_where_clause(where_clause: Option<&syn::WhereClause>) -> TokenStream {
    where_clause
        .map_or_else(TokenStream::new, |wc| strip_proof_blocks(quote!(#wc), BraceContext::Type))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemContext {
    TopLevel,
    ImplBlock,
}

struct ParsedItems {
    plain: Vec<TokenStream>,
    verus_items: Vec<TokenStream>,
}

fn slice_consumed(start: &syn::parse::ParseBuffer<'_>, end: ParseStream<'_>) -> TokenStream {
    let end_cursor = end.cursor();
    let mut cur = start.cursor();
    let mut ts = TokenStream::new();
    while let Some((tt, next)) = cur.token_tree() {
        if cur >= end_cursor {
            break;
        }
        ts.extend(core::iter::once(tt));
        cur = next;
    }
    ts
}

/// Returns `true` when `keyword` is a Verus field mode rather than a field name
/// or type. Following Verus syntax, a tuple field type after a mode may start
/// with `::` or `<T as Trait>::`.
fn is_field_modifier(input: ParseStream<'_>, keyword: &str, is_named: bool) -> bool {
    let fork = input.fork();
    if !fork.parse::<syn::Ident>().is_ok_and(|id| id == keyword) {
        return false;
    }
    if is_named {
        fork.parse::<syn::Ident>().is_ok()
    } else {
        !fork.is_empty()
            && !fork.peek(Token![,])
            && !fork.peek(Token![!])
            && !peek_turbofish_angles(&fork)
            && (!fork.peek(Token![<]) || fork.parse::<syn::TypePath>().is_ok())
    }
}

/// Strips an `exec` field modifier or rejects deprecated `ghost`/`tracked`
/// field modifiers on exec structs and enums (which would otherwise shift
/// tuple field indices or break struct literals/patterns under plain Cargo).
fn strip_exec_or_reject_ghost_field(content: ParseStream<'_>, is_named: bool) -> syn::Result<()> {
    if is_field_modifier(content, "exec", is_named) {
        drop(content.parse::<syn::Ident>());
        return Ok(());
    }
    for mode in ["ghost", "tracked"] {
        if is_field_modifier(content, mode, is_named) {
            return Err(syn::Error::new(
                content.span(),
                format!(
                    "`verin::verus!` does not support `{mode}` field modifiers on exec structs or enums; use `Ghost<T>` or `Tracked<T>` fields, or a `ghost struct` / `ghost enum`"
                ),
            ));
        }
    }
    Ok(())
}

fn parse_plain_named_fields(content: ParseStream<'_>) -> syn::Result<TokenStream> {
    let mut fields = Vec::new();
    while !content.is_empty() {
        let field_attrs = filter_plain_attrs(&content.call(syn::Attribute::parse_outer)?);
        let field_vis: syn::Visibility = content.parse()?;
        strip_exec_or_reject_ghost_field(content, true)?;
        let name: syn::Ident = content.parse()?;
        let colon: Token![:] = content.parse()?;
        let ty: syn::Type = parse_with_stripped_type_braces(content, true)?;
        let plain_ty = sanitize_plain_type(&ty);
        let comma = content.parse::<Token![,]>().ok();
        let comma_tok = comma.map_or_else(|| quote::quote_spanned!(ty.span() => ,), |c| quote!(#c));
        fields.push(quote!(#(#field_attrs)* #field_vis #name #colon #plain_ty #comma_tok));
        if comma.is_none() {
            break;
        }
    }
    if !content.is_empty() {
        return Err(content.error("expected `,` between struct fields"));
    }
    Ok(quote!(#(#fields)*))
}

fn parse_plain_tuple_fields(content: ParseStream<'_>) -> syn::Result<TokenStream> {
    let mut fields = Vec::new();
    while !content.is_empty() {
        let field_attrs = filter_plain_attrs(&content.call(syn::Attribute::parse_outer)?);
        let field_vis: syn::Visibility = content.parse()?;
        strip_exec_or_reject_ghost_field(content, false)?;
        let ty: syn::Type = parse_with_stripped_type_braces(content, true)?;
        let plain_ty = sanitize_plain_type(&ty);
        let comma = content.parse::<Token![,]>().ok();
        let comma_tok = comma.map_or_else(|| quote::quote_spanned!(ty.span() => ,), |c| quote!(#c));
        fields.push(quote!(#(#field_attrs)* #field_vis #plain_ty #comma_tok));
        if comma.is_none() {
            break;
        }
    }
    if !content.is_empty() {
        return Err(content.error("expected `,` between tuple fields"));
    }
    Ok(quote!(#(#fields)*))
}

fn consume_ghost_type_item(input: ParseStream<'_>) -> syn::Result<()> {
    let _ident: syn::Ident = input.parse()?;
    let mut generics: syn::Generics = input.parse()?;
    if input.peek(syn::token::Paren) {
        drop(input.parse::<Group>());
        generics.where_clause = input.parse()?;
        let _semi: Token![;] = input.parse()?;
        return Ok(());
    }
    generics.where_clause = input.parse()?;
    if input.peek(syn::token::Brace) {
        drop(input.parse::<Group>());
        return Ok(());
    }
    let _semi: Token![;] = input.parse()?;
    Ok(())
}

fn spanned_group(delim: Delimiter, stream: TokenStream, span: Span) -> Group {
    let mut group = Group::new(delim, stream);
    group.set_span(span);
    group
}

fn parse_plain_struct(
    attrs: &[syn::Attribute],
    vis: &syn::Visibility,
    struct_tok: Token![struct],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let ident: syn::Ident = input.parse()?;
    let mut generics: syn::Generics = parse_with_stripped_type_braces(input, true)?;
    let plain_generics = sanitize_plain_generics(&generics);
    if input.peek(syn::token::Paren) {
        let content;
        let paren = syn::parenthesized!(content in input);
        let fields = spanned_group(
            Delimiter::Parenthesis,
            parse_plain_tuple_fields(&content)?,
            paren.span.join(),
        );
        generics.where_clause = parse_with_stripped_type_braces(input, true)?;
        let semi: Token![;] = input.parse()?;
        let where_clause = sanitize_plain_where_clause(generics.where_clause.as_ref());
        return Ok(quote! {
            #(#attrs)*
            #vis #struct_tok #ident #plain_generics #fields #where_clause #semi
        });
    }
    generics.where_clause = parse_with_stripped_type_braces(input, true)?;
    let where_clause = sanitize_plain_where_clause(generics.where_clause.as_ref());
    if input.peek(syn::token::Brace) {
        let content;
        let brace = syn::braced!(content in input);
        let fields =
            spanned_group(Delimiter::Brace, parse_plain_named_fields(&content)?, brace.span.join());
        return Ok(quote! {
            #(#attrs)*
            #vis #struct_tok #ident #plain_generics #where_clause #fields
        });
    }
    let semi: Token![;] = input.parse()?;
    Ok(quote! {
        #(#attrs)*
        #vis #struct_tok #ident #plain_generics #where_clause #semi
    })
}

fn parse_plain_enum(
    attrs: &[syn::Attribute],
    vis: &syn::Visibility,
    enum_tok: Token![enum],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let ident: syn::Ident = input.parse()?;
    let mut generics: syn::Generics = parse_with_stripped_type_braces(input, true)?;
    generics.where_clause = parse_with_stripped_type_braces(input, true)?;
    let content;
    let brace = syn::braced!(content in input);
    let mut variants = Vec::new();
    while !content.is_empty() {
        let var_attrs = filter_plain_attrs(&content.call(syn::Attribute::parse_outer)?);
        let var_ident: syn::Ident = content.parse()?;
        let fields_tokens = if content.peek(syn::token::Brace) {
            let fields_content;
            let fb = syn::braced!(fields_content in content);
            let inner = spanned_group(
                Delimiter::Brace,
                parse_plain_named_fields(&fields_content)?,
                fb.span.join(),
            );
            quote!(#inner)
        } else if content.peek(syn::token::Paren) {
            let fields_content;
            let fp = syn::parenthesized!(fields_content in content);
            let inner = spanned_group(
                Delimiter::Parenthesis,
                parse_plain_tuple_fields(&fields_content)?,
                fp.span.join(),
            );
            quote!(#inner)
        } else {
            TokenStream::new()
        };
        let disc = if let Ok(eq) = content.parse::<Token![=]>() {
            let expr: syn::Expr = parse_with_stripped_type_braces(&content, false)?;
            let plain_expr = strip_proof_blocks(quote!(#expr), BraceContext::NonBlock);
            quote!(#eq #plain_expr)
        } else {
            TokenStream::new()
        };
        let comma = content.parse::<Token![,]>().ok();
        let comma_tok =
            comma.map_or_else(|| quote::quote_spanned!(var_ident.span() => ,), |c| quote!(#c));
        variants.push(quote!(#(#var_attrs)* #var_ident #fields_tokens #disc #comma_tok));
        if comma.is_none() {
            break;
        }
    }
    if !content.is_empty() {
        return Err(content.error("expected `,` between enum variants"));
    }
    let plain_generics = sanitize_plain_generics(&generics);
    let where_clause = sanitize_plain_where_clause(generics.where_clause.as_ref());
    let body = spanned_group(Delimiter::Brace, quote!(#(#variants)*), brace.span.join());
    Ok(quote! {
        #(#attrs)*
        #vis #enum_tok #ident #plain_generics #where_clause #body
    })
}

fn consume_ghost_const(input: ParseStream<'_>) -> syn::Result<()> {
    if input.parse::<Token![_]>().is_err() {
        let _ident: syn::Ident = input.parse()?;
    }
    let _colon: Token![:] = input.parse()?;
    consume_verus_spec_type(input)?;
    if input.parse::<Token![;]>().is_ok() {
        return Ok(());
    }
    let _eq: Token![=] = input.parse()?;
    let mut prev: Option<TokenTree> = None;
    let mut at_value_end = false;
    let mut in_params = false;
    while let Some((tt, _)) = input.cursor().token_tree() {
        if input.parse::<Token![;]>().is_ok() {
            return Ok(());
        }
        if !in_params && input.peek(Token![,]) {
            return Err(
                input.error("`verin::verus!` expected `;` at end of ghost `const` item before `,`")
            );
        }

        // Consume a full `as <type>` cast (including pointer/reference prefixes).
        // If parsing the type fails (for instance `x as u8 < 3`), fall through so
        // the expression scanner handles the remaining tokens.
        let cast_fork = input.fork();
        if cast_fork.parse::<Token![as]>().is_ok() && consume_verus_spec_type(&cast_fork).is_ok() {
            input.advance_to(&cast_fork);
            at_value_end = true;
            prev = None;
            continue;
        }

        // Consume turbofish (`::<...>`) or qualified path (`<...>::`) angle groups as
        // a unit so commas inside generic arguments stay inside the constant value.
        let angle_fork = input.fork();
        let is_turbofish = angle_fork.parse::<Token![::]>().is_ok();
        if (is_turbofish || !at_value_end)
            && angle_fork.peek(Token![<])
            && consume_balanced_angles(&angle_fork).is_ok()
        {
            input.advance_to(&angle_fork);
            at_value_end = is_turbofish;
            prev = None;
            continue;
        }

        // Attributes like `#[trigger]` or `#![auto]` precede an operand.
        if !at_value_end && input.parse::<Token![#]>().is_ok() {
            drop(input.parse::<Token![!]>());
            drop(input.parse::<Group>());
            prev = None;
            continue;
        }

        // Fork before advancing so macro items or macro operands can be inspected whole.
        let start = input.fork();
        let macro_fork = start.fork();
        drop(input.parse::<TokenTree>());
        if is_unexpected_item_boundary(prev.as_ref(), &tt, input)
            || (at_value_end && start.fork().parse::<syn::ImplItemMacro>().is_ok())
        {
            return Err(syn::Error::new(
                tt.span(),
                "`verin::verus!` expected `;` at end of ghost `const` item before subsequent item",
            ));
        }

        // Keep two-token operators (`||`, `<<`, `!is`, `!has`) together so their second
        // token is not misread as parameter pipes, qualified angles, or a plain identifier.
        let is_negated_verus_op = at_value_end
            && start.peek(Token![!])
            && input.fork().parse::<syn::Ident>().is_ok_and(|id| id == "is" || id == "has");
        at_value_end = if is_negated_verus_op
            || start.peek(Token![||])
            || (at_value_end && start.peek(Token![<<]))
        {
            drop(input.parse::<TokenTree>());
            false
        } else if macro_fork.parse::<syn::Macro>().is_ok() {
            // Advance past the entire macro invocation operand.
            input.advance_to(&macro_fork);
            true
        } else {
            match &tt {
                TokenTree::Punct(p) if p.as_char() == '|' => {
                    in_params = !in_params && !at_value_end;
                    false
                }
                TokenTree::Punct(p) => matches!(p.as_char(), '@' | '?'),
                TokenTree::Ident(id) => match id.to_string().as_str() {
                    "forall" | "exists" | "choose" => !input.peek(Token![|]),
                    "is" | "isnt" | "has" | "hasnt" | "matches" | "by" | "via" | "when" => {
                        !at_value_end
                    }
                    _ => {
                        start.peek(syn::Ident)
                            || start.peek(syn::LitBool)
                            || start.peek(Token![_])
                            || start.peek(Token![Self])
                    }
                },
                TokenTree::Literal(_) | TokenTree::Group(_) => true,
            }
        };
        prev = Some(tt);
    }
    Err(syn::Error::new(input.span(), "`verin::verus!` expected `;` at end of ghost `const` item"))
}

fn parse_plain_const(
    attrs: &[syn::Attribute],
    vis: &syn::Visibility,
    rust_quals: &[TokenStream],
    const_tok: Token![const],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let name_tok: TokenStream = if let Ok(underscore) = input.parse::<Token![_]>() {
        quote!(#underscore)
    } else {
        let ident: syn::Ident = input.parse()?;
        quote!(#ident)
    };
    let colon: Token![:] = input.parse()?;
    let ty: syn::Type = parse_with_stripped_type_braces(input, true)?;
    let plain_ty = sanitize_plain_type(&ty);
    if is_verus_clause_peek(input) {
        let body = consume_clauses_and_body(input, false)?;
        let plain_body = strip_proof_blocks(body.stream(), BraceContext::Block);
        reject_unsupported_exec_ops(plain_body.clone())?;
        let body_span = body.span();
        let rebuilt_body = spanned_group(Delimiter::Brace, plain_body, body_span);
        let tail = quote::quote_spanned!(body_span => = #rebuilt_body ;);
        return Ok(quote! {
            #(#attrs)*
            #vis #(#rust_quals)* #const_tok #name_tok #colon #plain_ty #tail
        });
    }
    let eq: Token![=] = input.parse()?;
    let mut raw_expr = TokenStream::new();
    let mut semi = None;
    while let Ok(tt) = input.parse::<TokenTree>() {
        if matches!(tt, TokenTree::Punct(ref p) if p.as_char() == ';') {
            semi = Some(tt);
            break;
        }
        raw_expr.extend(core::iter::once(tt));
    }
    let Some(semi) = semi else {
        return Err(syn::Error::new(
            input.span(),
            "`verin::verus!` expected `;` at end of `const` item",
        ));
    };
    let plain_expr = strip_proof_blocks(raw_expr, BraceContext::NonBlock);
    reject_unsupported_exec_ops(plain_expr.clone())?;
    let _validated: syn::Expr = syn::parse2(plain_expr.clone())?;
    Ok(quote! {
        #(#attrs)*
        #vis #(#rust_quals)* #const_tok #name_tok #colon #plain_ty #eq #plain_expr #semi
    })
}

fn try_parse_plain_impl_only_item(
    attrs: &[syn::Attribute],
    input: ParseStream<'_>,
) -> syn::Result<Option<TokenStream>> {
    let type_fork = input.fork();
    let vis_opt = type_fork.parse::<syn::Visibility>().ok();
    let def_opt = type_fork.parse::<Token![default]>().ok();
    if let Ok(type_tok) = type_fork.parse::<Token![type]>() {
        let modern_fork = input.fork();
        let modern_err = match parse_with_stripped_type_braces::<syn::ImplItemType>(
            &modern_fork,
            true,
        ) {
            Ok(ty_item) => {
                input.advance_to(&modern_fork);
                let vis = &ty_item.vis;
                let defaultness = &ty_item.modifiers.defaultness;
                let type_tok = &ty_item.type_token;
                let ident = &ty_item.ident;
                let plain_generics = sanitize_plain_generics(&ty_item.generics);
                let eq = &ty_item.eq_token;
                let plain_ty = sanitize_plain_type(&ty_item.ty);
                let plain_where =
                    sanitize_plain_where_clause(ty_item.generics.where_clause.as_ref());
                let semi = &ty_item.semi_token;
                return Ok(Some(quote! {
                    #(#attrs)*
                    #vis #defaultness #type_tok #ident #plain_generics #eq #plain_ty #plain_where #semi
                }));
            }
            Err(err) => err,
        };
        let legacy_fork = type_fork.fork();
        let legacy = (|| -> syn::Result<TokenStream> {
            let ident: syn::Ident = legacy_fork.parse()?;
            let generics: syn::Generics = parse_with_stripped_type_braces(&legacy_fork, true)?;
            let where_before: syn::WhereClause =
                parse_with_stripped_type_braces(&legacy_fork, true)?;
            let eq: Token![=] = legacy_fork.parse()?;
            let ty: syn::Type = parse_with_stripped_type_braces(&legacy_fork, true)?;
            let semi: Token![;] = legacy_fork.parse()?;
            let plain_generics = sanitize_plain_generics(&generics);
            let plain_where_before = sanitize_plain_where_clause(Some(&where_before));
            let plain_ty = sanitize_plain_type(&ty);
            Ok(quote! {
                #(#attrs)*
                #vis_opt #def_opt #type_tok #ident #plain_generics #plain_where_before #eq #plain_ty #semi
            })
        })();
        if let Ok(tokens) = legacy {
            input.advance_to(&legacy_fork);
            return Ok(Some(tokens));
        }
        return Err(modern_err);
    }

    let mac_fork = input.fork();
    if mac_fork.parse::<syn::Path>().is_ok() && mac_fork.peek(Token![!]) {
        let mut mac_item: syn::ImplItemMacro = input.parse()?;
        mac_item.attrs = attrs.to_vec();
        return Ok(Some(quote!(#mac_item)));
    }

    Ok(None)
}

fn parse_impl_item(
    attrs: &[syn::Attribute],
    impl_quals: &[TokenStream],
    impl_tok: Token![impl],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let mut generics: syn::Generics = parse_with_stripped_type_braces(input, true)?;

    let trait_part = {
        let fork = input.fork();
        let bang = fork.parse::<Token![!]>().ok();
        let trait_res =
            parse_with_stripped_type_braces::<syn::Path>(&fork, true).and_then(|path| {
                let for_tok: Token![for] = fork.parse()?;
                Ok((path, for_tok))
            });
        if let Ok((path, for_tok)) = trait_res {
            input.advance_to(&fork);
            let plain_path = strip_proof_blocks(quote!(#path), BraceContext::Type);
            quote!(#bang #plain_path #for_tok)
        } else {
            TokenStream::new()
        }
    };

    let self_ty: syn::Type = parse_with_stripped_type_braces(input, true)?;
    let plain_self_ty = sanitize_plain_type(&self_ty);
    generics.where_clause = parse_with_stripped_type_braces(input, true)?;
    let content;
    let brace = syn::braced!(content in input);
    let inner_attrs = filter_plain_attrs(&content.call(syn::Attribute::parse_inner)?);
    let inner = parse_items_in_ctx(&content, ItemContext::ImplBlock)?;
    let inner_items = inner.plain;
    // Drop an inherent `impl` whose items were all erased (e.g. for a `ghost struct`),
    // while keeping originally empty `impl` blocks and trait `impl`s.
    if trait_part.is_empty()
        && !inner_items.is_empty()
        && inner_items.iter().all(TokenStream::is_empty)
    {
        return Ok(TokenStream::new());
    }
    let plain_generics = sanitize_plain_generics(&generics);
    let where_clause = sanitize_plain_where_clause(generics.where_clause.as_ref());
    let body = spanned_group(
        Delimiter::Brace,
        quote!(#(#inner_attrs)* #(#inner_items)*),
        brace.span.join(),
    );
    Ok(quote! {
        #(#attrs)*
        #(#impl_quals)* #impl_tok #plain_generics #trait_part #plain_self_ty #where_clause #body
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_verus_fn_body(
    attrs: &[syn::Attribute],
    vis: &syn::Visibility,
    is_ghost: bool,
    is_uninterp: bool,
    nested: bool,
    rust_quals: &[TokenStream],
    fn_tok: Token![fn],
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let fn_ident: syn::Ident = input.parse()?;
    let generics: syn::Generics = parse_with_stripped_type_braces(input, true)?;

    let Ok(params_group) = input.parse::<Group>() else {
        return Err(syn::Error::new(
            input.span(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    };
    if params_group.delimiter() != Delimiter::Parenthesis {
        return Err(syn::Error::new(
            params_group.span(),
            "`verin::verus!` expected a parameter list `(...)` after `fn`",
        ));
    }

    if is_ghost {
        consume_ghost_remainder(input, is_uninterp, nested)?;
        return Ok(TokenStream::new());
    }

    let ret_tokens = if let Ok(arrow) = input.parse::<Token![->]>() {
        let ty = if let Some(named_ty) = try_parse_named_return(input) {
            named_ty
        } else {
            parse_with_stripped_type_braces::<syn::Type>(input, true)?
        };
        let plain_ty = sanitize_plain_type(&ty);
        quote!(#arrow #plain_ty)
    } else {
        TokenStream::new()
    };

    let where_tokens = strip_proof_blocks(parse_verus_where_clause(input), BraceContext::Type);
    let body = consume_clauses_and_body(input, nested)?;

    let plain_params = strip_proof_blocks(params_group.stream(), BraceContext::Type);
    let rebuilt_params = spanned_group(Delimiter::Parenthesis, plain_params, params_group.span());
    let plain_generics = sanitize_plain_generics(&generics);
    let plain_body = strip_proof_blocks(body.stream(), BraceContext::Block);
    reject_unsupported_exec_ops(plain_body.clone())?;
    let rebuilt_body = spanned_group(Delimiter::Brace, plain_body, body.span());
    Ok(quote! {
        #(#attrs)*
        #vis #(#rust_quals)* #fn_tok #fn_ident #plain_generics #rebuilt_params #ret_tokens #where_tokens #rebuilt_body
    })
}

fn is_const_fn_modifier_word(name: &str) -> bool {
    matches!(
        name,
        "unsafe" | "exec" | "spec" | "proof" | "open" | "closed" | "broadcast" | "uninterp"
    )
}

fn is_const_fn_modifier_token(tokens: &[TokenTree], idx: usize) -> bool {
    let Some(TokenTree::Ident(id)) = tokens.get(idx) else {
        return false;
    };
    let name = id.to_string();
    matches!(name.as_str(), "fn" | "extern")
        || (is_const_fn_modifier_word(&name)
            && tokens.get(idx + 1).is_none_or(|t| t.to_string() != ":"))
}

fn is_const_fn_modifier_peek(input: ParseStream<'_>) -> bool {
    if input.peek(Token![fn]) || input.peek(Token![extern]) {
        return true;
    }
    let fork = input.fork();
    fork.call(syn::Ident::parse_any)
        .is_ok_and(|id| is_const_fn_modifier_word(&id.to_string()) && !fork.peek(Token![:]))
}

enum VerusModifier {
    Continue,
    ErasedItem,
}

fn consume_verus_modifier(
    input: ParseStream<'_>,
    is_ghost: &mut bool,
    is_uninterp: &mut bool,
) -> syn::Result<VerusModifier> {
    let ident: syn::Ident = input.fork().parse().map_err(|_| {
        syn::Error::new(
            input.span(),
            "`verin::verus!` supports `fn`, `impl`, `struct`, `enum`, `const`, and `type` items",
        )
    })?;
    match ident.to_string().as_str() {
        "spec" => {
            drop(input.parse::<syn::Ident>());
            consume_checked(input);
            *is_ghost = true;
            Ok(VerusModifier::Continue)
        }
        "proof" | "ghost" | "tracked" => {
            drop(input.parse::<syn::Ident>());
            *is_ghost = true;
            Ok(VerusModifier::Continue)
        }
        "uninterp" => {
            drop(input.parse::<syn::Ident>());
            *is_ghost = true;
            *is_uninterp = true;
            Ok(VerusModifier::Continue)
        }
        "open" => {
            drop(input.parse::<syn::Ident>());
            if input.peek(syn::token::Paren) {
                drop(input.parse::<Group>());
            }
            Ok(VerusModifier::Continue)
        }
        "broadcast" => {
            drop(input.parse::<syn::Ident>());
            if input.fork().parse::<syn::Ident>().is_ok_and(|id| id == "group") {
                drop(input.parse::<syn::Ident>());
                let _group_name: syn::Ident = input.parse()?;
                let group_body: Group = input.parse()?;
                if group_body.delimiter() != Delimiter::Brace {
                    return Err(syn::Error::new(
                        group_body.span(),
                        "`verin::verus!` expected `{ ... }` body on `broadcast group`",
                    ));
                }
                drop(input.parse::<Token![;]>());
                return Ok(VerusModifier::ErasedItem);
            }
            if input.parse::<Token![use]>().is_ok() {
                consume_broadcast_use(input)?;
                return Ok(VerusModifier::ErasedItem);
            }
            Ok(VerusModifier::Continue)
        }
        "closed" | "exec" => {
            drop(input.parse::<syn::Ident>());
            Ok(VerusModifier::Continue)
        }
        _ => Err(syn::Error::new(
            ident.span(),
            "`verin::verus!` supports `fn`, `impl`, `struct`, `enum`, `const`, and `type` items",
        )),
    }
}

/// Sanitize a top-level `type` alias for plain Rust compilation.
fn parse_plain_type_alias(
    attrs: &[syn::Attribute],
    vis: &syn::Visibility,
    input: ParseStream<'_>,
) -> syn::Result<TokenStream> {
    let alias = parse_with_stripped_type_braces::<syn::ItemType>(input, true)?;
    let syn::ItemType { type_token, ident, generics, eq_token, ty, semi_token, .. } = &alias;
    let plain_generics = sanitize_plain_generics(generics);
    let plain_where = sanitize_plain_where_clause(generics.where_clause.as_ref());
    let plain_ty = sanitize_plain_type(ty);
    Ok(quote! {
        #(#attrs)*
        #vis #type_token #ident #plain_generics #plain_where #eq_token #plain_ty #semi_token
    })
}

fn parse_verus_vis_item(
    attrs: &[syn::Attribute],
    input: ParseStream<'_>,
    ctx: ItemContext,
) -> syn::Result<(TokenStream, Option<syn::Ident>)> {
    let vis: syn::Visibility = input.parse()?;
    let mut is_ghost = false;
    let mut is_uninterp = false;
    let mut rust_quals = Vec::<TokenStream>::new();

    loop {
        if let Ok(fn_tok) = input.parse::<Token![fn]>() {
            return Ok((
                parse_verus_fn_body(
                    attrs,
                    &vis,
                    is_ghost,
                    is_uninterp,
                    false,
                    &rust_quals,
                    fn_tok,
                    input,
                )?,
                None,
            ));
        }
        if let Ok(const_tok) = input.parse::<Token![const]>() {
            if is_const_fn_modifier_peek(input) {
                rust_quals.push(quote!(#const_tok));
                continue;
            }
            let only_default_in_impl = ctx == ItemContext::ImplBlock
                && rust_quals.len() == 1
                && rust_quals[0].to_string() == "default";
            if !rust_quals.is_empty() && !only_default_in_impl {
                return Err(syn::Error::new(
                    const_tok.span,
                    "`verin::verus!` does not allow function qualifiers on `const` items",
                ));
            }
            if is_ghost {
                consume_ghost_const(input)?;
                return Ok((TokenStream::new(), None));
            }
            return Ok((parse_plain_const(attrs, &vis, &rust_quals, const_tok, input)?, None));
        }
        if let Ok(struct_tok) = input.parse::<Token![struct]>() {
            if ctx != ItemContext::TopLevel || !rust_quals.is_empty() {
                return Err(syn::Error::new(
                    struct_tok.span,
                    "`verin::verus!` only supports `struct` items at top level",
                ));
            }
            if is_ghost {
                consume_ghost_type_item(input)?;
                return Ok((TokenStream::new(), None));
            }
            return Ok((parse_plain_struct(attrs, &vis, struct_tok, input)?, None));
        }
        if let Ok(enum_tok) = input.parse::<Token![enum]>() {
            if ctx != ItemContext::TopLevel || !rust_quals.is_empty() {
                return Err(syn::Error::new(
                    enum_tok.span,
                    "`verin::verus!` only supports `enum` items at top level",
                ));
            }
            let pub_enum_ident = matches!(vis, syn::Visibility::Public(_))
                .then(|| input.fork().parse::<syn::Ident>().ok())
                .flatten();
            if is_ghost {
                consume_ghost_type_item(input)?;
                return Ok((TokenStream::new(), pub_enum_ident));
            }
            return Ok((parse_plain_enum(attrs, &vis, enum_tok, input)?, pub_enum_ident));
        }
        if ctx == ItemContext::TopLevel
            && !is_ghost
            && rust_quals.is_empty()
            && input.peek(Token![type])
        {
            return Ok((parse_plain_type_alias(attrs, &vis, input)?, None));
        }
        if let Ok(tok) = input.parse::<Token![async]>() {
            rust_quals.push(quote!(#tok));
        } else if let Some(tok) = try_parse_keyword(input, "unsafe") {
            rust_quals.push(quote!(#tok));
        } else if let Ok(tok) = input.parse::<Token![extern]>() {
            let abi_fork = input.fork();
            if let Ok(abi) = abi_fork.parse::<syn::LitStr>() {
                input.advance_to(&abi_fork);
                rust_quals.push(quote!(#tok #abi));
            } else {
                rust_quals.push(quote!(#tok));
            }
        } else if let Some(tok) =
            (ctx == ItemContext::ImplBlock).then(|| input.parse::<Token![default]>().ok()).flatten()
        {
            rust_quals.push(quote!(#tok));
        } else if matches!(
            consume_verus_modifier(input, &mut is_ghost, &mut is_uninterp)?,
            VerusModifier::ErasedItem
        ) {
            return Ok((TokenStream::new(), None));
        }
    }
}

fn try_parse_impl_header(input: ParseStream<'_>) -> Option<(Vec<TokenStream>, Token![impl])> {
    let fork = input.fork();
    let mut quals = Vec::new();
    if let Ok(tok) = fork.parse::<Token![default]>() {
        quals.push(quote!(#tok));
    }
    if let Some(tok) = try_parse_keyword(&fork, "unsafe") {
        quals.push(quote!(#tok));
    }
    let impl_tok: Token![impl] = fork.parse().ok()?;
    input.advance_to(&fork);
    Some((quals, impl_tok))
}

fn parse_items_in_ctx(input: ParseStream<'_>, ctx: ItemContext) -> syn::Result<ParsedItems> {
    let mut plain = Vec::new();
    let mut verus_items = Vec::new();
    while !input.is_empty() {
        let item_start = input.fork();
        let attrs = filter_plain_attrs(&input.call(syn::Attribute::parse_outer)?);
        let pub_enum_ident = if let Some((impl_quals, impl_tok)) = try_parse_impl_header(input) {
            if ctx != ItemContext::TopLevel {
                return Err(syn::Error::new(
                    impl_tok.span,
                    "`verin::verus!` only supports `impl` items at top level",
                ));
            }
            plain.push(parse_impl_item(&attrs, &impl_quals, impl_tok, input)?);
            None
        } else {
            if ctx == ItemContext::ImplBlock
                && let Some(impl_only) = try_parse_plain_impl_only_item(&attrs, input)?
            {
                plain.push(impl_only);
                continue;
            }
            let (plain_item, enum_ident) = parse_verus_vis_item(&attrs, input, ctx)?;
            plain.push(plain_item);
            enum_ident
        };
        if ctx == ItemContext::TopLevel {
            let raw_item = slice_consumed(&item_start, input);
            if pub_enum_ident.is_some() {
                verus_items.push(quote! {
                    #[doc(hidden)]
                    #raw_item
                });
            } else {
                verus_items.push(raw_item);
            }
        }
    }
    Ok(ParsedItems { plain, verus_items })
}

// Empty `proof {}` in expression position evaluates to `()` in Verus, and
// simple `Ghost(x)` / `Tracked(x)` forms erase to `::assume_new()` in
// expression position and `Ghost { .. }` / `Tracked { .. }` in pattern
// position. Parsing the item via `syn` separates expressions from patterns,
// paths, and macro bodies cleanly.
#[derive(Default)]
struct PlainVerusRewriter {
    changed: bool,
}

impl syn::visit_mut::VisitMut for PlainVerusRewriter {
    fn visit_expr_mut(&mut self, expr: &mut syn::Expr) {
        match expr {
            syn::Expr::Struct(lit)
                if lit.path.is_ident("proof") && lit.fields.is_empty() && lit.rest.is_none() =>
            {
                let attrs = &lit.attrs;
                *expr = syn::parse_quote!(#(#attrs)* ());
                self.changed = true;
            }
            syn::Expr::Call(call) if call.args.len() == 1 => {
                if let syn::Expr::Path(path) = call.func.as_ref()
                    && path.qself.is_none()
                    && (path.path.is_ident("Ghost") || path.path.is_ident("Tracked"))
                {
                    let id = &path.path;
                    let attrs = &call.attrs;
                    *expr = syn::parse_quote!(#(#attrs)* #id::assume_new());
                    self.changed = true;
                    return;
                }
                syn::visit_mut::visit_expr_mut(self, expr);
            }
            _ => syn::visit_mut::visit_expr_mut(self, expr),
        }
    }

    fn visit_pat_mut(&mut self, pat: &mut syn::Pat) {
        if let syn::Pat::TupleStruct(pts) = pat
            && is_irrefutable_wrapper_tuple_struct(pts)
        {
            let id = &pts.path;
            let attrs = &pts.attrs;
            *pat = syn::parse_quote!(#(#attrs)* #id { .. });
            self.changed = true;
            return;
        }
        syn::visit_mut::visit_pat_mut(self, pat);
    }
}

fn is_irrefutable_wrapper_tuple_struct(pts: &syn::PatTupleStruct) -> bool {
    pts.qself.is_none()
        && pts.elems.len() == 1
        && (pts.path.is_ident("Ghost") || pts.path.is_ident("Tracked"))
        && pts.elems.iter().all(is_irrefutable_wrapper_inner_pat)
}

fn is_irrefutable_wrapper_inner_pat(pat: &syn::Pat) -> bool {
    match pat {
        syn::Pat::Wild(_) => true,
        syn::Pat::Ident(id) => {
            id.subpat.is_none()
                && !id.ident.to_string().trim_start_matches("r#").starts_with(char::is_uppercase)
        }
        syn::Pat::Tuple(t) => t.elems.iter().all(is_irrefutable_wrapper_inner_pat),
        syn::Pat::Paren(p) => is_irrefutable_wrapper_inner_pat(&p.pat),
        syn::Pat::TupleStruct(pts) => is_irrefutable_wrapper_tuple_struct(pts),
        _ => false,
    }
}

fn needs_ast_erasure(tokens: TokenStream) -> bool {
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Ident(id) if id == "proof" => {
                if matches!(
                    tokens.peek(),
                    Some(TokenTree::Group(g))
                        if g.delimiter() == Delimiter::Brace && g.stream().is_empty()
                ) {
                    return true;
                }
            }
            TokenTree::Ident(id) if id == "Ghost" || id == "Tracked" => {
                if matches!(
                    tokens.peek(),
                    Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
                ) {
                    return true;
                }
            }
            TokenTree::Group(g) if needs_ast_erasure(g.stream()) => return true,
            _ => {}
        }
    }
    false
}

fn erase_proof_expressions(tokens: TokenStream) -> TokenStream {
    use syn::visit_mut::VisitMut;
    if !needs_ast_erasure(tokens.clone()) {
        return tokens;
    }
    let Ok(mut item) = syn::parse2::<syn::Item>(tokens.clone()) else {
        return quote! {
            ::core::compile_error!("cannot disambiguate `proof {}` in this item; use `r#proof {}` for a struct or put the proof in its own block");
        };
    };
    let mut rewriter = PlainVerusRewriter::default();
    rewriter.visit_item_mut(&mut item);
    if rewriter.changed { quote!(#item) } else { tokens }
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
            "`verin::verus!` requires at least one item",
        ));
    }

    let parsed = syn::parse::Parser::parse2(
        |stream: ParseStream<'_>| parse_items_in_ctx(stream, ItemContext::TopLevel),
        input.clone(),
    )?;
    let plain_items = parsed.plain.into_iter().map(erase_proof_expressions);
    let verus_items =
        parsed.verus_items.into_iter().map(crate::parse_util::preserve_expr_none_groups);

    Ok(quote! {
        ::verin::__verin_if_not_verus! {
            #(#plain_items)*
        }

        ::verin::__verin_if_verus! {
            use ::verin::__private::vstd::array::ArrayAdditionalSpecFns as _;

            use ::verin::__private::vstd::prelude::{
                SpecAdd as _, SpecEuclideanMod as _, SpecEuclideanOrRealDiv as _, SpecMul as _,
                SpecOrd as _, SpecSub as _, View as _,
            };

            ::verin::__private::verus! {
                #(#verus_items)*
            }
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_loop_expansion(input: &TokenStream, plain_rust: &TokenStream) {
    let expanded = expand(&quote!(fn f() { #input })).unwrap().to_string();
    let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
    let expected = quote!(::verin::__verin_if_not_verus! { fn f() { #plain_rust } });
    assert_eq!(plain.trim(), expected.to_string());
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_loop_casts(value: &TokenStream) {
    for ty in [
        quote!(_),
        quote!(*const _),
        quote!(*mut Pair<u8, _>),
        quote!(&dyn Rule),
        quote!(&'static mut u8),
        quote!(fn(u8) -> u8),
        quote!(for<'a> fn(&'a u8) -> &'a u8),
        "unsafe extern \"C\" fn(u8)".parse().unwrap(),
        quote!((u8, _)),
        quote!([u8; 2]),
        quote!(<T as Rule>::Out),
        quote!(::m::Pair<u8, u16>),
        quote!(byte!()),
    ] {
        for rest in [quote!(), quote!(== q), quote!(, a)] {
            assert_loop_expansion(
                &quote!(loop invariant p as #ty #rest, { #value };),
                &quote!(loop { #value };),
            );
        }
    }
    for op in [
        "==>", "<==>", "<==", "=~=", "=~~=", "!~=", "!~~=", "===", "!==", "==", "!=", "<=", ">=",
        ">", ">>", "&&", "||", "&", "|", "^", "+", "-", "*", "/", "%", "is", "isnt", "!is", "has",
        "hasnt", "!has", "matches",
    ] {
        let spec: TokenStream = format!("x as int {op} y").parse().unwrap();
        assert_loop_expansion(
            &quote!(loop invariant #spec, { #value };),
            &quote!(loop { #value };),
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_loop_iterators() {
    assert_loop_expansion(
        &quote!(while c invariant { break } while d invariant true { break; }),
        &quote!(while c { break } while d { break; }),
    );
    assert_loop_expansion(
        &quote!(for i in invariant.. invariant true { break; }),
        &quote!(for i in invariant.. {
            break;
        }),
    );
    assert_loop_expansion(
        &quote!(while c invariant { b } *x = 1; g();),
        &quote!(while c { b } *x = 1; g();),
    );
    assert_loop_expansion(
        &quote!(while c invariant { ready } decreases 1int, { break; }),
        &quote!(while c {
            break;
        }),
    );
    assert_loop_expansion(
        &quote!(while c invariant { ready } as bool, { break; }),
        &quote!(while c {
            break;
        }),
    );
    for body in [
        quote!({}),
        quote!({
            a = b;
        }),
    ] {
        for rest in [quote!({ return true; } false), quote!({}), quote!(g();)] {
            assert_loop_expansion(
                &quote!(while c invariant #body #rest),
                &quote!(while c #body #rest),
            );
        }
        assert_loop_expansion(
            &quote!(while c invariant #body { proof { p(); } return true; } false),
            &quote!(while c #body { return true; } false),
        );
        assert_loop_expansion(
            &quote!(while c invariant #body while d invariant true #body),
            &quote!(while c #body while d #body),
        );
    }
    assert_loop_expansion(&quote!(while c invariant { b? } g();), &quote!(while c { b? } g();));
    assert_loop_expansion(
        &quote!(let s = S { done: while c invariant {}, ..old };),
        &quote!(let s = S { done: while c {}, ..old };),
    );
    assert_loop_expansion(
        &quote!(let s = S { done: loop invariant { break }, b };),
        &quote!(let s = S { done: loop { break }, b };),
    );
    assert_loop_expansion(
        &quote!(let s = S { done: loop invariant { break }, ..old };),
        &quote!(let s = S { done: loop { break }, ..old };),
    );
    let update = quote!(let s = S { done: for _ in 0..invariant {}, ..S { done: (), b: true } };);
    assert_loop_expansion(&update, &update);
    assert_loop_expansion(
        &quote!(while ready invariant decreases n, { break; }),
        &quote!(while ready {
            break;
        }),
    );
    let comma = quote!(,);
    let field = quote!(S { done: for _ in 0..invariant {} #comma });
    assert_loop_expansion(&field, &field);
    for input in ["for _ in it:&xs {}", "for _ in it:&xs invariant true, {}"] {
        assert_loop_expansion(&input.parse().unwrap(), &quote!(for _ in &xs {}));
    }
    let named = quote!(S { done: for _ in it: xs {} #comma });
    assert_loop_expansion(&named, &quote!(S { done: for _ in xs {} #comma }));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_loop_operators(value: &TokenStream) {
    for spec in [
        quote!(#value ==> #value@),
        quote!(a <==> b),
        quote!(a <== b),
        quote!(0 <= i <= 1),
        quote!(a =~= b),
        quote!(a =~~= b),
        quote!(a === b),
        quote!(a !== b),
        "&&& a &&& b".parse().unwrap(),
        "||| a ||| b".parse().unwrap(),
        quote!(x !is Some),
        quote!(s !has x),
        quote!(x isnt Some),
        quote!(s hasnt x),
        quote!(a !~= b),
        quote!(a !~~= b),
        quote!(x matches E::V {}),
        quote!(x matches E::V { y: 1 | 2, .. } ==> a),
        quote!(x is Some),
        quote!(x matches Some(y) ==> y > 0),
        quote!(s has x),
        quote!(x->0 == 1),
        quote!(a ==> b decreases n - i),
        quote!(a ==> b, ensures a),
        quote!(exists|k: int| 0 <= k < i && v[k] == 0),
        quote!(forall|k: int| #![trigger v[k]] 0 <= k ==> v[k] == 0),
        quote!(a || exists|k: int| 0 <= k < i && v[k] == 0),
        quote!(a && !forall|k: int| 0 <= k ==> v[k] == 0),
        quote!(a.forall || b <= 1),
        quote!(forall|f: spec_fn(int) -> int| f(0) == f(0)),
        quote!(a ==> exists|f: spec_fn(int, int) -> bool, k: int| f(0, k)),
        quote!(valid::<spec_fn(int) -> int>(f)),
        quote!(<S<spec_fn(int) -> int> as Rule>::valid(f) ==> a),
        quote!(f == g as spec_fn(int) -> int),
        quote!(E::<spec_fn(int) -> int>::V(f) == a),
        quote!(*final(x) == 0),
        quote!(final(x)@ == old(x)@.push(1)),
        quote!(x->Some_0.y == 1int),
        "x matches Some(y) &&& y is A".parse().unwrap(),
        quote!((a, b) == f(|k: spec_fn(int) -> int| k(0))),
        quote!(i < <Pair<u8, u16>>::MAX),
        quote!(i <= <Pair<u8, u16>>::MAX),
        quote!(i << <Pair<u8, u16>>::BITS),
        quote!(i < <S<u8> as Rule>::MAX),
        quote!(a[b@] == a[#[trigger] b@]),
        quote!(n <= 2 as Id<usize>),
        quote!(a << 2 == b >> 1),
        quote!(a ==> f::<T, U>(b)),
        quote!(a ==> !b),
        quote!(a ==> #[trigger] b),
        quote!(a ==> if b { true } else { false }),
        quote!(if x is Some { a } else { b }),
        quote!(a ==> if x isnt Some { a } else if s has x { b } else { a }),
        quote!(if let Some(y) = x { y is A } else { b } ==> a),
        quote!(match x is Some { true => a, _ => b }),
    ] {
        for comma in [quote!(), quote!(,)] {
            assert_loop_expansion(
                &quote!(while ready invariant #spec #comma { #value } && Empty {};),
                &quote!(while ready { #value } && Empty {};),
            );
        }
    }
    assert_loop_casts(value);
    assert_loop_expansion(
        &quote!(loop
            invariant
                0 <= count <= MAX,
                count as int <= raw@.len(),
                forall|j: int| 0 <= j && j < count as int ==> (#[trigger] out@[j]) == raw@[j],
            ensures
                out@.len() == if raw@.len() <= MAX as nat { raw@.len() } else { MAX as nat },
                out@ =~= raw@.subrange(0, out@.len() as int),
            decreases MAX - count,
            { #value } && if ready { return false; }; true),
        &quote!(loop { #value } && if ready { return false; }; true),
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_clause_boundaries(value: &TokenStream) {
    assert_loop_expansion(
        &quote!(for i in 0.. invariant { #value }, { break; }),
        &quote!(for i in 0.. {
            break;
        }),
    );
    let args = quote!(f(for i in 0..invariant { #value }, { next() }));
    assert_loop_expansion(&args, &args);
    assert_loop_expansion(
        &quote!(while ready invariant { arr }[0] == 1 { #value }),
        &quote!(while ready { #value }),
    );
    assert_loop_expansion(
        &quote!(for i in it: 0..#value { break; }),
        &quote!(for i in 0..#value { break; }),
    );
    assert_loop_expansion(
        &quote!(while ready invariant #value, true, decreases 1, { break; }),
        &quote!(while ready {
            break;
        }),
    );
    for spec in [
        quote!(#value ensures true),
        quote!(#value@ <= 2),
        quote!(#value is Some),
        quote!(#value matches Some(_)),
        quote!(forall == true),
        quote!(forall|i: int| i >= 0),
        quote!(exists|i: int| i >= 0),
        quote!(choose|i: int| i >= 0),
        quote!(#value :+ <T as X>::v),
        quote!({ #value }),
        quote!(if #value { true } else { false }),
        quote!(match #value { _ => true }),
    ] {
        assert_loop_expansion(
            &quote!(loop invariant #spec { break; }),
            &quote!(loop {
                break;
            }),
        );
    }
    for rest in [quote!(), quote!(&& Empty {};), quote!(&&Empty {})] {
        assert_loop_expansion(
            &quote!(loop invariant { break; } #rest),
            &quote!(loop { break; } #rest),
        );
    }
    let pair = quote!((for i in 0..1 invariant {}, { next() }));
    assert_loop_expansion(
        &quote!(f(loop invariant { break; } && Empty {})),
        &quote!(f(loop {
            break;
        } && Empty {})),
    );
    let fragments = quote!(for @; loop foo; for i in 0..+invariant; while; for i in xs; for i in xs::iter() {} for i in +;);
    assert_loop_expansion(&fragments, &fragments);
    assert_loop_expansion(&pair, &quote!((for i in 0..1 {}, { next() })));
    assert_loop_iterators();
    assert_loop_expansion(
        &quote!(loop invariant #value ==> true, { break; }),
        &quote!(loop {
            break;
        }),
    );
    assert_loop_expansion(
        &quote!(loop invariant 0 <= i <= 1, { break; }),
        &quote!(loop {
            break;
        }),
    );
    assert_loop_expansion(
        &quote!(for i in 0.. invariant #value, { break; }),
        &quote!(for i in 0.. {
            break;
        }),
    );
    assert_loop_expansion(
        &quote!(while let Some(i) = next() invariant #value { break; }),
        &quote!(while let Some(i) = next() {
            break;
        }),
    );
    assert_invalid_loop_clauses(value);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn assert_invalid_loop_clauses(value: &TokenStream) {
    for invalid in [
        quote!(loop invariant #value nonsense {}),
        quote!(while ready invariant true;),
        quote!(loop invariant true,),
        quote!(loop invariant true,;),
        quote!(loop invariant true),
        quote!(loop invariant #value : - 1 {}),
        quote!(loop invariant true ==> true;),
        quote!(loop invariant x as ;),
        quote!(loop invariant x matches ==> true {}),
        quote!(loop invariant # + x {}),
        quote!(loop invariant forall|i {}),
        quote!(loop invariant x as as {}),
        quote!(loop invariant x < {}),
        quote!(loop invariant if x),
        quote!(loop invariant @ {}),
        quote!(loop invariant ==> true {}),
        quote!(loop invariant true ==> true),
        quote!(loop invariant p.. .x {}),
        quote!(loop invariant if let + = x {}),
        quote!(loop invariant || while i < 2 invariant true;),
        quote!(loop invariant || loop invariant true;),
        quote!(loop invariant || for + {}),
        quote!(loop invariant || for i in 0..1 invariant true;),
    ] {
        let expanded = expand(&quote!(fn f() { #invalid })).unwrap().to_string();
        assert!(expanded.contains("cannot determine loop body"));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use proc_macro2::{TokenStream, TokenTree};
        use quote::{format_ident, quote};

        use super::super::{
            WORK_TOKENS, expand, parse_expr_prefix_end, prefix_end, starts_statement,
        };

        #[test]
        fn erases_empty_proof_blocks_consistently_with_verus() {
            let input = quote! {
                fn f() {
                    proof(1);
                    let a = proof {};
                    let b = (proof {});
                    let c = ({ proof {} });
                    let d = { proof {} [pick::<A, B>()].len() };
                    let e = { proof {} [7][0] };
                    let p = r#proof {};
                    let proof {} = p;
                    let _ = proof { x: 1 };
                    let _ = proof { ..p };
                }
            };
            let expected = quote! {
                fn f() {
                    proof(1);
                    let a = ();
                    let b = (());
                    let c = ({});
                    let d = { [pick::<A, B>()].len() };
                    let e = { [7][0] };
                    let p = r#proof {};
                    let proof {} = p;
                    let _ = proof { x: 1 };
                    let _ = proof { ..p };
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, native) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains(&expected.to_string()));
            assert!(native.contains(&input.to_string()));
            let invalid = expand(&quote!(fn f() { let x = (proof {}); let; })).unwrap();
            assert!(invalid.to_string().contains("cannot disambiguate"));
        }

        #[test]
        fn preserves_compound_none_groups_on_both_plain_and_verus_sides() {
            let add = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(1 + 2));
            let meta = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(cfg(all())));
            let input = quote! {
                #[#meta]
                fn dbl() -> (r: u8) ensures r == #add * 2 {
                    #add * 2
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, native) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("(1 + 2) * 2"));
            assert!(plain.contains("# [cfg (all ())]"));
            assert!(native.contains("ensures r == (1 + 2) * 2 { (1 + 2) * 2 }"));
            assert!(native.contains("# [cfg (all ())]"));
        }

        #[test]
        fn recognizes_none_wrapped_block_fragments_in_ghost_assertions() {
            let block = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!({}));
            let input = quote! {
                fn f(a: &mut u8) -> u8 {
                    let x = 7u8;
                    assert(x * 1 == x) by (nonlinear_arith) requires x == 7 #block
                    set(a);
                    assert(true) by #block
                    assert forall|k: int| k == k by #block
                    if true #block
                    assert(true);
                    *a
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("set (a) ;"));
            assert!(!plain.contains("assert"));
            assert!(!plain.contains("nonlinear_arith"));
        }

        #[test]
        fn distinguishes_clause_names_from_associated_macros() {
            let block = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!({ 7 }));
            let input = quote! {
                impl S {
                    fn contracted() -> u8 no_unwind { 7 }
                    ensures! { 9 }
                    proof fn lemma() ensures true { }
                    requires! { 10 }
                    fn neg_block(x: bool) -> u8
                        requires if x { true } else { false }
                        ensures !{ false }
                    { 7 }
                    fn forwarded_body(x: bool) -> u8
                        requires if x { true } else { false }
                    #block
                    fn macro_clause_body() -> u8
                        ensures flag!()
                    { 7 }
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("fn contracted () -> u8 { 7 } ensures ! { 9 }"));
            assert!(plain.contains("requires ! { 10 }"));
            assert!(plain.contains("fn neg_block (x : bool) -> u8 { 7 }"));
            assert!(plain.contains("fn forwarded_body (x : bool) -> u8 { 7 }"), "{plain}");
            assert!(plain.contains("fn macro_clause_body () -> u8 { 7 }"), "{plain}");
        }

        #[test]
        fn continues_clauses_after_block_expressions_with_xor() {
            let input = quote! {
                fn xor_exec(x: bool) -> u8
                    ensures match x { true => false, false => false } ^ true
                { 7 }
                proof fn xor_ghost(x: bool)
                    ensures match x { true => false, false => false } ^ true
                {}
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("fn xor_exec (x : bool) -> u8 { 7 }"), "{plain}");
            assert!(!plain.contains("xor_ghost"), "{plain}");
        }

        #[test]
        fn continues_clauses_after_block_expressions_with_when_and_via() {
            let input = quote! {
                pub open spec fn down(n: int) -> int
                    decreases if n > 0 { n } else { 0 } when n >= 0 via down_dec
                { if n <= 0 { 0 } else { down(n - 1) } }
                pub fn keep() -> u8 { 7 }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("down"), "{plain}");
            assert!(plain.contains("pub fn keep () -> u8 { 7 }"), "{plain}");
        }

        #[test]
        fn erases_ghost_functions_with_by_prover_clauses() {
            let input = quote! {
                pub proof fn mul(x: int, y: int) by (nonlinear_arith)
                    requires x >= 0, y >= 0
                    ensures x * y >= 0
                {}
                pub proof fn bv(x: u8) by (bit_vector)
                    ensures x & 0 == 0
                {}
                pub broadcast proof fn bmul(x: int) by (nonlinear_arith)
                    ensures #[trigger] (x * 0) == 0
                {}
                pub struct S;
                impl S {
                    pub proof fn method_bv(x: u8) by (bit_vector) {}
                }
                pub fn keep() -> u8 { 7 }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("mul"), "{plain}");
            assert!(!plain.contains("bv"), "{plain}");
            assert!(!plain.contains("method_bv"), "{plain}");
            assert!(plain.contains("pub fn keep () -> u8 { 7 }"), "{plain}");
            assert!(expand(&quote!(proof fn bad() by { })).is_err());
        }

        #[test]
        fn erases_ghost_functions_with_unnamed_tracked_return_types() {
            let input = quote! {
                pub proof fn identity(tracked x: u8) -> tracked u8 { x }
                pub proof fn ghost_ret(x: u8) -> ghost u8 { x }
                pub proof fn opt(tracked x: Option<u8>) -> tracked Option<u8> { x }
                pub proof fn as_type(x: tracked) -> tracked requires true { x }
                pub proof fn as_type_where<T>(x: tracked) -> tracked where T: Copy { x }
                pub proof fn as_type_body(x: tracked) -> tracked { x }
                pub fn keep() -> u8 { 7 }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("identity"), "{plain}");
            assert!(!plain.contains("ghost_ret"), "{plain}");
            assert!(!plain.contains("opt"), "{plain}");
            assert!(!plain.contains("as_type"), "{plain}");
            assert!(plain.contains("pub fn keep () -> u8 { 7 }"), "{plain}");
        }

        #[test]
        fn erases_inline_reveal_reveal_with_fuel_and_hide_directives() {
            let input = quote! {
                #[verifier::opaque]
                spec fn fact() -> bool { true }
                fn f(x: bool, a: &mut u8) -> u8 {
                    reveal(fact);
                    reveal(a::<u8>::b);
                    reveal_with_fuel(fact, 3);
                    hide(fact);
                    hide(&mut *a);
                    reveal(&mut *a);
                    reveal_with_fuel(&mut *a, 7);
                    reveal(<T as Tr>::fact);
                    reveal(fact, 2);
                    reveal_with_fuel(other);
                    reveal_with_fuel(other,);
                    reveal(other) + 1;
                    reveal[0];
                    match x {
                        true => reveal(fact),
                        false => hide(fact),
                    }
                    match x {
                        true => reveal(&mut *a),
                        false => (),
                    }
                    self::reveal(x);
                    7
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("reveal (fact)"), "{plain}");
            assert!(!plain.contains("reveal (a :: < u8 > :: b)"), "{plain}");
            assert!(!plain.contains("reveal_with_fuel (fact"), "{plain}");
            assert!(!plain.contains("hide (fact)"), "{plain}");
            assert!(plain.contains("hide (& mut * a) ;"), "{plain}");
            assert!(plain.contains("reveal (& mut * a) ;"), "{plain}");
            assert!(plain.contains("reveal_with_fuel (& mut * a , 7) ;"), "{plain}");
            assert!(plain.contains("reveal (< T as Tr > :: fact) ;"), "{plain}");
            assert!(plain.contains("reveal (fact , 2) ;"), "{plain}");
            assert!(plain.contains("true => { } , false => { } ,"), "{plain}");
            assert!(plain.contains("true => reveal (& mut * a) ,"), "{plain}");
            assert!(plain.contains("self :: reveal (x) ;"), "{plain}");
        }

        #[test]
        fn erases_broadcast_use_at_module_level_and_in_exec_bodies() {
            let input = quote! {
                broadcast use vstd::laws_eq::group_laws_eq;
                broadcast use vstd::seq_lib::{group_seq_properties, lemma_seq_empty};
                broadcast use { vstd::seq_lib::group_seq_properties, vstd::laws_eq::group_laws_eq, };
                pub fn f() -> u8 {
                    broadcast use vstd::seq_lib::group_seq_properties;
                    broadcast use vstd::laws_eq::group_laws_eq::<u8>, vstd::seq_lib::group_seq_properties,;
                    broadcast use { vstd::seq_lib::group_seq_properties };
                    7
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("broadcast"), "{plain}");
            assert!(plain.contains("pub fn f () -> u8 { 7 }"), "{plain}");

            let missing_semi =
                expand(&quote!(broadcast use vstd::laws_eq::group_laws_eq)).unwrap_err();
            assert!(missing_semi.to_string().contains("expected `;`"), "{missing_semi}");
            assert!(expand(&quote!(broadcast use 123;)).is_err());
            assert!(expand(&quote!(broadcast use a::<T;)).is_err());
            let unterminated_body =
                expand(&quote!(fn g() { broadcast use a })).unwrap().to_string();
            assert!(unterminated_body.contains("broadcast use a"), "{unterminated_body}");
        }

        #[test]
        fn erases_non_empty_proof_blocks_in_expression_positions() {
            let input = quote! {
                proof fn lemma() {}
                fn f(x: bool, proof: bool) -> u8 {
                    if proof {
                        let _ = 1;
                    }
                    if x == proof {
                        let _ = 1;
                    }
                    if (x) proof {
                        let _ = 1;
                    }
                    match x {
                        true => proof { lemma(); },
                        false => (),
                    }
                    let _g = || proof { lemma(); };
                    let _y = proof { lemma(); };
                    let _a = take(proof { lemma(); }, proof { lemma(); });
                    let _f = S { unit: proof { lemma(); } };
                    let _s = proof { a: 1 };
                    let _q = self::proof { a: 1 };
                    struct proof { a: u8 }
                    loop {
                        break proof { lemma(); };
                    }
                    if x {
                        let _ = || {
                            return proof { lemma(); };
                        };
                    }
                    7
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("lemma"), "{plain}");
            assert!(plain.contains("if proof { let _ = 1 ; }"), "{plain}");
            assert!(plain.contains("if x == proof { let _ = 1 ; }"), "{plain}");
            assert!(plain.contains("true => { } ,"), "{plain}");
            assert!(plain.contains("let _g = || { } ;"), "{plain}");
            assert!(plain.contains("let _y = { } ;"), "{plain}");
            assert!(plain.contains("take ({ } , { })"), "{plain}");
            assert!(plain.contains("S { unit : { } }"), "{plain}");
            assert!(plain.contains("break { } ;"), "{plain}");
            assert!(plain.contains("return { } ;"), "{plain}");
            assert!(plain.contains("let _s = proof { a : 1 } ;"), "{plain}");
            assert!(plain.contains("let _q = self :: proof { a : 1 } ;"), "{plain}");
            assert!(plain.contains("struct proof { a : u8 }"), "{plain}");
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn scans_loop_closure_and_match_arm_clauses_and_bars() {
            let malformed_closures: proc_macro2::TokenStream = concat!(
                "pub fn g() { ",
                "let _ = |v: u8| requires + { v }; ",
                "let _ = |v: u8| requires true 123 { v }; ",
                "let _ = |v: u8| requires true foo { v }; ",
                "let _ = |v: u8| requires , { v }; ",
                "let _ = |v: u8| requires ; { v }; ",
                "let _ = |v: u8| requires true; { v }; ",
                "let _ = |v: u8| -> u8 opens_invariants any / + { v }; ",
                "let _ = |v: u8| -> u8 opens_invariants + { v }; ",
                "let _ = |v: u8| ensures o is 123 { v }; ",
                "let _ = |v: u8| ensures |w: u8| requires + { w } { v }; ",
                "}",
            )
            .parse()
            .unwrap();
            assert!(expand(&malformed_closures).is_ok());

            let scanner_cases: proc_macro2::TokenStream = r"
                pub fn scanner_expressions(x: bool) -> u8 {
                    let _cl_empty_req = |v: u8| requires { v };
                    let _cl_empty_ens = |v: u8| requires v == 1, ensures { v };
                    let _cl_inv_none = |v: u8| -> u8 opens_invariants none { v };
                    let _cl_inv_none_c = |v: u8| -> u8 opens_invariants none, { v };
                    let _cl_inv_any = |v: u8| -> u8 opens_invariants any { v };
                    let _cl_inv_any_c = |v: u8| -> u8 opens_invariants any, { v };
                    let _cl_inv_any_compl = |v: u8| -> u8 opens_invariants any / [a] { v };
                    let _cl_inv_expr = |v: u8| -> u8 opens_invariants my_set { v };
                    let _cl_named_clauses = |requires: u8, recommends: u8|
                        ensures requires == 1, recommends == 1
                    { 7 };
                    let _cl_proof_op = |a: bool| ensures a :+ proof { true } { a };
                    let _cl_proof_var = |proof: bool| ensures proof == true { proof };
                    let _cl_dot_proof = |s: S| ensures s.proof == 1 { 7 };
                    let _cl_path_proof = |v: u8| ensures v == m::proof { v };
                    let _cl_arrow_proof = |e: E| ensures e->proof { 7 };
                    let _cl_ret_proof = |f: u8|
                        ensures f == |v: u8| -> proof { v }
                    { 7 };
                    let _cl_curried_spec = |f: u8|
                        ensures f == || |n: int| n
                    { 7 };
                    let _cl_spaced_refs = |x: &mut u8, p: &&&mut u8|
                        ensures p == & & &mut *x && (1u8 & 1u8) == 1u8
                    { 7 };
                    let _cl_array_ret = |f: u8|
                        ensures f == |n: int| -> [u8; 2] { [0, 0] }
                    { 7 };
                    let _cl_slice_ret = |f: u8|
                        ensures f == |n: int| -> &[u8] { &[] }
                    { 7 };
                    let _cl_comma = |v: u8|
                        ensures |w: u8| requires w > 0, { w },
                    { v };
                    let _cl_match_pat = |o: P| requires o matches P { a } { 7 };
                    let _cl_match_scrut = |v: u8| ensures match { v } { _ => true } { v };
                    let _cl_else_if = |b: bool| -> (r: u8)
                        ensures if b { r == 7 } else if !b { r == 7 } else { r == 7 }
                    { 7 };
                    let _cl_spec_exprs = |v: u8|
                        ensures (|k: spec_fn(int) -> bool| k(0)) == |k:&spec_fn(int) -> bool| k(0)
                            && (|k: proof_fn(int) -> bool| k(0)) == |k: proof_fn(int) -> bool| k(0)
                            && (|k: proof_fn[Copy](tracked int) -> tracked bool| k(0))
                                == |k: proof_fn[Copy](tracked int) -> tracked bool| k(0)
                            && (|n: int| -> tracked int { n }) == |n: int| -> tracked int { n }
                            && (|n: int| -> FnSpec(int) -> int { |m: int| m + n })
                                == |n: int| -> spec_fn(int) -> int { |m: int| m + n }
                            && FnSpec(1) == E::FnSpec(1)
                            && s.spec_fn(1) == 1
                            && e->spec_fn(1) == 1
                            && (|w: u8| FnSpec(w)) == |w: u8| FnSpec(w)
                            && f == proof_fn[Copy] |tracked a: u8, tracked (b, c): (u8, u8), tracked &d: &u8| a + b + c + d
                            && proof_fn[0] == 1
                            && tracked == 1
                            && (|tracked: u8| tracked) == |tracked: u8| tracked
                            && (|mut tracked: u8| tracked) == |mut tracked: u8| tracked
                            && (|m::tracked(x): m::tracked| x) == |m::tracked(x): m::tracked| x
                            && (|&tracked { a }: &tracked| a) == |&tracked { a }: &tracked| a
                            && (|k @ tracked { a }: tracked| a) == |k @ tracked { a }: tracked| a
                            && (|| tracked as int) == || tracked as int
                            && (|_: u8| tracked is Some) == |_: u8| tracked is Some
                            && (|w: u8| requires w > 0 { w }) == |w: u8| requires w > 0 { w }
                            && (|w: u8| requires w > 0, { w }) == |w: u8| requires w > 0, { w }
                            && (proof_fn |w: u8| ensures true { w }) == proof_fn |w: u8| ensures true { w }
                            && (proof_fn |&a: &u8, tracked b: u8| a + b)
                                == proof_fn |&a: &u8, tracked b: u8| a + b
                            && (|&w: &u8| tracked is Some) == |&w: &u8| tracked is Some
                            && (|k @ (_, _): (u8, u8)| k.0) == |k @ (_, _): (u8, u8)| k.0
                            && (|#[allow(unused)] w: u8| requires w > 0 { w })
                                == |#[allow(unused)] w: u8| requires w > 0 { w }
                            && (|#[allow(unused)] k @ (_, _): (u8, u8)| k.0)
                                == |#[allow(unused)] k @ (_, _): (u8, u8)| k.0
                            && (|forall| forall) == |forall| forall
                            && (|proof_fn| proof_fn) == |proof_fn| proof_fn
                            && (|w: u8| -> u8 opens_invariants none, { w })
                                == |w: u8| -> u8 opens_invariants none, { w }
                            && (|w: i8| -w) == |w: i8| -w
                            && (|w: i8| -!w) == |w: i8| -!w
                            && g == for<'a> |w: &'a u8| w
                            && if let a @ Some(_) = opt { a is Some } else { true }
                            && if let 1 | 2 | requires = x { true } else { true }
                            && r == p..&mut *q
                            && r_dbl == p..&&mut *q
                            && r_raw == p..&&raw const *q
                            && r_cl == p..|w: u8| w
                            && r_cl0 == p..|| -> u8 { 5 }
                            && r_qpath == p..<&'static str as Default>::default()
                            && r_qpath2 == p..<<T as A>::B as C>::D
                            && r_kw == 0..when
                            && r_lit == 0..10
                            && r_paren == 0..(1 + 2)
                            && r_not == 0..!x
                            && r_attr == 0..#[allow(unused)] x
                            && r_rr == 0.. ..1
                            && r_path == 0..::m::N
                            && r_op == 0.. :+ y
                            && r_choose == 0u8..choose|n: u8| n > 3
                            && r_proof == ()..proof {}
                            && r_as == (0.. as RangeFrom<u8>)
                            && (proof_fn || return { () }) == proof_fn || return { () }
                            && (proof_fn || return 'a: { () }) == proof_fn || return 'a: { () }
                            && (proof_fn || return S { a: 1 }) == proof_fn || return S { a: 1 }
                            && (proof_fn || return Empty {}) == proof_fn || return Empty {}
                            && (proof_fn || return e->x) == proof_fn || return e->x
                            && (|| break 'a) == || break 'a
                            && (|| break 'a 7) == || break 'a 7
                            && (|| break 7) == || break 7
                            && (|| break -1) == || break -1
                            && (|| break -= 1) == || break -= 1
                            && (|| break &= 1) == || break &= 1
                            && (|| break <<= 1) == || break <<= 1
                            && (|| break as u8) == || break as u8
                            && v matches 1.. || requires
                            && (|a: u8||b: u8| requires b > 0 { a + b })
                                == |a: u8||b: u8| requires b > 0 { a + b }
                            && (|a: u8||b: Seq<u8>| b@) == |a: u8||b: Seq<u8>| b@
                            && (|a: u8||| 7) == |a: u8||| 7
                            && f == proof_fn|||w: u8| w
                            && f == proof_fn[Copy]|||w: u8| w
                            && f == proof_fn||||p
                            && f == move proof_fn |w: u8| w
                            && (proof_fn || return->x) == proof_fn || return->x
                            && (|mut y: u8| y += 1) == |mut y: u8| y += 1
                            && (|mut y: u8| y -= 1) == |mut y: u8| y -= 1
                            && (|mut y: u8| y <<= 1) == |mut y: u8| y <<= 1
                            && (|| while i < 2 { break; }) == || while i < 2 { break; }
                            && (|| while i < 2 invariant true { break; })
                                == || while i < 2 invariant true { break; }
                            && (|| loop { break; }) == || loop { break; }
                            && (|| loop invariant true { break; }) == || loop invariant true { break; }
                            && (|| for &k in xs {}) == || for &k in xs {}
                            && (|| for k in 0..1 invariant true {}) == || for k in 0..1 invariant true {}
                            && p.. == r2
                            && p.. <= r2
                            && p.. != r2
                            && p.. !~= r2
                            && r2 == p.. && true
                    { v };
                    assert(true) by (nonlinear_arith)
                        requires (proof_fn || return S { a: 1 }) == proof_fn || return S { a: 1 }
                    { return; }
                    let _cblk = const { 1 };
                    let tracked _pf = proof_fn |v: u8| requires v > 0, { v };
                    let tracked _pf1 = proof_fn || return { () };
                    let tracked _pf2 = proof_fn || return S { a: 1 };
                    let tracked _pf3 = proof_fn || return proof { () };
                    let tracked _pf4 = proof_fn || return ensures;
                    let ghost _b1 = || break 'a { () };
                    let ghost _raw_s = &raw const S { a: 1 };
                    let ghost _rng_s = a..S { x: 1 };
                    let ghost _rng_inc = a..=S { x: 1 };
                    let ghost _rng_blk = a..{ 5 };
                    let _cl_req = |v: u8| -> (r: u8) ensures requires == v { v };
                    let _cl_curried = |a: u8||b: u8| requires b > 0 { a + b };
                    let _cl_brk = 'a: loop { break 'a |x: u8| -> (r: u8) ensures r == x { x }; };
                    let _cl_brk_op = loop { break !b | c; };
                    let _cl_match = match |x: u8| -> (r: u8) ensures r == x { x } { g => g(7) };
                    let _cl_mut = &mut |x: u8| -> (r: u8) requires x > 0 { x };
                    let _cl_attr = #[allow(unused_variables)] |x: u8| -> (r: u8) requires x > 0 { x };
                    let _cl_inner = { #![allow(unused_variables)] |x: u8| -> (r: u8) requires x > 0 { x } };
                    let _cl_arr = ([1] | 1, arr[0] | 1, vec![1] | 1);
                    let _cl_gt = 10u8 > |y: u8| -> (out: u8) ensures out == y { y }(7);
                    let _cl_shr = 28u8 >> |y: u8| -> (out: u8) ensures out == y { y }(2);
                    let _cl_cmp_gt = a < b && c > |y: u8| -> (out: u8) ensures out == y { y }(7);
                    let _cl_tf = S::<Vec<u8>> | x;
                    let _cl_tf_fn = S::<fn() -> u8> | x;
                    let _cl_semi_gt = a < b;
                    let _cl_after_semi_gt = 10u8 > |y: u8| -> (out: u8) ensures out == y { y }(7);
                    let _cl_spaced_zero = | | x || y | requires { v: true };
                    let _cl_spaced_curried = | | |x: u8||y: u8| requires y > 0 { y };
                    let _cl_curried3 = |a: u8||b: u8||c: u8| -> (r: u8) ensures r == a + b + c { a + b + c };
                    let _cl_glued_tuple = (|a: bool|| | a || b | requires(true), { *x = 7; true });
                    let _cl_lead_arm = match x { | a => |y: u8||z: u8| requires z > 0 { z } };
                    let _cl_bitor_curried = a | |x: u8||y: u8| requires y > 0 { y };
                    let _cl_or_or = if a || b || c | requires { *x = 1; } else { *x = 7; };
                    let _cl_cast_gt = if c as Id<bool> || requires { return; } { *x = 7; };
                    let _cl_gen_param = |v: Vec<u8>| if a | requires { 1u8 } else { 2u8 };
                    let _cl_typed_gt: bool = 10u8 > |y: u8| -> (out: u8) ensures out == y { y }(7);
                    let _cl_bitor_or = a | b || c | requires(x);
                    let _cl_semi_or = a || b;
                    let _cl_after_semi = on || c | requires(x);
                    let ghost _p = m::proof { a: 1 };
                    let ghost _sf = |k: spec_fn(int) -> bool| k(0);
                    let ghost _fs = FnSpec(1);
                    let ghost _efs = E::FnSpec(1);
                    let ghost _lbl = 'a: { break 'a true };
                    7
                }
            "
            .parse()
            .unwrap();
            let scanner_out = expand(&scanner_cases).unwrap().to_string();
            let (scanner_plain, _) =
                scanner_out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!scanner_plain.contains("ensures"), "{scanner_plain}");
            assert!(!scanner_plain.contains("opens_invariants"), "{scanner_plain}");
            assert!(!scanner_plain.contains("let ghost"), "{scanner_plain}");
            assert!(!scanner_plain.contains("let tracked"), "{scanner_plain}");
            let truncated: Vec<proc_macro2::TokenTree> = quote!(requires).into_iter().collect();
            assert!(super::super::nested_fn_body_index(&truncated, false).is_none());
            let fwd_s = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(S),
            ));
            let fwd_not = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(!T),
            ));
            let fwd_or = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(true | false),
            ));
            let fwd_long_or = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(1u8 | 2u8 | 3u8 | 4u8 | 5u8 | 6u8 | 7u8),
            ));
            let fwd_body = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!({ 7 }),
            ));
            let fwd_variant = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(A),
            ));
            let fwd_struct = expand(&quote! {
                fn f() {
                    let ghost _ = #fwd_s { a: 1 };
                    let ghost _ = a matches #fwd_or;
                    let _c1 = |a: bool| requires a matches #fwd_or { a };
                    let _c1_ref = |a: &bool| requires a matches &#fwd_or { a };
                    let _c1_mut = |a: &mut bool| requires a matches &mut #fwd_or { a };
                    let _c1_bind = |a: bool| requires a matches x @ #fwd_or { a };
                    let _c2 = |a: u8| requires a matches #fwd_long_or { a };
                    let _c2b = |o: Option<u8>| requires o matches #fwd_s(_) { o };
                    let _c2c = |s: S| requires s matches #fwd_s { a } { s };
                    let _c3 = || ensures (proof_fn || true) == proof_fn || return #fwd_not {};
                    let _c4 = |r: RangeFrom<u8>| requires r == 0.. #fwd_body;
                    let _c5 = |e: E| requires e is #fwd_variant { e };
                }
            })
            .unwrap()
            .to_string();
            let (fwd_plain, _) = fwd_struct.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!fwd_plain.contains("let ghost"), "{fwd_plain}");
            assert!(!fwd_plain.contains("requires"), "{fwd_plain}");
            assert!(!fwd_plain.contains("ensures"), "{fwd_plain}");
            // Partial consumption of a `None`-delimited group must return `None`, never underflow or loop.
            let short_or_tokens: Vec<proc_macro2::TokenTree> =
                quote!(let ghost #fwd_or = true;).into_iter().collect();
            assert!(
                super::super::prefix_end(&short_or_tokens, 2, syn::Pat::parse_single).is_none()
            );
            let long_or_tokens: Vec<proc_macro2::TokenTree> =
                quote!(let ghost #fwd_long_or = 1u8;).into_iter().collect();
            assert!(super::super::prefix_end(&long_or_tokens, 2, syn::Pat::parse_single).is_none());
            assert!(expand(&quote!(fn f() { loop invariant a matches #fwd_not {} })).is_err());
            for (toks, expected) in [
                (quote!(>), false),
                (quote!(->), false),
                (quote!(<u8>), false),
                (quote!(a: <u8>), false),
                (quote!(a; <u8>), false),
                (quote!(a | <u8>), false),
                (quote!(let x = a < b && c >), false),
                (quote!(a < b && c >), false),
                (quote!(a as fn() -> Id<bool>), true),
                (quote!(v: <T as m::Trait<Item = u8>>::Assoc<u8>), true),
                (quote!(a: foo::Bar<u8>), true),
                (quote!(foo::Bar<u8>), false),
                (quote!(S::<u8>), true),
            ] {
                let v: Vec<proc_macro2::TokenTree> = toks.clone().into_iter().collect();
                assert_eq!(super::super::ends_angle_operand(&v), expected, "{toks}");
            }
            // Repeated generic casts scale linearly instead of rescanning prior bars.
            let cast_chain =
                core::iter::repeat_n("a as Id<bool>", 200).collect::<Vec<_>>().join(" || ");
            let cast_src: proc_macro2::TokenStream =
                format!("pub fn f(a: bool) -> bool {{ {cast_chain} }}").parse().unwrap();
            assert!(expand(&cast_src).is_ok());
            // Leading match-arm bars, spaced empty closure headers, and trailing-comma
            // closure headers must not swallow a following `requires` identifier.
            let non_open = expand(&quote! {
                pub fn f(a: bool, requires: bool) -> u8 {
                    let g = | | if a | requires { 7u8 } else { 1u8 };
                    let h = |v: u8,| if a | requires { v } else { 1u8 };
                    let m = match 0u8 { | 0 => if a | requires { 7u8 } else { 1u8 }, _ => 0u8 };
                    g() + h(7) + m
                }
            })
            .unwrap()
            .to_string();
            let (non_open_plain, _) =
                non_open.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert_eq!(non_open_plain.matches("requires").count(), 4, "{non_open_plain}");
            // Range or-patterns (`1.. | 0`, `1..=2 | 3`), `for` patterns, `for<'a>` closures,
            // `fn() -> !` casts, and postfixes after contracted closures without `->`.
            let pat_and_postfix = expand(&quote! {
                pub fn f(x: u8, a: bool, b: bool, requires: bool) -> u8 {
                    if let 1.. | 0 = x {}
                    if let 1..=2 | 3 = x {}
                    let _typed: Option<u8> = Some(|v: u8| requires v > 0 { v }(7));
                    let 0u8.. = |v: u8| requires v > 0 { v }.apply();
                    let <S as T>::A.. | 0u8 = |v: u8| requires v > 0 { v }.apply();
                    for <S as T>::A.. | 0u8 in |v: u8| requires v > 0 { [v] }.apply() {}
                    let _ = match 0u8 { 0 => for _i in |v: u8| requires v > 0 { [v] } {}, _ => () };
                    for _i in [0u8] {}
                    let _after_impl = {
                        #![allow(unused)]
                        impl T for S {}
                        move |v: u8| requires v > 0 { v }
                    };
                    let _hrtb = for<'a> |r: &'a u8| requires true { *r };
                    let _hrtb_param = |_f: for<'a> fn(&'a u8)| a | requires;
                    let _neg = !|v: u8| requires true { v };
                    let _fn_never = x as fn() -> ! | requires;
                    let g = |v: u8| requires v == 7 { v }(7);
                    let h = |v: u8| requires v == 7 { v } as fn(u8) -> u8;
                    let _z = a || b | requires;
                    g + h(7)
                }
            })
            .unwrap()
            .to_string();
            let (pat_plain, _) =
                pat_and_postfix.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(pat_plain.contains("-> _ { v } (7)"), "{pat_plain}");
            assert!(pat_plain.contains("-> _ { v } as fn"), "{pat_plain}");
            assert_eq!(pat_plain.matches("requires").count(), 4, "{pat_plain}");
            // Leading-`|` or-patterns with `ensures` / `requires` struct variants in `match`
            // arms, nested `(...)` / `[...]` / `{...}` patterns, `const { ... }` patterns,
            // `impl Trait<{ 1 }> for S {}`, and match-arm turbofish commas.
            let pat_or_ensures = expand(&quote! {
                pub fn pat_or(e: E, opt: Option<E>, arr: [E; 1], w: W, x: u8, c: bool) -> u8 {
                    let _m1 = match e {
                        | A { x } | ensures { x } => { x }
                        | B { x } | ensures { x } if x > 0 => foo::<Option<u8>, fn() -> u8>(|v: u8| requires v > 0 { v }),
                        C => if c { 1 } else { |v: u8| requires v > 0 { v }(7) },
                        D => a < b,
                        | E { x } | requires { x } => x,
                    };
                    let _m2 = match opt {
                        None => { 0 }
                        Some(| A { x } | ensures { x }) => x,
                    };
                    if let Some(| A { x } | ensures { x }) = opt { x }
                    if let (| A { x } | ensures { x }) = e { x }
                    if let [| A { x } | ensures { x }] = arr { x }
                    if let W { f: | A { x } | ensures { x } } = w { x }
                    if let const { |v: u8| requires v > 0 { v }(7) } = x { x }
                    let _cl_for = |_: u8| for _i in [0u8] {};
                    let _blk_for = {
                        impl T<fn() -> u8, { 1 }> for S {}
                        for _i in [0u8] {}
                    };
                    let _start_for = { for _i in [0u8] {} };
                    let _none_pat = if let #fwd_or = true { 1 } else { 0 };
                    7
                }
            })
            .unwrap()
            .to_string();
            let (pat_or_plain, _) =
                pat_or_ensures.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert_eq!(pat_or_plain.matches("ensures").count(), 7, "{pat_or_plain}");
            assert_eq!(pat_or_plain.matches("requires").count(), 1, "{pat_or_plain}");
            // Non-closure tokens between bars must be rejected by `rewrite_closure` header validation.
            assert!(expand(&quote!(pub fn bad_bar() { | 1 + 2 | requires { 1 } })).is_ok());
            // Match arm bodies continued by `.` / `?`, brace macros, generic commas in return/qpath
            // types, and block arms followed by `..=5` range patterns.
            let match_arm_cont = expand(&quote! {
                pub fn arm_cont(o: Option<u8>, x: u8) -> Option<u8> {
                    let _a = match x {
                        1 => { o }.map(|v: u8| { proof { assert(v == v); } v }),
                        2 => { Some(o) }?.map(|v: u8| requires v > 0 { v }),
                        3 => val! { 3u8 } + app(|v: u8| requires v > 0 { v }),
                        4 => { 0u8 }
                        ..=5 => 7u8,
                        _ => 0u8,
                    };
                    let _b = match x {
                        y if <Pair<u8, u8>>::ap(|v: u8| requires v > 0 { v }) == y => {
                            |v: u8| -> Result<u8, u8> { proof { assert(true); } Ok(v) }
                        }
                        _ => |v: u8| -> Result<u8, u8> { Err(v) },
                    };
                    let _c = match x {
                        1 => |v: u8| -> Result<u8, u8> { proof { assert(true); } Ok(v) },
                        _ => |v: u8| -> Result<u8, u8> { Err(v) },
                    };
                    o
                }
            })
            .unwrap()
            .to_string();
            let (arm_cont_plain, _) =
                match_arm_cont.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!arm_cont_plain.contains("proof"), "{arm_cont_plain}");
            assert!(!arm_cont_plain.contains("requires"), "{arm_cont_plain}");
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn strips_nested_exec_spec_and_proof_functions_inside_bodies() {
            let input: proc_macro2::TokenStream = r#"
                pub fn f() -> u8 {
                    const K: u8 = 1;
                    fn h() -> (r: u8) ensures r == 7 { 7 }
                    fn clause_block(x: bool) -> u8
                        requires if x { true } else { false },
                    { 1 }
                    const fn c() -> u8 ensures true { 1 }
                    const unsafe fn cu() -> u8 { 1 }
                    async fn a() -> u8 { 1 }
                    unsafe fn u() -> u8 { 1 }
                    extern "C" fn ec() -> u8 { 1 }
                    extern fn ep() -> u8 { 1 }
                    struct LocalS;
                    enum LocalE { A }
                    group();
                    #[allow(dead_code)]
                    spec fn s() -> int { 1 }
                    open spec(checked) fn cs() -> int { 1 }
                    proof fn p() {}
                    spec const SC: int = 1;
                    ghost struct Gs { x: int }
                    ghost struct Unit;
                    ghost enum Ge { A }
                    broadcast group g { p }
                    assert(s() == 1);
                    h()
                }
            "#
            .parse()
            .unwrap();
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("const K : u8 = 1 ;"), "{plain}");
            assert!(plain.contains("fn h () -> u8 { 7 }"), "{plain}");
            assert!(plain.contains("fn clause_block (x : bool) -> u8 { 1 }"), "{plain}");
            assert!(plain.contains("const fn c () -> u8 { 1 }"), "{plain}");
            assert!(plain.contains("async fn a () -> u8 { 1 }"), "{plain}");
            assert!(plain.contains("unsafe fn u () -> u8 { 1 }"), "{plain}");
            assert!(plain.contains("extern \"C\" fn ec () -> u8 { 1 }"), "{plain}");
            assert!(plain.contains("extern fn ep () -> u8 { 1 }"), "{plain}");
            assert!(!plain.contains("spec fn"), "{plain}");
            assert!(!plain.contains("proof fn"), "{plain}");
            assert!(!plain.contains("spec const"), "{plain}");
            assert!(!plain.contains("ghost struct"), "{plain}");
            assert!(!plain.contains("ghost enum"), "{plain}");
            assert!(!plain.contains("broadcast group"), "{plain}");
            let malformed_nested: proc_macro2::TokenStream = concat!(
                "pub fn g() { pub(in 123) fn a() {} fn 123() {} fn incomplete() }",
                "pub fn g1() { fn incomplete_semi(); fn bad_clause() ensures + { 1 } fn bad_head() 123 { 1 } }",
                "pub fn g2() { spec const UNCLOSED }",
                "pub fn g3() { ghost struct UNCLOSED }",
                "pub fn g4() { broadcast group UNCLOSED }",
                "pub fn g5() { spec const 123; ghost struct 123; broadcast group 123 {} spec fn bad_ghost() ensures true, ; spec fn bad_ghost_semi() ensures true; fn bad_comma() requires , { 1 } fn bad_kw() no_unwind foo { 1 } fn bad_nw() no_unwind when + { 1 } fn bad_inv1() opens_invariants any / + { 1 } fn bad_inv2() opens_invariants + { 1 } fn bad_dw() decreases n when + { 1 } fn bad_dv() decreases n via + { 1 } fn bad_is() ensures o is 123 { 1 } fn bad_cl() ensures |v: u8| requires + { 1 } { 1 } }",
            )
            .parse()
            .unwrap();
            assert!(expand(&malformed_nested).is_ok());

            let punct_after: proc_macro2::TokenStream = r"
                pub fn after_attr() -> u8 {
                    spec fn s() -> int { 7 }
                    #[allow(unused_variables)]
                    let y = 1u8;
                    7
                }
                pub fn after_deref(x: &mut u8) -> u8 {
                    fn h() -> (r: u8) ensures r == 7 { 7 }
                    *x = h();
                    *x
                }
                pub fn after_deref_block(x: &mut u8, arr: &mut [u8; 1]) -> u8 {
                    fn h() -> (r: u8) ensures r == 3 { 3 }
                    *x = { proof { assert(true); } 7 };
                    fn h_paren() -> (r: u8) ensures r == 3 { 3 }
                    (*x) = { proof { assert(true); } 7 };
                    fn h_bracket() -> (r: u8) ensures r == 3 { 3 }
                    [arr][0][0] = { 7 };
                    fn h_loop() -> (r: u8) ensures r == 3 { 3 }
                    *x = loop invariant true { break 7; };
                    *x
                }
                pub fn after_closure() -> u8 {
                    fn h() -> (r: u8) ensures r == 7 { 7 }
                    let f = || { h() };
                    fn h2() -> (r: u8) ensures r == 7 { 7 }
                    || { 9u8 };
                    f()
                }
                pub fn after_tail(x: &u8) -> u8 {
                    fn h() -> (r: u8) ensures r == 7 { 7 }
                    *x + h()
                }
                pub fn after_tail_comma(x: &u8) -> u8 {
                    fn h() -> (r: u8) ensures r == 3, { 3 }
                    *x + { 4 }
                }
                pub fn after_semi() -> u8 {
                    fn h() -> (r: u8) ensures r == 7 { 7 };
                    h()
                }
                pub fn nested_uninterp_and_matches(x: bool) -> u8 {
                    uninterp spec fn u(n: int) -> int;
                    uninterp spec fn u_rec(n: int) -> int recommends n > 0, n < 10;
                    uninterp spec fn u_blk(b: bool) -> int recommends match b { _ => true };
                    uninterp spec fn u_braced(n: int) -> int recommends { n > 0 } && n < 10;
                    fn empty_req() -> u8 requires { 7 }
                    fn empty_ens(v: u8) -> (r: u8) requires v == 1, ensures { 7 }
                    fn braced_comma() -> (r: u8) ensures r > 1, { r == 7 }, { 7 }
                    fn braced_op() -> (r: u8) ensures ({ let y = 7u8; y }) == r { 7 }
                    fn braced_next_clause(v: u8) -> (r: u8) requires { v == 7 }, ensures r == v { v }
                    fn braced_second() -> (r: bool) ensures true, { true }, { true }
                    fn when_via(n: u8) -> u8 decreases n when n > 0 via helper { n }
                    fn decreases_only(n: u8) -> u8 decreases n { n }
                    spec fn rec_via(n: int) -> int recommends n > 0 via helper { n }
                    spec fn rec_only(n: int) -> int recommends n > 0 { n }
                    fn clause_named_params(requires: u8, recommends: u8) -> u8
                        ensures requires == 1, recommends == 1
                    { 7 }
                    proof fn proof_in_clause() ensures proof { true } { return; }
                    proof fn proof_after_op(a: bool) ensures a :+ proof { true } { return; }
                    fn h_comma() -> u8
                        ensures |v: u8| requires v > 0, { v },
                    { 7 }
                    fn h_ret_block()
                        ensures (proof_fn || return { () }) == proof_fn || return { () }
                    { *x = 1; }
                    proof fn h_ret_struct()
                        ensures (proof_fn || return S { a: 1 }) == proof_fn || return S { a: 1 }
                    { return; }
                    fn h_ret_empty_struct()
                        ensures (proof_fn || return Empty {}) == proof_fn || return Empty {}
                    { *x = 1; }
                    proof fn h_ret_arrow(e: E)
                        ensures (proof_fn || return e->x) == proof_fn || return e->x
                    { return; }
                    fn h_brk_label()
                        ensures (|| break 'a) == || break 'a
                    { 7 }
                    const exec fn h_const_exec() -> (r: u8) ensures r == 7 { 7 }
                    const extern fn h_const_ext() -> (r: u8) ensures r == 7 { 7 }
                    const spec fn h_const_spec() -> int { 7 }
                    const exec: u8 = 1;
                    fn no_unwind_when(b: bool) -> u8 no_unwind when b { 7 }
                    fn inv_none(x: &mut u8) opens_invariants none, { *x = 7; }
                    fn inv_any() opens_invariants any {}
                    fn inv_any_comma() opens_invariants any, {}
                    fn inv_any_compl() opens_invariants any / [a] {}
                    fn inv_expr() opens_invariants my_set {}
                    fn match_pat(o: P) -> u8 requires o matches P { a } { 7 }
                    fn match_braced_scrut(v: u8) -> u8 ensures match { v } { _ => true } { 7 }
                    fn unsafe_clause(v: u8) -> u8 ensures unsafe { f(v) } { 7 }
                    fn closure_clause(s: S) -> u8 ensures s == |n: int| -> int { n } { 7 }
                    fn macro_clause(s: S) -> u8 ensures set!{ 1 } * s == s { 7 }
                    fn else_if_clause(b: bool) -> (r: u8)
                        ensures if b { r == 7 } else if !b { r == 7 } else { r == 7 }
                    { 7 }
                    fn match_sub_semi(b: bool, n: int)
                        decreases match b { true => 1int, false => 2int } - n
                    {};
                    fn m(b: bool) -> u8
                        requires if b { Some(1) } else { None } matches Some(_)
                        no_unwind
                    { 7 }
                    fn with_match_paren(b: bool) -> u8
                        ensures match (b) { true => true, false => true }
                    { 7 }
                    7
                }
                pub fn nested_tail_expr(x: &u8) -> u8 {
                    fn h() -> (r: u8) ensures r == 3 { 3 }
                    *x + { 4 }
                }
                pub fn nested_tail_bracket(arr: [u8; 1]) -> u8 {
                    fn h() -> (r: u8) ensures r == 3 { 3 }
                    [arr[0]][{ 0 }]
                }
                pub fn nested_no_unwind_bare_block(x: &mut u8, n: u8) {
                    proof fn p1() no_unwind {}
                    { *x = 7; }
                    proof fn p2() requires {}
                    { *x = 7; }
                    proof fn p3() ensures true {}
                    { *x = 7; }
                    proof fn p4(n: u8) ensures n == n {}
                    { *x = 7; }
                    proof fn p5() opens_invariants none, {}
                    { *x = 7; }
                    fn h() -> u8 no_unwind { 3 }
                    { *x = 7; }
                    fn h_proof(n: u8) ensures n == n { proof {} }
                    { *x = 7; }
                    fn h_view(s: Seq<u8>) -> (r: u8) ensures r == s@ { 3 }
                    { *x = 7; }
                }
                pub fn nested_eof_proof(b: bool, x: bool, n: int) {
                    proof fn p1(b: bool, x: bool)
                        ensures match b { true => true, false => true } && x
                    {}
                    proof fn p2(b: bool, n: int)
                        ensures match b { true => 7, false => 7 } - n == n
                    {}
                    proof fn p3(b: bool, n: int)
                        ensures match b { true => 7, false => 7 } < 10
                    {}
                }
            "
            .parse()
            .unwrap();
            let punct_out = expand(&punct_after).unwrap().to_string();
            let (punct_plain, _) = punct_out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!punct_plain.contains("spec fn"), "{punct_plain}");
            assert!(!punct_plain.contains("ensures"), "{punct_plain}");
            assert!(punct_plain.contains("let y = 1u8 ;"), "{punct_plain}");
            assert!(punct_plain.contains("* x = h () ;"), "{punct_plain}");
            assert!(punct_plain.contains("* x + h ()"), "{punct_plain}");
            let truncated: Vec<proc_macro2::TokenTree> = quote!(no_unwind).into_iter().collect();
            assert!(super::super::nested_fn_body_index(&truncated, true).is_none());
            let fwd_s = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(S),
            ));
            let fwd_not = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(!T),
            ));
            let fwd_or = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(true | false),
            ));
            let fwd_long_or = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(1u8 | 2u8 | 3u8 | 4u8 | 5u8 | 6u8 | 7u8),
            ));
            let fwd_body = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!({ 7 }),
            ));
            let fwd_variant = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(A),
            ));
            let fwd_nested = expand(&quote! {
                fn f() {
                    fn h1(a: bool) requires a matches #fwd_or {}
                    fn h1_ref(a: &bool) requires a matches &#fwd_or {}
                    fn h1_mut(a: &mut bool) requires a matches &mut #fwd_or {}
                    fn h1_bind(a: bool) requires a matches x @ #fwd_or {}
                    fn h2(a: u8) requires a matches #fwd_long_or {}
                    fn h2b(o: Option<u8>) requires o matches #fwd_s(_) {}
                    proof fn h2c(s: S) requires s matches #fwd_s { a } { return; }
                    proof fn h3() ensures (proof_fn || true) == proof_fn || return #fwd_not {}
                    fn h4(r: RangeFrom<u8>) -> u8 requires r == 0.. #fwd_body
                    fn h5(e: E) requires e is #fwd_variant {}
                }
            })
            .unwrap()
            .to_string();
            let (fwd_plain, _) = fwd_nested.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!fwd_plain.contains("requires"), "{fwd_plain}");
            assert!(!fwd_plain.contains("ensures"), "{fwd_plain}");
            // Nested ghost/tracked structs & enums with const-generic `{ ... }` blocks and `->`
            // in generics/where clauses must be erased cleanly without truncating at `{ 1 }`.
            let nested_ghost_types = expand(&quote! {
                pub fn g() -> u8 {
                    ghost struct S<T = fn() -> u8, const N: usize = { 1 }> {
                        x: int,
                        t: T,
                    }
                    ghost enum E<const N: usize = { 1 }> { A }
                    tracked struct U<const N: usize = { 1 }>(int);
                    42
                }
            })
            .unwrap()
            .to_string();
            let (ghost_types_plain, _) =
                nested_ghost_types.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!ghost_types_plain.contains("ghost"), "{ghost_types_plain}");
            assert!(!ghost_types_plain.contains("tracked"), "{ghost_types_plain}");
            assert!(ghost_types_plain.contains("42"), "{ghost_types_plain}");
            assert!(
                expand(&quote!(pub fn incomplete() { ghost struct Bad<const N: usize = { 1 }> }))
                    .is_ok()
            );
        }

        #[test]
        fn rejects_ghost_and_tracked_field_modifiers_on_exec_structs_and_enums() {
            for (bad, mode) in [
                (quote!(pub struct Acc(pub ghost u8, pub u8, pub u8);), "ghost"),
                (quote!(pub struct Pair { pub x: u8, pub ghost y: u8 }), "ghost"),
                (quote!(pub struct TrackedField { pub a: u8, pub tracked g: () }), "tracked"),
                (quote!(pub struct TrackedTup(pub tracked u8, pub u8);), "tracked"),
                (quote!(pub enum E { Step(u8, ghost int) }), "ghost"),
                (quote!(pub enum E { Halt { code: u8, tracked w: () } }), "tracked"),
                (
                    quote!(
                        struct S(u8, ghost::m::A);
                    ),
                    "ghost",
                ),
                (quote!(struct S(u8, tracked <u8 as T>::A);), "tracked"),
            ] {
                let err = expand(&bad).unwrap_err().to_string();
                assert!(
                    err.contains(&format!("does not support `{mode}` field modifiers")),
                    "unexpected error for `{bad}`: {err}"
                );
                assert!(err.contains("Ghost<T>"), "{err}");
            }
        }

        #[test]
        fn erases_ghost_and_tracked_wrapper_calls_and_patterns() {
            let input = quote! {
                pub fn sink(
                    Ghost(g): Ghost<u8>,
                    Tracked(mut t): Tracked<()>,
                    Ghost(_): Ghost<u8>,
                ) -> (Ghost(out): Ghost<u8>) {
                    let Tracked(u) = t;
                    let Ghost((p, (q))) = g;
                    let Tracked(ref r) = t;
                    let Tracked(Ghost(nested)) = t;
                    let Ghost(trail,) = g;
                    let (a, Ghost(b)) = (7u8, Ghost(1u8));
                    let _m = match k {
                        Ghost(0) => 1,
                        Ghost(1 | 2) => 1,
                        Ghost(ZERO) => 1,
                        Ghost(r#ZERO) => 1,
                        Ghost((ZERO, _)) => 1,
                        Ghost(x @ 1) => x,
                        Ghost(_) => 2,
                        Tracked(1) => 3,
                        Tracked(None) => 4,
                        Kind::Ghost(x) => x,
                        _ => 7,
                    };
                    let _c = Ghost(a@ + 1int);
                    let _d = Ghost::<int>(1int);
                    let _fn_tf = Ghost::<fn(u8) -> Vec<u8>>(1int);
                    let _e = Tracked(());
                    let _f = Ghost(a);
                    let _t = Tracked(a);
                    let _q = self::Ghost(1u8);
                    let _m = x.Ghost(1u8);
                    let _k = Ghost::<u8>::assume_new();
                    let _n = Ghost::new(1u8);
                    let _st = Ghost::<u8> { f: 1 };
                    let _sb = Ghost { f: 1 };
                    let _indirect = (f)(1u8);
                    let _qcall = <T as Tr>::f(1u8);
                    let <T as Tr>::P(x) = v;
                    let Pair(x, y) = p;
                    let Some(x) = opt;
                    struct Ghost(u8);
                    Ghost(a)
                }
                pub fn no_ast_erasure() {
                    let _ = Ghost { f: 1 };
                    let _ = Tracked { f: 1 };
                    let _ = Ghost == !x;
                    let _ = Ghost := !x;
                    let _ = Ghost :: *x;
                    let _ = Ghost::<u8;
                    let _ = Ghost::<u8
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(
                plain.contains(
                    "pub fn sink (Ghost { .. } : Ghost < u8 > , Tracked { .. } : Tracked < () > , Ghost { .. } : Ghost < u8 > ,) -> Ghost < u8 >"
                ),
                "{plain}"
            );
            assert!(plain.contains("let Tracked { .. } = t ;"), "{plain}");
            assert!(plain.contains("let Ghost { .. } = g ;"), "{plain}");
            assert!(
                plain.contains("let (a , Ghost { .. }) = (7u8 , Ghost :: assume_new ()) ;"),
                "{plain}"
            );
            assert!(plain.contains("Ghost (0) => 1 ,"), "{plain}");
            assert!(plain.contains("Ghost (1 | 2) => 1 ,"), "{plain}");
            assert!(plain.contains("Ghost (ZERO) => 1 ,"), "{plain}");
            assert!(plain.contains("Ghost (r#ZERO) => 1 ,"), "{plain}");
            assert!(plain.contains("Ghost ((ZERO , _)) => 1 ,"), "{plain}");
            assert!(plain.contains("Ghost (x @ 1) => x ,"), "{plain}");
            assert!(plain.contains("Ghost { .. } => 2 ,"), "{plain}");
            assert!(plain.contains("Tracked (1) => 3 ,"), "{plain}");
            assert!(plain.contains("Tracked (None) => 4 ,"), "{plain}");
            assert!(plain.contains("Kind :: Ghost (x) => x ,"), "{plain}");
            assert!(plain.contains("let _c = Ghost :: assume_new () ;"), "{plain}");
            assert!(plain.contains("let _d = Ghost :: < int > :: assume_new () ;"), "{plain}");
            assert!(
                plain
                    .contains("let _fn_tf = Ghost :: < fn (u8) -> Vec < u8 > > :: assume_new () ;"),
                "{plain}"
            );
            assert!(plain.contains("let _e = Tracked :: assume_new () ;"), "{plain}");
            assert!(plain.contains("let _f = Ghost :: assume_new () ;"), "{plain}");
            assert!(plain.contains("let _t = Tracked :: assume_new () ;"), "{plain}");
            assert!(plain.contains("let _q = self :: Ghost (1u8) ;"), "{plain}");
            assert!(plain.contains("struct Ghost (u8) ;"), "{plain}");
        }

        #[test]
        fn rejects_verus_matches_bigand_and_bigor_in_exec_code() {
            for (src, needle) in [
                (
                    "fn f(o: Option<u8>) -> u8 { if o matches Some(v) { v } else { 0 } }",
                    "does not support Verus `matches` in exec code",
                ),
                (
                    "fn f() -> bool { 1u8 matches (1u8) }",
                    "does not support Verus `matches` in exec code",
                ),
                (
                    "fn f(o: &u8) -> bool { (o) matches &1u8 }",
                    "does not support Verus `matches` in exec code",
                ),
                (
                    "fn f(o: [u8; 1]) -> bool { o matches [1] }",
                    "does not support Verus `matches` in exec code",
                ),
                (
                    "fn f(o: Option<u8>) -> bool { o matches ::core::option::Option::None }",
                    "does not support Verus `matches` in exec code",
                ),
                (
                    "fn f(a: bool) -> bool { &&& a &&& true }",
                    "does not support Verus `&&&` conjunctions in exec code",
                ),
                (
                    "fn f(a: bool) -> bool { ||| a ||| false }",
                    "does not support Verus `|||` disjunctions in exec code",
                ),
                (
                    "const B: bool = { &&& true &&& false };",
                    "does not support Verus `&&&` conjunctions in exec code",
                ),
                (
                    "exec const C: bool ensures C { ||| true ||| false }",
                    "does not support Verus `|||` disjunctions in exec code",
                ),
            ] {
                let ts: proc_macro2::TokenStream = src.parse().unwrap();
                let err = expand(&ts).unwrap_err().to_string();
                assert!(err.contains(needle), "missing `{needle}` in `{err}`");
            }
            // Ordinary Rust identifiers/macros named `matches`, spaced refs/closures, and triple-ref types stay valid.
            let ok: proc_macro2::TokenStream = "
                fn f(x: &&&u8) -> bool {
                    let r: &&&u8 = x;
                    let _cl = || -> &&&u8 { x };
                    let _spaced = & & &1u8;
                    let _conj = true && &true;
                    let _disj = false || |v: bool| v;
                    let _spaced_or = 0u8 | || 1u8;
                    let matches = true;
                    let _ = 1 + matches;
                    let _ = core::matches!(Some(1u8), Some(_));
                    #[allow(unused)]
                    matches(1);
                    if matches { true } else { false }
                }
            "
            .parse()
            .unwrap();
            assert!(expand(&ok).is_ok());
        }

        #[test]
        fn erases_ghost_assertions_in_match_arms_and_preserves_other_calls() {
            let input: proc_macro2::TokenStream = "
                fn f(x: bool) {
                    match x {
                        true => assert(x),
                        false => assume(true),
                    }
                    match x {
                        true => assert(x) by {}
                        false => assert forall|k: int| k == k by {}
                    }
                    match x {
                        true => assert(x)
                    }
                    match x {
                        true => assert(x) + 1,
                        false => 0,
                    }
                    let _ = assert(x);
                    let _q = self::assert(x);
                    match v {
                        A | assert(y) => (),
                        _ => (),
                    }
                }
            "
            .parse()
            .unwrap();
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("true => { } , false => { } ,"), "{plain}");
            assert!(plain.contains("true => { } false => { }"), "{plain}");
            assert!(plain.contains("true => { } }"), "{plain}");
            assert!(plain.contains("true => assert (x) + 1 ,"), "{plain}");
            assert!(plain.contains("let _ = assert (x) ;"), "{plain}");
            assert!(plain.contains("let _q = self :: assert (x) ;"), "{plain}");
            assert!(plain.contains("A | assert (y) => ()"), "{plain}");
        }

        #[test]
        fn ghost_const_preserves_following_constant() {
            for value in [
                quote!(false || forall|a: bool, b: bool| total(a, b)),
                quote!(true && forall|a: bool, b: bool| total(a, b)),
                quote!(false || exists|a: bool| a),
                quote!(true && exists|a: bool| a),
                quote!(forall|a: bool, b: bool| a || b),
                quote!(false || (forall|a: bool, b: bool| a || b)),
                quote!(<Pair<u8, u16>>::OK),
                quote!(<Pair<u8, u16>>::holds()),
                quote!((<Pair<u8, u16>>::OK)),
                quote!(Pair::<u8, u16>::holds()),
                quote!(x | y),
                quote!(1 << 2),
                quote!(1 << 2 > 0),
                quote!(Pair::<spec_fn(int) -> int, u8>::OK),
                quote!(<Pair<spec_fn(int) -> int, u8>>::OK),
                quote!(x as byte!()),
                quote!(x as m::Pair<u8, u16>),
                quote!(p as *const Pair<u8, u16> == p),
                quote!(p as *mut m::Pair<u8, u16>),
                quote!(p as &mut Pair<u8, u16>),
                quote!(p as &'static Pair<u8, u16>),
                quote!(p as *const *mut Pair<u8, u16>),
                quote!(x as usize * n < 10),
                quote!(s has <Pair<u8, u16>>::KEY),
                quote!(s hasnt <Pair<u8, u16>>::KEY),
                quote!(s !has <Pair<u8, u16>>::KEY),
                quote!(x !is Some),
                quote!(x isnt Some),
                quote!(x as Pair<u8, u16> == y),
                quote!(forall|a: int, b: int| #[trigger] ok!(a, b)),
                quote!(forall|a: int, b: int| #![auto] ok!(a, b)),
                quote!(x is Some),
                quote!(1 < 2 && ::m::yes!()),
            ] {
                // `> ::` must not close an unclosed `<` from the constant above.
                let next_item = quote!(
                    const SAVED: bool = 3 > ::m::MIN;
                );
                let out = expand(&quote!(spec const TEST: bool = #value; #next_item)).unwrap();
                let expected = quote!(::verin::__verin_if_not_verus! { #next_item });
                assert!(out.to_string().starts_with(&expected.to_string()));
                for (sep, expected_err) in
                    [(quote!(,), "before `,`"), (quote!(), "before subsequent item")]
                {
                    let invalid = quote!(spec const TEST: bool = #value #sep #next_item);
                    assert!(expand(&invalid).unwrap_err().to_string().contains(expected_err));
                }
            }
        }

        #[test]
        fn ghost_const_ends_at_semicolon_with_open_angles() {
            let next_item = quote!(
                const SAVED: bool = 3 > 2;
            );

            let out = expand(&quote!(spec const TEST: bool = x as u8 < 3; #next_item)).unwrap();

            let expected = quote!(::verin::__verin_if_not_verus! { #next_item });
            assert!(out.to_string().starts_with(&expected.to_string()));
            assert!(expand(&quote!(spec const TEST: bool = x as u8 < 3)).is_err());
            for (next, expected_err) in [
                (quote!(const), "before subsequent item"),
                (quote!(pub const), "before subsequent item"),
                (quote!(spec const), "before subsequent item"),
                (quote!(static), "before subsequent item"),
                (quote!(struct Next; pub static), "before subsequent item"),
                (quote!(impl Next {} static), "before subsequent item"),
                (quote!(, const), "before `,`"),
            ] {
                let invalid = quote!(spec const TEST: bool = x as u8 < 3 #next NEXT: bool = 3 > 2;);
                let msg = expand(&invalid).unwrap_err().to_string();
                assert!(msg.contains(expected_err), "{msg}");
            }
            assert!(expand(&quote!(spec const TEST: bool = <Pair<u8, u16)).is_err());
        }

        #[test]
        fn ghost_type_allows_item_keywords() {
            for ty in [
                quote!(Option<impl Copy + use<>>),
                quote!(Option<extern "C" fn(u8)>),
                quote!(Option<*const u8>),
                quote!(Option<&'static u8>),
            ] {
                assert!(expand(&quote!(spec fn f() -> #ty { g() })).is_ok());
            }
        }

        #[test]
        fn ghost_const_rejects_missing_semicolon_before_macro() {
            let forwarded = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(emit));
            for (value, mac_path) in [
                (quote!(1 < 2), quote!(emit)),
                (quote!(1 < 2), quote!(crate::emit)),
                (quote!(1 < 2), quote!(::this::emit)),
                (
                    quote!(1 < 2),
                    quote!(
                        #[allow(dead_code)]
                        ::this::emit
                    ),
                ),
                (quote!(1 < 2), quote!(#forwarded)),
                (quote!(is), quote!(emit)),
                (quote!(Self), quote!(emit)),
                (quote!(x matches _), quote!(emit)),
                (quote!(tracked), quote!(emit)),
                (quote!(when), quote!(emit)),
                (quote!(false || true), quote!(emit)),
                (quote!(true && false), quote!(emit)),
                (quote!(<Pair<u8, u16>>::OK), quote!(emit)),
            ] {
                for trailing in [
                    quote!(),
                    quote!(
                        fn read() -> u8 {
                            S::SAVED
                        }
                    ),
                ] {
                    let valid =
                        quote!(impl S { spec const TEST: bool = #value; #mac_path!(); } #trailing);
                    let plain = quote!(impl S { #mac_path!(); } #trailing);
                    let out = expand(&valid).unwrap().to_string();
                    assert!(out.starts_with(
                        &quote!(::verin::__verin_if_not_verus! { #plain }).to_string()
                    ));
                    for sep in [quote!(), quote!(,)] {
                        let invalid = quote!(
                            impl S { spec const TEST: bool = #value #sep #mac_path!(); } #trailing
                        );
                        assert!(expand(&invalid).unwrap_err().to_string().contains("expected `;`"));
                    }
                }
            }
        }

        #[test]
        fn preserves_loop_boundaries() {
            for name in
                ["invariant", "invariant_except_break", "invariant_ensures", "ensures", "decreases"]
            {
                let word = quote::format_ident!("{name}");
                for head in [quote!(while ready), quote!(for i in 0..1), quote!(loop)] {
                    let body = quote!({
                        break;
                    });
                    super::super::assert_loop_expansion(
                        &quote!(#head #word true, { true }, #body),
                        &quote!(#head #body),
                    );
                    super::super::assert_loop_expansion(
                        &quote!(#head #word true, { true }, !false, { false }, #body),
                        &quote!(#head #body),
                    );
                    let rest = quote!(#body { after(); });
                    super::super::assert_loop_expansion(
                        &quote!(#head #word true, #rest),
                        &quote!(#head #rest),
                    );
                    for fields in
                        [quote!(), quote!(other: true), quote!(other, ..S { other: true })]
                    {
                        super::super::assert_loop_expansion(
                            &quote!(S { done: #head #word true, #body, #fields }),
                            &quote!(S { done: #head #body, #fields }),
                        );
                    }
                    let pair = quote!((#head #body, { after() }));
                    super::super::assert_loop_expansion(
                        &quote!((#head #word true, #body, { after() })),
                        &pair,
                    );
                }
                let raw = syn::Ident::new_raw(name, word.span());
                let tail = quote!(&& if b { return false; }; true);
                for bound in [quote!(#word), quote!(#raw), quote!((#word))] {
                    let expected = quote!(for i in 0..#bound { match i { _ => () } } #tail);
                    super::super::assert_loop_expansion(&expected, &expected);
                }
                for body in [
                    quote!(),
                    quote!(unit),
                    quote!(unit;),
                    quote!(match i {
                        _ => (),
                    }),
                    quote!(touch(&mut seen)),
                ] {
                    super::super::assert_loop_expansion(
                        &quote!(for i in it: 0..1 #word valid { #body } #tail),
                        &quote!(for i in 0..1 { #body } #tail),
                    );
                }
            }
            for head in [quote!(for i in 0..1), quote!(while ready), quote!(loop)] {
                for next in [
                    quote!(&& Empty {};),
                    quote!(|| Empty {};),
                    quote!(&& { return false; };),
                    quote!([0] == [0] && Empty {}.ok();),
                ] {
                    let rest = quote!({ match i { 0 => return true, _ => () } } #next false);
                    super::super::assert_loop_expansion(
                        &quote!(#head invariant true, decreases 1int, #rest),
                        &quote!(#head #rest),
                    );
                }
            }
            super::super::assert_clause_boundaries(&quote!(valid));
        }

        fn plain_body(body: &proc_macro2::TokenStream) -> String {
            let expanded = expand(&quote!(fn f() { #body })).unwrap().to_string();
            let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
            plain.trim().to_owned()
        }

        fn kept(body: &proc_macro2::TokenStream) -> String {
            quote!(::verin::__verin_if_not_verus! { fn f() { #body } }).to_string()
        }

        #[test]
        fn erases_ghost_statements() {
            for statement in [
                quote!(let ghost before = x;),
                quote!(let ghost mut before: int = 0;),
                quote!(let ghost (a, _) = if let Some(y) = x { y } else { (0, 1) };),
                quote!(let ghost big = x > 0 && let Some(_) = y;),
                quote!(let tracked token = make();),
                quote!(let ghost &before = value;),
                quote!(let ghost S { a, .. } = s;),
                quote!(let ghost late: Seq<spec_fn(int) -> int>;),
                quote!(let ghost a = f as spec_fn(int) -> int;),
                quote!(let ghost s: S<u8> = S::<u8> { a: 1, ..old };),
                quote!(let ghost all = forall|i: int| p(i) ==> q(i)@;),
                quote!(let ghost f = |x: int| x + 1;),
                quote!(let ghost a = { x };),
                quote!(let ghost a = b == S { c, d: 1 };),
                quote!(let ghost a = &S {};),
                quote!(let ghost a = S { x: ::core::u8::MAX };),
                "let ghost a = S { x:-1 };".parse().unwrap(),
                quote!(let ghost a = !S { b }.valid();),
                quote!(let ghost a = b + S { ..c };),
                quote!(let ghost a = S { b };),
                quote!(let ghost a = v@;),
                quote!(let ghost a = 0..=n;),
                quote!(let ghost a = x isnt Some || x.forall | b;),
                quote!(let ghost a = x is Some && y matches Some(b) ==> b is None;),
                quote!(let ghost a = v[0] == [b, c][1];),
                quote!(let ghost a = v[pick::<A, B>()][b..];),
                quote!(let ghost a = b <= c && d != e;),
                "let ghost a = b<=-c && d==-e && f=~=g ==>h;".parse().unwrap(),
                quote!(let tracked f = proof_fn |x: int| { assert(x == x); };),
                quote!(#[allow(unused)] let ghost before = x;),
                quote!(assert(x == x);),
                "assume(x == x);".parse().unwrap(),
                quote!(assert(x ==> x) by { lemma(x); }),
                quote!(assert(x ==> x) by { lemma(x); };),
                quote!(assert(x & 1 <= 1) by (bit_vector);),
                quote!(assert(x * y >= 0) by (nonlinear_arith) requires x >= 0, y >= 0;),
                quote!(assert(x * y >= 0) by (nonlinear_arith) requires x >= 0 { lemma(x); }),
                quote!(assert(x) by requires x {}),
                quote!(assert(x) by (nonlinear_arith) requires x, { lemma(x); }),
                quote!(assert(x) by (nonlinear_arith) requires if b { x } else { true } {}),
                quote!(assert forall|i: int| #[trigger] p(i) implies q(i) by { lemma(i); }),
                quote!(assert forall|i: int| p(i) by { lemma(i); };),
                quote!(assert forall|by: int| by == by by {}),
                quote!(assert forall|implies: int| implies == 1 implies q(implies) by {}),
                quote!(assert forall|i: int| #![auto] p(S { i }) by {}),
                quote!(assert forall|i: int| S { x: i }.valid() by {}),
            ] {
                assert_eq!(plain_body(&quote!(g(); #statement h())), kept(&quote!(g(); h())));
                assert_eq!(plain_body(&statement), kept(&quote!()));
                assert_eq!(
                    plain_body(&quote!(loop { #statement if b { #statement } })),
                    kept(&quote!(loop {
                        if b {}
                    }))
                );
            }
            for last in [
                quote!(assert(x)),
                "assume(x)".parse().unwrap(),
                quote!(assert(x == y) by (bit_vector)),
                quote!(assert(x) by (nonlinear_arith) requires y),
            ] {
                assert_eq!(plain_body(&quote!(g(); #last)), kept(&quote!(g();)));
            }
        }

        #[test]
        fn erases_checked_spec_functions() {
            let expected = quote!(::verin::__verin_if_not_verus! { fn f() {} }).to_string();
            for checked in [
                quote!(spec(checked) fn p(x: u8) -> bool { x > 0 }),
                quote!(pub open spec(checked) fn p(x: u8) -> bool { x > 0 }),
            ] {
                let expanded = expand(&quote!(#checked fn f() {})).unwrap().to_string();
                let (plain, verus) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                assert_eq!(plain.trim(), expected);
                assert!(verus.contains("spec (checked) fn"));
                assert!(expand(&quote!(fn g() ensures true #checked)).is_err());
            }
            for unknown in [quote!(spec(other) fn p() {}), quote!(spec[checked] fn p() {})] {
                assert!(expand(&unknown).is_err());
            }
        }

        #[test]
        fn erases_implementations_that_only_hold_proofs() {
            let plain = |items: &proc_macro2::TokenStream| {
                let expanded = expand(items).unwrap().to_string();
                let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                plain.trim().to_owned()
            };
            let ghost = quote!(
                spec fn p(&self) -> bool {
                    true
                }
                proof fn lemma(&self) {}
            );
            assert_eq!(
                plain(&quote!(ghost struct S { x: int } impl S { #ghost } fn f() {})),
                quote!(::verin::__verin_if_not_verus! { fn f() {} }).to_string()
            );
            for (verus, rust) in [
                (quote!(impl S {}), quote!(impl S {})),
                (quote!(impl T for S { #ghost }), quote!(impl T for S {})),
                (quote!(impl S { #ghost fn f() {} }), quote!(impl S { fn f() {} })),
            ] {
                assert_eq!(
                    plain(&verus),
                    quote!(::verin::__verin_if_not_verus! { #rust }).to_string()
                );
            }
        }

        #[test]
        fn strips_exec_mode_from_fields() {
            for (verus, rust) in [
                ("struct S { pub exec a: u8, exec b: u8 }", "struct S { pub a: u8, b: u8, }"),
                ("struct S { exec: u8, b: u8 }", "struct S { exec: u8, b: u8, }"),
                ("struct S(pub exec u8);", "struct S(pub u8,);"),
                ("struct S(exec u8,);", "struct S(u8,);"),
                ("struct S(exec, exec<u8>, exec!(u8));", "struct S(exec, exec<u8> , exec!(u8),);"),
                ("struct S(tracked::<u8>);", "struct S(tracked:: <u8> ,);"),
                ("struct S(exec ::m::A, exec <u8 as T>::A);", "struct S(::m::A, <u8 as T> ::A,);"),
                ("enum E { A { exec a: u8 }, B(exec u8) }", "enum E { A { a: u8, }, B(u8,), }"),
            ] {
                let [verus, rust] =
                    [verus, rust].map(|code| code.parse::<proc_macro2::TokenStream>().unwrap());
                let expanded = expand(&verus).unwrap().to_string();
                let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected = quote!(::verin::__verin_if_not_verus! { #rust }).to_string();
                assert_eq!(plain.trim(), expected);
            }
        }

        #[test]
        fn finds_the_body_after_a_block_in_a_clause() {
            let expected = quote!(::verin::__verin_if_not_verus! { fn f() { g() } }).to_string();
            for suffix in [
                quote!(@),
                quote!(@.len()),
                quote!([0]),
                quote!((x)),
                quote!(is None),
                quote!(isnt None),
                quote!(has x),
                quote!(hasnt x),
            ] {
                let clause = quote!(x == if b { y } else { z } #suffix);
                for items in [
                    quote!(fn f() ensures #clause { g() }),
                    quote!(fn f() ensures #clause, { g() }),
                    quote!(proof fn p() ensures #clause, {} fn f() { g() }),
                ] {
                    let expanded = expand(&items).unwrap().to_string();
                    let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                    assert_eq!(plain.trim(), expected);
                }
            }
        }

        #[test]
        fn distinguishes_word_operators_from_impl_macros() {
            let mut cases = vec![
                (
                    "fn f() ensures if a { b } else { c } has !(d) { 1 }".to_owned(),
                    "fn f() { 1 }".to_owned(),
                ),
                (
                    "fn f() ensures if a { b } else { c } has !d { 1 }".to_owned(),
                    "fn f() { 1 }".to_owned(),
                ),
            ];
            for word in ["is", "isnt", "has", "hasnt", "matches"] {
                for group in ["{ 2 }", "(2);", "[2];"] {
                    cases.push((
                        format!("impl S {{ fn f() ensures true {{ 1 }} {word}! {group} }}"),
                        format!("impl S {{ fn f() {{ 1 }} {word}! {group} }}"),
                    ));
                }
            }
            for (verus, rust) in cases {
                let [verus, rust] =
                    [verus, rust].map(|code| code.parse::<proc_macro2::TokenStream>().unwrap());
                let expanded = expand(&verus).unwrap().to_string();
                let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected = quote!(::verin::__verin_if_not_verus! { #rust }).to_string();
                assert_eq!(plain.trim(), expected);
            }
        }

        #[test]
        fn strips_the_names_in_a_tuple_result() {
            for (verus, rust) in [
                (quote!(((a, b): (u8, u8))), quote!((u8, u8))),
                (quote!(((a, (_, c)): S<u8>)), quote!(S<u8>)),
                (quote!(((u8, u8), u8)), quote!(((u8, u8), u8))),
                (quote!(((u8, u8))), quote!(((u8, u8)))),
                (quote!(((dyn A + B), u8)), quote!(((dyn A + B), u8))),
            ] {
                let expanded = expand(&quote!(fn f() -> #verus { g() })).unwrap().to_string();
                let (plain, _) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                assert_eq!(
                    plain.trim(),
                    quote!(::verin::__verin_if_not_verus! { fn f() -> #rust { g() } }).to_string()
                );
            }
        }

        #[test]
        fn strips_the_contracts_of_closures() {
            for (verus, rust) in [
                (quote!(|x: u8| -> (y: u8) { x }), quote!(|x: u8| -> u8 { x })),
                (
                    quote!(|x: u8| -> (y: u8) requires x < 255, ensures y == x + 1, { x + 1 }),
                    quote!(|x: u8| -> u8 { x + 1 }),
                ),
                (
                    quote!(|x: u8| -> (y: u8) requires x < 255 ensures y == x + 1 { x + 1 }),
                    quote!(|x: u8| -> u8 { x + 1 }),
                ),
                (
                    quote!(move |a, (b, c): (u8, u8)| -> S<u8> ensures a == b ==> c == a { d(a) }),
                    quote!(move |a, (b, c): (u8, u8)| -> S<u8> { d(a) }),
                ),
                (quote!(|| requires p(), q() { g() }), quote!(|| { g() })),
                (quote!(|| -> () opens_invariants { mask }, { g() }), quote!(|| -> () { g() })),
                (quote!(|| ensures x opens_invariants { a } { g() }), quote!(|| { g() })),
                (quote!(|| ensures x opens_invariants [a, b] { g() }), quote!(|| { g() })),
                (quote!(|| ensures x opens_invariants any / [a] { g() }), quote!(|| { g() })),
                (
                    quote!(|x: u8| -> ((a, b): (u8, u8)) ensures a == b { (x, x) }),
                    quote!(|x: u8| -> (u8, u8) { (x, x) }),
                ),
                (quote!(|x| ensures x == x opens_invariants none { x }), quote!(|x| { x })),
                (quote!(|x: u8| -> u8 opens_invariants any { x }), quote!(|x: u8| -> u8 { x })),
                (quote!(|x| ensures { x }), quote!(|x| { x })),
                (
                    quote!(|x| ensures if x { a } else { b }@.len() > 0, { proof { l(x); } x }),
                    quote!(|x| { x }),
                ),
                (
                    quote!(|x| ensures x, { |y| -> (z: u8) requires y { y } }),
                    quote!(|x| { |y| -> u8 { y } }),
                ),
            ] {
                for (verus, rust) in [
                    (quote!(let f = #verus; f(1)), quote!(let f = #rust; f(1))),
                    (quote!(call(#verus, 1)), quote!(call(#rust, 1))),
                    (quote!(#verus), quote!(#rust)),
                    (quote!(return #verus), quote!(return #rust)),
                    (quote!({ proof { l(); } #verus }), quote!({ #rust })),
                    (quote!({ if a { g(); } #verus }), quote!({ if a { g(); } #rust })),
                    (quote!({ m! { a } #verus }), quote!({ m! { a } #rust })),
                    (
                        quote!(match x {
                            A => #verus,
                        }),
                        quote!(match x {
                            A => #rust,
                        }),
                    ),
                ] {
                    assert_eq!(plain_body(&verus), kept(&rust));
                }
            }
        }

        #[test]
        fn keeps_closures_without_a_contract() {
            for body in [
                quote!(|x: u8| -> u8 { x }),
                quote!(|x: u8| -> (u8, u8) { (x, x) }),
                quote!(|x| x + 1),
                quote!(|| requires),
                quote!(|x),
                quote!(|x| -x),
                quote!([on || requires(x), {
                    audit();
                    true
                }]),
                quote!([on? | a | requires(x), {
                    audit();
                    true
                }]),
                quote!([on || a | requires(x), {
                    audit();
                    true
                }]),
                quote!([on() || requires(x), {
                    audit();
                    true
                }]),
                quote!([A::<B> || requires(x), {
                    audit();
                    true
                }]),
                quote!(a | b | c),
                quote!(a || b),
                quote!(a | b),
                quote!(match x {
                    A | ensures => ensures,
                }),
                quote!(|x| requires x < 1),
                quote!(|x| requires x < 1; { x }),
                quote!(|x| -> requires),
                quote!(|x| -> + requires x { x }),
                quote!(|x| opens_invariants any { x }),
                quote!((|| -> () opens_invariants { mask })),
                quote!((|| -> () opens_invariants none, g(), { g() })),
                quote!((|| -> (r: u8) f(), { g() })),
                quote!(|| -> () opens_invariants; { g() }),
                quote!({ S {} | x | requires(y), { z } }),
                quote!({ a = if b { c } else { d } | x | requires(y), { z } }),
                quote!((|| -> () opens_invariants { mask }, g())),
            ] {
                assert_eq!(plain_body(&body), kept(&body));
            }
        }

        #[test]
        fn finds_loop_bodies_before_ghost_statements() {
            for next in [
                quote!(let ghost after = i;),
                quote!(assert(i == 10) by {}),
                quote!(proof { p(); }),
            ] {
                for clauses in [
                    quote!(invariant i <= 10, decreases 10 - i,),
                    quote!(invariant i <= 10),
                    quote!(invariant),
                ] {
                    assert_eq!(
                        plain_body(&quote!(while i < 10 #clauses { i += 1; } #next g();)),
                        kept(&quote!(while i < 10 { i += 1; } g();))
                    );
                }
            }
        }

        #[test]
        fn keeps_statements_that_are_not_ghost() {
            for body in [
                quote!(let ghost = 1; let tracked: u8 = 2; f(ghost, tracked)),
                quote!(assert!(x); debug_assert!(y);),
                "s.assert(x); m::assume(x); let a = assert; let b = s.assume;".parse().unwrap(),
                quote!(let ghost a = x let b = g();),
                quote!(let ghost a = x g();),
                quote!(let ghost a = x s.b = 1;),
                quote!(let ghost a = if b { x } else { y } g();),
                quote!(let ghost a = S { b } g();),
                quote!(let ghost a: u8 g();),
                quote!(let ghost a = v@ { v.push(1); };),
                quote!(let ghost a = v { v.push(1); };),
                quote!(let ghost a = *x *x = 7;),
                quote!(let ghost a: = 1;),
                quote!(let ghost a = x [b, c].into_iter().for_each(g);),
                quote!(let ghost a = x [0u8; 32].hash(h);),
                quote!(let ghost a = x is Some (s.f)();),
                quote!(let ghost a = x is(b, c);),
                quote!(let ghost a = !x { v.push(1); };),
                quote!(let ghost a = x as int (g(), h());),
                quote!(let ghost a = x as int [g()];),
                quote!(let ghost a: int (g());),
                quote!(let ghost a = x is m::g();),
                quote!(let ghost a = x !is Some (s.f)();),
                quote!(let ghost a = x #[allow(unused)] (s.f)();),
                "let ghost a = x # g();".parse().unwrap(),
                quote!(let ghost a = x forall|i| (i);),
                quote!(let ghost a = forall|i;),
                quote!(let ghost a = x proof_fn|i| g();),
                quote!(let ghost a = x isnt Some [b].len();),
                quote!(let ghost a = x matches Some(_) (s.f)();),
                quote!(let tracked f = proof_fn.x g();),
                quote!(let ghost a = x [g(),].into_iter().for_each(h);),
                quote!(assert(x) by (nonlinear_arith) requires y [g(), h()].len();),
                quote!(assert(x) by (nonlinear_arith) requires y *x = 7;),
                quote!(let ghost a = x { return };),
                quote!(let tracked f = proof_fn x;),
                quote!(let ghost a = *x *x += 7;),
                quote!(let ghost a = *x *x=-7;),
                quote!(let ghost a = *x *x-=-7;),
                quote!(let ghost a = v { m::push(1); };),
                quote!(let ghost a = v { (1, 2) };),
                quote!(let ghost a = v@ { b };),
                quote!(let ghost Some(a) = b else { return; };),
                quote!(let ghost a = x),
                quote!(let ghost;),
                quote!(assert(x) g();),
                quote!(assert(x) by g();),
                quote!(assert(x) by (bit_vector) g();),
                quote!(assert(x) by (nonlinear_arith) requires y g();),
                quote!(assert(x) by (nonlinear_arith) requires y invariant(z);),
                quote!(assert(x) by (nonlinear_arith) requires y, ensures z;),
                quote!(assert(x) by requires y;),
                quote!(assert forall|i: int| p(i); let by = { g() };),
                quote!(assert forall|i: int| p(i) by g();),
                quote!(assert forall|i: int| p(i); { g() }),
                quote!(assert forall|i: int| p(i); h(); by { g() }),
                "assume(x) by { g() }".parse().unwrap(),
                quote!(assert forall|i: int| p(i)),
                "assume x;".parse().unwrap(),
            ] {
                assert_eq!(plain_body(&body), kept(&body));
            }
        }

        #[test]
        fn parses_loop_operators() {
            super::super::assert_loop_operators(&quote!(valid));
        }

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
                    r#proof {}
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
                    let a = { r#proof {} - 1 };
                    let b = { r#proof {} * &7 };
                    let c = { r#proof {}[0] };
                    let d = { r#proof {} != r#proof {} };
                    let e = { r#proof {} as u8 };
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
            assert!(!rendered.contains("allow (unused_imports"));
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
                    fn empty_proof_tail() -> proof { r#proof {} }
                    fn empty_proof_punct(x: proof) -> u8 {
                        match x {
                            proof {} => 1,
                        }
                    }
                    fn empty_proof_unary(x: u8) -> u8 { !x }
                    fn empty_proof_unit() {}
                    fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                        let a = { r#proof {} - 1 };
                        let b = { r#proof {} * &7 };
                        let c = { r#proof {}[0] };
                        let d = { r#proof {} != r#proof {} };
                        let e = { r#proof {} as u8 };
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
            assert!(!rendered.contains("allow (unused_imports"));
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
                    let _ = [r#proof {}];
                    drop(r#proof {});
                    let _ = (r#proof {});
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
            assert!(!rendered.contains("allow (unused_imports"));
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
                        let _ = [r#proof {}];
                        drop(r#proof {});
                        let _ = (r#proof {});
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
        fn keeps_type_aliases() {
            for alias in [
                quote!(
                    type Pair = (u8, u8);
                ),
                quote!(
                    #[allow(dead_code)]
                    pub(crate) type Named<T, const N: usize> = Holder<T, { N }>;
                ),
                quote!(
                    pub type Items<T>
                    where
                        T: Clone,
                    = [T; 2];
                ),
            ] {
                let expanded = expand(&alias).unwrap().to_string();
                let (plain, verus) = expanded.split_once(":: verin :: __verin_if_verus !").unwrap();
                assert_eq!(
                    plain.trim(),
                    quote!(::verin::__verin_if_not_verus! { #alias }).to_string()
                );
                assert!(verus.contains(&alias.to_string()));
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rejects_empty_unsupported_and_incomplete_items() {
            for bad in [
                quote!(),
                quote!(#!),
                quote!(
                    union NotSupported {
                        x: u8,
                    }
                ),
                quote!(123),
                quote!(
                    impl Foo {
                        struct BadInsideImpl {}
                    }
                ),
                quote!(
                    impl Foo {
                        enum BadEnumInsideImpl {}
                    }
                ),
                quote!(
                    impl Foo {
                        impl BadImplInsideImpl {}
                    }
                ),
                quote!(async const BAD_CONST: u8 = 1;),
                quote!(async type BadAsyncAlias = u8;),
                quote!(spec type BadGhostAlias = u8;),
                quote!(
                    type NoValue;
                ),
                quote!(async struct BadAsyncStruct;),
                quote!(async enum BadAsyncEnum {}),
                quote!(spec const MISSING_SEMI: int = 1),
                quote!(spec const 123: int = 1;),
                quote!(spec const NO_COLON int = 1;),
                quote!(const 123: u8 = 1;),
                quote!(const NO_COLON u8 = 1;),
                quote!(const BAD_TY: 123 = 1;),
                quote!(const NO_EQ: u8 1;),
                quote!(const BAD_EXPR: u8 = ;),
                quote!(const NO_SEMI: u8 = 1),
                quote!(struct 123;),
                quote!(struct BadGen<1>;),
                quote!(struct BadWhere where 123;),
                quote!(struct MissingSemi),
                quote!(struct BadTuple(u8) where 123;),
                quote!(struct BadTupleSemi(u8)),
                quote!(struct BadTupleField(u8 u16);),
                quote!(struct BadTupleAttr(#! u8);),
                quote!(struct BadTupleVis(pub(in 123) u8);),
                quote!(struct BadTupleTy(123);),
                quote!(struct BadNamed { a: u8 b: u16 }),
                quote!(struct BadNamedAttr { #! a: u8 }),
                quote!(struct BadNamedVis { pub(in 123) a: u8 }),
                quote!(struct BadNamedIdent { 123: u8 }),
                quote!(struct BadNamedColon { a u8 }),
                quote!(struct BadNamedTy { a: 123 }),
                quote!(ghost struct 123;),
                quote!(ghost struct BadGen<1>;),
                quote!(ghost struct BadTuple(int) where 123;),
                quote!(ghost struct BadTupleSemi(int)),
                quote!(ghost struct BadWhere where 123;),
                quote!(ghost struct MissingSemi),
                quote!(ghost enum 123 {}),
                quote!(enum 123 {}),
                quote!(enum BadGen<1> {}),
                quote!(enum BadWhere where 123 {}),
                quote!(enum MissingBrace),
                quote!(enum BadVar { A B }),
                quote!(enum BadVarAttr { #! A }),
                quote!(enum BadVarIdent { 123 }),
                quote!(enum BadVarDisc { A = }),
                quote!(enum BadVarNamed { A { a: 123 } }),
                quote!(enum BadVarTuple { A(123) }),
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
            assert!(plain.contains("match { } { _ => { } }"));
            assert!(plain.contains("if let _ = { } { }"));
            assert!(plain.contains("while let _ = { } { break ; }"));
            assert!(plain.contains("proof { } if c => 1"));
            assert!(plain.contains("let _ = { } ;"));
            assert!(plain.contains("let _ = ({ }) ;"));
            assert!(plain.contains("let _ = if c { } else { } ;"));
            assert!(plain.contains("let p : proof = { } ;"));
            assert!(plain.contains("* slot = { } ;"));
            assert!(plain.contains("'a + { } ;"));
            assert!(!plain.contains("cfg (any ())"));
            assert!(plain.contains("(1 + 2) * 2 + x"));
            assert!(plain.contains("let _ = { } as u8 ;"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn supports_structs_enums_consts_ghost_types_and_loop_clauses() {
            let input = quote! {
                /// Maximum items.
                #[verifier::opaque]
                pub const MAX_ITEMS: usize = { proof { assert(true); } 16 };
                exec const EXEC_LIMIT: u8 = 2 + 2;
                pub open spec const SPEC_LIMIT: int = 16;
                proof const PROOF_LIMIT: int = 1;

                pub ghost struct GhostNamed {
                    pub f: spec_fn(int) -> int,
                }
                ghost struct GhostTuple<T>(T, int) where T: Copy;
                ghost struct GhostUnit;
                pub ghost enum GhostEnum {
                    A(int),
                }

                #[derive(Debug, Clone)]
                #[verifier::ext_equal]
                pub struct NamedStruct<T>
                where
                    T: Copy,
                {
                    pub x: T,
                    pub ghost: bool,
                    last: u8
                }

                pub struct TupleStruct<T>(
                    pub T,
                    ghost,
                    ghost<u8>
                ) where T: Copy;

                pub struct OnlyGhostField(ghost);
                pub struct UnitStruct;

                /// Public enum wrapped in a Verus child module.
                #[derive(Debug)]
                #[verifier::ext_equal]
                pub enum Action<T>
                where
                    T: Copy,
                {
                    /// Unit variant.
                    Idle = 0,
                    /// Tuple variant.
                    Step(T),
                    /// Named variant.
                    Halt {
                        code: u8,
                    }
                }

                enum PrivateEnum {
                    One,
                    Two(u8),
                }

                impl UnitStruct {
                    pub const INNER: usize = 3;
                    spec const GHOST_INNER: int = 3;
                }

                fn loops_and_clauses(mut i: u32, n: u32, flag: bool, xs: [u8; 2]) -> u32 {
                    #[verifier::loop_isolation(false)]
                    while i < n
                        invariant
                            i <= n,
                        decreases
                            n - i,
                    {
                        proof { assert(i < n); }
                        i += 1;
                    }
                    {
                        let _ = 1;
                    }
                    while { proof { assert(true); } i < n }
                        invariant
                            { i <= n }
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            if flag { true } else { false }
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            match i { 0 => true, _ => true }
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            { i } + 1 > 0
                    {
                        i += 1;
                    }
                    while i < n
                        invariant_ensures
                            i <= n
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            { i } as u32 == i
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            { opt } matches Some(_) && { opt } is Some
                    {
                        i += 1;
                    }
                    while i < n
                        invariant
                            true
                    {
                        i += 1;
                    }
                    {
                        let _ = 2;
                    }
                    while i < n
                        invariant
                            { arr }[0] == 1
                    {
                        i += 1;
                    }
                    while (flag) {
                        i += 1;
                    }
                    while invariant {
                        break;
                    }
                    while i < decreases {
                        break;
                    }
                    for &x in 0..n
                        invariant
                            x <= n,
                    {
                        proof {}
                        i += x;
                    }
                    for x in it: 0..n
                        invariant
                            it.index == x,
                    {
                        proof {}
                        i += x;
                    }
                    for x in it: 0..n {
                        i += x;
                    }
                    for x in foo::bar() {
                        i += x;
                    }
                    for x in xs + ys {
                        i += x;
                    }
                    for x in (0..n) {
                        i += x;
                    }
                    for x in a + { xs } {
                        i += x;
                    }
                    for x in a + invariant {
                        i += x;
                    }
                    for Foo { x } in { proof {}; xs }
                        invariant
                            true,
                    {
                        i += u32::from(x);
                    }
                    for _ in invariant {
                        break;
                    }
                    loop
                        invariant_except_break
                            i <= n,
                        ensures
                            i == n,
                        decreases
                            n - i,
                    {
                        proof {}
                        break;
                    }
                    loop {
                        break;
                    }
                    // Degenerate fragments without loop bodies stay untouched without panic.
                    while i;
                    while i invariant true;
                    for x;
                    for x in;
                    for x in xs invariant true;
                    loop invariant true;
                    loop foo;
                    loop 123;
                    i
                }
                fn eof_while() { while a }
                fn eof_for() { for x }
                fn eof_for_expr() { for x in xs }
            };
            let rendered = expand(&input).unwrap().to_string();
            assert!(!rendered.contains("allow (unused_imports"));
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain_part.contains("pub const MAX_ITEMS : usize = { 16 } ;"));
            assert!(plain_part.contains("const EXEC_LIMIT : u8 = 2 + 2 ;"));
            assert!(!plain_part.contains("SPEC_LIMIT"));
            assert!(!plain_part.contains("PROOF_LIMIT"));
            assert!(!plain_part.contains("GhostNamed"));
            assert!(!plain_part.contains("GhostTuple"));
            assert!(!plain_part.contains("GhostUnit"));
            assert!(!plain_part.contains("GhostEnum"));
            assert!(!plain_part.contains("verifier"));
            assert!(!plain_part.contains("Tracked"));
            assert!(plain_part.contains("pub x : T , pub ghost : bool , last : u8 ,"));
            assert!(plain_part.contains(
                "pub struct TupleStruct < T > (pub T , ghost , ghost < u8 > ,) where T : Copy ;"
            ));
            assert!(plain_part.contains("pub struct OnlyGhostField (ghost ,) ;"));
            assert!(plain_part.contains("pub struct UnitStruct ;"));
            assert!(plain_part.contains("pub enum Action < T > where T : Copy"));
            assert!(plain_part.contains("Idle = 0 ,"));
            assert!(plain_part.contains("Step (T ,) ,"));
            assert!(plain_part.contains("Halt { code : u8 , } ,"));
            assert!(plain_part.contains("enum PrivateEnum { One , Two (u8 ,) , }"));
            assert!(plain_part.contains("impl UnitStruct { pub const INNER : usize = 3 ; }"));
            assert!(plain_part.contains("while i < n { i += 1 ; } { let _ = 1 ; }"));
            assert!(plain_part.contains("while { i < n } { i += 1 ; }"));
            assert!(plain_part.contains("while invariant { break ; }"));
            assert!(plain_part.contains("while i < decreases { break ; }"));
            assert!(plain_part.contains("for & x in 0 .. n { i += x ; }"));
            assert!(plain_part.contains("for x in foo :: bar () { i += x ; }"));
            assert!(plain_part.contains("for Foo { x } in { xs } { i += u32 :: from (x) ; }"));
            assert!(plain_part.contains("for _ in invariant { break ; }"));
            assert!(plain_part.contains("loop { break ; }"));
            assert!(!plain_part.contains("invariant_except_break"));
            assert!(!plain_part.contains("invariant_ensures"));
            assert!(!plain_part.contains("it . index"));

            // Verus side keeps `pub enum` at caller scope with `#[doc(hidden)]` (no child module).
            assert!(verus_part.contains("# [doc (hidden)]"));
            assert!(verus_part.contains("pub enum Action"));
            assert!(verus_part.contains("# [doc (hidden)] pub ghost enum GhostEnum"));
            assert!(!verus_part.contains("mod __verin_verus_enum_"));
            assert!(!verus_part.contains("# [doc (hidden)] enum PrivateEnum"));

            // Standalone `pub enum` stays inside a single `verus! { ... }` block at caller scope.
            let enum_only = quote! {
                pub enum OnlyEnum {
                    A,
                }
            };
            let enum_only_out = expand(&enum_only).unwrap().to_string();
            let (_, enum_only_verus) =
                enum_only_out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(enum_only_verus.contains("# [doc (hidden)] pub enum OnlyEnum"));
            assert!(!enum_only_verus.contains("mod __verin_verus_enum_"));
            assert_eq!(enum_only_verus.matches("__private :: verus !").count(), 1);
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s14_1_raw_cfg_const_macro_and_loop_soundness_cases() {
            let input = quote! {
                #[rustfmt::skip]
                pub enum r#type {
                    A([u8; super::CAP]),
                    B { x: super::Payload },
                }

                #[cfg(false)]
                pub enum Disabled {
                    Never,
                }

                #[cfg(feature = "a")]
                pub enum Alt {
                    A,
                }

                #[cfg(feature = "b")]
                pub enum Alt {
                    B,
                }

                pub const extern "C" fn abi_const(x: u8) -> u8 {
                    x + 1
                }

                const _: () = ();
                spec const _: int = 1 + 2;
                spec const UNINTERP_CONST: int;

                pub struct TupleMacros(ghost!(u8), tracked!(u16));
                pub enum VariantMacros {
                    Pair(ghost!(u8), tracked!(u16)),
                }

                fn loops(sink: &mut usize, invariant: usize, arr: [u8; 1], opt: Option<u8>) -> usize {
                    let mut n = 0;
                    for _ in 0..2 invariant () == { () } {
                        n += 1;
                    }
                    while n < 3 invariant { arr }[0] == 1 {
                        n += 1;
                    }
                    for _ in 0..2 invariant true, {
                        n += 1;
                    }
                    *sink = 9;
                    {
                        n += 10;
                    }
                    for _ in 0..2 invariant true, {
                        n += 1;
                    }
                    matches!(n, 2);
                    {
                        n += 10;
                    }
                    for _ in 0..2 invariant true, {
                        n += 1;
                    }
                    #[allow(unused)]
                    {
                        n += 10;
                    }
                    for i in 0..invariant {
                        n += i;
                    }
                    for i in 0..invariant invariant i <= invariant {
                        n += i;
                    }
                    for i in 0.. invariant i >= 0 {
                        if i == 1 { break; }
                    }
                    for i in 0.. foo {
                        n += i;
                    }
                    while n < 4 invariant x == Foo { a: 1 }, ensures n <= 4, {
                        n += 1;
                    }
                    while n < 4 invariant true, { arr }[0] == 1 {
                        n += 1;
                    }
                    while n < 4 invariant true, { 1 } * 2 == 2 {
                        n += 1;
                    }
                    while n < 4 invariant true, { 1 } == 1 {
                        n += 1;
                    }
                    while n < 4 invariant true, { opt } matches Some(_) {
                        n += 1;
                    }
                    while n < 4 invariant true, { opt } is Some {
                        n += 1;
                    }
                    while n < 4 invariant true, { true } ensures n <= 4 {
                        n += 1;
                    }
                    while n < 4 invariant true, { opt } as usize == 0 {
                        n += 1;
                    }
                    while n < 4 invariant matches!(opt, Some(_)) && matches == 0 {
                        n += 1;
                    }
                    while n < 4 invariant x@ <= 4 {
                        n += 1;
                    }
                    foo(loop invariant true { break; }, { 1 });
                    n
                }
            };
            let rendered = expand(&input).unwrap().to_string();
            assert!(!rendered.contains("allow (unused_imports"));
            let (plain_part, verus_part) =
                rendered.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain_part.contains("pub const extern \"C\" fn abi_const"));
            assert!(plain_part.contains("const _ : () = () ;"));
            assert!(!plain_part.contains("UNINTERP_CONST"));
            assert!(
                plain_part.contains("pub struct TupleMacros (ghost ! (u8) , tracked ! (u16) ,) ;")
            );
            assert!(plain_part.contains("Pair (ghost ! (u8) , tracked ! (u16) ,) ,"));
            assert!(plain_part.contains("for _ in 0 .. 2 { n += 1 ; }"));
            assert!(plain_part.contains("* sink = 9 ; { n += 10 ; }"));
            assert!(plain_part.contains("matches ! (n , 2) ; { n += 10 ; }"));
            assert!(plain_part.contains("for i in 0 .. invariant { n += i ; }"));
            assert!(plain_part.contains("for i in 0 .. { if i == 1 { break ; } }"));
            assert!(plain_part.contains("foo (loop { break ; } , { 1 }) ;"));
            assert!(!verus_part.contains("mod __verin_verus_enum_"));
            assert!(verus_part.contains("pub enum r#type"));
            assert!(verus_part.contains("super :: CAP"));
            assert!(verus_part.contains("super :: Payload"));
            assert!(!verus_part.contains("super :: super :: CAP"));
            assert!(verus_part.contains("# [doc (hidden)] # [cfg (false)] pub enum Disabled"));

            // Missing `;` or malformed ghost `const` errors cleanly.
            for bad_const in [
                quote! { spec const BAD: int = 1 const SAVED: u8 = 2; },
                quote! { spec const BAD: ; },
                quote! { spec const BAD: int 1; },
            ] {
                assert!(expand(&bad_const).is_err());
            }

            // Degenerate / non-clause loop headers stay untouched without panic.
            let none_g = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(1));
            let bad_loops = quote! {
                fn f() {
                    while ;
                    while x foo {}
                    for x in a #none_g {}
                    for x in 0..1 foo {}
                    for x in 0..foo bar {}
                    for x in (0) + invariant foo {}
                }
                fn eof_loop() { loop invariant true }
                fn eof_open_for() { for x in 0.. invariant true }
                fn tail_loop(mut n: usize) { while n < 1 invariant true { n += 1; } }
            };
            assert!(expand(&bad_loops).is_ok());

            // S15-1: `impl` inner attributes, associated `type` items, and item macros.
            let impl_forms = quote! {
                impl<Item> View for Context<Item> {
                    #![allow(dead_code)]
                    #![verifier::inline]
                    #[cfg(all())]
                    #[verifier::opaque]
                    type V = Seq<Item>;
                    default type Assoc<T> = Vec<T> where T: Copy;
                    #[allow(dead_code)]
                    get!();
                    my_mod::emit_braced! { a }
                    get!();
                    closed spec fn view(&self) -> Seq<Item> { self.items@ }
                    fn len(&self) -> usize { self.items.len() }
                }
            };
            let impl_out = expand(&impl_forms).unwrap().to_string();
            let (impl_plain, impl_verus) =
                impl_out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(impl_plain.contains("# ! [allow (dead_code)]"));
            assert!(!impl_plain.contains("verifier"));
            assert!(impl_plain.contains("# [cfg (all ())] type V = Seq < Item > ;"));
            assert!(impl_plain.contains("default type Assoc < T > = Vec < T > where T : Copy ;"));
            assert!(impl_plain.contains("# [allow (dead_code)] get ! () ;"));
            assert!(impl_plain.contains("my_mod :: emit_braced ! { a } get ! () ;"));
            assert!(!impl_plain.contains("closed spec fn view"));
            assert!(impl_verus.contains("type V = Seq < Item > ;"));
            assert!(impl_verus.contains("closed spec fn view"));

            // Malformed `impl` inner attributes, visibility, associated types, and macros error.
            for bad_impl in [
                quote! { impl S { #![] } },
                quote! { impl S { pub(123) fn f() {} } },
                quote! { impl S { type Bad = ; } },
                quote! { impl S { bad_mac!() } },
            ] {
                assert!(expand(&bad_impl).is_err());
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s16_b1_attrs_items_const_exprs_and_blocks() {
            let fwd_add = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(1 + 1),
            ));
            let fwd_ty = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(&u8),
            ));
            let fwd_block = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!({
                    n += 1;
                }),
            ));
            let fwd_fn_body = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!({ 7 }),
            ));
            let fwd_verifier_meta = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(verifier::inline),
            ));
            let fwd_non_meta = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(123),
            ));

            let extra_kw_items: proc_macro2::TokenStream = concat!(
                "pub uninterp spec fn uninterp_no_clause(x: int) -> int;",
                "pub uninterp spec fn uninterp_with_clause(x: int) -> int recommends x > 0;",
                "spec const UNSAFE_FN_TY: unsafe extern \"C\" fn() -> u8 = unimplemented!();",
                "default unsafe impl<T> Trait for DefaultConst<{ proof {}; 7 }, 7> {",
                "  #![cfg_attr(all(), verifier::inline)]",
                "  #![r#verifier::inline]",
                "  #![allow(dead_code)]",
                "  type Out<U> where U: Copy = [u8; { proof {}; 7 }];",
                "  default const K: u8 = 1;",
                "  default fn df(&self) -> u8 { 1 }",
                "}",
            )
            .parse()
            .unwrap();
            let unsafe_fn_sig: proc_macro2::TokenStream =
                "pub unsafe fn unsafe_exec_fn() -> u8".parse().unwrap();

            let input = quote! {
                // S16-13: conditional, nested, raw, absolute, and forwarded verifier attrs.
                #[cfg_attr(all(), verifier::ext_equal)]
                #[cfg_attr(all(), cfg_attr(all(), r#verifier::inline))]
                #[cfg_attr(all(), cfg_attr(all(), verifier::inline, allow(dead_code)))]
                #[r#cfg_attr(all(), ::verifier::inline, allow(dead_code))]
                #[r#verifier::inline]
                #[::verifier::inline]
                #[cfg_attr(all(), #fwd_verifier_meta)]
                #[cfg_attr(all())]
                #[cfg_attr()]
                #[cfg_attr]
                #[::cfg_attr(all(), allow(dead_code))]
                #[cfg_attr(all(), allow(dead_code),)]
                #[cfg_attr(all(), (a))]
                #[cfg_attr(all(), #fwd_non_meta)]
                #[rustfmt::cfg_attr(all(), verifier::inline)]
                pub struct AttrS {
                    #[cfg_attr(all(), verifier::inline)]
                    pub x: [u8; { proof {}; 7 }],
                    pub y: [u8; #fwd_add * 2],
                    pub r: #fwd_ty,
                }

                // S16-5 & S16-22: proof in const exprs + forwarded expr grouping across items.
                pub struct TupleS([u8; { proof {}; 7 }], [u8; #fwd_add * 2], [&u8]);
                pub struct DefaultConst<const N: usize = { #fwd_add * 2 }, const M: usize = { proof {}; 7 }>([u8; N], [u8; M]);
                pub enum DiscE {
                    A = #fwd_add * 2,
                    B = { proof {}; 7 },
                    C([u8; { proof {}; 7 }]),
                }
                pub const ROW: [u8; { proof {}; 7 }] = [0; #fwd_add * 2];
                pub const CHECKED_C: u8 ensures CHECKED_C == 1 { proof {}; 1 }
                pub const exec fn const_exec_fn(x: [u8; { proof {}; 7 }]) -> [u8; #fwd_add * 2]
                    where [u8; { proof {}; 7 }]: Copy,
                {
                    let _ = x;
                    [0; #fwd_add * 2]
                }
                #unsafe_fn_sig #fwd_fn_body
                pub fn fwd_loop_body(mut n: u8) -> u8 {
                    #![cfg_attr(all(), verifier::inline)]
                    #![cfg_attr(all(), allow(unused), verifier::inline)]
                    #![allow(unused)]
                    #[::verifier::inline]
                    #[cfg_attr(all(), allow(unused), verifier::inline)]
                    #[cfg_attr(all(), cfg_attr(all(), verifier::inline, allow(unused)))]
                    #[cfg_attr(all(), allow(unused))]
                    #[cold]
                    #[cfg_attr]
                    #[cfg_attr()]
                    #! ()
                    #? []
                    while n < 2 invariant true, #fwd_block
                    for _ in it: 0..2 #fwd_block
                    for _ in 0..2 invariant true, #fwd_block
                    n
                }

                // S16-7, S16-8, S16-25, S16-28: spec_fn types, union() calls, open(crate), broadcast group.
                spec fn union() -> int { 1 }
                spec const ONE: int = union();
                spec const TWO: int = union!();
                spec const FUN: spec_fn(int) -> int = |v: int| v;
                spec const OPT: Option<Option<spec_fn(int) -> int>> = None;
                spec const REF_TY: &'static mut u8 = unimplemented!();
                spec const PTR_C: *const u8 = unimplemented!();
                spec const PTR_M: *mut u8 = unimplemented!();
                spec const HRTB: for<'a> fn(&'a u8) -> &'a u8 = unimplemented!();
                spec const FN_NO_RET: fn(u8) = unimplemented!();
                spec const DYN_T: &dyn Copy + 'static = unimplemented!();
                spec const NEVER_T: ! = unimplemented!();
                spec const ARR_T: [int; 2] = [1, 2];
                spec const QSELF_T: <u8 as Copy>::Item = 0;
                spec const ABS_T: ::core::option::Option<int> = None;
                spec const FN_TRAIT_T: impl Fn(int) -> int + Copy = |x| x;
                spec const FN_TRAIT_NO_RET: impl Fn(int) = |_| {};
                pub open(crate) spec fn open_crate_fn(union: int, p: *const u8, s: &'static u8) -> int
                    requires
                        union > 0,
                        p as *const u8 == p,
                        Foo::<&'static u8, const N>::ok(p, s),
                        Bar::<Option<Option<int>>, const M>::ok(p, s),
                        f as fn(int) -> int == g,
                { union }
                pub open(in super) spec fn open_in_fn() -> int { 1 }
                pub broadcast group my_grp { open_crate_fn, open_in_fn };
                pub const SAVED: u8 = 6;
                #extra_kw_items
            };

            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("ext_equal"));
            assert!(!plain.contains("r#verifier"));
            assert!(!plain.contains(":: verifier"));
            assert!(plain.contains("rustfmt :: cfg_attr (all () , verifier :: inline)"));
            assert!(plain.contains("allow (dead_code)"));
            assert!(plain.contains("[u8 ; { 7 }]"));
            assert!(plain.contains("[u8 ; (1 + 1) * 2]"));
            assert!(plain.contains("r : & u8"));
            assert!(plain.contains("A = (1 + 1) * 2"));
            assert!(plain.contains("B = { 7 }"));
            assert!(plain.contains("pub const CHECKED_C : u8 = { 1 } ;"));
            assert!(plain.contains("pub const fn const_exec_fn"));
            assert!(plain.contains("pub unsafe fn unsafe_exec_fn () -> u8 { 7 }"));
            assert!(plain.contains("while n < 2 { n += 1 ; }"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; }"));
            assert!(plain.contains("pub const SAVED : u8 = 6 ;"));
            assert!(plain.contains("default unsafe impl"));
            assert!(plain.contains("type Out < U > where U : Copy = [u8 ; { 7 }] ;"));
            assert!(plain.contains("default const K : u8 = 1 ;"));
            assert!(plain.contains("default fn df"));
            assert!(!plain.contains("uninterp_no_clause"));
            assert!(!plain.contains("my_grp"));

            // S16-25 & malformed Verus types/groups must fail cleanly instead of swallowing items.
            for bad in [
                quote! { spec fn missing() -> bool requires true, impl S { fn saved() -> bool { true } } },
                quote! { spec fn missing() -> Option<bool> impl S { fn saved() -> bool { true } } },
                quote! { spec fn bad_ret() -> 123 {} },
                "spec fn bad_static() requires true, static X: u8 = 1;".parse().unwrap(),
                quote! { spec fn eof_clause() requires true },
                quote! { fn bad_fwd_body() #fwd_add },
                quote! { spec const BAD: int = 1, const SAVED: u8 = 6; },
                quote! { spec const BAD_FOR: for u8 = 1; },
                quote! { spec const BAD_ANGLE: Option<int = 1; },
                quote! { spec const BAD_FN_TY: fn 123 = 1; },
                quote! { spec const BAD_FN_BR: fn { } = 1; },
                quote! { spec const BAD_FN_RET: fn() -> 123 = 1; },
                quote! { spec const BAD_QSELF: <u8 as Copy> 123 = 1; },
                quote! { spec const BAD_QSELF2: <u8 = 1; },
                quote! { spec const BAD_SPEC_FN: spec_fn = 1; },
                quote! { spec const BAD_FN_TRAIT_RET: impl Fn(int) -> 123 = 1; },
                quote! { spec const BAD_TRAIT_PLUS: dyn Copy + 123 = 1; },
                quote! { spec const BAD_PTR: *123 = 1; },
                quote! { pub broadcast group 123; },
                quote! { pub broadcast group bad_grp 123; },
                quote! { pub broadcast group bad_grp (a, b); },
                quote! { pub broadcast group bad_grp (a); },
                quote! { impl S { pub const exec const X: u8 = 1; } },
                quote! { impl S { type 123; } },
                quote! { impl S { type T<1> where U: Copy = u8; } },
                quote! { impl S { type T where U: Copy u8; } },
                quote! { impl S { type T where U: Copy = ; } },
                quote! { impl S { type T where U: Copy = u8 } },
                quote! { pub const C: u8 ensures C == 1; },
            ] {
                assert!(expand(&bad).is_err(), "expected error for: {bad}");
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s16_b2_loop_clauses_proof_erasure_and_braces() {
            let input = quote! {
                // S16-6 & S16-15: nonempty proof with `;` and single-expr braced blocks.
                const SEVEN: u8 = { proof { assert(true); }; 7 };
                fn brace_and_semi(b: bool) -> u8 {
                    proof { assert(true); };
                    proof { assert(true); } #[allow(unused)] let _ = 1;
                    'blk: { proof {} }
                    if b { proof {} } else if { true } { proof {} } else if ;
                    if b { proof {} } else foo;
                    if { proof { assert(true); } b } { 7 } else { 0 }
                }

                // S16-10: open-ended `for i in 0..` with grouped, braced, and negated invariants.
                fn open_ranges(p: bool) -> usize {
                    let mut n = 0usize;
                    for i in 0.. invariant (i <= 3), { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant { i <= 3 }, { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant { i <= 3 } { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant !(i > 3), { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant !p, { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant { if i == 3 { break; } n += 1; }
                    for i in 0.. invariant true;
                    for i in +.. invariant true { n += 1; }
                    for i in a+.invariant { n += 1; }
                    for i in a.+invariant { n += 1; }
                    for i in (0..3) { n += i; }
                    for _ in (0..1);
                    n
                }

                // S16-11: post-loop macro invocations named like Verus clauses.
                fn post_loop_macros() -> usize {
                    let mut n = 0usize;
                    for _ in 0..2 invariant true, { n += 1; } invariant! { n } { n += 10; }
                    for _ in 0..2 invariant true, { n += 1; } decreases! { n } { n += 10; }
                    for _ in 0..2 invariant true, { n += 1; } is! { n } { n += 10; }
                    for _ in 0..2 invariant true, { n += 1; } foo { n += 10; }
                    for _ in 0..2 invariant true, { n += 1; } foo + { n += 10; }
                    for _ in 0..2 invariant helper!(1) && true { n += 1; }
                    n
                }

                // S16-12: generic casts, turbofish, and keyword-named fields at end of invariant.
                fn cast_and_fields(cfg: Config) -> usize {
                    let mut n: usize = 0;
                    for _ in 0..2 invariant n <= 2 as Id<usize> { n += 1; } { n += 10; }
                    while n < 2 invariant cfg.matches && cfg.is && cfg.forall && cfg.exists && cfg.choose { n += 1; } { n += 10; }
                    loop invariant Foo::<Option<fn(u8) -> u8>>::ok(n) && a != <T as X>::v && a :+ <T as X>::v { n += 1; break; } { n += 10; }
                    for _ in 0..2 invariant n as ;
                    for _ in 0..2 invariant Foo::<u8 ;
                    n
                }

                // S16-23 & S16-24: method receiver, else-if brace, loop in let, match with `;`,
                // guarded match after generic & braced macro scrutinees.
                fn receiver_and_match(b: bool, c: bool, p: proof) -> u8 {
                    match b {
                        true => { proof {} }.touch(),
                        false => (),
                    }
                    let _ = if c { proof {} } else if { true } { proof {} } else { proof {} };
                    let _ = if c { proof {} } else if ;
                    let out = loop {
                        if b { break 7u8 }
                        proof {}
                    };
                    let _ = while b { proof {} break; };
                    let _ = for _ in 0..1 { proof {} };
                    let _ = (loop { proof {} break 1u8; });
                    match true {
                        true => { proof {} },
                        false => { proof {} },
                    };
                }
                fn guarded_patterns() {
                    let _ = match Result::<proof, ()>::Ok(p).unwrap() {
                        proof {} if c => 1,
                        _ => 0,
                    };
                    let _ = match id! { p } {
                        proof {} if c => 1,
                        _ => 0,
                    };
                    let _ = match f as fn(u8) -> u8 {
                        _ => 0,
                    };
                    out
                }
            };

            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assert (true)"));
            assert!(!plain.contains("fn brace_and_semi (b : bool) -> u8 { ;"));
            assert!(plain.contains("for i in 0 .. { if i == 3 { break ; } n += 1 ; }"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } invariant ! { n } { n += 10 ; }"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } decreases ! { n } { n += 10 ; }"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } is ! { n } { n += 10 ; }"));
            assert!(plain.contains("while n < 2 { n += 1 ; } { n += 10 ; }"));
            assert!(plain.contains("loop { n += 1 ; break ; } { n += 10 ; }"));
            assert!(plain.contains("true => { } . touch ()"));
            assert!(plain.contains("else if { true } { } else { }"));
            assert!(plain.contains("let out = loop { if b { break 7u8 } } ;"));
            assert!(plain.contains("match true { true => { } , false => { } , } ;"));
            assert!(
                plain.contains(
                    "Result :: < proof , () > :: Ok (p) . unwrap () { proof { } if c => 1"
                )
            );
            assert!(plain.contains("id ! { p } { proof { } if c => 1"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s16_d1_loop_boundaries_unit_proofs_and_type_const_proofs() {
            let input = quote! {
                pub enum DiscFilled {
                    Ready = { proof { assert(true); } 7 },
                    Empty = { proof {} 8 },
                    Plain = { 9 },
                }
                pub struct TupleFilled([u8; { proof { assert(true); } 7 }]);
                pub struct NamedFilled {
                    raw: [u8; { proof { assert(true); } 7 }],
                }
                pub enum VariantFilled {
                    Raw([u8; { proof { assert(true); } 7 }]),
                }
                pub const CONST_FILLED: [u8; { proof { assert(true); } 7 }] = [0; 7];
                pub struct ConstRow<const N: usize = { proof { assert(true); } 7 }>([u8; N]);
                impl ConstRow<{ proof { assert(true); } 7 }> {
                    pub fn check() -> usize { 7 }
                }
                impl HasAssoc for ConstRow<7> {
                    type Out = [u8; { proof { assert(true); } 7 }];
                }
                pub fn fn_filled<T>(
                    x: [u8; { proof { assert(true); } 7 }],
                    _h: Holder<{ proof { assert(true); } 7 }>,
                ) -> [u8; { proof { assert(true); } 7 }]
                where
                    T: Into<[u8; { proof { assert(true); } 7 }]>,
                {
                    x
                }
                pub fn named_ret_filled() -> (out: [u8; { proof { assert(true); } 7 }]) {
                    [0; 7]
                }

                fn loops_and_erasure(
                    invariant: Bounds,
                    matches: bool,
                    is: bool,
                    forall: bool,
                    exists: bool,
                    choose: bool,
                    b: bool,
                    c: bool,
                    p: proof,
                ) -> usize {
                    let mut n = 0usize;
                    let mut slot = ();
                    let dst = &mut slot;
                    for i in 0..invariant.upper { n += i; }
                    for i in 0..invariant(2) { n += i; }
                    for i in 0..invariant { n += i; } { n += 10; }
                    for _ in 0..2 invariant true, { n += 1; } *dst = loop { n += 10; break; };
                    for _ in 0..2 invariant true, { n += 1 } *dst = loop { n += 10; break; };
                    for _ in 0..2 invariant true, { n += 1; } || loop { n += 10; break; };
                    for _ in 0..2 invariant true, { f() } *dst = loop { n += 10; break; };
                    for _ in 0..2 invariant true, { f() } || loop { n += 10; break; };
                    for _ in 0..2 invariant true, { # } * 2 == 2 { n += 1; }
                    for _ in 0..2 invariant true, { f() } * 2 != 1 { n += 1; }
                    for _ in 0..2 invariant true, { b } || true { n += 1; }
                    for _ in 0..2 invariant true, { f() } | 1 { n += 1; }
                    for _ in 0..2 invariant true, { f() } #[allow(unused)] { n += 10; }
                    for _ in 0..2 invariant true, { f() } invariant! { n } { n += 10; }
                    for _ in 0..2 invariant true, { f() } foo + { n += 10; }
                    for _ in 0..2 invariant Foo { a: 1 } * 2 == 2 { n += 1; }
                    for _ in 0..2 invariant true, { f() } * 2;
                    for _ in 0..2 invariant true, { f() } * 2
                    for i in 0..invariant { n += i; } { n += 10; }
                    for i in 0..=invariant { n += i; } { n += 10; }
                    for i in a + -invariant { n += i; } { n += 10; }
                    for i in 0.. invariant { i <= 3 }, ;
                    for _ in 0..2 invariant matches { n += 1; } if true { n += 10; }
                    while n < 2 invariant is { n += 1; } if true { n += 10; }
                    loop invariant forall { n += 1; break; } if true { n += 10; }
                    for _ in 0..2 invariant exists { n += 1; } if true { n += 10; }
                    while n < 2 invariant choose { n += 1; } if true { n += 10; }
                    while n < 2 invariant forall|k: int| k >= 0 { n += 1; }
                    let () = { proof {} };
                    let _: () = { proof {} };
                    let a + () = { proof {} };
                    let _ = { proof {} };
                    { n = { proof {} }; }
                    unit(n = { proof {} });
                    unit(match b { true => (), false => () });
                    let _ = (a == { 1 });
                    let _ = (+>() { proof {} });
                    let _ = (-<() { proof {} });
                    let f = || -> () { proof {} };
                    let () = match b { true => { proof {} }, false => {} };
                    match b { true => match b { true => { proof {} }, false => {} }, false => {} }
                    if b { proof {} };
                    unit(if b { proof {} });
                    if b { proof {} } else if c { proof {} };
                    if b { proof {} } else if c { proof {} } else { proof {} };
                    if b { proof {} } else if c ;
                    if b { proof {} } else if ;
                }
                fn compound_scrutinees() {
                    let _ = match if c { p } else { p } { proof {} if c => 1, _ => 0 };
                    let _ = match match c { true => p, false => p } { proof {} if c => 1, _ => 0 };
                    let _ = match 'a: loop { break 'a p; } { proof {} if c => 1, _ => 0 };
                    let _ = match { p } { proof {} if c => 1, _ => 0 };
                    n
                }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assert (true)"));
            assert!(plain.contains("for i in 0 .. invariant . upper { n += i ; }"));
            assert!(plain.contains("for i in 0 .. invariant (2) { n += i ; }"));
            assert!(plain.contains("for i in 0 .. invariant { n += i ; } { n += 10 ; }"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } * dst = loop"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } || loop"));
            assert!(plain.contains("for _ in 0 .. 2 { n += 1 ; } if true { n += 10 ; }"));
            assert!(plain.contains("let () = { } ;"));
            assert!(plain.contains("let _ : () = { } ;"));
            assert!(plain.contains("let _ = { } ;"));
            assert!(plain.contains("let f = || -> () { } ;"));
            assert!(plain.contains("if b { } ;"));
            assert!(plain.contains("unit (if b { }) ;"));
            assert!(plain.contains("if c { p } else { p } { proof { } if c => 1"));
            assert!(plain.contains("Ready = { 7 }"));
            assert!(plain.contains("Empty = { 8 }"));
            assert!(plain.contains("struct TupleFilled ([u8 ; { 7 }] ,) ;"));
            assert!(plain.contains("type Out = [u8 ; { 7 }] ;"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s16_d2_spec_types_modifiers_paths_and_terminators() {
            let fwd_pair = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!((u8, u8)),
            ));
            let fwd_arr = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!([u8; 2]),
            ));
            let fwd_ref = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(&Self),
            ));
            let fwd_bad = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(u8 extra),
            ));
            let fwd_bad_kw = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(while),
            ));

            let uninterp_kw = quote::format_ident!("uninterp");
            let input = quote! {
                spec fn fwd_pair_fn(x: #fwd_pair) -> #fwd_pair { x }
                spec fn fwd_arr_fn(x: #fwd_arr) -> #fwd_arr { x }
                spec fn fwd_ref_fn(x: #fwd_ref) -> #fwd_ref { x }
                spec fn fwd_nested() -> spec_fn(int) -> #fwd_pair { |_: int| (1, 2) }
                spec fn mac_paren() -> byte!() { 7u8 }
                spec fn mac_bracket() -> m::byte![u8] { 7u8 }
                spec fn mac_brace() -> byte! { u8 } { 7u8 }
                spec const MAC_C: byte!() = 7u8;
                impl S {
                    spec fn ret_self() -> Self { S { v: 1 } }
                    spec fn ret_self_ref(x: &Self) -> &Self { x }
                    spec fn ret_double_ref(x: &&Self) -> &&Self { x }
                    spec fn ret_mod_path() -> self::Alias { 1 }
                    spec fn ret_super_path() -> super::Alias { 1 }
                    spec fn ret_crate_path() -> crate::Alias { 1 }
                    spec const SELF_C: Self = S { v: 1 };
                }
                const open: u8 = 1;
                const closed: u8 = 2;
                const exec: u8 = 3;
                const proof: u8 = 4;
                const spec: u8 = 5;
                const #uninterp_kw: u8 = 6;
                const broadcast: u8 = 7;
                spec const CALL_OPEN: int = open();
                spec const CALL_CLOSED: int = closed();
                spec const CALL_EXEC: int = exec();
                spec const CALL_PROOF: int = proof();
                spec const CALL_SPEC: int = spec();
                spec const CALL_UNINTERP: int = #uninterp_kw();
                spec const CALL_BROADCAST: int = broadcast();
                spec const FIELD_OPEN: int = s.open + m::open() + const { 1 };
                fn mod_params(open: bool, closed: bool, broadcast: bool) -> bool
                    requires open, closed, broadcast,
                    ensures open && closed && broadcast,
                {
                    open && closed && broadcast
                }
                const SAVED: u8 = 6;
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("const open : u8 = 1 ;"));
            assert!(plain.contains("const closed : u8 = 2 ;"));
            assert!(plain.contains("const exec : u8 = 3 ;"));
            assert!(plain.contains("const proof : u8 = 4 ;"));
            assert!(plain.contains("const spec : u8 = 5 ;"));
            assert!(plain.contains("const uninterp : u8 = 6 ;"));
            assert!(plain.contains("const broadcast : u8 = 7 ;"));
            assert!(plain.contains("const SAVED : u8 = 6 ;"));
            assert!(plain.contains("fn mod_params"));

            // L43 & malformed spec type / unexpected modifier-started items error locally.
            for bad in [
                quote! { spec const BAD: bool = 1 < 2, const SAVED: u8 = 6; },
                quote! { spec const BAD: bool = x < y, const SAVED: u8 = 6; },
                quote! { spec const BAD: int = 1 open(crate) spec fn next() -> int { 2 } },
                quote! { spec const BAD: int = 1 broadcast group g { a } },
                quote! { spec const BAD: int = 1 proof fn next() {} },
                quote! { spec const BAD: int = 1 const fn next() {} },
                quote! { spec const BAD: int = 1 const _: () = (); },
                quote! { spec fn bad_fwd() -> #fwd_bad { 0 } },
                quote! { spec fn bad_fwd_kw() -> #fwd_bad_kw { 0 } },
                quote! { spec fn bad_kw() -> fn_not_allowed::while { 0 } },
                quote! { spec const BAD_MAC: byte! ; },
            ] {
                assert!(expand(&bad).is_err(), "expected error for `{bad}`");
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn handles_s16_e2_loops_union_ghost_const_turbofish_and_proof_erasure() {
            let fwd_turbo = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(Option::<u8>),
            ));
            let fwd_unit = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(()),
            ));
            let input = quote! {
                // L59: turbofish generic args in specification types (direct, forwarded, nested, path).
                spec fn fwd_turbo_fn(x: #fwd_turbo) -> #fwd_turbo { x }
                spec fn direct_turbo_fn() -> core::option::Option::<Vec::<u8>>::Item { 0 }
                spec const TURBO_CONST: Option::<u8> = None;

                // L53: `union` parameter, field, spec const, and `ensures { ... }`.
                struct HasUnion { union: bool }
                fn exec_union_bare(union: bool) -> (v: bool) requires union ensures v { union }
                fn exec_union_brace_clause(union: bool) -> (v: bool) requires union ensures { true } { union }
                fn member_union(x: HasUnion) -> (v: bool) requires x.union ensures v { x.union }
                proof fn proof_union_bare(union: bool) requires union ensures union {}
                spec fn spec_union_bare(union: bool) -> bool recommends union decreases 1 { union }
                spec const union: Option<u8> = Some(7u8);
                spec const UNION_IS_SOME: bool = union is Some;
                spec const UNION_EQ: bool = union == None;
                spec const UNION_PATH: bool = m::union && true;

                // L51: valid ghost const forms (macros, turbofish commas, quantifiers, bitwise/logical or, paths).
                struct Host;
                impl Host {
                    spec const TERMINATED: bool = 1 < 2;
                    emit!();
                    spec const MACRO_INIT: bool = yes!();
                    emit!();
                    spec const MACRO_AFTER_OP: bool = 1 + yes!();
                    spec const MACRO_AFTER_KW: bool = return yes!();
                    spec const TURBO_COMMAS: bool = Foo::<Option<fn(u8) -> u8>, u16>::bar();
                    spec const QUANT_COMMAS: bool = forall|a: int, b: int| a == b;
                    spec const OR_OPS: bool = x | y == 0 && a || b;
                    spec const CAST_MAC: u8 = x as byte!();
                    spec const PATH_CALL: bool = Foo::bar(1);
                    spec const PATH_TUPLE_IDX: bool = a Foo::0;
                }

                // L55: empty proofs before grouped or array-literal lengths/tails, preserving real indexed struct.
                struct TypeParenBare([u8; { proof {} (7) }]);
                struct TypeIndexBare([u8; { proof {} [7usize][0] }]);
                fn tail_paren_bare() -> usize { proof {} (7) }
                fn tail_index_bare() -> usize { proof {} [7usize][0] }
                fn tail_array_comma() -> [usize; 2] { proof {} [7usize, 8usize] }
                fn tail_array_repeat() -> [usize; 2] { proof {} [7usize; 2] }
                fn tail_array_empty() -> [usize; 0] { proof {} [] }
                fn tail_index_struct() -> usize { r#proof {} [1usize] }
                fn tail_index_call() -> usize { proof {} [0usize]() }

                // L47 + L63: unit loop tails before destructuring `[n] =` and `&& for`.
                fn loop_unit_boundaries(b: bool) -> bool {
                    let mut n = 0usize;
                    for _ in 0usize..2 invariant true, { n += 1; () }
                    [n] = { [n + 10] };
                    for _ in 0usize..2 invariant true, { n += 1; (()) }
                    [n] = { [n + 10] };
                    for _ in 0usize..2 invariant true, { #fwd_unit }
                    [n] = { [n + 10] };
                    for _ in 0usize..2 invariant true, { unit_fn() }
                    [n] = { [n + 10] };
                    for _ in 0usize..2 invariant true, { a }[0] == 1 { n += 1; }
                    let invariant = 1usize;
                    for _ in 0usize..invariant { () }
                    && for _ in 0usize..0 { return true; };
                    for _ in it: 0usize..invariant { () }
                    && for _ in 0usize..0 { return true; };
                    for _ in 0usize..invariant { unit_fn() }
                    && for _ in 0usize..0 { return true; };
                    for _ in 0usize..invariant { if b {} }
                    && { return true; };
                    for _ in 0usize..invariant { { () } }
                    && { return true; };
                    for _ in 0usize..invariant { if b { () } else { () } }
                    && { return true; };
                    for _ in 0usize..invariant { if b { return false; } else { true } } && b {
                        n += 1;
                    }
                    for _ in 0usize..invariant { if b { true } else { false } } && b {
                        n += 1;
                    }
                    for _ in 0usize.. invariant { b } && b { n += 1; }
                    let _ = n;
                    false
                }

                // L61 + L65: nested proofs inside parenthesized conditions, calls, and scrutinees.
                fn nested_proof_in_parens(p: proof, b: bool) -> u8 {
                    if ({ proof { assert(true); } b }) { proof {} };
                    while ({ proof { assert(true); } b }) invariant true { break; }
                    let a = match id({ proof { assert(true); } p }) { proof {} if b => 1, _ => 0 };
                    let c = match ({ proof { assert(true); } p }) { proof {} if b => 1, _ => 0 };
                    let d = match if id_b({ proof { assert(true); } b }) { p } else { p } {
                        proof {} if b => 1,
                        _ => 0,
                    };
                    a + c + d
                }

                // L71: empty proofs in explicit unit conditional, match, paren, and nested unit return positions.
                fn explicit_unit_positions(b: bool) -> u8 {
                    let () = if b { proof {} } else {};
                    let () = if b {} else { proof {} };
                    let _: () = if b { proof {} } else {};
                    let _: (()) = if b { proof {} } else {};
                    let () = match b { true => if b { proof {} } else {}, false => {} };
                    let () = ({ proof {} });
                    let () = (({ proof {} }));
                    let () = (if b { proof {} } else {});
                    let () = (match b { true => { proof {} }, false => {} });
                    let f = || -> (()) { proof {} };
                    f();
                    let () = if match b { true => true, false => false } { proof {} } else {};
                    if b { touch(); }
                    if b { proof {} } else {}
                    let () = { proof {} }.touch();
                    let () = ({ proof {} }.touch());
                    let () = (if b { proof {} } else {}).touch();
                    let _ = ({ proof {} });
                    let _: ((), ()) = ((), ());
                    let _g = || -> (proof) { proof {} };
                    let _ = match b {
                        true => if b { proof {} } else { proof {} },
                        false => r#proof {},
                    };
                    if b { proof {} } else {} (7usize);
                    { proof {} } (7usize);
                    if b { proof {} } else {} [7usize][0];
                    let _ = { if b { proof {} } else {} !b };
                    let _ = if b { 1u8 } else { 2u8 } != 3u8;
                    match (0u8, 0u8) {
                        (0, 0) => if b { proof {} } else {}
                        (1, _) => {}
                        _ => {}
                    }
                    7
                }

                const KEEP: u8 = 7;
            };

            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assert (true)"));
            assert!(plain.contains("const KEEP : u8 = 7 ;"));
            assert!(plain.contains("fn exec_union_bare (union : bool) -> bool { union }"));
            assert!(plain.contains("fn member_union (x : HasUnion) -> bool { x . union }"));
            assert!(plain.contains("impl Host { emit ! () ; emit ! () ; }"));
            assert!(plain.contains("struct TypeParenBare ([u8 ; { (7) }] ,) ;"));
            assert!(plain.contains("struct TypeIndexBare ([u8 ; { [7usize] [0] }] ,) ;"));
            assert!(plain.contains("fn tail_paren_bare () -> usize { (7) }"));
            assert!(plain.contains("fn tail_index_bare () -> usize { [7usize] [0] }"));
            assert!(plain.contains("fn tail_array_comma () -> [usize ; 2] { [7usize , 8usize] }"));
            assert!(plain.contains("fn tail_array_repeat () -> [usize ; 2] { [7usize ; 2] }"));
            assert!(plain.contains("fn tail_array_empty () -> [usize ; 0] { [] }"));
            assert!(plain.contains("fn tail_index_struct () -> usize { r#proof { } [1usize] }"));
            assert!(plain.contains("for _ in 0usize .. 2 { n += 1 ; () } [n] = { [n + 10] } ;"));
            assert!(plain.contains(
                "for _ in 0usize .. invariant { () } && for _ in 0usize .. 0 { return true ; } ;"
            ));
            assert!(plain.contains("if ({ b }) { } ;"));
            assert!(plain.contains("while ({ b }) { break ; }"));
            assert!(plain.contains("match id ({ p }) { proof { } if b => 1 , _ => 0 }"));
            assert!(plain.contains("match ({ p }) { proof { } if b => 1 , _ => 0 }"));
            assert!(plain.contains("match if id_b ({ b }) { p } else { p } { proof { } if b => 1"));
            assert!(plain.contains("let () = if b { } else { } ;"));
            assert!(plain.contains("let _ : (()) = if b { } else { } ;"));
            assert!(
                plain.contains("let () = match b { true => if b { } else { } , false => { } } ;")
            );
            assert!(plain.contains("let () = ({ }) ;"));
            assert!(plain.contains("let () = (({ })) ;"));
            assert!(plain.contains("let () = (if b { } else { }) ;"));
            assert!(plain.contains("let f = || -> (()) { } ;"));
            assert!(plain.contains("let () = { } . touch () ;"));
            assert!(plain.contains("let () = ({ } . touch ()) ;"));
            assert!(plain.contains("let _ = ({ }) ;"));
            assert!(plain.contains("let _g = || -> (proof) { } ;"));
            assert!(plain.contains("if b { } else { } (7usize) ;"));
            assert!(plain.contains("{ } (7usize) ;"));
            assert!(plain.contains("if b { } else { } [7usize] [0] ;"));
            assert!(plain.contains("let _ = { if b { } else { } ! b } ;"));
            assert!(plain.contains("(0 , 0) => if b { } else { } (1 , _) => { }"));
            assert!(
                plain.contains("for _ in 0usize .. invariant { if b { } } && { return true ; } ;")
            );
            assert!(
                plain.contains("for _ in 0usize .. invariant { { () } } && { return true ; } ;")
            );
            assert!(plain.contains(
                "for _ in 0usize .. invariant { if b { () } else { () } } && { return true ; } ;"
            ));

            // Negative boundaries that MUST error instead of swallowing items or macros.
            for bad in [
                quote! { impl S { spec const TEST: bool = 1 < 2 emit!(); } },
                quote! { impl S { spec const TEST: bool = 1 < 2, emit!(); } },
                quote! { impl S { spec const TEST: bool = true emit!(); } },
                quote! { impl S { spec const TEST: bool = (1 < 2) emit!(); } },
                quote! { impl S { spec const TEST: bool = 1 < 2 m::emit!(); } },
                quote! { impl S { spec const TEST: bool = xs@ emit!(); } },
                quote! { impl S { spec const TEST: bool = xs? emit!(); } },
                quote! { impl S { spec const TEST: bool = x | y, emit!(); } },
                quote! { spec const BAD: bool = true union Foo { a: u8 } },
                quote! { spec const BAD: bool = true union Foo<T> { a: T } },
                quote! { spec const BAD: bool = true union Foo where T: Copy { a: T } },
                quote! { fn bad(x: bool) requires x union Foo { a: u8 } },
                quote! { spec fn bad_turbo() -> Option::<u8 { None } },
            ] {
                assert!(expand(&bad).is_err(), "expected error for `{bad}`");
            }
        }

        #[test]
        fn lowers_spec_fn_types_across_items_and_bodies() {
            use proc_macro2::{Span, TokenTree};

            use super::super::{BraceContext, rewrite_spec_fn_type, strip_proof_blocks};

            let input = quote! {
                type Pred = spec_fn(int) -> bool;
                pub type GenericPred<T> = spec_fn(T) -> bool;
                type Nested = spec_fn(Map<spec_fn(int) -> bool, int>, a: ::core::primitive::u8, b:&u8, core::primitive::u8,) -> spec_fn() -> int;
                type UnitRet = spec_fn(int);
                type GhostAlias = Ghost<spec_fn(int) -> int>;
                type OptAlias = Option<spec_fn(int) -> bool>;
                struct S {
                    g: Ghost<spec_fn(int) -> int>,
                    p: Ghost<(spec_fn(int) -> int)>,
                    spec_fn: u8,
                }
                enum E {
                    V(Ghost<spec_fn(int) -> int>),
                }
                struct W<T>(Ghost<T>);
                impl W<spec_fn(int) -> int> {
                    fn use_it(
                        spec_fn(x): MyTuple,
                        g: Ghost<spec_fn(int) -> int>,
                        u: Ghost<spec_fn(int)>,
                    ) -> Ghost<spec_fn(int) -> int> {
                        let _l: Ghost<spec_fn(int) -> int> = g;
                        let _t = Ghost::<spec_fn(int)>(|_: int| ());
                        let _c = m::spec_fn(1) + spec_fn(2) + x.spec_fn(3) + spec_fn[0];
                        g
                    }
                }
                fn spec_fn(v: u8) -> u8 { v }
            };
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(
                plain.contains("type Pred = :: verin :: __private :: FnSpec < (int ,) , bool > ;")
            );
            assert!(
                plain.contains("type UnitRet = :: verin :: __private :: FnSpec < (int ,) , () > ;")
            );
            assert!(plain.contains("spec_fn (x) : MyTuple"));
            assert!(
                plain.contains("m :: spec_fn (1) + spec_fn (2) + x . spec_fn (3) + spec_fn [0]")
            );
            assert!(plain.contains("fn spec_fn (v : u8) -> u8"));
            assert!(
                rewrite_spec_fn_type(
                    &[TokenTree::Ident(syn::Ident::new("spec_fn", Span::call_site()))],
                    0,
                    false,
                )
                .is_none()
            );
            let plain_unit =
                strip_proof_blocks(quote!(spec_fn(int)), BraceContext::Type).to_string();
            assert_eq!(plain_unit, ":: verin :: __private :: FnSpec < (int ,) , () >");
            let colon_start =
                strip_proof_blocks(quote!(: spec_fn(int)), BraceContext::Type).to_string();
            assert_eq!(colon_start, ": :: verin :: __private :: FnSpec < (int ,) , () >");
            let pat_arrow_fail =
                strip_proof_blocks(quote!(spec_fn(int) ->), BraceContext::Block).to_string();
            assert_eq!(pat_arrow_fail, "spec_fn (int) ->");
            let joint_ref = strip_proof_blocks(
                "spec_fn(y:&u8)".parse::<TokenStream>().unwrap(),
                BraceContext::Type,
            )
            .to_string();
            assert_eq!(joint_ref, ":: verin :: __private :: FnSpec < (& u8 ,) , () >");
        }

        fn measure_expand_work(input: &TokenStream) -> (TokenStream, usize) {
            WORK_TOKENS.with(|c| c.set(0));
            let expanded = expand(input).unwrap();
            let work = WORK_TOKENS.with(core::cell::Cell::get);
            (expanded, work)
        }

        fn build_loops_body(count: usize) -> TokenStream {
            let mut body = TokenStream::new();
            for idx in 0..count {
                let i = format_ident!("i{idx}");
                let j = format_ident!("j{idx}");
                body.extend(quote! {
                    let mut #i: u8 = 0;
                    while #i < 2
                        invariant #i <= 2, #i < 100
                        decreases 2 - #i
                    {
                        #i = #i + 1;
                    }
                    for #j in 0..2u8
                        invariant v0 < 100
                    {
                        v0 = (v0 + #j) % 100;
                    }
                    loop
                        invariant #i <= 2
                        decreases 2 - #i
                    {
                        break;
                    }
                });
            }
            quote! {
                pub fn many_loops() -> (r: u8)
                    ensures r < 100
                {
                    let mut v0: u8 = 0;
                    #body
                    v0
                }
            }
        }

        fn build_mixed_body(count: usize) -> TokenStream {
            let mut body = TokenStream::new();
            for idx in 0..count {
                let v = format_ident!("v{idx}");
                let sp = format_ident!("sp{idx}");
                let cl = format_ident!("cl{idx}");
                let lm = format_ident!("lm{idx}");
                match idx % 5 {
                    0 => body.extend(quote! {
                        spec fn #sp(x: int) -> int { x + 1 }
                        proof { assert(#sp(1) == 2); }
                        let #cl = |x: u8| -> (y: u8) requires x < 100 ensures y < 100 { x };
                        v0 = #cl(v0);
                    }),
                    1 => body.extend(quote! {
                        let mut #v: Option<u8> = Some(v0);
                        while let Some(w) = #v
                            invariant v0 < 100, #v matches Some(q) ==> q < 100,
                            decreases if #v matches Some(_) { 1nat } else { 0nat },
                        {
                            v0 = (w + v0) % 100;
                            #v = None;
                        }
                    }),
                    2 => body.extend(quote! {
                        match v0 % 3 {
                            0 | 1 => {
                                let tracked #v = ();
                                assert(Some(v0) matches Some(z) ==> z < 100);
                            }
                            _ => {}
                        }
                    }),
                    3 => body.extend(quote! {
                        proof fn #lm() ensures true { }
                        proof { #lm(); }
                        assert forall|k: int| 0 <= k < 3 implies k < 3 by { }
                    }),
                    _ => body.extend(quote! {
                        for #v in 0..2u8
                            invariant v0 < 100, if v0 < 50 { true } else { v0 >= 50 },
                        {
                            if (v0 >= 50) || false {
                                proof { assert(v0 == v0) by { assert(true); } }
                            }
                        }
                    }),
                }
            }
            quote! {
                pub fn many_mixed() -> (r: u8)
                    ensures r < 100
                    no_unwind
                {
                    let mut v0: u8 = 0;
                    #body
                    let end_cl = |x: u8| -> (y: u8) requires x < 100 ensures y < 100 { x };
                    end_cl(v0)
                }
            }
        }

        #[test]
        fn scales_linearly_with_loop_and_mixed_statement_count() {
            let (loops_small_out, loops_small_work) = measure_expand_work(&build_loops_body(100));
            let (loops_large_out, loops_large_work) = measure_expand_work(&build_loops_body(400));
            assert!(syn::parse2::<syn::File>(loops_small_out).is_ok());
            assert!(syn::parse2::<syn::File>(loops_large_out).is_ok());
            assert!(loops_small_work > 0);
            assert!(
                loops_large_work <= loops_small_work * 5,
                "loop expansion scaled super-linearly: 100 loops -> {loops_small_work}, 400 loops -> {loops_large_work}",
            );

            let (mixed_small_out, mixed_small_work) = measure_expand_work(&build_mixed_body(100));
            let (mixed_large_out, mixed_large_work) = measure_expand_work(&build_mixed_body(400));
            assert!(syn::parse2::<syn::File>(mixed_small_out).is_ok());
            assert!(syn::parse2::<syn::File>(mixed_large_out).is_ok());
            assert!(mixed_small_work > 0);
            assert!(
                mixed_large_work <= mixed_small_work * 5,
                "mixed expansion scaled super-linearly: 100 stmts -> {mixed_small_work}, 400 stmts -> {mixed_large_work}",
            );
        }

        #[test]
        fn windowed_scanners_handle_long_prefixes_and_edge_cases() {
            // Long prefix (> PREFIX_WINDOW_START tokens) in prefix_end, parse_expr_prefix_end,
            // and starts_statement, plus empty-slice and early-failure branches.
            let long_cond = quote! {
                fn long_loop(a: u8, b: u8) -> u8 {
                    let mut x = a;
                    while a + b + a + b + a + b + a + b + a + b + a + b + a + b < 200
                        invariant x <= 200
                    {
                        x = 1;
                    }
                    for (a0, a1, a2, a3, a4, a5, a6, a7, a8, a9) in core::iter::empty::<(u8, u8, u8, u8, u8, u8, u8, u8, u8, u8)>()
                        invariant x <= 200
                    {
                        let _ = (a0, a1, a2, a3, a4, a5, a6, a7, a8, a9);
                    }
                    while x < 1
                        decreases if x < 1 { 1 } else { 0 }
                    {
                        let y = a + b + a + b + a + b + a + b + a + b + a + b + a + b;
                        x = y;
                    }
                    x
                }
            };
            let out = expand(&long_cond).unwrap();
            assert!(syn::parse2::<syn::File>(out).is_ok());

            assert!(!starts_statement(&[]));
            let bad_stmt: Vec<TokenTree> =
                quote!(+ + + + + + + + + + + + + + + + + +).into_iter().collect();
            assert!(!starts_statement(&bad_stmt));
            let short_in_long_stmt: Vec<TokenTree> =
                quote!(1; 2; 3; 4; 5; 6; 7; 8; 9; 10;).into_iter().collect();
            assert!(starts_statement(&short_in_long_stmt));
            let margin_stmt: Vec<TokenTree> =
                quote!(1 + 2 + 3 + 4 + 5 + 6 + 7; a; b; c;).into_iter().collect();
            assert!(starts_statement(&margin_stmt));
            let long_stmt: Vec<TokenTree> =
                quote!(1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 + 11; let z = 1;)
                    .into_iter()
                    .collect();
            assert!(starts_statement(&long_stmt));
            let eof_stmt: Vec<TokenTree> =
                quote!(1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 +).into_iter().collect();
            assert!(!starts_statement(&eof_stmt));

            let empty_tokens: Vec<TokenTree> = Vec::new();
            assert_eq!(prefix_end(&empty_tokens, 0, syn::Pat::parse_single), None);
            assert_eq!(parse_expr_prefix_end(&empty_tokens, 0), None);
            let bad_pat: Vec<TokenTree> =
                quote!(+ + + + + + + + + + + + + + + + + +).into_iter().collect();
            assert_eq!(prefix_end(&bad_pat, 0, syn::Pat::parse_single), None);
            let long_pat: Vec<TokenTree> =
                quote!(a::b::c::d::e::f::g::h::i, tail).into_iter().collect();
            assert!(prefix_end(&long_pat, 0, syn::Pat::parse_single).is_some());
            let trunc_pat: Vec<TokenTree> =
                quote!(a::b::c::d::e::f::g::h::i::).into_iter().collect();
            assert_eq!(prefix_end(&trunc_pat, 0, syn::Pat::parse_single), None);
            let bad_expr: Vec<TokenTree> =
                quote!(+ + + + + + + + + + + + + + + + + +).into_iter().collect();
            assert_eq!(parse_expr_prefix_end(&bad_expr, 0), None);
            let trunc_expr: Vec<TokenTree> =
                quote!(1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 +).into_iter().collect();
            assert_eq!(parse_expr_prefix_end(&trunc_expr, 0), None);

            // Nested match and match before `,` / `=>` floor in find_match_head, plus
            // BarState `stmt_start` continuation guards and malformed assert forall.
            let nested_match = quote! {
                fn nested_match_ok(x: u8, y: u8) -> u8 {
                    let _ = (match x { 0 => 1, _ => 2 }, { y });
                    let _ = { 1u8 } as u16;
                    let _ = { 1u8 } + 2u8;
                    let _ = if x == 0 { 1 } else { 2 } | 3;
                    let _ = |a: u8| { a } ;
                    match { let z = x; z } {
                        0 => match y { 0 => 1, _ => 2 },
                        _ => {
                            if x == 1 { 3 } else { 4 }
                        }
                    }
                }
            };
            let nested_out = expand(&nested_match).unwrap();
            assert!(syn::parse2::<syn::File>(nested_out).is_ok());
        }

        #[test]
        fn spec_fn_and_match_edge_tokens_strip_cleanly() {
            let fn_spec_fn_tokens: Vec<TokenTree> =
                quote!(fn spec_fn(int) -> int).into_iter().collect();
            assert!(super::super::rewrite_spec_fn_type(&fn_spec_fn_tokens, 1, false).is_none());
            let stripped_edge = super::super::strip_proof_blocks(
                quote!(
                    match a => { 1 };
                    match b, { 2 };
                    match c, match d { 0 => 1, _ => 2 };
                    match a >> b { _ => 1 };
                    match a -> b { _ => 1 };
                    fn spec_fn(x: u8) -> u8;
                    a.spec_fn(1);
                    m::spec_fn(1);
                    a : + spec_fn(1);
                    spec_fn(int) - > ;
                    spec_fn(int) -= 1;
                    spec_fn(int) == 1;
                    spec_fn(int) := 1;
                    type NestedFn = spec_fn(fn(u8) -> u8, Vec<u8>) -> int;
                    { 1 }, { 2 } | 3;
                    assert forall|k: int| k == k;
                ),
                super::super::BraceContext::Block,
            );
            assert!(!stripped_edge.is_empty());
        }

        #[test]
        fn consume_balanced_angles_stops_at_following_item() {
            use syn::parse::Parser as _;

            for (angles, ok) in [
                (quote!(<impl Copy + use<>>), true),
                (quote!(<u8,>), true),
                (quote!(<u8 use m::Item>), false),
                (quote!(<u8; 2>), false),
            ] {
                assert_eq!(super::super::consume_balanced_angles.parse2(angles).is_ok(), ok);
            }
        }

        #[test]
        fn sanitize_type_brace_prefix_stops_at_top_level_brace_and_sanitizes_type_groups() {
            use syn::parse::Parser as _;

            let run = |tokens: proc_macro2::TokenStream| {
                (|input: syn::parse::ParseStream<'_>| {
                    let (stream, orig_offsets) =
                        super::super::sanitize_type_brace_prefix(input, true);
                    drop(input.parse::<proc_macro2::TokenStream>());
                    Ok((stream.to_string(), *orig_offsets.last().unwrap()))
                })
                .parse2(tokens)
                .unwrap()
            };

            assert_eq!(run(quote!(Foo<u8> { body })), ("Foo < u8 >".to_owned(), 4));
            assert_eq!(run(quote!(Foo<u8,> { body })), ("Foo < u8 , >".to_owned(), 5));
            let (arrow_const, total) = run(quote!(Foo<fn() -> u8, { proof {} 1 }> { body }));
            assert_eq!(total, 10);
            assert!(arrow_const.contains("{ 1 }"), "{arrow_const}");
            assert!(!arrow_const.contains("body"), "{arrow_const}");

            let out = expand(&quote! {
                type MacroTy = m! { proof {} };
                type ArrClos = [u8; (|x: usize| requires x > 0 { x })(1)];
                fn ret_const() -> Foo<fn() -> u8, { proof {} 1 }> { 0 }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("type MacroTy = m ! { proof { } } ;"), "{plain}");
            assert!(!plain.contains("requires"), "{plain}");
            assert!(plain.contains("fn ret_const () -> Foo < fn () -> u8 , { 1 } >"), "{plain}");
        }

        #[test]
        fn has_match_head_classifies_match_bodies_with_leading_bar_patterns() {
            let out = expand(&quote! {
                fn f(x: u8) -> u8 {
                    match x {
                        | A | requires => { 7u8 }
                        _ => 0u8,
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("| A | requires => { 7u8 }"), "{plain}");
        }

        #[test]
        fn matching_angle_open_skips_inner_arrows_and_rejects_statement_or_bar_delimiters() {
            use super::super::{ends_angle_operand, matching_angle_open};
            for (toks, open, operand) in [
                (quote!(a as Id<fn() -> bool>), Some(3), true),
                (quote!(S::<&u8>), Some(3), true),
                (quote!(S::<a; b>), None, false),
                (quote!(S::<a | b>), None, false),
            ] {
                let v: Vec<proc_macro2::TokenTree> = toks.clone().into_iter().collect();
                assert_eq!(matching_angle_open(&v), open, "{toks}");
                assert_eq!(ends_angle_operand(&v), operand, "{toks}");
            }
        }

        #[test]
        fn is_impl_for_distinguishes_impl_headers_from_for_loops_across_generics_and_boundaries() {
            use super::super::{expand, is_impl_for};
            for (toks, expected) in [
                (quote!(impl ::core::marker::Copy for S), true),
                (quote!(impl Trait<{ 1 }, u8> for S), true),
                (quote!(impl Trait<fn() -> u8> for S), true),
                (quote!(let _ = for), false),
                (quote! { type A = impl Copy; for }, false),
                (quote!(impl => for), false),
                (quote!(impl T for S {} for), false),
            ] {
                let v: Vec<proc_macro2::TokenTree> = toks.clone().into_iter().collect();
                let for_idx = v.iter().rposition(|t| t.to_string() == "for").unwrap();
                assert_eq!(is_impl_for(&v, for_idx), expected, "{toks}");
            }
            let out = expand(&quote! {
                fn f(xs: &[u8]) {
                    {
                        impl Trait<{ 1 }, u8> for S {}
                        let _ = move |v: u8| requires v > 0 { v };
                    }
                    let _ = for | A | requires in xs {};
                    {
                        type A = impl Copy;
                        for | A | requires in xs {}
                    }
                    {
                        impl T for S {}
                        for | A | requires in xs {}
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert_eq!(plain.matches("| A | requires").count(), 3, "{plain}");
            assert!(!plain.contains("requires v > 0"), "{plain}");
        }

        #[test]
        fn ends_block_arm_recognizes_range_pattern_following_block_arm() {
            use super::super::{ends_block_arm, expand};
            for (toks, expected) in
                [(quote!(0 => { 1 } ..=2), true), (quote!(0 => { 1 }.foo()), false)]
            {
                let v: Vec<proc_macro2::TokenTree> = toks.clone().into_iter().collect();
                assert_eq!(ends_block_arm(&v, 3, 3), expected, "{toks}");
            }
            let out = expand(&quote! {
                fn f(x: u8) -> u8 {
                    match x {
                        0 => { 1u8 }
                        .. | A | requires => { 7u8 }
                        _ => 0u8,
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("| A | requires => { 7u8 }"), "{plain}");
        }

        #[test]
        fn bar_state_resets_pattern_and_open_closure_phases_at_guard_if_and_arm_arrow() {
            use super::super::{BarState, BraceContext, expand};
            let arrow_after_bar: Vec<proc_macro2::TokenTree> = quote!(| =>).into_iter().collect();
            let mut state = BarState::new(BraceContext::NonBlock);
            assert!(!state.blocks_closure(&arrow_after_bar, BraceContext::NonBlock));
            let out = expand(&quote! {
                fn f(x: u8) -> fn(u8) -> u8 {
                    match x {
                        0 if |v: u8| requires v > 0 { v }(1) == 1 => |v: u8| requires v > 0 { v },
                        _ => |v: u8| requires v > 0 { v },
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
        }

        #[test]
        fn is_non_bar_operand_ignores_break_labels_and_attributes_before_closures() {
            use super::super::{BraceContext, expand, is_non_bar_operand};
            for (toks, expected) in [
                (quote!(#(a)), true),
                (quote!(#[a]), false),
                (quote!(x[0]), true),
                (quote!(#![a]), false),
                (quote!(#![a] #![b]), false),
            ] {
                let v: Vec<proc_macro2::TokenTree> = toks.clone().into_iter().collect();
                assert_eq!(is_non_bar_operand(&v, BraceContext::NonBlock, 0), expected, "{toks}");
            }
            let out = expand(&quote! {
                fn f() {
                    let _ = 'a: loop {
                        let x = 0;
                        break 'a |v: u8| requires v > 0 { v };
                    };
                    let _ = {
                        #![allow(unused)]
                        |v: u8| requires v > 0 { v }
                    };
                    let _ = {
                        #![allow(unused)]
                        #![allow(clippy::all)]
                        |v: u8| requires v > 0 { v }
                    };
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
        }

        #[test]
        fn is_verus_item_starter_after_modifier_accepts_modifier_specific_clauses_and_rejects_mismatched_followers()
         {
            use super::super::is_verus_item_starter_after_modifier;
            use syn::parse::Parser as _;
            for (modifier, tokens, expected) in [
                ("open", quote!((crate) spec fn), true),
                ("proof", quote!((x) fn), false),
                ("spec", quote!((checked) fn), true),
                ("broadcast", quote!(group G {}), true),
                ("broadcast", quote! { use f; }, true),
                ("proof", quote! { use f; }, false),
            ] {
                let got = (|input: syn::parse::ParseStream<'_>| {
                    let ok = is_verus_item_starter_after_modifier(modifier, input);
                    drop(input.parse::<proc_macro2::TokenStream>());
                    Ok(ok)
                })
                .parse2(tokens.clone())
                .unwrap();
                assert_eq!(got, expected, "{modifier} {tokens}");
            }
        }

        #[test]
        fn is_unexpected_item_boundary_rejects_verus_modifier_item_after_missing_semicolon() {
            assert!(
                expand(&quote! { spec const BAD: bool = true broadcast group g { a }; }).is_err()
            );
            assert!(expand(&quote! { spec const OK: bool = x.broadcast group g { a }; }).is_ok());
        }

        #[test]
        fn is_union_item_after_union_rejects_generic_union_item_after_missing_semicolon() {
            assert!(
                expand(&quote! { spec const BAD: bool = true union Foo<T> { a: T }; }).is_err()
            );
        }

        #[test]
        fn nested_fn_body_index_locates_body_after_no_unwind_when_opens_invariants_and_via() {
            let out = expand(&quote! {
                fn outer() {
                    fn inner(x: u8) -> u8
                        requires x > 0
                        no_unwind when x > 0
                    {
                        x
                    }
                    fn inv(x: u8) -> u8
                        opens_invariants any / [1]
                    {
                        x
                    }
                    fn dec(x: u8) -> u8
                        decreases x when x > 0 via dec_fn
                    {
                        x
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("no_unwind"), "{plain}");
            assert!(!plain.contains("opens_invariants"), "{plain}");
            assert!(!plain.contains("dec_fn"), "{plain}");
            assert!(plain.contains("fn inner (x : u8) -> u8 { x }"), "{plain}");
            assert!(plain.contains("fn inv (x : u8) -> u8 { x }"), "{plain}");
            assert!(plain.contains("fn dec (x : u8) -> u8 { x }"), "{plain}");
        }

        #[test]
        fn opaque_attr_len_strips_inner_verifier_attrs_and_rejects_non_bracket_forms() {
            use super::super::{expand, opaque_attr_len};
            let out = expand(&quote! {
                fn f() -> u8 {
                    #![allow(unused)]
                    #![verifier::opaque]
                    1
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("# ! [allow (unused)]"), "{plain}");
            assert!(!plain.contains("verifier"), "{plain}");
            for malformed in [
                quote!(#(verifier::opaque)),
                quote!(#!(verifier::opaque)),
                quote!(#?[verifier::opaque]),
            ] {
                let v: Vec<proc_macro2::TokenTree> = malformed.clone().into_iter().collect();
                assert!(opaque_attr_len(&v, 0).is_none(), "{malformed}");
            }
        }

        #[test]
        fn opaque_macro_len_does_not_treat_negated_block_after_keyword_as_macro() {
            let out = expand(&quote! {
                fn f() -> bool {
                    if !{
                        proof {
                            assert(true);
                        }
                        false
                    } {
                        true
                    } else {
                        false
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assert"), "{plain}");
        }

        #[test]
        fn pop_trailing_outer_attrs_preserves_inner_attribute_before_erased_proof_block() {
            let out = expand(&quote! {
                fn f() {
                    #![allow(unused)]
                    proof {
                        assert(true);
                    }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("# ! [allow (unused)]"), "{plain}");
            assert!(!plain.contains("assert"), "{plain}");
        }

        #[test]
        fn next_continues_nested_fn_clause_rejects_semicolons_attributes_and_non_clause_idents() {
            use super::super::next_continues_nested_fn_clause;
            assert!(!next_continues_nested_fn_clause(None));
            for (toks, expected) in [
                (quote!(;), false),
                (quote!(#), false),
                (quote!(+), true),
                (quote!(let), false),
                (quote!(requires), true),
                (quote!({}), true),
            ] {
                let first = toks.clone().into_iter().next();
                assert_eq!(next_continues_nested_fn_clause(first.as_ref()), expected, "{toks}");
            }
        }

        #[test]
        fn nested_item_slice_end_bounds_nested_items_across_modifiers_and_stops_at_fn_body() {
            use super::super::{expand, nested_item_slice_end};
            let fn_followed: Vec<proc_macro2::TokenTree> =
                quote! { fn inner() {} if true { 2 } }.into_iter().collect();
            assert_eq!(nested_item_slice_end(&fn_followed, 0), Some(4));
            let bare_group: Vec<proc_macro2::TokenTree> =
                quote!(group { a: 1 }).into_iter().collect();
            assert_eq!(nested_item_slice_end(&bare_group, 0), None);
            let uninterp_decl: proc_macro2::TokenStream =
                "uninterp spec fn helper() -> int;".parse().unwrap();
            let uninterp_tokens: Vec<proc_macro2::TokenTree> =
                uninterp_decl.clone().into_iter().collect();
            assert_eq!(nested_item_slice_end(&uninterp_tokens, 0), Some(uninterp_tokens.len()));
            let out = expand(&quote! {
                fn outer_u() {
                    #uninterp_decl
                }
                fn outer() {
                    pub fn first() requires true {}
                    let _ = 0u8;
                    pub fn second() requires true {}
                    pub(crate) fn third() requires true {}
                    extern "C" fn fourth() requires true {}
                    fn braced_clause() requires match x { _ => true } ensures true {}
                    open(crate) spec fn fifth() -> int { 1 }
                    spec const C: int = 1;
                    broadcast group G { helper }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("fn outer_u () { }"), "{plain}");
            assert!(!plain.contains("requires"), "{plain}");
            assert!(!plain.contains("ensures"), "{plain}");
            assert!(!plain.contains("fifth"), "{plain}");
            assert!(!plain.contains("spec const"), "{plain}");
            assert!(!plain.contains("broadcast"), "{plain}");
            assert!(plain.contains("pub fn first () { }"), "{plain}");
            assert!(plain.contains("pub fn second () { }"), "{plain}");
            assert!(plain.contains("pub (crate) fn third () { }"), "{plain}");
            assert!(plain.contains("extern \"C\" fn fourth () { }"), "{plain}");
            assert!(plain.contains("fn braced_clause () { }"), "{plain}");

            // Non-string literals after `extern` must not be silently consumed.
            assert!(expand(&quote!(extern 123 fn bad() {})).is_err());
            assert!(expand(&quote!(extern 'c' fn bad() {})).is_err());
            let nested_bad = expand(&quote!(
                fn outer() {
                    extern 123 fn bad() {}
                }
            ))
            .unwrap()
            .to_string();
            let (nested_plain, _) =
                nested_bad.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(nested_plain.contains("extern 123 fn bad"), "{nested_plain}");
            assert!(
                expand(&quote!(spec fn ok(g: extern "C" fn(u8)) -> extern fn(u8) { g })).is_ok()
            );
            assert!(
                expand(&quote!(spec fn b(g: extern 123 fn(u8)) -> extern 'c' fn(u8) { g }))
                    .is_err()
            );
            assert!(
                expand(&quote!(spec fn c(g: extern "C" fn(u8)) -> extern 'c' fn(u8) { g }))
                    .is_err()
            );
        }

        #[test]
        fn rewrite_nested_fn_ignores_item_shaped_tokens_outside_block_context() {
            let out = expand(&quote! {
                fn f() {
                    let _ = (proof fn g() {});
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("proof fn g"), "{plain}");
        }

        #[test]
        fn rebuild_stripped_group_strips_closure_contract_in_nested_type_array_length() {
            let out = expand(&quote! {
                type NestedArr = ([u8; (|x: usize| requires x > 0 { x })(1)],);
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
        }

        #[test]
        fn rebuild_stripped_group_sets_mixed_site_span_only_on_brace_groups_with_erased_proofs() {
            use super::super::{BraceContext, strip_proof_blocks};
            let input: proc_macro2::TokenStream =
                "  (proof { assert(true); } 1) { proof { assert(true); } 1 } { 1 }"
                    .parse()
                    .unwrap();
            let stripped: Vec<proc_macro2::TokenTree> =
                strip_proof_blocks(input, BraceContext::Block).into_iter().collect();
            let cols: Vec<usize> = stripped.iter().map(|tt| tt.span().start().column).collect();
            assert_eq!(cols.len(), 3, "{stripped:?}");
            assert!(cols[0] > 0, "parenthesized group should keep its span: {cols:?}");
            assert_eq!(cols[1], 0, "brace group with erased proof should use mixed_site: {cols:?}");
            assert!(cols[2] > 0, "plain brace group should keep its span: {cols:?}");
        }

        #[test]
        fn consume_ghost_const_handles_qualified_paths_negated_ops_and_missing_semicolon_after_unary_not()
         {
            assert!(
                expand(&quote! {
                    spec const C: bool = <Foo<u8, u16> as Bar>::VAL;
                    spec const D: bool = x !is <Foo<u8, u16> as Bar>::A;
                    spec const E: bool = x !has <Foo<u8, u16> as Bar>::A;
                })
                .is_ok()
            );
            assert!(
                expand(&quote! {
                    spec const BAD: bool = x < y, z > w;
                })
                .is_err()
            );
            assert!(
                expand(&quote! {
                    impl S {
                        spec const BAD: bool = !is emit!();
                    }
                })
                .is_err()
            );
        }

        #[test]
        fn is_const_fn_modifier_token_does_not_misread_nested_ghost_const_named_after_modifier() {
            let out = expand(&quote! {
                fn outer() {
                    spec const open: int = 1;
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("fn outer () { }"), "{plain}");
            assert!(!plain.contains("spec const"), "{plain}");
        }

        #[test]
        fn continues_expr_tail_continues_return_tail_across_prefix_punct_tokens() {
            let out = expand(&quote! {
                fn f() {
                    let _a = || ensures return -S { a: 1 } { 7u8 };
                    let _b = || ensures return <<T as A>::B as C>::D + S { a: 1 } { 7u8 };
                    let _c = || ensures return 'a: loop { break 'a; } + S { a: 1 } { 7u8 };
                    let _d = || ensures return ::core::option::Option::None + S { a: 1 } { 7u8 };
                    let _e = || ensures return !S { a: 1 } { 7u8 };
                    let _f = || ensures return ..S { a: 1 } { 7u8 };
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("ensures"), "{plain}");
            assert!(!plain.contains("a : 1"), "{plain}");
            assert_eq!(plain.matches("{ 7u8 }").count(), 6, "{plain}");
        }

        #[test]
        fn advance_clause_operator_distinguishes_arrow_projection_from_shift_operators() {
            let out = expand(&quote! {
                fn outer() {
                    fn proj() requires return e->f {}
                    fn shift() requires a >> (1) {}
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
            assert!(plain.contains("fn proj () { }"), "{plain}");
            assert!(plain.contains("fn shift () { }"), "{plain}");
        }

        #[test]
        fn turbofish_call_end_requires_colon_colon_lt_and_rejects_semicolons() {
            use super::super::{expand, turbofish_call_end};
            let valid: Vec<proc_macro2::TokenTree> = quote!(::<T>(x)).into_iter().collect();
            assert_eq!(turbofish_call_end(&valid, 0), Some((5, 6)));
            for invalid in [quote!(::>>(x)), quote!(:=<T>(x)), quote! { ::<a; b>(x) }] {
                let v: Vec<proc_macro2::TokenTree> = invalid.clone().into_iter().collect();
                assert_eq!(turbofish_call_end(&v, 0), None, "{invalid}");
            }
            let out = expand(&quote! {
                fn f() {
                    let _ = Ghost::<u8;
                    let y = 1 > (2);
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assume_new"), "{plain}");
        }

        #[test]
        fn reject_unsupported_exec_ops_tracks_macro_operands_and_unstripped_tracked_lets() {
            assert!(expand(&quote! { fn f() -> bool { foo!() matches &1 } }).is_err());
            assert!(expand(&quote! { fn f() { foo! { 1 } matches 1; } }).is_ok());
            assert!(
                expand(&quote! { fn f(x: Option<u8>) { let b = x matches Some(_); } }).is_err()
            );
            assert!(
                expand(&quote! {
                    fn f(x: Option<u8>) {
                        let tracked true = x matches Some(_) else { return; };
                    }
                })
                .is_ok()
            );
        }

        #[test]
        fn find_loop_body_brace_accepts_value_returning_loop_bodies_at_eof_in_tuples_and_before_blocks()
         {
            use super::super::{assert_loop_expansion, expand};
            let out = expand(&quote! {
                fn at_eof() -> u8 {
                    loop invariant true { break 7 }
                }
                fn in_tuple() -> (u8, u8) {
                    (loop invariant { break 7 }, { 1 })
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("invariant"), "{plain}");
            assert!(!plain.contains("cannot determine loop body"), "{plain}");
            assert!(plain.contains("(loop { break 7 } , { 1 })"), "{plain}");
            assert_loop_expansion(
                &quote!(while c invariant {} { let _ = 1; }),
                &quote!(while c {} { let _ = 1; }),
            );
        }

        #[test]
        fn rewrite_closure_preserves_malformed_return_arrows_and_plain_braced_closures_before_casts()
         {
            let malformed = expand(&quote! {
                fn f() {
                    let _ = |x: u8| x > u8 requires true { x };
                }
            })
            .unwrap()
            .to_string();
            let (malformed_plain, _) =
                malformed.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(malformed_plain.contains("requires"), "{malformed_plain}");
            let plain_cast = expand(&quote! {
                fn f() {
                    let _ = |x: u8| { x } as fn(u8) -> u8;
                }
            })
            .unwrap()
            .to_string();
            let (cast_plain, _) = plain_cast.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!cast_plain.contains("-> _"), "{cast_plain}");
        }

        #[test]
        fn matches_or_fragment_end_rejects_braced_or_pattern_in_matches_clause() {
            let out = expand(&quote! {
                fn f() {
                    loop invariant x matches { true | false } {}
                }
            })
            .unwrap()
            .to_string();
            assert!(out.contains("cannot determine loop body"), "{out}");
        }

        #[test]
        fn is_verus_proof_expr_preserves_non_empty_proof_blocks_after_path_sep_or_plus() {
            let out = expand(&quote! {
                fn f() {
                    let _ = m::proof { let y = 1; };
                    let _ = x + proof { let y = 1; };
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert_eq!(plain.matches("proof { let y = 1 ; }").count(), 2, "{plain}");
        }

        #[test]
        fn strip_proof_blocks_inner_propagates_nested_ghost_fn_erasure_to_outer_brace_span() {
            use super::super::{BraceContext, strip_proof_blocks};
            let input: proc_macro2::TokenStream =
                "  { spec fn h() -> int { 1 } 9u8 }".parse().unwrap();
            let stripped: Vec<proc_macro2::TokenTree> =
                strip_proof_blocks(input, BraceContext::Block).into_iter().collect();
            assert_eq!(stripped.len(), 1, "{stripped:?}");
            assert_eq!(
                stripped[0].span().start().column,
                0,
                "brace group with erased nested ghost fn should use mixed_site"
            );
        }

        #[test]
        fn rewrite_ghost_wrapper_call_preserves_qualified_and_struct_decl_ghost_calls() {
            let out = expand(&quote! {
                fn f() {
                    struct Ghost(pub u8);
                    let _ = m::Ghost(1 + 2);
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assume_new"), "{plain}");
        }

        #[test]
        fn push_spec_expr_token_scans_nested_loop_clauses_and_hrtb_closures_in_spec_exprs() {
            let out = expand(&quote! {
                fn outer() {
                    fn with_loop() requires true || loop invariant true { break; } {}
                    fn with_plain_while() requires while c { 1 } == () {}
                    fn with_hrtb() requires for<'a> |x: &'a u8| *x == 0 == f {}
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
            assert!(plain.contains("fn with_loop () { }"), "{plain}");
            assert!(plain.contains("fn with_plain_while () { }"), "{plain}");
            assert!(plain.contains("fn with_hrtb () { }"), "{plain}");
        }

        #[test]
        fn flat_none_len_counts_empty_parenthesized_group_as_single_token_inside_none_group() {
            use super::super::prefix_end;
            let fwd = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                quote!(() x),
            ));
            let tokens: Vec<proc_macro2::TokenTree> = quote!(&#fwd).into_iter().collect();
            assert!(prefix_end(&tokens, 0, syn::Pat::parse_single).is_none());
        }

        #[test]
        fn prefix_end_rejects_zero_token_parse_progress() {
            use super::super::prefix_end;
            let tokens: Vec<proc_macro2::TokenTree> = quote!(x).into_iter().collect();
            assert!(prefix_end(&tokens, 0, <syn::Generics as syn::parse::Parse>::parse).is_none());
        }

        #[test]
        fn operand_prefix_advances_past_bracketed_proof_fn_and_trailing_comma_quantifier() {
            let out = expand(&quote! {
                fn outer() {
                    fn inner()
                        requires
                            true && proof_fn[Send] |x: int| x == x,
                            forall|x: int,| x == x,
                    {}
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
            assert!(plain.contains("fn inner () { }"), "{plain}");
        }

        #[test]
        fn is_ident_token_rejects_parenthesized_variant_after_is() {
            let out = expand(&quote! {
                fn f() {
                    loop invariant x is (A) {}
                }
            })
            .unwrap()
            .to_string();
            assert!(out.contains("cannot determine loop body"), "{out}");
        }

        #[test]
        fn is_closure_contract_start_does_not_treat_opens_invariants_without_return_type_as_closure_contract()
         {
            let out = expand(&quote! {
                fn outer() {
                    fn inner() requires |x: u8| opens_invariants == 0 {}
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("requires"), "{plain}");
            assert!(plain.contains("fn inner () { }"), "{plain}");
        }

        #[test]
        fn has_assignment_detects_assignment_with_joint_unary_prefix() {
            use super::super::{expand, has_assignment};
            let expr: Vec<proc_macro2::TokenTree> =
                "x =-1".parse::<proc_macro2::TokenStream>().unwrap().into_iter().collect();
            assert!(has_assignment(&expr));
            let input: proc_macro2::TokenStream =
                "fn f(mut x: i32) { let ghost g = 1 x =-1; }".parse().unwrap();
            let out = expand(&input).unwrap().to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("let ghost g"), "{plain}");
        }

        #[test]
        fn ghost_statement_len_preserves_pub_use_item_inside_exec_body() {
            let out = expand(&quote! {
                fn f() {
                    pub use core::option::Option;
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("pub use core :: option :: Option ;"), "{plain}");
        }

        #[test]
        fn ghost_match_arm_len_preserves_assert_call_in_tuple_without_fat_arrow() {
            let out = expand(&quote! {
                fn f() -> ((), u8) {
                    (assert(true), 1)
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("(assert (true) , 1)"), "{plain}");
        }

        #[test]
        fn for_header_preserves_for_range_ending_in_invariant_before_adjacent_block() {
            let out = expand(&quote! {
                fn f(invariant: usize) {
                    for _ in 0usize..invariant { () } { () }
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("for _ in 0usize .. invariant { () } { () }"), "{plain}");
        }

        #[test]
        fn assert_requires_end_erases_assert_by_requires_with_trailing_comma_before_semicolon() {
            let out = expand(&quote! {
                fn f(x: u8) {
                    assert(x * 1 == x) by (nonlinear_arith) requires x == 7,;
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(!plain.contains("assert"), "{plain}");
            assert!(plain.contains("fn f (x : u8) { }"), "{plain}");
        }

        #[test]
        fn assert_forall_len_does_not_erase_assignment_after_malformed_assert_forall_implies() {
            let out = expand(&quote! {
                fn f(mut y: u8) {
                    assert forall|x: int| x > 0 implies y = 1;
                    assert(true) by {}
                    assert forall|x: int| x > 0 implies = by {}
                }
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("y = 1 ;"), "{plain}");
            assert!(plain.contains("implies = by { }"), "{plain}");
        }

        #[test]
        fn rewrite_spec_fn_params_tracks_angle_depth_and_arrows_across_param_commas() {
            let out = expand(&quote! {
                type Bounded = spec_fn(x: impl Trait<fn(u8) -> u8, Item: Copy>, y: u8) -> bool;
                type Generic = spec_fn(x: Option<u8>, y: u8) -> bool;
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("Item : Copy"), "{plain}");
            assert!(!plain.contains("y : u8"), "{plain}");
        }

        #[test]
        fn rewrite_spec_fn_type_preserves_path_qualified_spec_fn_calls() {
            let out = expand(&quote! {
                type P = Box<dyn m::spec_fn(u8) -> bool>;
            })
            .unwrap()
            .to_string();
            let (plain, _) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
            assert!(plain.contains("dyn m :: spec_fn (u8) -> bool"), "{plain}");
            assert!(!plain.contains("FnSpec"), "{plain}");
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

        #[test]
        fn erases_empty_proof_blocks_consistently_with_verus() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0..6, any::<u8>()), |(depth, n)| {
                    let mut block = quote!({ proof {} });
                    let mut unit = quote!({});
                    for _ in 0..depth {
                        block = quote!(({ #block }));
                        unit = quote!(({ #unit }));
                    }
                    let input = quote! {
                        fn f() {
                            proof(1);
                            let a = (proof {});
                            let b = #block;
                            let p = proof { x: #n };
                            let q = proof { ..p };
                            let r = (r#proof {})[#n];
                            proof {} [#n].len()
                        }
                    };
                    let expected = quote! {
                        fn f() {
                            proof(1);
                            let a = (());
                            let b = #unit;
                            let p = proof { x: #n };
                            let q = proof { ..p };
                            let r = (r#proof {})[#n];
                            [#n].len()
                        }
                    };
                    let out = expand(&input).unwrap().to_string();
                    let (plain, native) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
                    prop_assert!(plain.contains(&expected.to_string()));
                    prop_assert!(native.contains(&input.to_string()));
                    let invalid =
                        expand(&quote!(fn f() { let x = (proof {}); let #n = ; })).unwrap();
                    prop_assert!(invalid.to_string().contains("cannot disambiguate"));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn joins_loop_operands() {
            use proptest::test_runner::{Config, TestRunner};

            let operands = prop::sample::select(vec![
                quote!(x),
                quote!(xs@.len()),
                quote!(f::<T>(x)),
                quote!((n as int)),
                quote!(if b { x } else { y }),
                quote!((S { x })),
                quote!(v[i]),
            ]);
            let operators = prop::sample::select(vec![
                quote!(==>),
                quote!(<==>),
                quote!(<==),
                quote!(=~=),
                quote!(=~~=),
                quote!(===),
                quote!(!==),
                "&&&".parse().unwrap(),
                "|||".parse().unwrap(),
                quote!(has),
                quote!(<),
                quote!(<=),
                quote!(>),
                quote!(>=),
                quote!(==),
                quote!(!=),
            ]);
            let parts = prop::collection::vec((operators, operands.clone()), 1..6);
            let mut runner = TestRunner::new(Config {
                cases: 128,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(operands, parts, any::<bool>()), |(mut spec, rest, comma)| {
                    for (operator, operand) in rest {
                        spec.extend(quote!(#operator #operand));
                    }
                    let sep = comma.then(|| quote!(,));
                    super::super::assert_loop_expansion(
                        &quote!(while ready invariant #spec #sep { touch() } && Empty {};),
                        &quote!(while ready { touch() } && Empty {};),
                    );
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn preserves_loop_boundaries() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0u16..1000, 0usize..5, any::<bool>()), |(id, index, comma)| {
                    let name = [
                        "invariant",
                        "invariant_except_break",
                        "invariant_ensures",
                        "ensures",
                        "decreases",
                    ][index];
                    let word = format_ident!("{name}");
                    let raw = syn::Ident::new_raw(name, word.span());
                    let local = format_ident!("local{id}");
                    let punct = comma.then(|| quote!(,));
                    let borrowed = quote!({ #local() } && Empty {};);
                    super::super::assert_loop_expansion(
                        &quote!(for i in 0..#id invariant #local, #borrowed),
                        &quote!(for i in 0..#id #borrowed),
                    );
                    let rest = quote!({ #local() } && if #local { return false; }; true);
                    for bound in [quote!(#word), quote!(#raw)] {
                        let expected = quote!(for i in 0..#bound #rest);
                        super::super::assert_loop_expansion(&expected, &expected);
                    }
                    for head in [quote!(for i in 0..#id), quote!(while #local), quote!(loop)] {
                        for fields in
                            [quote!(), quote!(other: #local), quote!(other, ..S { other: #local })]
                        {
                            super::super::assert_loop_expansion(
                                &quote!(S { done: #head #word true, {}, #fields }),
                                &quote!(S { done: #head {}, #fields }),
                            );
                        }
                        for spec in [quote!({ #local },), quote!({ #local }, !#local, { true },)] {
                            super::super::assert_loop_expansion(
                                &quote!(#head #word true, #spec #rest),
                                &quote!(#head #rest),
                            );
                        }
                        super::super::assert_loop_expansion(
                            &quote!((#head #word true, {}, { #local })),
                            &quote!((#head {}, { #local })),
                        );
                        super::super::assert_loop_expansion(
                            &quote!(#head #word true, {} { #local(); }),
                            &quote!(#head {} { #local(); }),
                        );
                        super::super::assert_loop_expansion(
                            &quote!(#head #word #local #punct #rest),
                            &quote!(#head #rest),
                        );
                    }
                    super::super::assert_loop_operators(&quote!(#local));
                    super::super::assert_clause_boundaries(&quote!(#local));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn ghost_const_value_boundaries() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 64,
                failure_persistence: None,
                max_local_rejects: 0,
                max_global_rejects: 0,
                ..Config::default()
            });
            runner
                .run(&(1u8..10, 1usize..5, any::<u16>()), |(n, arity, suffix)| {
                    let args = (0..arity).map(|i| format_ident!("a{i}"));
                    let mac_name = format_ident!("emit_{suffix}");
                    let ty = format_ident!("Pair{suffix}");
                    let forwarded =
                        proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(#mac_name));
                    for (value, mac) in [
                        (quote!(false || forall|#(#args: bool),*| true), quote!(#mac_name)),
                        (quote!(true && exists|x: int, y: int| x < y), quote!(#mac_name)),
                        (quote!(<#ty<Option<u8>, u16>>::OK), quote!(#mac_name)),
                        (quote!(#ty::<u8, u16>::holds()), quote!(#mac_name)),
                        (quote!(#n < 10), quote!(::m::#mac_name)),
                        (quote!(#n < 10), quote!(#[allow(dead_code)] ::m::#mac_name)),
                        (quote!(#n < 10), quote!(#forwarded)),
                        (quote!(is), quote!(#mac_name)),
                        (quote!(Self), quote!(#mac_name)),
                        (quote!(tracked), quote!(#mac_name)),
                        (quote!(when), quote!(#mac_name)),
                        (quote!(x is Some), quote!(#mac_name)),
                        (quote!(x | y), quote!(#mac_name)),
                        (quote!(#n << 2), quote!(#mac_name)),
                        (quote!(#n << 2 > 0), quote!(#mac_name)),
                        (quote!(#ty::<spec_fn(int) -> int, u8>::OK), quote!(#mac_name)),
                        (quote!(<#ty<spec_fn(int) -> int, u8>>::OK), quote!(#mac_name)),
                        (quote!(x as byte!()), quote!(#mac_name)),
                        (quote!(p as *const #ty<u8, u16> == p), quote!(#mac_name)),
                        (quote!(p as *mut m::#ty<u8, u16>), quote!(#mac_name)),
                        (quote!(p as &mut #ty<u8, u16>), quote!(#mac_name)),
                        (quote!(p as &'static #ty<u8, u16>), quote!(#mac_name)),
                        (quote!(p as *const *mut #ty<u8, u16>), quote!(#mac_name)),
                        (quote!(x as usize * n < #n), quote!(#mac_name)),
                        (quote!(s has <#ty<u8, u16>>::KEY), quote!(#mac_name)),
                        (quote!(x as #ty<u8, u16>), quote!(#mac_name)),
                        (quote!(forall|x: int| #[trigger] yes!(x)), quote!(#mac_name)),
                        (quote!(forall|x: int| #![auto] yes!(x)), quote!(#mac_name)),
                        (quote!(true || false), quote!(#mac_name)),
                        (quote!(::m::yes!()), quote!(#mac_name)),
                    ] {
                        let after = quote!(#mac!(); const SAVED: bool = #n > ::m::MIN;);
                        let input = quote!(impl S { spec const TEST: bool = #value; #after });
                        let out = expand(&input).unwrap().to_string();
                        let expected = quote!(::verin::__verin_if_not_verus! { impl S { #after } });
                        prop_assert!(out.starts_with(&expected.to_string()));
                        for sep in [quote!(), quote!(,)] {
                            let invalid =
                                quote!(impl S { spec const TEST: bool = #value #sep #after });
                            let msg = expand(&invalid).unwrap_err().to_string();
                            prop_assert!(msg.contains("expected `;`"));
                        }
                    }
                    let open = quote!(spec const TEST: bool = x as u8 < #n);
                    let saved = quote!(const SAVED: bool = 3 > #n;);
                    let out = expand(&quote!(#open; #saved)).unwrap().to_string();
                    let expected = quote!(::verin::__verin_if_not_verus! { #saved });
                    prop_assert!(out.starts_with(&expected.to_string()));
                    prop_assert!(expand(&open).is_err());
                    prop_assert!(expand(&quote!(spec const TEST: bool = <#ty<u8, u16)).is_err());
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn preserves_rust_impl_items() {
            use proptest::test_runner::{Config, TestRunner};

            let inputs = (0_u8..3, any::<bool>(), any::<bool>(), any::<bool>(), 1_usize..500);
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&inputs, |(delimiter, qualified, first, allow, n)| {
                let path = if qualified { quote!(helpers::get) } else { quote!(get) };
                let call = match delimiter {
                    0 => quote!(#path!(#n);),
                    1 => quote!(#path![#n];),
                    _ => quote!(#path! { #n }),
                };
                let meta = allow.then(|| quote!(#[allow(dead_code)]));
                let assoc = quote!(#meta type V = [u8; #n];);
                let items = if first { quote!(#assoc #call) } else { quote!(#call #assoc) };
                let rust = quote! {
                    impl View for Context {
                        #![allow(dead_code)]
                        #items
                        fn len(&self) -> usize { 0 }
                    }
                };
                syn::parse2::<syn::ItemImpl>(rust.clone()).unwrap();
                let input = quote! {
                    impl View for Context {
                        #![allow(dead_code)]
                        #![verifier::inline]
                        #items
                        closed spec fn view(&self) -> Seq<u8> { self.0@ }
                        fn len(&self) -> usize { 0 }
                    }
                };
                let out = expand(&input).unwrap().to_string();
                let (plain, verus) = out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected = quote!(::verin::__verin_if_not_verus! { #rust });
                prop_assert_eq!(plain.trim(), expected.to_string());
                prop_assert!(verus.contains(&items.to_string()));
                Ok(())
            })
            .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                max_local_rejects: 0,
                max_global_rejects: 0,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn strips_specs_and_validates_errors_for_arbitrary_names(
                suffix in 1u32..500u32,
                bound in 1u64..1000u64,
                scoped in any::<bool>(),
                after in any::<bool>(),
                tuple in any::<bool>(),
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
                        let _ = [r#proof {}];
                        drop(r#proof {});
                        let _ = (r#proof {});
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
                    fn empty_proof_tail() -> proof { r#proof {} }
                    fn empty_proof_punct(x: proof) -> u8 {
                        proof {};
                        match x {
                            proof {} => 1,
                        }
                    }
                    fn empty_proof_unary(x: u8) -> u8 { proof {} !x }
                    fn empty_proof_unit() { proof {} }
                    fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                        let a = { r#proof {} - 1 };
                        let b = { r#proof {} * &7 };
                        let c = { r#proof {}[0] };
                        let d = { r#proof {} != r#proof {} };
                        let e = { r#proof {} as u8 };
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
                prop_assert!(!rendered.contains("allow (unused_imports"));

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
                            let _ = [r#proof {}];
                            drop(r#proof {});
                            let _ = (r#proof {});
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
                        fn empty_proof_tail() -> proof { r#proof {} }
                        fn empty_proof_punct(x: proof) -> u8 {
                            match x {
                                proof {} => 1,
                            }
                        }
                        fn empty_proof_unary(x: u8) -> u8 { !x }
                        fn empty_proof_unit() {}
                        fn empty_proof_operands() -> (i8, i8, i8, bool, u8) {
                            let a = { r#proof {} - 1 };
                            let b = { r#proof {} * &7 };
                            let c = { r#proof {}[0] };
                            let d = { r#proof {} != r#proof {} };
                            let e = { r#proof {} as u8 };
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

                let vis = if scoped { quote!(pub(crate)) } else { quote!(pub) };
                let ty = if tuple { quote!((u8, u8)) } else { quote!([u8; 2]) };
                for bad in [
                    quote!(),
                    quote!(#!),
                    quote!(union #ty_name { x: u8 }),
                    quote!(123),
                    quote!(impl #ty_name { struct Bad {} }),
                    quote!(impl #ty_name { enum Bad {} }),
                    quote!(impl #ty_name { impl Bad {} }),
                    quote!(#vis async const BAD_CONST: #ty = #bound;),
                    quote!(async struct #ty_name;),
                    quote!(async enum #ty_name {}),
                    quote!(#vis spec const BAD_SEMI: int = #bound),
                    quote!(#vis spec const #bound: int = #bound;),
                    quote!(#vis spec const BAD_COLON int = #bound;),
                    quote!(#vis const #bound: #ty = #bound;),
                    quote!(#vis const BAD_COLON #ty = #bound;),
                    quote!(#vis const BAD_TY: #bound = #bound;),
                    quote!(#vis const BAD_EQ: #ty #bound;),
                    quote!(#vis const BAD_EXPR: #ty = ;),
                    quote!(#vis const BAD_SEMI: #ty = #bound),
                    quote!(#vis struct #bound;),
                    quote!(struct #ty_name<1>;),
                    quote!(struct #ty_name where #bound;),
                    quote!(struct #ty_name),
                    quote!(struct #ty_name(u8) where #bound;),
                    quote!(struct #ty_name(u8)),
                    quote!(struct #ty_name(u8 u16);),
                    quote!(struct #ty_name(#! u8);),
                    quote!(struct #ty_name(pub(in #bound) u8);),
                    quote!(struct #ty_name(#bound);),
                    quote!(struct #ty_name { a: #ty b: u16 }),
                    quote!(struct #ty_name { #! a: #ty }),
                    quote!(struct #ty_name { pub(in #bound) a: #ty }),
                    quote!(struct #ty_name { #bound: #ty }),
                    quote!(struct #ty_name { a u8 }),
                    quote!(struct #ty_name { a: #bound }),
                    quote!(#vis ghost struct #bound;),
                    quote!(ghost struct #ty_name<1>;),
                    quote!(ghost struct #ty_name(int) where #bound;),
                    quote!(ghost struct #ty_name(int)),
                    quote!(ghost struct #ty_name where #bound;),
                    quote!(ghost struct #ty_name),
                    quote!(#vis ghost enum #bound {}),
                    quote!(#vis enum #bound {}),
                    quote!(enum #ty_name<1> {}),
                    quote!(enum #ty_name where 123 {}),
                    quote!(enum #ty_name),
                    quote!(enum #ty_name { A B }),
                    quote!(enum #ty_name { #! A }),
                    quote!(enum #ty_name { 123 }),
                    quote!(enum #ty_name { A = }),
                    quote!(enum #ty_name { A { a: 123 } }),
                    quote!(enum #ty_name { A(123) }),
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
                let needle_if_let = "if let _ = { } { }";
                let needle_while_let = "while let _ = { } { break ; }";
                let needle_match_unit = "match c { true => { } , false => { } , }";
                let needle_match_guard = "proof { } if c => 1";
                let needle_init = "let _ = { } ;";
                let needle_assign = "* slot = { } ;";
                let needle_quote = "'a + { } ;";
                let needle_cast = "let _ = { } as u8 ;";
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

                let seen_ty = if after { quote!(u16) } else { quote!([u8; 2]) };
                let step = quote!(i += #bound;);
                let body = if after { quote!(#step proof {}) } else { quote!(proof {} #step) };
                let s12_items = quote! {
                    #[verifier::opaque]
                    pub const MAX_BOUND: u64 = { proof { assert(true); } #bound };
                    exec const EXEC_BOUND: u64 = #bound + 1;
                    pub open spec const SPEC_BOUND: int = #bound;
                    pub ghost struct GhostS { pub f: spec_fn(int) -> int }
                    ghost struct GhostT<T>(T, int) where T: Copy;
                    ghost struct GhostU;
                    pub ghost enum GhostE { A(int) }
                    #[verifier::ext_equal]
                    pub struct #ty_name<T> where T: Copy {
                        pub val: T,
                        pub ghost: bool,
                        last: u8
                    }
                    pub struct Tup<T>(pub T, ghost, ghost<u8>) where T: Copy;
                    pub struct OnlyGhostTup(ghost);
                    struct ExecNamed { pub exec seen: #seen_ty, exec: u8 }
                    struct ExecTup(exec #seen_ty, exec ::m::A, exec <u8 as T>::A, exec);
                    pub struct UnitS;
                    pub enum Act<T> where T: Copy {
                        Idle = 0,
                        Step(T),
                        Halt { code: u8 }
                    }
                    enum PrivAct { One, Two(u8) }
                    impl UnitS {
                        pub const N: u64 = #bound;
                        spec const SN: int = #bound;
                    }
                    fn #fn_name(mut i: u64, n: u64, flag: bool, xs: [u64; 1]) -> u64 {
                        #[verifier::loop_isolation(false)]
                        while i < #bound invariant i <= #bound, decreases #bound - i, { #body }
                        { let _ = #bound; }
                        while { proof {} i < n } invariant { i <= n } { i += 1; }
                        while i < n invariant if flag { true } else { false } { i += 1; }
                        while i < n invariant match i { 0 => true, _ => true } { i += 1; }
                        while i < n invariant { i } + 1 > 0 { i += 1; }
                        while i < n invariant_ensures i <= n { i += 1; }
                        while i < n invariant { i } as u64 == i { i += 1; }
                        while i < n invariant { opt } matches Some(_) && { opt } is Some { i += 1; }
                        while i < n invariant true { i += 1; } { let _ = 2; }
                        while i < n invariant { arr }[0] == 1 { i += 1; }
                        while (flag) { i += 1; }
                        while invariant { break; }
                        while i < decreases { break; }
                        for &x in 0..#bound invariant x <= n, { proof {} i += x; }
                        for x in it: 0..#bound invariant it.index == x, { proof {} i += x; }
                        for x in it: 0..#bound { i += x; }
                        for x in foo::bar() { i += x; }
                        for x in xs + ys { i += x; }
                        for x in (0..#bound) { i += x; }
                        for x in a + { xs } { i += x; }
                        for x in a + invariant { i += x; }
                        for Foo { x } in { proof {}; xs } invariant true, { i += x; }
                        for _ in invariant { break; }
                        loop invariant_except_break i <= n, ensures i == n, decreases n - i, { proof {} break; }
                        loop { break; }
                        while i;
                        while i invariant true;
                        for x;
                        for x in;
                        for x in xs invariant true;
                        loop invariant true;
                        loop foo;
                        loop 123;
                        i
                    }
                    fn clause_end(flag: bool) -> u8
                        ensures
                            if flag { a } else { b } isnt None,
                            if flag { c } else { d } has #bound,
                            if flag { c } else { d } hasnt #bound,
                    { 1 }
                    impl WordMacro {
                        fn one() -> u8 ensures true { 1 }
                        has! { #bound }
                    }
                    fn eof_while() { while a }
                    fn eof_for() { for x }
                    fn eof_for_expr() { for x in xs }
                };
                let s12_out = expand(&s12_items).unwrap().to_string();
                let (s12_plain, s12_verus) =
                    s12_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let expected_const = format!("pub const MAX_BOUND : u64 = {{ {bound}u64 }} ;");
                prop_assert!(s12_plain.contains(&expected_const));
                let exec_named = quote!(struct ExecNamed { pub seen: #seen_ty, exec: u8, });
                prop_assert!(s12_plain.contains(&exec_named.to_string()));
                let exec_tuple = quote!(struct ExecTup(#seen_ty, ::m::A, <u8 as T>::A, exec,););
                prop_assert!(s12_plain.contains(&exec_tuple.to_string()));
                let clause_end = "fn clause_end (flag : bool) -> u8 { 1 }";
                prop_assert!(s12_plain.contains(clause_end));
                let word_macro = quote!(fn one() -> u8 { 1 } has! { #bound });
                prop_assert!(s12_plain.contains(&word_macro.to_string()));
                prop_assert!(!s12_plain.contains("SPEC_BOUND"));
                prop_assert!(!s12_plain.contains("GhostS"));
                prop_assert!(!s12_plain.contains("verifier"));
                prop_assert!(!s12_plain.contains("Tracked"));
                let needle_while_next =
                    quote!(while i < #bound { #step } { let _ = #bound; }).to_string();
                let needle_while_blk = "while { i < n } { i += 1 ; }";
                let needle_for_plain = quote!(for &x in 0..#bound { i += x; }).to_string();
                let needle_for_pat = "for Foo { x } in { xs } { i += x ; }";
                let needle_loop_plain = "loop { break ; }";
                prop_assert!(s12_plain.contains(&needle_while_next));
                prop_assert!(s12_plain.contains(needle_while_blk));
                prop_assert!(s12_plain.contains(&needle_for_plain));
                prop_assert!(s12_plain.contains(needle_for_pat));
                prop_assert!(s12_plain.contains(needle_loop_plain));
                prop_assert!(!s12_plain.contains("invariant_except_break"));
                prop_assert!(!s12_plain.contains("invariant_ensures"));
                prop_assert!(!s12_plain.contains("it . index"));
                prop_assert!(s12_verus.contains("# [doc (hidden)] pub enum Act"));
                prop_assert!(!s12_verus.contains("mod __verin_verus_enum_"));
                prop_assert!(!s12_verus.contains("# [doc (hidden)] enum PrivAct"));

                let only_enum = quote!(pub enum #ty_name { A });
                let only_enum_out = expand(&only_enum).unwrap().to_string();
                let (_, only_enum_verus) =
                    only_enum_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                prop_assert_eq!(only_enum_verus.matches("__private :: verus !").count(), 1);

                for bad_impl in [
                    quote! { impl #ty_name { #![] } },
                    quote! { impl #ty_name { pub(123) fn f() {} } },
                    quote! { impl #ty_name { type Bad = ; } },
                    quote! { impl #ty_name { bad_mac!() } },
                ] {
                    prop_assert!(expand(&bad_impl).is_err());
                }

                // S16-B1: attrs, const exprs, forwarded groups/blocks, spec_fn, union(), impl forms.
                let fwd_expr = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(#bound + 1),
                ));
                let fwd_ref_ty = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(&u8),
                ));
                let fwd_blk = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!({ n += 1; }),
                ));
                let fwd_body = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!({ #bound }),
                ));
                let fwd_meta = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(verifier::inline),
                ));
                let fwd_bad_meta = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(123),
                ));
                let prop_kw_items: proc_macro2::TokenStream = format!(
                    concat!(
                        "pub uninterp spec fn u_spec(x: int) -> int;",
                        "pub uninterp spec fn u_spec_c(x: int) -> int recommends x > 0;",
                        "spec const U_FN_TY: unsafe extern \"C\" fn() -> u8 = unimplemented!();",
                        "default unsafe impl<T> Trait for {ty_name}<{{ proof {{}}; 7 }}> {{",
                        "  #![cfg_attr(all(), verifier::inline)]",
                        "  type Out<U> where U: Copy = [u8; {{ proof {{}}; 7 }}];",
                        "  default const K: u8 = 1;",
                        "  default fn df(&self) -> u8 {{ 1 }}",
                        "}}",
                    ),
                    ty_name = ty_name,
                )
                .parse()
                .unwrap();
                let prop_unsafe_sig: proc_macro2::TokenStream =
                    "pub unsafe fn u_fn() -> u64".parse().unwrap();
                let s16_b1 = quote! {
                    #[cfg_attr(all(), verifier::ext_equal)]
                    #[cfg_attr(all(), cfg_attr(all(), r#verifier::inline))]
                    #[r#cfg_attr(all(), ::verifier::inline, allow(dead_code))]
                    #[r#verifier::inline]
                    #[::verifier::inline]
                    #[cfg_attr(all(), #fwd_meta)]
                    #[cfg_attr(all())]
                    #[cfg_attr()]
                    #[cfg_attr]
                    #[::cfg_attr(all(), allow(dead_code))]
                    #[cfg_attr(all(), allow(dead_code),)]
                    #[cfg_attr(all(), (a))]
                    #[cfg_attr(all(), #fwd_bad_meta)]
                    #[rustfmt::cfg_attr(all(), verifier::inline)]
                    pub struct #ty_name<const N: usize = { #fwd_expr * 2 }> {
                        pub a: [u8; { proof {}; 7 }],
                        pub b: [u8; #fwd_expr * 2],
                        pub r: #fwd_ref_ty,
                    }
                    pub struct TupSlice([&u8]);
                    pub enum Disc { A = #fwd_expr * 2, B = { proof {}; 7 } }
                    pub const C_ENS: u64 ensures C_ENS == #bound { proof {}; #bound }
                    pub const exec fn #fn_name(mut n: u8) -> u64 {
                        #![cfg_attr(all(), verifier::inline)]
                        #[::verifier::inline]
                        #[cfg_attr(all(), allow(unused), verifier::inline)]
                        #[cfg_attr]
                        #[cfg_attr()]
                        #! ()
                        #? []
                        while n < 2 invariant true, #fwd_blk
                        for _ in it: 0..2 #fwd_blk
                        #bound
                    }
                    #prop_unsafe_sig #fwd_body
                    spec fn union() -> int { 1 }
                    spec const U1: int = union();
                    spec const U2: int = union!();
                    spec const F1: spec_fn(int) -> int = |v: int| v;
                    spec const F2: Option<Option<spec_fn(int) -> int>> = None;
                    spec const F3: &'static mut u8 = unimplemented!();
                    spec const F4: *const u8 = unimplemented!();
                    spec const F5: *mut u8 = unimplemented!();
                    spec const F6: for<'a> fn(&'a u8) -> &'a u8 = unimplemented!();
                    spec const F6B: fn(u8) = unimplemented!();
                    spec const F7: &dyn Copy + 'static = unimplemented!();
                    spec const F8: ! = unimplemented!();
                    spec const F9: [int; 2] = [1, 2];
                    spec const F10: <u8 as Copy>::Item = 0;
                    spec const F11: ::core::option::Option<int> = None;
                    spec const F12: impl Fn(int) -> int + Copy = |x| x;
                    spec const F13: impl Fn(int) = |_| {};
                    pub open(crate) spec fn o_crate(union: int, p: *const u8, s: &'static u8) -> int
                        requires
                            union > 0,
                            p as *const u8 == p,
                            Foo::<&'static u8, const N>::ok(p, s),
                            Bar::<Option<Option<int>>, const M>::ok(p, s),
                            f as fn(int) -> int == g,
                    { union }
                    pub open(in super) spec fn o_in() -> int { 1 }
                    pub broadcast group bg { o_crate, o_in };
                    #prop_kw_items
                };
                let s16_out = expand(&s16_b1).unwrap().to_string();
                let (s16_plain, _) =
                    s16_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                prop_assert!(!s16_plain.contains("ext_equal"));
                prop_assert!(!s16_plain.contains("r#verifier"));
                prop_assert!(!s16_plain.contains(":: verifier"));
                prop_assert!(s16_plain.contains("rustfmt :: cfg_attr (all () , verifier :: inline)"));
                prop_assert!(s16_plain.contains("pub const fn"));
                prop_assert!(s16_plain.contains("default unsafe impl"));
                let needle_where = "where U : Copy = [u8 ; { 7 }] ;";
                prop_assert!(s16_plain.contains(needle_where));
                for bad_s16 in [
                    quote! { spec fn #fn_name() -> bool requires true, impl #ty_name { fn s() {} } },
                    quote! { spec fn #fn_name() -> Option<bool> impl #ty_name { fn s() {} } },
                    quote! { spec fn #fn_name() -> #bound {} },
                    format!("spec fn {fn_name}() requires true, static X: u8 = {bound};")
                        .parse()
                        .unwrap(),
                    quote! { spec fn #fn_name() requires true },
                    quote! { fn #fn_name() #fwd_expr },
                    quote! { #vis spec const BAD: int = #bound, const SAVED: u8 = 6; },
                    quote! { #vis spec const BAD: for #ty = #bound; },
                    quote! { #vis spec const BAD: Option<#ty = #bound; },
                    quote! { #vis spec const BAD: fn #bound = #bound; },
                    quote! { #vis spec const BAD: fn { #bound } = #bound; },
                    quote! { #vis spec const BAD: fn(#ty) -> #bound = #bound; },
                    quote! { #vis spec const BAD: <#ty as Copy> #bound = #bound; },
                    quote! { #vis spec const BAD: <#ty = #bound; },
                    quote! { #vis spec const BAD: spec_fn = #bound; },
                    quote! { #vis spec const BAD: impl Fn(int) -> #bound = #bound; },
                    quote! { #vis spec const BAD: dyn Copy + #bound = #bound; },
                    quote! { #vis spec const BAD: *#bound = #bound; },
                    quote! { #vis broadcast group #bound; },
                    quote! { #vis broadcast group bad #bound; },
                    quote! { #vis broadcast group bad (#ty); },
                    quote! { impl #ty_name { type #bound; } },
                    quote! { impl #ty_name { type T<1> where U: Copy = u8; } },
                    quote! { impl #ty_name { type T where U: Copy u8; } },
                    quote! { impl #ty_name { type T where U: Copy = ; } },
                    quote! { impl #ty_name { type T where U: Copy = u8 } },
                    quote! { #vis const C: u64 ensures C == #bound; },
                ] {
                    prop_assert!(expand(&bad_s16).is_err());
                }

                // S16-B2: loop clauses, proof erasure, receivers, match scrutinees.
                let s16_b2 = quote! {
                    const SEVEN: u64 = { proof { assert(true); }; #bound };
                    fn #fn_name(b: bool, c: bool, p: proof, cfg: Config) -> u64 {
                        proof { assert(true); };
                        proof { assert(true); } #[allow(unused)] let _ = 1;
                        'blk: { proof {} }
                        if b { proof {} } else if { true } { proof {} } else if ;
                        if b { proof {} } else foo;
                        let mut n = 0usize;
                        for i in 0.. invariant (i <= 3), { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant { i <= 3 }, { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant { i <= 3 } { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant !(i > 3), { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant !b, { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant { if i == 3 { break; } n += 1; }
                        for i in 0.. invariant true;
                        for i in +.. invariant true { n += 1; }
                        for i in a+.invariant { n += 1; }
                        for i in a.+invariant { n += 1; }
                        for _ in (0..1);
                        for _ in 0..2 invariant true, { n += 1; } invariant! { n } { n += 10; }
                        for _ in 0..2 invariant true, { n += 1; } foo { n += 10; }
                        for _ in 0..2 invariant true, { n += 1; } foo + { n += 10; }
                        for _ in 0..2 invariant helper!(1) && true { n += 1; }
                        for _ in 0..2 invariant n <= 2 as Id<usize> { n += 1; } { n += 10; }
                        while n < 2 invariant cfg.matches && cfg.is && cfg.forall && cfg.exists && cfg.choose { n += 1; } { n += 10; }
                        loop invariant Foo::<Option<fn(u8) -> u8>>::ok(n) && a != <T as X>::v && a :+ <T as X>::v { n += 1; break; } { n += 10; }
                        for _ in 0..2 invariant n as ;
                        for _ in 0..2 invariant Foo::<u8 ;
                        match b {
                            true => { proof {} }.touch(),
                            false => (),
                        }
                        let _ = if c { proof {} } else if { true } { proof {} } else { proof {} };
                        let _ = if c { proof {} } else if ;
                        let out = loop {
                            if b { break #bound }
                            proof {}
                        };
                        let _ = while b { proof {} break; };
                        let _ = for _ in 0..1 { proof {} };
                        let _ = (loop { proof {} break 1u8; });
                        match true {
                            true => { proof {} },
                            false => { proof {} },
                        };
                    }
                    fn guarded_patterns() {
                        let _ = match Result::<proof, ()>::Ok(p).unwrap() {
                            proof {} if c => 1,
                            _ => 0,
                        };
                        let _ = match id! { p } {
                            proof {} if c => 1,
                            _ => 0,
                        };
                        let _ = match f as fn(u8) -> u8 {
                            _ => 0,
                        };
                        out
                    }
                };
                let b2_out = expand(&s16_b2).unwrap().to_string();
                let (b2_plain, _) =
                    b2_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let needle_touch = "true => { } . touch ()";
                let needle_post_mac =
                    "for _ in 0 .. 2 { n += 1 ; } invariant ! { n } { n += 10 ; }";
                let needle_match_semi =
                    "match true { true => { } , false => { } , } ;";
                let needle_gen_match =
                    "Result :: < proof , () > :: Ok (p) . unwrap () { proof { } if c => 1";
                prop_assert!(!b2_plain.contains("assert (true)"));
                prop_assert!(b2_plain.contains(needle_touch));
                prop_assert!(b2_plain.contains(needle_post_mac));
                prop_assert!(b2_plain.contains(needle_match_semi));
                prop_assert!(b2_plain.contains(needle_gen_match));

                // S16-D1: bounded clause endpoints, adjacent blocks, trailing comma, bare
                // keyword operands, explicit unit proofs, no-else if, compound scrutinees,
                // and nonempty/unterminated proof blocks in type-level constants.
                let s16_d1 = quote! {
                    pub enum #ty_name {
                        Ready = { proof { assert(true); } #bound },
                        Empty = { proof {} #bound },
                    }
                    pub struct TupleD1([u8; { proof { assert(true); } #bound }]);
                    impl HasAssoc for TupleD1 {
                        type Out = [u8; { proof { assert(true); } #bound }];
                    }
                    fn #fn_name(invariant: Bounds, matches: bool, b: bool, c: bool, p: proof) -> usize {
                        let mut n = 0usize;
                        let mut slot = ();
                        let dst = &mut slot;
                        for i in 0..invariant.upper { n += i; }
                        for i in 0..invariant(2) { n += i; }
                        for i in 0..invariant { n += i; } { n += 10; }
                        for _ in 0..2 invariant true, { n += 1; } *dst = loop { n += 10; break; };
                        for _ in 0..2 invariant true, { n += 1; } || loop { n += 10; break; };
                        for _ in 0..2 invariant matches { n += 1; } if true { n += 10; }
                        while n < 2 invariant forall|k: int| k >= 0 { n += 1; }
                        let () = { proof {} };
                        let _: () = { proof {} };
                        let f = || -> () { proof {} };
                        match b { true => match b { true => { proof {} }, false => {} }, false => {} }
                        if b { proof {} };
                        unit(if b { proof {} });
                        let _ = match if c { p } else { p } { proof {} if c => 1, _ => 0 };
                        n
                    }
                };
                let d1_out = expand(&s16_d1).unwrap().to_string();
                let (d1_plain, _) =
                    d1_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let needle_field_iter = "for i in 0 .. invariant . upper { n += i ; }";
                let needle_call_iter = "for i in 0 .. invariant (2) { n += i ; }";
                let needle_adj_block = "for i in 0 .. invariant { n += i ; } { n += 10 ; }";
                let needle_unit_let = "let () = { } ;";
                let needle_if_semi = "if b { } ;";
                let needle_cond_match = "if c { p } else { p } { proof { } if c => 1";
                prop_assert!(!d1_plain.contains("assert (true)"));
                prop_assert!(d1_plain.contains(needle_field_iter));
                prop_assert!(d1_plain.contains(needle_call_iter));
                prop_assert!(d1_plain.contains(needle_adj_block));
                prop_assert!(d1_plain.contains(needle_unit_let));
                prop_assert!(d1_plain.contains(needle_if_semi));
                prop_assert!(d1_plain.contains(needle_cond_match));

                // S16-D2: forwarded spec types, macro spec types, path keywords, modifier consts
                // and calls, and `<` before missing terminator.
                let fwd_pair = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!((u8, u8)),
                ));
                let s16_d2 = quote! {
                    spec fn #fn_name(x: #fwd_pair) -> #fwd_pair { x }
                    spec fn mac_t() -> byte!() { 1 }
                    impl #ty_name {
                        spec fn me() -> Self { Self }
                        spec fn r(x: &&Self) -> &super::Alias { x }
                    }
                    const open: u8 = 1;
                    const closed: u8 = 2;
                    spec const C_OPEN: int = open() + s.open + const { 1 };
                    const SAVED: u8 = #bound as u8;
                };
                let d2_out = expand(&s16_d2).unwrap().to_string();
                let (d2_plain, _) =
                    d2_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                prop_assert!(d2_plain.contains("const open : u8 = 1 ;"));
                prop_assert!(d2_plain.contains("const SAVED : u8 ="));
                prop_assert!(
                    expand(&quote!(spec const BAD: bool = 1 < 2, const SAVED: u8 = #bound as u8;))
                        .is_err()
                );

                // S16-E2: turbofish spec types, `union` operands, ghost const macro/comma
                // terminators, unit loop tails, nested proofs in parens, array/paren proof tails,
                // and explicit unit conditionals/parens/returns.
                let fwd_turbo = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(Option::<u8>),
                ));
                let fwd_unit = proc_macro2::TokenTree::Group(proc_macro2::Group::new(
                    proc_macro2::Delimiter::None,
                    quote!(()),
                ));
                let s16_e2 = quote! {
                    spec fn #fn_name(x: #fwd_turbo) -> core::option::Option::<Vec::<u8>>::Item { 0 }
                    spec const TURBO_C: Option::<u8> = None;
                    struct HasUnion { union: bool }
                    fn union_ok(union: bool, x: HasUnion) -> (v: bool)
                        requires union && x.union
                        ensures { true }
                    {
                        union && x.union
                    }
                    spec fn spec_u(union: bool) -> bool recommends union decreases 1 { union }
                    spec const union: Option<u8> = Some(1u8);
                    spec const U_IS: bool = union is Some && (union == None) && m::union;
                    impl #ty_name {
                        spec const T1: bool = 1 < #bound;
                        emit!();
                        spec const T2: bool = yes!();
                        emit!();
                        spec const T3: bool = 1 + yes!();
                        spec const T4: bool = return yes!();
                        spec const T5: bool = Foo::<Option<fn(u8) -> u8>, u16>::bar();
                        spec const T6: bool = forall|a: int, b: int| a == b;
                        spec const T7: bool = x | y == 0 && a || b;
                        spec const T7_CAST: u8 = x as byte!();
                        spec const T8: bool = Foo::bar(1);
                        spec const T9: bool = a Foo::0;
                    }
                    struct ArrParen([u8; { proof {} (7) }]);
                    struct ArrIdx([u8; { proof {} [7usize][0] }]);
                    fn tails(b: bool, p: proof) -> u8 {
                        let _ = { proof {} (7usize) };
                        let _ = { proof {} [7usize][0] };
                        let _ = { proof {} [7usize, 8usize] };
                        let _ = { proof {} [7usize; 2] };
                        let _ = { proof {} [] };
                        let _ = { r#proof {} [1usize] };
                        let _ = { proof {} [0usize]() };
                        let mut n = 0usize;
                        for _ in 0usize..2 invariant true, { n += 1; () }
                        [n] = { [n + 10] };
                        for _ in 0usize..2 invariant true, { n += 1; (()) }
                        [n] = { [n + 10] };
                        for _ in 0usize..2 invariant true, { #fwd_unit }
                        [n] = { [n + 10] };
                        for _ in 0usize..2 invariant true, { unit_fn() }
                        [n] = { [n + 10] };
                        for _ in 0usize..2 invariant true, { a }[0] == 1 { n += 1; }
                        let invariant = 1usize;
                        for _ in 0usize..invariant { () }
                        && for _ in 0usize..0 { return 1; };
                        for _ in it: 0usize..invariant { () }
                        && for _ in 0usize..0 { return 1; };
                        for _ in 0usize..invariant { unit_fn() }
                        && for _ in 0usize..0 { return 1; };
                        for _ in 0usize..invariant { if b {} }
                        && { return 1; };
                        for _ in 0usize..invariant { { () } }
                        && { return 1; };
                        for _ in 0usize..invariant { if b { () } else { () } }
                        && { return 1; };
                        for _ in 0usize..invariant { if b { return 1; } else { true } } && b {
                            n += 1;
                        }
                        for _ in 0usize..invariant { if b { true } else { false } } && b {
                            n += 1;
                        }
                        for _ in 0usize.. invariant { b } && b { n += 1; }
                        if ({ proof { assert(true); } b }) { proof {} };
                        while ({ proof { assert(true); } b }) invariant true { break; }
                    }
                    fn guarded_scrutinees(b: bool, p: proof) {
                        let _ = match id({ proof { assert(true); } p }) { proof {} if b => 1, _ => 0 };
                        let _ = match ({ proof { assert(true); } p }) { proof {} if b => 1, _ => 0 };
                        let _ = match if id_b({ proof { assert(true); } b }) { p } else { p } {
                            proof {} if b => 1,
                            _ => 0,
                        };
                        let () = if b { proof {} } else {};
                        let () = if b {} else { proof {} };
                        let _: (()) = if b { proof {} } else {};
                        let () = match b { true => if b { proof {} } else {}, false => {} };
                        let () = ({ proof {} });
                        let () = (({ proof {} }));
                        let () = (if b { proof {} } else {});
                        let () = (match b { true => { proof {} }, false => {} });
                        let f = || -> (()) { proof {} };
                        f();
                        let () = if match b { true => true, false => false } { proof {} } else {};
                        if b { touch(); }
                        if b { proof {} } else {}
                        let () = { proof {} }.touch();
                        let () = ({ proof {} }.touch());
                        let () = (if b { proof {} } else {}).touch();
                        let _ = ({ proof {} });
                        let _: ((), ()) = ((), ());
                        let _g = || -> (proof) { proof {} };
                        let _ = match b {
                            true => if b { proof {} } else { proof {} },
                            false => r#proof {},
                        };
                        if b { proof {} } else {} (7usize);
                        { proof {} } (7usize);
                        if b { proof {} } else {} [7usize][0];
                        let _ = { if b { proof {} } else {} !b };
                        let _ = if b { 1u8 } else { 2u8 } != 3u8;
                        match (0u8, 0u8) {
                            (0, 0) => if b { proof {} } else {}
                            (1, _) => {}
                            _ => {}
                        }
                        let _ = n;
                        #bound as u8
                    }
                };
                let e2_out = expand(&s16_e2).unwrap().to_string();
                let (e2_plain, _) =
                    e2_out.split_once(":: verin :: __verin_if_verus !").unwrap();
                let needle_union = "fn union_ok (union : bool , x : HasUnion) -> bool";
                let needle_arr_p = "struct ArrParen ([u8 ; { (7) }] ,) ;";
                let needle_arr_i = "struct ArrIdx ([u8 ; { [7usize] [0] }] ,) ;";
                let needle_keep_idx = "let _ = { r#proof { } [1usize] } ;";
                let needle_loop_assign =
                    "for _ in 0usize .. 2 { n += 1 ; () } [n] = { [n + 10] } ;";
                let needle_loop_and =
                    "for _ in 0usize .. invariant { () } && for _ in 0usize .. 0 { return 1 ; } ;";
                let needle_if_paren = "if ({ b }) { } ;";
                let needle_guard_call = "match id ({ p }) { proof { } if b => 1 , _ => 0 } ;";
                let needle_unit_if = "let () = if b { } else { } ;";
                let needle_unit_parens = "let () = ({ }) ;";
                let needle_unit_ret = "let f = || -> (()) { } ;";
                let needle_touch_keep = "let () = { } . touch () ;";
                let needle_paren_keep = "let _ = ({ }) ;";
                let needle_if_paren_stmt = "if b { } else { } (7usize) ;";
                let needle_blk_paren_stmt = "{ } (7usize) ;";
                let needle_if_idx_stmt = "if b { } else { } [7usize] [0] ;";
                let needle_if_not_stmt = "let _ = { if b { } else { } ! b } ;";
                let needle_loop_if =
                    "for _ in 0usize .. invariant { if b { } } && { return 1 ; } ;";
                let needle_loop_blk =
                    "for _ in 0usize .. invariant { { () } } && { return 1 ; } ;";
                prop_assert!(!e2_plain.contains("assert (true)"));
                prop_assert!(e2_plain.contains(needle_union));
                prop_assert!(e2_plain.contains(needle_arr_p));
                prop_assert!(e2_plain.contains(needle_arr_i));
                prop_assert!(e2_plain.contains(needle_keep_idx));
                prop_assert!(e2_plain.contains(needle_loop_assign));
                prop_assert!(e2_plain.contains(needle_loop_and));
                prop_assert!(e2_plain.contains(needle_if_paren));
                prop_assert!(e2_plain.contains(needle_guard_call));
                prop_assert!(e2_plain.contains(needle_unit_if));
                prop_assert!(e2_plain.contains(needle_unit_parens));
                prop_assert!(e2_plain.contains(needle_unit_ret));
                prop_assert!(e2_plain.contains(needle_touch_keep));
                prop_assert!(e2_plain.contains(needle_paren_keep));
                prop_assert!(e2_plain.contains(needle_if_paren_stmt));
                prop_assert!(e2_plain.contains(needle_blk_paren_stmt));
                prop_assert!(e2_plain.contains(needle_if_idx_stmt));
                prop_assert!(e2_plain.contains(needle_if_not_stmt));
                prop_assert!(e2_plain.contains(needle_loop_if));
                prop_assert!(e2_plain.contains(needle_loop_blk));
                for bad_e2 in [
                    quote! { impl #ty_name { spec const TEST: bool = 1 < #bound emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = 1 < #bound, emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = true emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = (1 < #bound) emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = 1 < #bound m::emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = xs@ emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = xs? emit!(); } },
                    quote! { impl #ty_name { spec const TEST: bool = x | y, emit!(); } },
                    quote! { spec const BAD: bool = true union Foo { a: u8 } },
                    quote! { spec const BAD: bool = true union Foo<T> { a: T } },
                    quote! { spec const BAD: bool = true union Foo where T: Copy { a: T } },
                    quote! { fn #fn_name(x: bool) requires x union Foo { a: u8 } },
                    quote! { spec fn #fn_name() -> Option::<u8 { None } },
                    quote! { type BadSpecFn = spec_fn(int) -> ; },
                ] {
                    prop_assert!(expand(&bad_e2).is_err());
                }
            }
        }
    }
}
