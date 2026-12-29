//! Shared literal-suffix, `where`-clause, and conditional-attribute validators
//! used across `#[verin::domain]`, `#[verin::model]`, and `#[verin::closed_set]`.

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use syn::spanned::Spanned;

/// Unwrap transparent `syn::Expr::Group` layers produced by forwarded
/// `macro_rules!` `$x:literal` or `$x:expr` fragments before inspecting literal
/// or unary-negation DSL bounds, leaving inner expressions and macro calls
/// untouched.
pub fn peel_expr_group(mut expr: &syn::Expr) -> &syn::Expr {
    while let syn::Expr::Group(group) = expr {
        expr = &group.expr;
    }
    expr
}

/// Find the first attribute attached to a literal, its unary sign, or an
/// enclosing transparent `Expr::Group`.
fn literal_attr(expr: &syn::Expr) -> Option<&syn::Attribute> {
    let (attrs, inner) = match expr {
        syn::Expr::Group(group) => (&group.attrs, Some(&group.expr)),
        syn::Expr::Unary(unary) => (&unary.attrs, Some(&unary.expr)),
        syn::Expr::Lit(lit) => (&lit.attrs, None),
        _ => return None,
    };
    attrs.first().or_else(|| literal_attr(inner?))
}

fn reject_attr(attr: Option<&syn::Attribute>) -> syn::Result<()> {
    attr.map_or(Ok(()), |attr| {
        Err(syn::Error::new(attr.span(), "attributes are not supported on a literal"))
    })
}

/// Reject attributes placed on a literal option where the macro only extracts
/// the literal value (so `#[cfg(...)]` would otherwise be silently dropped).
///
/// # Errors
///
/// Returns a [`syn::Error`] pointing at the first attribute.
pub fn reject_literal_attrs(expr: &syn::Expr) -> syn::Result<()> {
    reject_attr(literal_attr(expr))
}

/// Reject attributes placed on either literal endpoint of a range expression.
///
/// # Errors
///
/// Returns a [`syn::Error`] pointing at the first attribute.
pub fn reject_range_attrs(range: &syn::ExprRange) -> syn::Result<()> {
    let ends = [&range.start, &range.end];
    reject_attr(ends.into_iter().flatten().find_map(|end| literal_attr(end)))
}

/// Unwrap only outermost `Delimiter::None` groups wrapping an entire token
/// stream (such as a forwarded `$p:path` argument inside `distinct_by($p)`),
/// preserving all inner groups, expression precedence, and nested macro
/// invocations verbatim.
pub fn peel_outer_none_groups(mut tokens: TokenStream) -> TokenStream {
    loop {
        let mut iter = tokens.clone().into_iter();
        match (iter.next(), iter.next()) {
            (Some(TokenTree::Group(group)), None) if group.delimiter() == Delimiter::None => {
                tokens = group.stream();
            }
            _ => return tokens,
        }
    }
}

/// Drain all remaining tokens from a [`syn::parse::ParseStream`] without
/// introducing a fallible error branch.
pub fn drain_tokens(input: syn::parse::ParseStream<'_>) -> TokenStream {
    let mut out = TokenStream::new();
    while let Ok(tt) = input.parse::<TokenTree>() {
        out.extend(core::iter::once(tt));
    }
    out
}

pub(crate) fn is_macro_rules_def_head(
    prev: Option<&TokenTree>,
    id: &syn::Ident,
    bang: &proc_macro2::Punct,
    group: &Group,
) -> bool {
    let preceded_by_quote = matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '\'');
    !preceded_by_quote
        && id == "macro_rules"
        && bang.as_char() == '!'
        && group.delimiter() != Delimiter::None
}

pub(crate) fn is_macro_invocation_head(
    prev: Option<&TokenTree>,
    id: &syn::Ident,
    bang: &proc_macro2::Punct,
    group: &Group,
) -> bool {
    let preceded_by_quote = matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '\'');
    !preceded_by_quote
        && bang.as_char() == '!'
        && group.delimiter() != Delimiter::None
        && !matches!(
            id.to_string().as_str(),
            "if" | "else"
                | "while"
                | "match"
                | "return"
                | "break"
                | "in"
                | "yield"
                | "let"
                | "for"
                | "loop"
                | "const"
                | "static"
                | "async"
                | "unsafe"
                | "move"
                | "ref"
                | "mut"
                | "as"
                | "where"
                | "dyn"
                | "impl"
                | "fn"
                | "pub"
                | "use"
                | "mod"
                | "type"
                | "struct"
                | "enum"
                | "trait"
                | "extern"
        )
}

/// Return `true` when `inner` is a compound expression that needs explicit
/// parentheses to preserve precedence before `following`. Negative literals
/// (such as a forwarded `$lo:literal` expanding to `-1`) are left
/// unparenthesized so range patterns like `$lo..=5` stay valid, except before
/// `.` method/field access (`$n.abs()`) or `as` casts (`$n as u8`).
pub(crate) fn none_group_needs_parens(inner: &TokenStream, following: &[TokenTree]) -> bool {
    let Ok(expr) = syn::parse2::<syn::Expr>(inner.clone()) else {
        return false;
    };
    if is_negated_literal(&expr) {
        return needs_parens_for_negated_literal(following);
    }
    is_compound(&expr)
}

fn is_negated_literal(expr: &syn::Expr) -> bool {
    matches!(
        peel_expr_group(expr),
        syn::Expr::Unary(u)
            if matches!(u.op, syn::UnOp::Neg(_))
                && matches!(peel_expr_group(&u.expr), syn::Expr::Lit(_))
    )
}

fn needs_parens_for_negated_literal(following: &[TokenTree]) -> bool {
    match following {
        [TokenTree::Punct(p), TokenTree::Ident(_), ..] if p.as_char() == '.' => true,
        [TokenTree::Ident(id), ..] if id == "as" => true,
        _ => false,
    }
}

/// Return `true` when an adjacent operator could bind tighter than `expr`.
fn is_compound(expr: &syn::Expr) -> bool {
    !matches!(
        peel_expr_group(expr),
        syn::Expr::Path(_)
            | syn::Expr::Lit(_)
            | syn::Expr::Paren(_)
            | syn::Expr::Tuple(_)
            | syn::Expr::Array(_)
            | syn::Expr::Block(_)
            | syn::Expr::If(_)
            | syn::Expr::Match(_)
            | syn::Expr::While(_)
            | syn::Expr::ForLoop(_)
            | syn::Expr::Loop(_)
            | syn::Expr::Unsafe(_)
            | syn::Expr::Const(_)
            | syn::Expr::Async(_)
            | syn::Expr::TryBlock(_)
            | syn::Expr::Macro(_)
            | syn::Expr::Let(_)
    )
}

/// Parenthesize compound expressions wrapped in invisible `Delimiter::None`
/// groups (such as a `macro_rules!` `$n:expr` expanding to `1 + 1`) so
/// re-emitted items preserve operand grouping without touching types or
/// attributes that happen to parse as expressions.
pub struct ForwardedOperands;

impl syn::visit_mut::VisitMut for ForwardedOperands {
    fn visit_expr_mut(&mut self, expr: &mut syn::Expr) {
        syn::visit_mut::visit_expr_mut(self, expr);
        if let syn::Expr::Group(group) = expr
            && is_compound(&group.expr)
        {
            *expr = syn::Expr::Paren(syn::ExprParen {
                attrs: group.attrs.clone(),
                paren_token: syn::token::Paren(group.group_token.span),
                expr: group.expr.clone(),
            });
        }
    }
}

/// Return `(consumed_len, is_inner, bracket_group)` if `items[i..]` starts an
/// outer (`#[...]`) or inner (`#![...]`) attribute.
fn attr_prefix(items: &[TokenTree], i: usize) -> Option<(usize, bool, &Group)> {
    let TokenTree::Punct(hash) = &items[i] else {
        return None;
    };
    if hash.as_char() != '#' {
        return None;
    }
    match (items.get(i + 1), items.get(i + 2)) {
        (Some(TokenTree::Group(g)), _) if g.delimiter() == Delimiter::Bracket => {
            Some((2, false, g))
        }
        (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g)))
            if bang.as_char() == '!' && g.delimiter() == Delimiter::Bracket =>
        {
            Some((3, true, g))
        }
        _ => None,
    }
}

/// Convert non-macro `Delimiter::None` groups that wrap compound Rust
/// expressions (such as a forwarded `$limit:expr` expanding to `1 + 1`) into
/// explicit `(...)` parentheses so operator precedence (`$limit * 2` =>
/// `(1 + 1) * 2`) survives `proc_macro` round-tripping, while leaving macro
/// invocation payloads (`select!($limit)`), non-trigger attributes (`#[$m]`),
/// and atomic/type fragments intact.
pub fn preserve_expr_none_groups(tokens: TokenStream) -> TokenStream {
    let items: Vec<TokenTree> = tokens.into_iter().collect();
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0;
    while i < items.len() {
        let prev = i.checked_sub(1).and_then(|p| items.get(p));
        if let Some((len, is_inner, group)) = attr_prefix(&items, i) {
            let mut inner_iter = group.stream().into_iter();
            if is_inner
                && let Some(TokenTree::Ident(id)) = inner_iter.next()
                && id == "trigger"
            {
                let mut body = TokenStream::from(TokenTree::Ident(id));
                body.extend(preserve_expr_none_groups(inner_iter.collect()));
                let mut ng = Group::new(Delimiter::Bracket, body);
                ng.set_span(group.span());
                out.extend_from_slice(&items[i..i + 2]);
                out.push(TokenTree::Group(ng));
            } else {
                out.extend_from_slice(&items[i..i + len]);
            }
            i += len;
            continue;
        }
        if matches!(
            (items.get(i), items.get(i + 1), items.get(i + 2), items.get(i + 3)),
            (
                Some(TokenTree::Ident(id)),
                Some(TokenTree::Punct(bang)),
                Some(TokenTree::Ident(_)),
                Some(TokenTree::Group(g)),
            ) if is_macro_rules_def_head(prev, id, bang, g)
        ) {
            out.extend_from_slice(&items[i..i + 4]);
            i += 4;
            continue;
        }
        if matches!(
            (items.get(i), items.get(i + 1), items.get(i + 2)),
            (Some(TokenTree::Ident(id)), Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g)))
                if is_macro_invocation_head(prev, id, bang, g)
        ) {
            out.extend_from_slice(&items[i..i + 3]);
            i += 3;
            continue;
        }
        match &items[i] {
            TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                let inner = preserve_expr_none_groups(g.stream());
                let delim = if none_group_needs_parens(&inner, &items[i + 1..]) {
                    Delimiter::Parenthesis
                } else {
                    Delimiter::None
                };
                let mut ng = Group::new(delim, inner);
                ng.set_span(g.span());
                out.push(TokenTree::Group(ng));
            }
            TokenTree::Group(g) => {
                let mut ng = Group::new(g.delimiter(), preserve_expr_none_groups(g.stream()));
                ng.set_span(g.span());
                out.push(TokenTree::Group(ng));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

/// Unwrap transparent `syn::Type::Group` layers produced by forwarded
/// `macro_rules!` `$t:ty` fragments before classifying carrier types.
pub fn peel_type_group(mut ty: &syn::Type) -> &syn::Type {
    while let syn::Type::Group(group) = ty {
        ty = &group.elem;
    }
    ty
}

/// Unwrap both transparent `syn::Type::Group` and parenthesized `syn::Type::Paren`
/// wrappers around a type before classifying primitives or widening targets.
pub fn peel_type_wrappers(mut ty: &syn::Type) -> &syn::Type {
    loop {
        match ty {
            syn::Type::Group(group) => ty = &group.elem,
            syn::Type::Paren(paren) => ty = &paren.elem,
            _ => return ty,
        }
    }
}

/// Canonical structural key for a type after peeling outer
/// transparent/parenthesized wrappers and normalizing non-macro `r#`
/// raw-identifier prefixes (except on keywords, where `r#true` names an
/// identifier distinct from `true`) so equivalent spellings (`Wide`, `(Wide)`,
/// `r#Wide`, forwarded `Wide`) compare equal, while preserving token
/// boundaries, punctuation spacing (`=>` vs `= >`), literal vs identifier
/// distinctions (`1u8` vs `1 u8`), and raw/none-group tokens inside macro
/// arguments (`pick!(r#ab)` vs `pick!(ab)`).
pub fn canonical_type_key(ty: &syn::Type) -> String {
    fn write_group(g: &Group, in_macro_args: bool, out: &mut String) {
        match g.delimiter() {
            Delimiter::None if !in_macro_args => write_tokens(g.stream(), false, out),
            Delimiter::None => {
                out.push_str("G:N{");
                write_tokens(g.stream(), true, out);
                out.push_str("}|");
            }
            Delimiter::Parenthesis => {
                out.push_str("G:(");
                write_tokens(g.stream(), in_macro_args, out);
                out.push_str(")|");
            }
            Delimiter::Bracket => {
                out.push_str("G:[");
                write_tokens(g.stream(), in_macro_args, out);
                out.push_str("]|");
            }
            Delimiter::Brace => {
                out.push_str("G:{");
                write_tokens(g.stream(), in_macro_args, out);
                out.push_str("}|");
            }
        }
    }

    fn write_tokens(tokens: TokenStream, in_macro_args: bool, out: &mut String) {
        let items: Vec<TokenTree> = tokens.into_iter().collect();
        let mut i = 0;
        while i < items.len() {
            let prev = i.checked_sub(1).and_then(|p| items.get(p));
            if !in_macro_args {
                if let (
                    Some(TokenTree::Ident(id)),
                    Some(TokenTree::Punct(bang)),
                    Some(TokenTree::Ident(mac_name)),
                    Some(TokenTree::Group(g)),
                ) = (items.get(i), items.get(i + 1), items.get(i + 2), items.get(i + 3))
                    && is_macro_rules_def_head(prev, id, bang, g)
                {
                    out.push_str("I:macro_rules|M:|I:");
                    out.push_str(&crate::unraw_ident(mac_name));
                    out.push('|');
                    write_group(g, true, out);
                    i += 4;
                    continue;
                }
                if let (
                    Some(TokenTree::Ident(id)),
                    Some(TokenTree::Punct(bang)),
                    Some(TokenTree::Group(g)),
                ) = (items.get(i), items.get(i + 1), items.get(i + 2))
                    && is_macro_invocation_head(prev, id, bang, g)
                {
                    out.push_str("I:");
                    out.push_str(&crate::unraw_ident(id));
                    out.push_str("|M:|");
                    write_group(g, true, out);
                    i += 3;
                    continue;
                }
            }
            match &items[i] {
                TokenTree::Group(g) => write_group(g, in_macro_args, out),
                TokenTree::Ident(id) => {
                    out.push_str("I:");
                    let written = id.to_string();
                    // Keep `r#` on keywords so e.g. `r#true` stays distinct from `true`.
                    let plain = written.strip_prefix("r#").filter(|plain| {
                        !in_macro_args && syn::parse_str::<syn::Ident>(plain).is_ok()
                    });
                    out.push_str(plain.unwrap_or(&written));
                    out.push('|');
                }
                TokenTree::Punct(p) => {
                    out.push_str("P:");
                    out.push(p.as_char());
                    out.push(':');
                    out.push(if p.spacing() == proc_macro2::Spacing::Joint { 'j' } else { 'a' });
                    out.push('|');
                }
                TokenTree::Literal(lit) => {
                    out.push_str("L:");
                    out.push_str(&lit.to_string());
                    out.push('|');
                }
            }
            i += 1;
        }
    }

    let peeled = peel_type_wrappers(ty);
    let mut out = String::new();
    write_tokens(quote::quote!(#peeled), false, &mut out);
    out
}

/// Extract the nested attribute list from `cfg_attr(condition, attr1, attr2, ...)`
/// tokens, skipping any condition predicate (including boolean literals such as
/// `true` / `false` that do not parse as `syn::Meta`).
pub fn parse_cfg_attr_metas(tokens: TokenStream) -> Vec<syn::Meta> {
    let mut iter = tokens.into_iter();
    for tt in &mut iter {
        if matches!(tt, TokenTree::Punct(ref p) if p.as_char() == ',') {
            break;
        }
    }
    let rest: TokenStream = iter.collect();
    let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
    syn::parse::Parser::parse2(parser, rest).map_or_default(|items| items.into_iter().collect())
}

/// Create a hygiene-isolated (`Span::mixed_site()`) identifier for internal
/// macro parameters, locals, and helper items so caller constants, types, and
/// callbacks cannot collide with or be shadowed by generated bindings.
pub fn hygienic_ident(name: &str) -> syn::Ident {
    syn::Ident::new(name, Span::mixed_site())
}

/// Allocate a hygiene-isolated (`Span::mixed_site()`) identifier starting from
/// `base` that avoids every name in `reserved`.
pub(crate) fn fresh_hygienic_ident(
    base: &str,
    reserved: &std::collections::BTreeSet<String>,
) -> syn::Ident {
    let mut candidate = base.to_owned();
    while reserved.contains(&candidate) {
        candidate.push('_');
    }
    hygienic_ident(&candidate)
}

/// Emit dummy local `fn` declarations shadowing every identifier in `idents`
/// inside a generated `const _: () = { ... };` block so caller `const` items
/// with the same name can never turn generated parameters or `let` bindings
/// into refutable constant patterns (`E0005`), marking each mask used without
/// emitting `#[allow(dead_code, non_snake_case)]` lint overrides.
pub(crate) fn emit_local_masks(idents: &[&syn::Ident]) -> TokenStream {
    if idents.is_empty() {
        return TokenStream::new();
    }
    quote::quote! {
        #(
            fn #idents() {}
        )*
        const _: () = {
            #( let _ = #idents as fn(); )*
        };
    }
}

/// Collect all identifier names from `generics` including its `where` clause
/// (which `quote!(#generics)` omits).
pub(crate) fn collect_generics_idents(
    generics: &syn::Generics,
    out: &mut std::collections::BTreeSet<String>,
) {
    crate::verus_emit::collect_token_idents(quote::quote!(#generics), out);
    if let Some(wc) = &generics.where_clause {
        crate::verus_emit::collect_token_idents(quote::quote!(#wc), out);
    }
}

/// Collect all lifetime names (without leading `'`) appearing anywhere inside
/// `tokens`, recursively descending into delimiter groups.
pub(crate) fn collect_lifetime_idents(
    tokens: TokenStream,
    out: &mut std::collections::BTreeSet<String>,
) {
    let items: Vec<TokenTree> = tokens.into_iter().collect();
    let mut i = 0;
    while i < items.len() {
        if let (Some(TokenTree::Punct(p)), Some(TokenTree::Ident(id))) =
            (items.get(i), items.get(i + 1))
            && p.as_char() == '\''
        {
            out.insert(crate::unraw_ident(id));
        }
        if let TokenTree::Group(g) = &items[i] {
            collect_lifetime_idents(g.stream(), out);
        }
        i += 1;
    }
}

/// Allocate a fresh lifetime starting from `base` (e.g. `"de"` -> `'de`, `'de_`, ...)
/// that avoids every lifetime name in `used`.
pub(crate) fn fresh_lifetime(
    base: &str,
    used: &std::collections::BTreeSet<String>,
) -> syn::Lifetime {
    let mut candidate = base.to_owned();
    while used.contains(&candidate) {
        candidate.push('_');
    }
    syn::Lifetime::new(&format!("'{candidate}"), Span::mixed_site())
}

/// A binding that no constant of the caller can turn into a pattern, for use
/// beside a caller's type or bound where an unexpanded macro can expand to any
/// identifier.
///
/// The tuple-struct constructor `name` already occupies this value namespace,
/// so the caller cannot also define a constant with the same name; a local
/// mask only needs to shadow the constructor. Two bindings can coexist when
/// their `span`s differ in macro hygiene.
pub(crate) fn owner_binding(name: &syn::Ident, span: Span) -> syn::Ident {
    let mut binding = name.clone();
    binding.set_span(span);
    binding
}

/// Return `true` when `generics` declares a type parameter shadowing `name`
/// (treating raw `r#name` and non-raw `name` as identical).
pub(crate) fn has_type_param(generics: &syn::Generics, name: &syn::Ident) -> bool {
    generics.type_params().any(|p| crate::unraw_ident(&p.ident) == crate::unraw_ident(name))
}

/// When a type parameter has the same name as the domain, emit a type alias
/// `type __VerinDomainOwner<...> = #name<...>;` with fresh bare parameter names
/// (no bounds, no `where` clause) so impl headers can still name the domain.
/// Otherwise return `name` directly so no alias can shadow a caller macro.
pub(crate) fn emit_generic_self_alias(
    name: &syn::Ident,
    generics: &syn::Generics,
    reserved: &std::collections::BTreeSet<String>,
) -> (TokenStream, syn::Ident) {
    if !has_type_param(generics, name) {
        return (TokenStream::new(), name.clone());
    }
    let alias = fresh_hygienic_ident("__VerinDomainOwner", reserved);
    let mut used_lts = std::collections::BTreeSet::new();
    collect_lifetime_idents(quote::quote!(#generics), &mut used_lts);
    let mut alias_params = Vec::with_capacity(generics.params.len());
    let mut alias_args = Vec::with_capacity(generics.params.len());
    for (idx, param) in generics.params.iter().enumerate() {
        match param {
            syn::GenericParam::Lifetime(_) => {
                let lt = fresh_lifetime(&format!("__verin_lt_{idx}"), &used_lts);
                used_lts.insert(crate::unraw_ident(&lt.ident));
                alias_params.push(quote::quote!(#lt));
                alias_args.push(quote::quote!(#lt));
            }
            syn::GenericParam::Type(_) => {
                let tp = fresh_hygienic_ident(&format!("__VerinP{idx}"), reserved);
                alias_params.push(quote::quote!(#tp));
                alias_args.push(quote::quote!(#tp));
            }
            syn::GenericParam::Const(cp) => {
                let cp_id = fresh_hygienic_ident(&format!("__VERIN_C{idx}"), reserved);
                let cp_ty = &cp.ty;
                alias_params.push(quote::quote!(const #cp_id: #cp_ty));
                // Wrap in `{ ... }` so a caller-scope type with this name cannot shadow it.
                alias_args.push(quote::quote!({ #cp_id }));
            }
        }
    }
    let decl = quote::quote! {
        type #alias<#(#alias_params),*> = #name<#(#alias_args),*>;
    };
    (decl, alias)
}

/// Rewrite outer `Self` tokens in `tokens` to `owner` for emission outside the
/// type definition, refusing blocks that shadow `owner` with a local item or
/// import.
///
/// An item behind `#[cfg(...)]` still counts as shadowing because a proc macro
/// cannot know whether the cfg predicate is active.
///
/// # Errors
///
/// Returns a [`syn::Error`] if a block that uses `Self` also declares or
/// imports an item named `owner`.
pub fn name_owner(tokens: TokenStream, owner: &syn::Ident) -> syn::Result<TokenStream> {
    checked_owner(tokens, owner, true)
}

// Model fields and callbacks can wrap blocks with a local type alias before
// imports take effect, preserving `Self` alongside imported names.
pub(crate) fn model_owner(tokens: TokenStream, owner: &syn::Ident) -> syn::Result<TokenStream> {
    checked_owner(tokens, owner, false)
}

enum HiddenOwner {
    Named(syn::Ident),
    Glob(Span),
}

fn checked_owner(
    tokens: TokenStream,
    owner: &syn::Ident,
    reject_imports: bool,
) -> syn::Result<TokenStream> {
    let written = tokens.to_string();
    let resolved = replace_self_tokens(tokens.clone(), owner);
    let hidden = declared_in_block(tokens.clone(), &resolved, owner, false, None, reject_imports)
        .filter(|_| resolved.to_string() != written);
    if let Some(hidden) = hidden {
        let error = match hidden {
            HiddenOwner::Named(item) => syn::Error::new(
                item.span(),
                format!("`{item}` hides the type of this name, so `Self` cannot be used beside it"),
            ),
            HiddenOwner::Glob(span) => syn::Error::new(
                span,
                format!(
                    "glob import may hide `{owner}`, so `Self` cannot be used beside it; import the needed names explicitly"
                ),
            ),
        };
        Err(error)
    } else if reject_imports {
        Ok(resolved)
    } else {
        Ok(replace_model_self(tokens, owner))
    }
}

/// Find a local or imported item named `owner` (or a glob import when
/// `reject_imports` is set) in a scope where `Self` changed. Inside a `use`
/// group, `group_path` carries the segment before `{...}` so `self` inside the
/// group resolves to that segment.
fn declared_in_block(
    tokens: TokenStream,
    resolved: &TokenStream,
    owner: &syn::Ident,
    in_block: bool,
    group_path: Option<&syn::Ident>,
    reject_imports: bool,
) -> Option<HiddenOwner> {
    let mut declares = false;
    let mut path = group_path.cloned();
    let mut following = tokens.clone().into_iter().skip(1);
    // Replacement preserves token-tree shape; only descend into groups where
    // `Self` changed (or `use` groups). Transparent groups bind in the parent.
    tokens.into_iter().zip(resolved.clone()).find_map(|(token, after)| {
        let next = following.next();
        match (token, after) {
            (TokenTree::Group(group), TokenTree::Group(after)) => {
                if path.is_none()
                    && group.delimiter() != Delimiter::None
                    && group.stream().to_string() == after.stream().to_string()
                {
                    return None;
                }
                let in_block = in_block || group.delimiter() == Delimiter::Brace;
                declared_in_block(
                    group.stream(),
                    &after.stream(),
                    owner,
                    in_block,
                    path.as_ref(),
                    reject_imports,
                )
            }
            (TokenTree::Ident(id), _) => {
                // Segments followed by `::` or `as` do not bind in scope.
                let binds = reject_imports
                    && path.is_some()
                    && match &next {
                        Some(TokenTree::Punct(p)) => p.as_char() != ':',
                        Some(TokenTree::Ident(word)) => word != "as",
                        _ => true,
                    };
                let name = path.clone().filter(|_| id == "self").unwrap_or_else(|| id.clone());
                let named =
                    (declares || binds) && crate::unraw_ident(&name) == crate::unraw_ident(owner);
                declares = in_block
                    && matches!(next, Some(TokenTree::Ident(_)))
                    && ["struct", "enum", "union", "trait", "type", "mod"].iter().any(|k| id == k);
                if path.is_some() || (in_block && id == "use") {
                    path = Some(name.clone());
                }
                named.then_some(HiddenOwner::Named(name))
            }
            (TokenTree::Punct(p), _) => {
                match p.as_char() {
                    ';' => path = None,
                    ',' => path = group_path.cloned(),
                    '*' if reject_imports && path.is_some() => {
                        return Some(HiddenOwner::Glob(p.span()));
                    }
                    _ => {}
                }
                None
            }
            _ => None,
        }
    })
}

/// Return `true` if `id` opens an item that rebinds `Self`. Contextual keyword
/// `union` only opens an item when followed by a type identifier.
fn starts_item_with_self(id: &syn::Ident, next: Option<&TokenTree>) -> bool {
    match id.to_string().as_str() {
        "impl" | "trait" | "struct" | "enum" => true,
        "union" => next
            .is_some_and(|next| syn::parse2::<syn::Ident>(TokenStream::from(next.clone())).is_ok()),
        _ => false,
    }
}

/// Replace outer `Self` keyword tokens inside `tokens` with `replacement` so
/// model field types like `Option<Box<Self>>` and `[u8; Self::SIZE]` remain
/// valid inside free const assertions and generated Serde/projection impls,
/// while leaving macro invocation arguments (e.g. `stringify!(Self)`,
/// `my_macro!(Self)`) and nested `impl`/`trait`/`struct`/`enum`/`union` bodies intact.
pub fn replace_self_tokens(tokens: TokenStream, replacement: &syn::Ident) -> TokenStream {
    replace_self_inner(tokens, replacement, false)
}

pub(crate) fn replace_model_self(tokens: TokenStream, owner: &syn::Ident) -> TokenStream {
    replace_self_inner(tokens, owner, true)
}

/// Returns `true` when `tokens` contains a macro invocation (including inside
/// transparent `Delimiter::None` groups) that could bring a type shadowing
/// `Self`'s replacement into scope.
fn has_macro_invocation(tokens: TokenStream) -> bool {
    let items: Vec<TokenTree> = tokens.into_iter().collect();
    items.iter().enumerate().any(|(i, tt)| match tt {
        TokenTree::Group(g) if g.delimiter() == Delimiter::None => has_macro_invocation(g.stream()),
        TokenTree::Ident(id) => matches!(
            (items.get(i + 1), items.get(i + 2)),
            (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g)))
                if is_macro_invocation_head(
                    i.checked_sub(1).and_then(|p| items.get(p)),
                    id,
                    bang,
                    g,
                )
        ),
        _ => false,
    })
}

fn replace_self_inner(
    tokens: TokenStream,
    replacement: &syn::Ident,
    alias_imports: bool,
) -> TokenStream {
    let items: Vec<TokenTree> = tokens.into_iter().collect();
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0;
    // Track open `<` depth inside an item header so const-generic braces like
    // `impl Width<{ 1 + 1 }> for Local { ... }` do not terminate the header early.
    let mut header: Option<usize> = None;
    while i < items.len() {
        let prev = i.checked_sub(1).and_then(|p| items.get(p));
        if matches!(
            (items.get(i), items.get(i + 1), items.get(i + 2), items.get(i + 3)),
            (
                Some(TokenTree::Ident(id)),
                Some(TokenTree::Punct(bang)),
                Some(TokenTree::Ident(_)),
                Some(TokenTree::Group(g)),
            ) if is_macro_rules_def_head(prev, id, bang, g)
        ) {
            out.extend_from_slice(&items[i..i + 4]);
            i += 4;
            continue;
        }
        if matches!(
            (items.get(i), items.get(i + 1), items.get(i + 2)),
            (Some(TokenTree::Ident(id)), Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g)))
                if is_macro_invocation_head(prev, id, bang, g)
        ) {
            out.extend_from_slice(&items[i..i + 3]);
            i += 3;
            continue;
        }
        if let Some(depth) = header {
            header = match &items[i] {
                TokenTree::Punct(p) if p.as_char() == ';' => None,
                TokenTree::Punct(p) if p.as_char() == '<' => Some(depth + 1),
                TokenTree::Punct(p) if p.as_char() == '>' => {
                    let arrow = matches!(prev, Some(TokenTree::Punct(p)) if p.as_char() == '-');
                    Some(if arrow { depth } else { depth.saturating_sub(1) })
                }
                TokenTree::Group(g) if depth == 0 && g.delimiter() == Delimiter::Brace => None,
                _ => header,
            };
            out.push(items[i].clone());
            i += 1;
            continue;
        }
        match &items[i] {
            TokenTree::Ident(id) if starts_item_with_self(id, items.get(i + 1)) => {
                header = Some(0);
                out.push(items[i].clone());
            }
            TokenTree::Ident(id) if id == "Self" => {
                let mut rep = replacement.clone();
                rep.set_span(id.span());
                out.push(TokenTree::Ident(rep));
            }
            TokenTree::Group(g) => {
                let mut body = replace_self_inner(g.stream(), replacement, alias_imports);
                // When a block imports the owner's name (explicitly, via glob, or
                // via a macro) alongside `Self`, bind a fresh outer alias before
                // the import takes effect. Comparing the block with itself skips
                // inner scopes with their own imports.
                if alias_imports
                    && g.delimiter() == Delimiter::Brace
                    && body.to_string() != g.stream().to_string()
                    && (declared_in_block(g.stream(), &g.stream(), replacement, true, None, true)
                        .is_some()
                        || has_macro_invocation(g.stream()))
                {
                    let mut reserved =
                        std::collections::BTreeSet::from([crate::unraw_ident(replacement)]);
                    crate::verus_emit::collect_token_idents(g.stream(), &mut reserved);
                    let alias = fresh_hygienic_ident("__VerinOwner", &reserved);
                    let inner = replace_self_tokens(g.stream(), &alias);
                    body = quote::quote!(type #alias = #replacement; { #inner });
                }
                let mut ng = Group::new(g.delimiter(), body);
                ng.set_span(g.span());
                out.push(TokenTree::Group(ng));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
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

/// Returns `true` when `suffix` is a standard Rust primitive float literal suffix.
pub fn is_rust_float_suffix(suffix: &str) -> bool {
    matches!(suffix, "f32" | "f64")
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

/// Standard Rust primitive integer literal suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntSuffix {
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
}

impl IntSuffix {
    /// Parse a standard Rust integer literal suffix.
    pub fn parse(suffix: &str) -> Option<Self> {
        match suffix {
            "i8" => Some(Self::I8),
            "i16" => Some(Self::I16),
            "i32" => Some(Self::I32),
            "i64" => Some(Self::I64),
            "i128" => Some(Self::I128),
            "isize" => Some(Self::Isize),
            "u8" => Some(Self::U8),
            "u16" => Some(Self::U16),
            "u32" => Some(Self::U32),
            "u64" => Some(Self::U64),
            "u128" => Some(Self::U128),
            "usize" => Some(Self::Usize),
            _ => None,
        }
    }

    /// Return the canonical primitive integer suffix text.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::I128 => "i128",
            Self::Isize => "isize",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::U128 => "u128",
            Self::Usize => "usize",
        }
    }

    /// Return the primitive integer type identifier positioned at `span`.
    pub fn ident(self, span: Span) -> syn::Ident {
        syn::Ident::new(self.as_str(), span)
    }

    /// Returns `true` for unsigned integer suffixes (`u8`..=`u128`, `usize`).
    pub const fn is_unsigned(self) -> bool {
        matches!(self, Self::U8 | Self::U16 | Self::U32 | Self::U64 | Self::U128 | Self::Usize)
    }

    /// Returns `true` when `value` fits in this fixed-width suffix type.
    /// Pointer-width suffixes (`isize`, `usize`) defer range checks to
    /// target-side numeric gates so cross-compilation is host-independent.
    pub fn fits_i128(self, value: i128) -> bool {
        match self {
            Self::I8 => i8::try_from(value).is_ok(),
            Self::I16 => i16::try_from(value).is_ok(),
            Self::I32 => i32::try_from(value).is_ok(),
            Self::I64 => i64::try_from(value).is_ok(),
            Self::I128 | Self::Isize | Self::U128 | Self::Usize => true,
            Self::U8 => u8::try_from(value).is_ok(),
            Self::U16 => u16::try_from(value).is_ok(),
            Self::U32 => u32::try_from(value).is_ok(),
            Self::U64 => u64::try_from(value).is_ok(),
        }
    }
}

/// Validate a Rust integer literal's optional type suffix against its parsed
/// value and unary sign.
///
/// Returns `Ok(None)` for unsuffixed literals or `Ok(Some(parsed_suffix))`
/// when `value` (and `negative`) fits in the suffix type. Pointer-width
/// suffixes (`isize`, `usize`) defer target-width bounds to target-side numeric
/// gates so cross-compilation never depends on host pointer width.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `suffix` is not a Rust integer suffix, when
/// unary `-` is applied to an unsigned suffix, or when `value` overflows its
/// declared fixed-width suffix type.
pub fn validate_int_lit_suffix(
    value: i128,
    negative: bool,
    suffix: &str,
    span: Span,
    context: &str,
) -> syn::Result<Option<IntSuffix>> {
    if suffix.is_empty() {
        return Ok(None);
    }
    let Some(parsed) = IntSuffix::parse(suffix) else {
        return Err(syn::Error::new(
            span,
            format!("unexpected literal suffix `{suffix}` in {context}"),
        ));
    };
    let canonical = parsed.as_str();
    if parsed.is_unsigned() && negative {
        return Err(syn::Error::new(
            span,
            format!("cannot apply unary `-` to unsigned integer suffix `{canonical}` in {context}"),
        ));
    }
    if !parsed.fits_i128(value) {
        return Err(syn::Error::new(
            span,
            format!(
                "integer literal `{value}{canonical}` overflows its suffix type `{canonical}` in {context}"
            ),
        ));
    }
    Ok(Some(parsed))
}

/// Validate that an integer literal suffix is either empty or equals `expected`.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `suffix` is not a Rust integer suffix or
/// differs from `expected`.
pub fn validate_exact_int_suffix(
    suffix: &str,
    expected: IntSuffix,
    span: Span,
    context: &str,
) -> syn::Result<()> {
    if suffix.is_empty() {
        return Ok(());
    }
    let Some(parsed) = IntSuffix::parse(suffix) else {
        return Err(syn::Error::new(
            span,
            format!("unexpected literal suffix `{suffix}` in {context}"),
        ));
    };
    if parsed != expected {
        return Err(syn::Error::new(
            span,
            format!(
                "integer literal suffix `{}` does not match expected type `{}` in {context}",
                parsed.as_str(),
                expected.as_str(),
            ),
        ));
    }
    Ok(())
}

/// A validated integer literal suffix paired with its source token span.
#[derive(Clone, Copy)]
pub struct IntSuffixSpan {
    /// Parsed integer literal suffix.
    pub suffix: IntSuffix,
    /// Source span of the literal token.
    pub span: Span,
}

/// Optional lower and upper endpoint suffixes parsed from a numeric range.
#[derive(Clone, Copy, Default)]
pub struct RangeIntSuffixes {
    min: Option<IntSuffixSpan>,
    max: Option<IntSuffixSpan>,
}

impl RangeIntSuffixes {
    /// Construct range endpoint suffixes from optional lower and upper bounds.
    pub const fn new(min: Option<IntSuffixSpan>, max: Option<IntSuffixSpan>) -> Self {
        Self { min, max }
    }

    /// Return the first recorded endpoint suffix, preferring the lower bound.
    pub fn first(self) -> Option<IntSuffixSpan> {
        self.min.or(self.max)
    }

    /// Iterate over recorded endpoint suffixes in lower-then-upper order.
    pub fn iter(self) -> impl Iterator<Item = IntSuffixSpan> {
        self.min.into_iter().chain(self.max)
    }
}

/// Emit a compile-time `IntSuffixCarrier` guard verifying that `resolved_ty`'s
/// underlying primitive integer matches `entry.suffix`.
pub fn emit_int_suffix_guard(entry: IntSuffixSpan, resolved_ty: &TokenStream) -> TokenStream {
    let suffix_ident = entry.suffix.ident(entry.span);
    quote::quote! {
        const _: () = ::verin::__private::assert_int_suffix_carrier::<
            #resolved_ty,
            ::core::primitive::#suffix_ident,
        >();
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
/// Empty `where` clauses (e.g. `struct Foo(u8) where;`) are accepted just like
/// ordinary Rust.
///
/// # Errors
///
/// Returns a [`syn::Error`] when `generics.where_clause` contains predicates.
pub fn reject_where_clause(generics: &syn::Generics, macro_name: &str) -> syn::Result<()> {
    if let Some(where_clause) = &generics.where_clause
        && !where_clause.predicates.is_empty()
    {
        return Err(syn::Error::new(
            where_clause.span(),
            format!("`{macro_name}` does not support `where` clauses"),
        ));
    }
    Ok(())
}

/// Classification of built-in Rust attribute paths (`derive`, `cfg`, `cfg_attr`),
/// distinguishing real built-ins from inert tool attributes such as
/// `#[rustfmt::derive(...)]`, `#[rustfmt::cfg(...)]`, or `#[rustfmt::cfg_attr(...)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltinAttr {
    Derive,
    Cfg,
    CfgAttr,
    Other,
}

/// Classify a Rust attribute path as a built-in `derive`, `cfg`, `cfg_attr`, or
/// other (tool/user) attribute.
///
/// Built-in `cfg` and `cfg_attr` are valid only as single-segment paths without
/// a leading `::` (`cfg`, `r#cfg`, `cfg_attr`, `r#cfg_attr`). Built-in `derive`
/// may be bare (`derive`, `r#derive`) or qualified through `core`/`std`
/// (`core::derive`, `::std::prelude::v1::derive`, `core::prelude::rust_2021::derive`,
/// etc.).
pub(crate) fn classify_builtin_attr(path: &syn::Path) -> BuiltinAttr {
    let segs: Vec<String> = path.segments.iter().map(|s| crate::unraw_ident(&s.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => match only.as_str() {
            "derive" => BuiltinAttr::Derive,
            "cfg" => BuiltinAttr::Cfg,
            "cfg_attr" => BuiltinAttr::CfgAttr,
            _ => BuiltinAttr::Other,
        },
        [root, leaf] if matches!(root.as_str(), "core" | "std") && leaf == "derive" => {
            BuiltinAttr::Derive
        }
        [root, prelude, edition, leaf]
            if matches!(root.as_str(), "core" | "std")
                && prelude == "prelude"
                && matches!(
                    edition.as_str(),
                    "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024"
                )
                && leaf == "derive" =>
        {
            BuiltinAttr::Derive
        }
        _ => BuiltinAttr::Other,
    }
}

fn reject_conditional_member_meta(
    meta: &syn::Meta,
    member_kind: &str,
    inside_cfg_attr: bool,
) -> syn::Result<()> {
    match classify_builtin_attr(meta.path()) {
        BuiltinAttr::Cfg => Err(syn::Error::new(
            meta.span(),
            format!(
                "`#[cfg(...)]` on {member_kind} is unsupported; apply `#[cfg(...)]` to the whole item instead"
            ),
        )),
        BuiltinAttr::CfgAttr => {
            if let syn::Meta::List(list) = meta {
                for nested in parse_cfg_attr_metas(list.tokens.clone()) {
                    reject_conditional_member_meta(&nested, member_kind, true)?;
                }
            }
            Ok(())
        }
        BuiltinAttr::Derive | BuiltinAttr::Other => {
            let first_ident = meta.path().segments.first().map(|s| crate::unraw_ident(&s.ident));
            if inside_cfg_attr && first_ident.as_deref() == Some("verin") {
                return Err(syn::Error::new(
                    meta.span(),
                    format!(
                        "conditional `verin` attributes inside `#[cfg_attr(...)]` on {member_kind} are unsupported; apply `#[cfg(...)]` to the whole item instead"
                    ),
                ));
            }
            Ok(())
        }
    }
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

/// Returns whether `attr` is a lone `#[repr(transparent)]`.
///
/// Every generated `#[verin::domain]` already emits `#[repr(transparent)]`, and
/// rustc rejects duplicate `repr(transparent)` attributes with E0692.
pub(crate) fn is_transparent_repr(attr: &syn::Attribute) -> bool {
    crate::path_is_unraw_ident(attr.path(), "repr")
        && attr
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|hints| {
                hints.len() == 1 && crate::path_is_unraw_ident(&hints[0], "transparent")
            })
}

fn meta_is_deprecated(meta: &syn::Meta) -> bool {
    if crate::path_is_unraw_ident(meta.path(), "deprecated") {
        return true;
    }
    if matches!(classify_builtin_attr(meta.path()), BuiltinAttr::CfgAttr)
        && let syn::Meta::List(list) = meta
    {
        return parse_cfg_attr_metas(list.tokens.clone()).iter().any(meta_is_deprecated);
    }
    false
}

/// Returns `true` when any attribute in `attrs` is a `#[deprecated...]`
/// attribute (including raw `#[r#deprecated...]` or nested `#[cfg_attr(..., deprecated...)]`).
pub(crate) fn has_deprecated_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| meta_is_deprecated(&attr.meta))
}

/// Project selected attribute leaves through nested `cfg_attr(...)` wrappers
/// without copying unrelated sibling attributes.
fn project_attrs(
    attrs: &[syn::Attribute],
    leaf: fn(&syn::Meta) -> Option<TokenStream>,
) -> Vec<syn::Attribute> {
    fn project(meta: &syn::Meta, leaf: fn(&syn::Meta) -> Option<TokenStream>) -> Vec<TokenStream> {
        if let syn::Meta::List(list) = meta
            && matches!(classify_builtin_attr(&list.path), BuiltinAttr::CfgAttr)
        {
            let condition: TokenStream = list
                .tokens
                .clone()
                .into_iter()
                .take_while(|tt| !matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
                .collect();
            return parse_cfg_attr_metas(list.tokens.clone())
                .iter()
                .flat_map(|nested| project(nested, leaf))
                .map(|attr| quote::quote!(cfg_attr(#condition, #attr)))
                .collect();
        }
        leaf(meta).into_iter().collect()
    }

    attrs
        .iter()
        .flat_map(|attr| project(&attr.meta, leaf))
        .map(|meta| syn::parse_quote!(#[#meta]))
        .collect()
}

/// Forward caller `allow`/`expect` policies for `deprecated` or `warnings`
/// onto generated code that repeats field types, preserving `cfg_attr` gates
/// and turning `expect` into `allow` so expectations are checked only once.
pub(crate) fn type_allow(attrs: &[syn::Attribute]) -> TokenStream {
    let attrs = project_attrs(attrs, |meta| {
        let syn::Meta::List(list) = meta else { return None };
        if !["allow", "expect"].iter().any(|name| crate::path_is_unraw_ident(&list.path, name)) {
            return None;
        }
        let lints = list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .unwrap_or_default();
        ["deprecated", "warnings"]
            .iter()
            .find_map(|name| {
                lints.iter().find(|lint| crate::path_is_unraw_ident(lint.path(), name))
            })
            .map(|lint| quote::quote!(allow(#lint)))
    });
    quote::quote!(#(#attrs)*)
}

/// Returns `#[allow(deprecated)]` for generated code referencing a domain or its
/// inner type: unconditionally when the domain itself is `#[deprecated]`, or
/// matching any caller `#[allow/expect(deprecated|warnings)]` on the domain.
pub(crate) fn domain_allow(attrs: &[syn::Attribute]) -> TokenStream {
    if has_deprecated_attr(attrs) { deprecated_allow_attr(true) } else { type_allow(attrs) }
}

/// Converts `#[expect(deprecated, ...)]` on a domain into `#[allow(deprecated)]`
/// while preserving any other expected lints, for string/duration domains whose
/// generated struct replaces the alias with `String` or `Duration`.
pub(crate) fn relax_deprecated_expect(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    attrs
        .iter()
        .flat_map(|attr| {
            let attr = core::slice::from_ref(attr);
            let moved = project_attrs(attr, |meta| split_deprecated_expect(meta, true));
            if moved.is_empty() {
                return attr.to_vec();
            }
            let mut attrs = project_attrs(attr, |meta| split_deprecated_expect(meta, false));
            attrs.extend(moved);
            attrs
        })
        .collect()
}

/// Extracts `allow(deprecated)` from an `expect(...)` attribute (when `allowance`
/// is `true`) or retains the remaining non-deprecated lints (when `false`).
fn split_deprecated_expect(meta: &syn::Meta, allowance: bool) -> Option<TokenStream> {
    let list = match meta {
        syn::Meta::List(list) if crate::path_is_unraw_ident(&list.path, "expect") => list,
        _ => return (!allowance).then(|| quote::quote!(#meta)),
    };
    let lints = list
        .parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
        .unwrap_or_default();
    let (deprecated, others): (Vec<_>, Vec<_>) =
        lints.iter().partition(|lint| crate::path_is_unraw_ident(lint.path(), "deprecated"));
    if allowance {
        return (!deprecated.is_empty()).then(|| quote::quote!(allow(deprecated)));
    }
    // A `reason = "..."` argument alone names no lint.
    others
        .iter()
        .any(|lint| matches!(lint, syn::Meta::Path(_)))
        .then(|| quote::quote!(expect(#(#others),*)))
}

/// Emit `#[allow(deprecated)]` guarded by the same `cfg_attr` conditions as
/// any `#[deprecated]` attributes on the member or item.
pub(crate) fn member_allow(attrs: &[syn::Attribute]) -> TokenStream {
    let attrs = project_attrs(attrs, |meta| {
        crate::path_is_unraw_ident(meta.path(), "deprecated")
            .then(|| quote::quote!(allow(deprecated)))
    });
    quote::quote!(#(#attrs)*)
}

/// Forward direct and conditional `#[deprecated...]` attributes from `attrs`
/// onto generated field getters on `#[verin::model]`.
pub(crate) fn extract_deprecated_attrs(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    project_attrs(attrs, |meta| {
        crate::path_is_unraw_ident(meta.path(), "deprecated").then(|| quote::quote!(#meta))
    })
}

/// Emit `#[allow(deprecated)]` only when `is_deprecated` is `true`, keeping
/// non-deprecated declarations free of lint overrides (`#![forbid(deprecated)]`).
pub(crate) fn deprecated_allow_attr(is_deprecated: bool) -> TokenStream {
    if is_deprecated {
        quote::quote! { #[allow(deprecated)] }
    } else {
        TokenStream::new()
    }
}

/// Wrap generated helper/impl items in `#[allow(deprecated)] const _: () = { ... };`
/// only when `is_deprecated` is `true` and `tokens` is non-empty.
pub(crate) fn wrap_deprecated_allow(is_deprecated: bool, tokens: TokenStream) -> TokenStream {
    wrap_with_attrs(&deprecated_allow_attr(is_deprecated), tokens)
}

/// Wrap non-empty generated items in `const _: () = { ... };` carrying `attrs`.
pub(crate) fn wrap_with_attrs(attrs: &TokenStream, tokens: TokenStream) -> TokenStream {
    if attrs.is_empty() || tokens.is_empty() {
        return tokens;
    }
    quote::quote! {
        #attrs
        const _: () = {
            #tokens
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test_support {
    use proc_macro2::{Delimiter, Group, TokenTree};
    use quote::{ToTokens as _, quote};
    use syn::visit_mut::VisitMut as _;

    /// Render `[u8; $n * 2]` after `ForwardedOperands` when `$n` is `operand`.
    pub fn forwarded_operands(operand: &str) -> String {
        let n = TokenTree::from(Group::new(Delimiter::None, operand.parse().unwrap()));
        let mut ty: syn::Type = syn::parse2(quote!([u8; #n * 2])).unwrap();
        super::ForwardedOperands.visit_type_mut(&mut ty);
        ty.into_token_stream().to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod hygienic_ident {
        use std::collections::BTreeSet;

        use quote::{format_ident, quote};

        use super::super::{
            collect_generics_idents, collect_lifetime_idents, emit_generic_self_alias,
            fresh_lifetime, hygienic_ident,
        };

        #[test]
        fn preserves_identifier_spelling() {
            assert_eq!(hygienic_ident("__verin_raw").to_string(), "__verin_raw");
            assert_eq!(hygienic_ident("__verin_f").to_string(), "__verin_f");
        }

        #[test]
        fn collects_generics_lifetimes_and_emits_bare_generic_self_alias() {
            let mut without_where = BTreeSet::new();
            let g_plain: syn::Generics = syn::parse_quote!(<'a, T, const N: usize>);
            collect_generics_idents(&g_plain, &mut without_where);
            assert!(without_where.contains("T"));
            assert!(without_where.contains("N"));

            let mut with_where = BTreeSet::new();
            let mut g_where: syn::Generics = syn::parse_quote!(<T>);
            g_where.where_clause =
                Some(syn::parse_quote!(where T: Trait<__VerinWireMarker> + for<'de> Fn(&'de u8)));
            collect_generics_idents(&g_where, &mut with_where);
            assert!(with_where.contains("__VerinWireMarker"));

            let mut lts = BTreeSet::new();
            collect_lifetime_idents(
                quote!(<'a, T> where T: for<'de> Fn(&'de u8) + Sized),
                &mut lts,
            );
            assert!(lts.contains("a"));
            assert!(lts.contains("de"));
            assert_eq!(fresh_lifetime("de", &lts).to_string(), "'de_");
            assert_eq!(fresh_lifetime("fresh", &lts).to_string(), "'fresh");

            // Only a type parameter can shadow the domain; raw identifiers share the same name.
            let none = BTreeSet::new();
            let row = format_ident!("Row");
            let plain: syn::Generics = syn::parse_quote!(<'a, T, const Row: usize>);
            for generics in [syn::Generics::default(), plain] {
                let (decl, owner) = emit_generic_self_alias(&row, &generics, &none);
                assert!(decl.is_empty());
                assert_eq!(owner, row);
            }
            let same: syn::Generics = syn::parse_quote!(<'a, Row, const N: usize>);
            let raw: syn::Generics = syn::parse_quote!(<'a, r#Row, const N: usize>);
            for name in [row, syn::parse_quote!(r#Row)] {
                for generics in [&same, &raw] {
                    let (decl, owner) = emit_generic_self_alias(&name, generics, &none);
                    assert_eq!(owner.to_string(), "__VerinDomainOwner");
                    assert_eq!(
                        decl.to_string(),
                        format!(
                            "type __VerinDomainOwner < '__verin_lt_0 , __VerinP1 , const __VERIN_C2 : usize > = {name} < '__verin_lt_0 , __VerinP1 , {{ __VERIN_C2 }} > ;"
                        )
                    );
                }
            }
        }
    }

    mod drain_tokens {
        use quote::quote;

        use super::super::drain_tokens;

        #[test]
        fn drains_empty_and_non_empty_parse_streams() {
            let empty = syn::parse::Parser::parse2(
                |input: syn::parse::ParseStream<'_>| Ok(drain_tokens(input)),
                quote!(),
            )
            .unwrap();
            assert!(empty.is_empty());

            let drained = syn::parse::Parser::parse2(
                |input: syn::parse::ParseStream<'_>| Ok(drain_tokens(input)),
                quote!(a, b + c),
            )
            .unwrap();
            assert_eq!(drained.to_string(), "a , b + c");
        }
    }

    mod peel_expr_group {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::peel_expr_group;

        #[test]
        fn peels_zero_one_and_nested_expr_groups() {
            let plain: syn::Expr = syn::parse_quote!(42);
            assert!(matches!(peel_expr_group(&plain), syn::Expr::Lit(_)));

            let g1 = Group::new(Delimiter::None, quote!(42));
            let g2 = Group::new(Delimiter::None, TokenStream::from(TokenTree::Group(g1)));
            let wrapped: syn::Expr = syn::parse2(TokenStream::from(TokenTree::Group(g2))).unwrap();
            assert!(matches!(wrapped, syn::Expr::Group(_)));
            let peeled = peel_expr_group(&wrapped);
            assert!(matches!(peeled, syn::Expr::Lit(_)));
            assert_eq!(quote!(#peeled).to_string(), "42");
        }
    }

    mod peel_outer_none_groups {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::peel_outer_none_groups;

        #[test]
        fn peels_only_outermost_none_groups_and_preserves_inner_none_groups() {
            let inner_expr = Group::new(Delimiter::None, quote!(1 + 1));
            let inner_ts = TokenStream::from(TokenTree::Group(inner_expr));
            let call: TokenStream = [
                TokenTree::Ident(quote::format_ident!("select")),
                TokenTree::Punct(proc_macro2::Punct::new('!', proc_macro2::Spacing::Alone)),
                TokenTree::Group(Group::new(Delimiter::Parenthesis, inner_ts)),
            ]
            .into_iter()
            .collect();
            let brace = Group::new(Delimiter::Brace, call);
            let path_ts: TokenStream = [
                TokenTree::Ident(quote::format_ident!("key")),
                TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Joint)),
                TokenTree::Punct(proc_macro2::Punct::new(':', proc_macro2::Spacing::Alone)),
                TokenTree::Punct(proc_macro2::Punct::new('<', proc_macro2::Spacing::Alone)),
                TokenTree::Group(brace),
                TokenTree::Punct(proc_macro2::Punct::new('>', proc_macro2::Spacing::Alone)),
            ]
            .into_iter()
            .collect();
            let outer1 = Group::new(Delimiter::None, path_ts);
            let outer2 = Group::new(Delimiter::None, TokenStream::from(TokenTree::Group(outer1)));
            let peeled = peel_outer_none_groups(TokenStream::from(TokenTree::Group(outer2)));
            assert_eq!(peeled.to_string(), "key :: < { select ! (1 + 1) } >");
            assert!(matches!(peeled.clone().into_iter().next(), Some(TokenTree::Ident(_))));
            assert!(format!("{peeled:?}").contains("None"));

            let paren = Group::new(Delimiter::Parenthesis, quote!(1));
            let unchanged = peel_outer_none_groups(TokenStream::from(TokenTree::Group(paren)));
            assert_eq!(unchanged.to_string(), "(1)");
            assert!(format!("{unchanged:?}").contains("delimiter: Parenthesis"));
        }
    }

    mod preserve_expr_none_groups {
        use proc_macro2::{Delimiter, Group, Punct, Spacing, TokenStream, TokenTree};
        use quote::{format_ident, quote};

        use super::super::preserve_expr_none_groups;

        #[test]
        #[allow(clippy::too_many_lines)]
        fn parenthesizes_compound_expr_groups_and_keeps_macros_and_atoms_intact() {
            let add_group = Group::new(Delimiter::None, quote!(1 + 1));
            let mul_ts: TokenStream = [
                TokenTree::Group(add_group.clone()),
                TokenTree::Punct(Punct::new('*', Spacing::Alone)),
                TokenTree::Literal(proc_macro2::Literal::u8_unsuffixed(2)),
            ]
            .into_iter()
            .collect();
            let preserved = preserve_expr_none_groups(mul_ts);
            assert_eq!(preserved.to_string(), "(1 + 1) * 2");

            // Non-`!` punct between ident and group is NOT a macro invocation.
            let non_mac_ts: TokenStream = [
                TokenTree::Ident(format_ident!("x")),
                TokenTree::Punct(Punct::new('+', Spacing::Alone)),
                TokenTree::Group(add_group.clone()),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(non_mac_ts).to_string(), "x + (1 + 1)");

            // `if ! $e` where `$e` is a `Delimiter::None` group is negation, NOT a macro invocation.
            let if_not_ref: TokenStream = [
                TokenTree::Ident(format_ident!("if")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Group(Group::new(Delimiter::None, quote!(&Limit))),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(if_not_ref).to_string(), "if ! (& Limit)");

            // Non-keyword ident + `!` + `Delimiter::None` is also not a macro call.
            let non_delim_bang: TokenStream = [
                TokenTree::Ident(format_ident!("foo")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Group(add_group.clone()),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(non_delim_bang).to_string(), "foo ! (1 + 1)");

            // Macro payload must stay verbatim with Delimiter::None intact.
            let mac_ts: TokenStream = [
                TokenTree::Ident(format_ident!("select")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Group(Group::new(
                    Delimiter::Parenthesis,
                    TokenStream::from(TokenTree::Group(add_group.clone())),
                )),
            ]
            .into_iter()
            .collect();
            let preserved_mac = preserve_expr_none_groups(mac_ts);
            assert_eq!(preserved_mac.to_string(), "select ! (1 + 1)");
            assert!(format!("{preserved_mac:?}").contains("None"));

            // Local `macro_rules! name { ... }` definition keeps inner None groups opaque,
            // while non-definition forms (`'macro_rules!`, `macro_rules +`, None group) do not.
            let mac_def_ts: TokenStream = [
                TokenTree::Ident(format_ident!("macro_rules")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Ident(format_ident!("width")),
                TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    TokenStream::from(TokenTree::Group(add_group.clone())),
                )),
            ]
            .into_iter()
            .collect();
            let preserved_mac_def = preserve_expr_none_groups(mac_def_ts);
            assert_eq!(preserved_mac_def.to_string(), "macro_rules ! width { 1 + 1 }");
            assert!(format!("{preserved_mac_def:?}").contains("None"));

            let mac_def_none_ts: TokenStream = [
                TokenTree::Ident(format_ident!("macro_rules")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Ident(format_ident!("width")),
                TokenTree::Group(add_group.clone()),
            ]
            .into_iter()
            .collect();
            assert_eq!(
                preserve_expr_none_groups(mac_def_none_ts).to_string(),
                "macro_rules ! width (1 + 1)"
            );

            let quoted_mac_def: TokenStream = [
                TokenTree::Punct(Punct::new('\'', Spacing::Joint)),
                TokenTree::Ident(format_ident!("macro_rules")),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Ident(format_ident!("width")),
                TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    TokenStream::from(TokenTree::Group(add_group.clone())),
                )),
            ]
            .into_iter()
            .collect();
            assert_eq!(
                preserve_expr_none_groups(quoted_mac_def).to_string(),
                "'macro_rules ! width { (1 + 1) }"
            );

            let mac_plus_def: TokenStream = [
                TokenTree::Ident(format_ident!("macro_rules")),
                TokenTree::Punct(Punct::new('+', Spacing::Alone)),
                TokenTree::Ident(format_ident!("width")),
                TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    TokenStream::from(TokenTree::Group(add_group)),
                )),
            ]
            .into_iter()
            .collect();
            assert_eq!(
                preserve_expr_none_groups(mac_plus_def).to_string(),
                "macro_rules + width { (1 + 1) }"
            );

            // Atomic / non-compound and non-expr fragments stay Delimiter::None,
            // while all precedence-sensitive compound expressions get wrapped.
            let atom_group = Group::new(Delimiter::None, quote!(MyType));
            let non_expr = Group::new(Delimiter::None, quote!(fn(u8) -> u8));
            let ref_group = Group::new(Delimiter::None, quote!(&Limit));
            let neg_var_group = Group::new(Delimiter::None, quote!(-x));
            let neg_lit_group = Group::new(Delimiter::None, quote!(-1));
            let cast_group = Group::new(Delimiter::None, quote!(1 as u8));
            let range_group = Group::new(Delimiter::None, quote!(1..2));
            let closure_group = Group::new(Delimiter::None, quote!(|x: u8| x));
            let assign_group = Group::new(Delimiter::None, quote!(x = 1));
            let brace_ts = TokenStream::from(TokenTree::Group(Group::new(
                Delimiter::Brace,
                [
                    TokenTree::Group(atom_group),
                    TokenTree::Group(non_expr),
                    TokenTree::Group(ref_group),
                    TokenTree::Group(neg_var_group),
                    TokenTree::Group(neg_lit_group),
                    TokenTree::Group(cast_group),
                    TokenTree::Group(range_group),
                    TokenTree::Group(closure_group),
                    TokenTree::Group(assign_group),
                ]
                .into_iter()
                .collect(),
            )));
            let preserved_brace = preserve_expr_none_groups(brace_ts);
            assert_eq!(
                preserved_brace.to_string(),
                "{ MyType fn (u8) -> u8 (& Limit) (- x) - 1 (1 as u8) (1 .. 2) (| x : u8 | x) (x = 1) }"
            );

            // Outer/inner meta attributes stay intact while `#![trigger ...]` preserves groups.
            let meta_group = Group::new(Delimiter::None, quote!(cfg(all())));
            let outer_attr: TokenStream = [
                TokenTree::Punct(Punct::new('#', Spacing::Alone)),
                TokenTree::Group(Group::new(
                    Delimiter::Bracket,
                    TokenStream::from(TokenTree::Group(meta_group.clone())),
                )),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(outer_attr).to_string(), "# [cfg (all ())]");

            let inner_attr: TokenStream = [
                TokenTree::Punct(Punct::new('#', Spacing::Alone)),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Group(Group::new(
                    Delimiter::Bracket,
                    TokenStream::from(TokenTree::Group(meta_group)),
                )),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(inner_attr).to_string(), "# ! [cfg (all ())]");

            let trigger_expr = Group::new(Delimiter::None, quote!(1 + 2));
            let trigger_attr: TokenStream = [
                TokenTree::Punct(Punct::new('#', Spacing::Alone)),
                TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                TokenTree::Group(Group::new(
                    Delimiter::Bracket,
                    [
                        TokenTree::Ident(format_ident!("trigger")),
                        TokenTree::Group(trigger_expr),
                        TokenTree::Punct(Punct::new('*', Spacing::Alone)),
                        TokenTree::Literal(proc_macro2::Literal::u8_unsuffixed(2)),
                    ]
                    .into_iter()
                    .collect(),
                )),
            ]
            .into_iter()
            .collect();
            assert_eq!(
                preserve_expr_none_groups(trigger_attr).to_string(),
                "# ! [trigger (1 + 2) * 2]"
            );

            // Bare `#` not starting an attribute falls through untouched.
            let bare_hash: TokenStream = [
                TokenTree::Punct(Punct::new('#', Spacing::Alone)),
                TokenTree::Punct(Punct::new('+', Spacing::Alone)),
            ]
            .into_iter()
            .collect();
            assert_eq!(preserve_expr_none_groups(bare_hash).to_string(), "# +");
        }
    }

    mod is_rust_float_suffix {
        use super::super::is_rust_float_suffix;

        #[test]
        fn matches_exact_rust_float_suffixes() {
            assert!(is_rust_float_suffix("f32"));
            assert!(is_rust_float_suffix("f64"));
            assert!(!is_rust_float_suffix(""));
            assert!(!is_rust_float_suffix("u8"));
            assert!(!is_rust_float_suffix("ms"));
            assert!(!is_rust_float_suffix("f32y"));
            assert!(!is_rust_float_suffix("f64_"));
            assert!(!is_rust_float_suffix("f320"));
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

    mod peel_type_wrappers {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::peel_type_wrappers;

        #[test]
        fn peels_mixed_none_groups_and_parens() {
            let plain: syn::Type = syn::parse_quote!(u8);
            assert!(matches!(peel_type_wrappers(&plain), syn::Type::Path(_)));

            let g = Group::new(Delimiter::None, quote!((f64)));
            let wrapped: syn::Type = syn::parse2(TokenStream::from(TokenTree::Group(g))).unwrap();
            let peeled = peel_type_wrappers(&wrapped);
            assert!(matches!(peeled, syn::Type::Path(_)));
            assert_eq!(quote!(#peeled).to_string(), "f64");
        }
    }

    mod canonical_type_key {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use quote::quote;

        use super::super::canonical_type_key;

        #[test]
        fn normalizes_parens_groups_brackets_braces_and_raw_idents() {
            let plain: syn::Type = syn::parse_quote!(Wide);
            let paren: syn::Type = syn::parse_quote!((Wide));
            let raw: syn::Type = syn::parse_quote!(r#Wide);
            let g = Group::new(Delimiter::None, quote!(Wide));
            let grouped: syn::Type = syn::parse2(TokenStream::from(TokenTree::Group(g))).unwrap();
            assert_eq!(canonical_type_key(&plain), "I:Wide|");
            assert_eq!(canonical_type_key(&paren), "I:Wide|");
            assert_eq!(canonical_type_key(&raw), "I:Wide|");
            assert_eq!(canonical_type_key(&grouped), "I:Wide|");

            let inner_g = Group::new(Delimiter::None, quote!(r#type));
            let arr_ty: syn::Type = syn::parse2(quote!(([#inner_g; { 1 + 1 }], u8))).unwrap();
            assert_eq!(
                canonical_type_key(&arr_ty),
                "G:(G:[I:r#type|P:;:a|G:{L:1|P:+:a|L:1|}|]|P:,:a|I:u8|)|"
            );

            // Distinct widening targets that previously collapsed must stay distinct.
            let const_cast: syn::Type = syn::parse_quote!(<Tag<{ true as usize }> as Choose>::Wide);
            let const_ident: syn::Type = syn::parse_quote!(<Tag<{ trueasusize }> as Choose>::Wide);
            assert_ne!(canonical_type_key(&const_cast), canonical_type_key(&const_ident));

            // Raw keywords (`r#true`) name ordinary identifiers rather than keywords (`true`).
            let literal: syn::Type = syn::parse_quote!(Tag<{ true }>);
            let constant: syn::Type = syn::parse_quote!(Tag<{ r#true }>);
            assert_ne!(canonical_type_key(&literal), canonical_type_key(&constant));

            let mac_two: syn::Type = syn::parse_quote!(pick!(a b));
            let mac_one: syn::Type = syn::parse_quote!(pick!(ab));
            assert_ne!(canonical_type_key(&mac_two), canonical_type_key(&mac_one));

            let mac_inner_two: syn::Type = syn::parse_quote!(pick!([a b]));
            let mac_inner_one: syn::Type = syn::parse_quote!(pick!([ab]));
            assert_ne!(canonical_type_key(&mac_inner_two), canonical_type_key(&mac_inner_one));

            let mac_joint: syn::Type = syn::parse_quote!(pick!(=>));
            let mac_alone: syn::Type = syn::parse_quote!(pick!(= >));
            assert_ne!(canonical_type_key(&mac_joint), canonical_type_key(&mac_alone));

            let mac_raw: syn::Type = syn::parse_quote!(pick!(r#ab));
            let mac_plain: syn::Type = syn::parse_quote!(pick!(ab));
            assert_ne!(canonical_type_key(&mac_raw), canonical_type_key(&mac_plain));

            let mac_suffixed: syn::Type = syn::parse_quote!(pick!(1u8));
            let mac_split: syn::Type = syn::parse_quote!(pick!(1 u8));
            assert_ne!(canonical_type_key(&mac_suffixed), canonical_type_key(&mac_split));

            // Local `macro_rules! name { ... }` preserves rawness & token boundaries inside body.
            let mdef_raw: syn::Type = syn::parse_quote!(
                [u8; {
                    macro_rules! w {
                        (r#ab) => {
                            1
                        };
                    }
                    w!(r#ab)
                }]
            );
            let mdef_plain: syn::Type = syn::parse_quote!(
                [u8; {
                    macro_rules! w {
                        (ab) => {
                            1
                        };
                    }
                    w!(ab)
                }]
            );
            assert_ne!(canonical_type_key(&mdef_raw), canonical_type_key(&mdef_plain));
            let non_mdef: syn::Type = syn::parse_quote!([u8; { foo + bar(1) }]);
            assert!(canonical_type_key(&non_mdef).contains("I:foo|P:+:a|I:bar|"));

            // Invisible None-group inside macro args stays distinct from unwrapped tokens,
            // and non-macro `if !{ ... }` inside a const expression does not trigger macro mode.
            let mac_none_g = Group::new(Delimiter::None, quote!(a));
            let mac_grouped: syn::Type = syn::parse2(quote!(pick!(#mac_none_g))).unwrap();
            let mac_unwrapped: syn::Type = syn::parse_quote!(pick!(a));
            assert_ne!(canonical_type_key(&mac_grouped), canonical_type_key(&mac_unwrapped));

            let const_not_block: syn::Type =
                syn::parse_quote!([u8; { if !{ false } { 1 } else { 2 } }]);
            assert!(canonical_type_key(&const_not_block).contains("P:!:a|G:{I:false|}|"));
        }
    }

    mod fresh_hygienic_ident {
        use std::collections::BTreeSet;

        use super::super::fresh_hygienic_ident;

        #[test]
        fn appends_underscores_until_outside_reserved() {
            let mut reserved = BTreeSet::new();
            assert_eq!(fresh_hygienic_ident("__verin_x", &reserved).to_string(), "__verin_x");
            reserved.insert("__verin_x".to_owned());
            reserved.insert("__verin_x_".to_owned());
            assert_eq!(fresh_hygienic_ident("__verin_x", &reserved).to_string(), "__verin_x__");
        }
    }

    mod emit_local_masks {
        use super::super::{emit_local_masks, hygienic_ident};

        #[test]
        fn emits_used_fn_masks_without_lint_overrides() {
            assert!(emit_local_masks(&[]).is_empty());
            let a = hygienic_ident("__verin_a");
            let b = hygienic_ident("__verin_b");
            let rendered = emit_local_masks(&[&a, &b]).to_string();
            assert!(rendered.contains("fn __verin_a () { }"));
            assert!(rendered.contains("fn __verin_b () { }"));
            assert!(rendered.contains("let _ = __verin_a as fn () ;"));
            assert!(rendered.contains("let _ = __verin_b as fn () ;"));
            assert!(!rendered.contains("allow"));
        }
    }

    mod deprecated_helpers {
        use quote::quote;

        use super::super::{
            deprecated_allow_attr, domain_allow, extract_deprecated_attrs, has_deprecated_attr,
            relax_deprecated_expect, wrap_deprecated_allow,
        };

        #[test]
        fn relaxes_only_expected_deprecation_lints() {
            let relaxed = |tokens: proc_macro2::TokenStream| {
                let item: syn::ItemStruct = syn::parse2(quote!(#tokens struct A;)).unwrap();
                let attrs = relax_deprecated_expect(&item.attrs);
                quote!(#(#attrs)*).to_string()
            };
            for (attrs, expected) in [
                (quote!(#[expect(deprecated)]), quote!(#[allow(deprecated)])),
                (quote!(#[expect(deprecated, reason = "r")]), quote!(#[allow(deprecated)])),
                (
                    quote!(#[expect(dead_code, deprecated, reason = "r")] #[inline]),
                    quote!(#[expect(dead_code, reason = "r")] #[allow(deprecated)] #[inline]),
                ),
                (
                    quote!(#[cfg_attr(all(), doc = "x", expect(deprecated), expect(dead_code))]),
                    quote!(
                        #[cfg_attr(all(), doc = "x")]
                        #[cfg_attr(all(), expect(dead_code))]
                        #[cfg_attr(all(), allow(deprecated))]
                    ),
                ),
            ] {
                assert_eq!(relaxed(attrs), expected.to_string());
            }
            let kept = quote!(
                #[doc = "x"]
                #[allow(deprecated)]
                #[expect(dead_code)]
                #[cfg_attr(all(), expect(dead_code), inline)]
            );
            assert_eq!(relaxed(kept.clone()), kept.to_string());
        }

        #[test]
        fn allows_deprecated_field_types_when_caller_allows_or_deprecates() {
            let plain = domain_allow(&[syn::parse_quote!(#[allow(dead_code)])]);
            assert_eq!(plain.to_string(), "");
            for attr in [
                syn::parse_quote!(#[deprecated]),
                syn::parse_quote!(#[allow(deprecated)]),
                syn::parse_quote!(#[expect(deprecated)]),
            ] {
                assert_eq!(domain_allow(&[attr]).to_string(), "# [allow (deprecated)]");
            }
        }

        #[test]
        fn detects_and_wraps_deprecated_attributes() {
            let plain: Vec<syn::Attribute> = vec![syn::parse_quote!(#[doc = "x"])];
            let direct: Vec<syn::Attribute> = vec![syn::parse_quote!(#[deprecated = "old"])];
            let raw: Vec<syn::Attribute> = vec![syn::parse_quote!(#[r#deprecated])];
            let cfg_dep: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[cfg_attr(all(), deprecated(note = "n"))])];
            let cfg_other: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[cfg_attr(all(), doc = "x")])];
            let cfg_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[cfg_attr])];

            assert!(!has_deprecated_attr(&plain));
            assert!(!has_deprecated_attr(&cfg_other));
            assert!(!has_deprecated_attr(&cfg_path));
            assert!(has_deprecated_attr(&direct));
            assert!(has_deprecated_attr(&raw));
            assert!(has_deprecated_attr(&cfg_dep));

            assert_eq!(extract_deprecated_attrs(&plain).len(), 0);
            assert_eq!(extract_deprecated_attrs(&direct).len(), 1);
            assert_eq!(extract_deprecated_attrs(&raw).len(), 1);
            assert_eq!(extract_deprecated_attrs(&cfg_dep).len(), 1);

            assert!(deprecated_allow_attr(false).is_empty());
            assert_eq!(deprecated_allow_attr(true).to_string(), "# [allow (deprecated)]");

            assert!(wrap_deprecated_allow(true, quote!()).is_empty());
            assert_eq!(wrap_deprecated_allow(false, quote!(impl A {})).to_string(), "impl A { }");
            let wrapped = wrap_deprecated_allow(true, quote!(impl A {})).to_string();
            assert!(wrapped.contains("# [allow (deprecated)] const _ : () = { impl A { } } ;"));
        }
    }

    mod parse_cfg_attr_metas {
        use quote::quote;

        use super::super::parse_cfg_attr_metas;

        #[test]
        fn skips_literal_and_predicate_conditions_and_parses_nested_metas() {
            let lit = parse_cfg_attr_metas(quote!(true, derive(Deserialize), cfg(any())));
            assert_eq!(lit.len(), 2);
            let pred = parse_cfg_attr_metas(quote!(all(feature = "a"), verin(1..=5)));
            assert_eq!(pred.len(), 1);
            let eq_cond = parse_cfg_attr_metas(quote!(feature = "a", allow(dead_code)));
            assert_eq!(eq_cond.len(), 1);
            assert_eq!(parse_cfg_attr_metas(quote!(true)).len(), 0);
            assert_eq!(parse_cfg_attr_metas(quote!(true, 1 + 2)).len(), 0);
        }
    }

    mod is_macro_invocation_head {
        use proc_macro2::{Delimiter, Group, Punct, Spacing, TokenStream, TokenTree};
        use quote::format_ident;

        use super::super::is_macro_invocation_head;

        #[test]
        fn classifies_macro_heads_keywords_labels_and_delimiters() {
            let bang = Punct::new('!', Spacing::Alone);
            let plus = Punct::new('+', Spacing::Alone);
            let quote_tt = TokenTree::Punct(Punct::new('\'', Spacing::Joint));
            let plus_tt = TokenTree::Punct(plus.clone());
            let paren = Group::new(Delimiter::Parenthesis, TokenStream::new());
            let none = Group::new(Delimiter::None, TokenStream::new());

            assert!(is_macro_invocation_head(None, &format_ident!("my_mac"), &bang, &paren));
            assert!(is_macro_invocation_head(
                Some(&plus_tt),
                &format_ident!("my_mac"),
                &bang,
                &paren,
            ));
            assert!(!is_macro_invocation_head(None, &format_ident!("my_mac"), &plus, &paren));
            assert!(!is_macro_invocation_head(None, &format_ident!("my_mac"), &bang, &none));
            assert!(!is_macro_invocation_head(None, &format_ident!("if"), &bang, &paren));
            assert!(!is_macro_invocation_head(None, &format_ident!("break"), &bang, &paren));
            assert!(!is_macro_invocation_head(
                Some(&quote_tt),
                &format_ident!("done"),
                &bang,
                &paren,
            ));
        }
    }

    mod visit_expr_mut {
        use super::super::test_support::forwarded_operands;

        #[test]
        fn parenthesizes_compound_forwarded_operands_only() {
            assert_eq!(forwarded_operands("1 + 1"), "[u8 ; (1 + 1) * 2]");
            assert_eq!(forwarded_operands("&N"), "[u8 ; (& N) * 2]");
            for atom in ["N", "3", "(1 + 1)", "N ! (1 + 1)", "{ 1 + 1 }"] {
                let plain = atom.parse::<proc_macro2::TokenStream>().unwrap();
                assert_eq!(forwarded_operands(atom), format!("[u8 ; {plain} * 2]"));
            }
        }
    }

    mod none_group_needs_parens {
        use quote::quote;

        use super::super::none_group_needs_parens;

        #[test]
        fn parenthesizes_compound_expressions_and_keeps_atoms_and_non_exprs() {
            assert!(none_group_needs_parens(&quote!(1 + 2), &[]));
            assert!(none_group_needs_parens(&quote!(&x), &[]));
            assert!(!none_group_needs_parens(&quote!(x), &[]));
            assert!(!none_group_needs_parens(&quote!(42), &[]));
            assert!(!none_group_needs_parens(&quote!((1 + 2)), &[]));
            assert!(!none_group_needs_parens(&quote!((1, 2)), &[]));
            assert!(!none_group_needs_parens(&quote!([1, 2]), &[]));
            assert!(!none_group_needs_parens(&quote!({ 1 }), &[]));
            assert!(!none_group_needs_parens(
                &quote!(if c {
                    1
                }),
                &[]
            ));
            assert!(!none_group_needs_parens(&quote!(foo!(1)), &[]));
            assert!(!none_group_needs_parens(&quote!(let x = 3u8), &[]));
            assert!(!none_group_needs_parens(&quote!(pub struct), &[]));

            // Negative literals skip parens in range patterns and general contexts,
            // but keep parens before `.` method/field access and `as` casts.
            let range_tail: Vec<proc_macro2::TokenTree> = quote!(..=5).into_iter().collect();
            let method_tail: Vec<proc_macro2::TokenTree> = quote!(.abs()).into_iter().collect();
            let cast_tail: Vec<proc_macro2::TokenTree> = quote!(as u8).into_iter().collect();
            let plus_tail: Vec<proc_macro2::TokenTree> = quote!(+ x).into_iter().collect();
            let ident_tail: Vec<proc_macro2::TokenTree> = quote!(foo).into_iter().collect();
            assert!(!none_group_needs_parens(&quote!(-1), &[]));
            assert!(!none_group_needs_parens(&quote!(-1), &range_tail));
            assert!(!none_group_needs_parens(&quote!(-1), &plus_tail));
            assert!(!none_group_needs_parens(&quote!(-1), &ident_tail));
            assert!(none_group_needs_parens(&quote!(-1i8), &method_tail));
            assert!(none_group_needs_parens(&quote!(-1i8), &cast_tail));
        }
    }

    mod name_owner {
        use quote::{format_ident, quote};

        use super::super::name_owner;

        #[test]
        fn refuses_self_beside_shadowing_local_item() {
            let tag = format_ident!("Tag");
            for item in [
                quote!(
                    struct Tag;
                ),
                quote!(
                    enum r#Tag {}
                ),
                quote!(
                    type Tag = u8;
                ),
                quote!(
                    mod Tag {}
                ),
                quote!(
                    use other::Thing as Tag;
                ),
                quote!(
                    use other::Tag;
                ),
                quote!(
                    use other::Tag::{self};
                ),
                quote!(
                    use other::{
                        Width,
                        Tag::{A, self},
                    };
                ),
                quote!(
                    use other::{Thing as r#Tag, Width};
                ),
            ] {
                let forwarded = proc_macro2::Group::new(proc_macro2::Delimiter::None, item.clone());
                assert!(name_owner(quote!({ #forwarded Self::MIN }), &tag).is_err());
                let error = name_owner(quote!([u8; { #item Self::MIN }]), &tag).unwrap_err();
                assert!(error.to_string().contains("hides the type of this name"));
                let alone = quote!([u8; { #item 1 }]);
                assert_eq!(name_owner(alone.clone(), &tag).unwrap().to_string(), alone.to_string());
            }
            for glob in [
                quote!(
                    use other::*;
                ),
                quote!(
                    use other::{Width, *};
                ),
            ] {
                let error = name_owner(quote!([u8; { #glob Self::MIN }]), &tag).unwrap_err();
                assert!(error.to_string().contains("glob import may hide `Tag`"));
                let alone = quote!([u8; { #glob 1 }]);
                assert_eq!(name_owner(alone.clone(), &tag).unwrap().to_string(), alone.to_string());
                let aliased = super::super::model_owner(quote!([u8; { #glob Self::MIN }]), &tag)
                    .unwrap()
                    .to_string();
                assert!(aliased.contains("type __VerinOwner = Tag ;"), "{aliased}");
            }
        }

        #[test]
        fn names_owner_beside_non_shadowing_items_and_paths() {
            let tag = format_ident!("Tag");
            for (tokens, resolved) in [
                (quote!([u8; { Tag::A + Self::B }]), "[u8 ; { Tag :: A + Tag :: B }]"),
                (
                    quote!(
                        [u8; {
                            struct Other;
                            Self::B
                        }]
                    ),
                    "[u8 ; { struct Other ; Tag :: B }]",
                ),
                (
                    quote!(
                        ({
                            struct Tag;
                            1
                        }) + Self::B
                    ),
                    "({ struct Tag ; 1 }) + Tag :: B",
                ),
                (quote!({ Self::B + union::Tag::A }), "{ Tag :: B + union :: Tag :: A }"),
                (
                    quote!({
                        stringify!(
                            type Tag = Other;
                        );
                        Self::B
                    }),
                    "{ stringify ! (type Tag = Other ;) ; Tag :: B }",
                ),
                (quote!((Self, u8)), "(Tag , u8)"),
            ] {
                assert_eq!(name_owner(tokens, &tag).unwrap().to_string(), resolved);
            }
        }

        #[test]
        fn names_owner_after_headers_and_non_binding_uses() {
            let tag = format_ident!("Tag");
            for item in [
                quote!(
                    struct Other<T: Into<Option<u8>>> {
                        x: T,
                    }
                ),
                quote!(
                    use other::{Tag as Other, Width};
                ),
                quote!(
                    use other::Tag::{self as Other, A};
                ),
                quote!(
                    use Tag::A;
                    let Tag = 1;
                ),
            ] {
                let resolved = name_owner(quote!([u8; { #item Self::B }]), &tag).unwrap();
                assert_eq!(resolved.to_string(), quote!([u8; { #item Tag::B }]).to_string());
            }
        }
    }

    mod replace_self_tokens {
        use quote::{format_ident, quote};

        use super::super::replace_self_tokens;

        #[test]
        #[allow(clippy::too_many_lines)]
        fn replaces_outer_self_while_preserving_macros_and_nested_items() {
            let node = format_ident!("Node");
            assert_eq!(
                replace_self_tokens(quote!(Option<Box<Self>>), &node).to_string(),
                "Option < Box < Node >>"
            );
            assert_eq!(
                replace_self_tokens(quote!([u8; Self::SIZE]), &node).to_string(),
                "[u8 ; Node :: SIZE]"
            );
            assert_eq!(
                replace_self_tokens(quote!([u8; if !(Self::FLAG) { 1 } else { 2 }]), &node)
                    .to_string(),
                "[u8 ; if ! (Node :: FLAG) { 1 } else { 2 }]"
            );
            assert_eq!(
                replace_self_tokens(
                    quote!(
                        [u8; if 'done: loop {
                            break 'done !(Self::FLAG);
                        } {
                            1
                        } else {
                            2
                        }]
                    ),
                    &node,
                )
                .to_string(),
                "[u8 ; if 'done : loop { break 'done ! (Node :: FLAG) ; } { 1 } else { 2 }]"
            );
            assert_eq!(
                replace_self_tokens(quote!([u8; stringify!(Self).len()]), &node).to_string(),
                "[u8 ; stringify ! (Self) . len ()]"
            );
            assert_eq!(
                replace_self_tokens(quote!(my_mac!(Self)), &node).to_string(),
                "my_mac ! (Self)"
            );
            assert_eq!(
                replace_self_tokens(
                    quote!(
                        [u8; {
                            macro_rules! width {
                                (Self) => {
                                    2
                                };
                                ($other:ident) => {
                                    3
                                };
                            }
                            width!(Self)
                        }]
                    ),
                    &node,
                )
                .to_string(),
                "[u8 ; { macro_rules ! width { (Self) => { 2 } ; ($ other : ident) => { 3 } ; } width ! (Self) }]"
            );
            assert_eq!(
                replace_self_tokens(
                    quote!(
                        [u8; {
                            struct TupleLocal([u8; Self::K]);
                            trait LocalTrait
                            where
                                Self: Sized,
                            {
                                fn f(&self) -> Self;
                            }
                            struct Local;
                            let _ = { Self::C };
                            impl<T> Local<T> {
                                const A: usize = 2;
                                const SIZE: usize = Self::A;
                            }
                            Local::SIZE + Self::OUTER
                        }]
                    ),
                    &node,
                )
                .to_string(),
                quote!(
                    [u8; {
                        struct TupleLocal([u8; Self::K]);
                        trait LocalTrait
                        where
                            Self: Sized,
                        {
                            fn f(&self) -> Self;
                        }
                        struct Local;
                        let _ = { Node::C };
                        impl<T> Local<T> {
                            const A: usize = 2;
                            const SIZE: usize = Self::A;
                        }
                        Local::SIZE + Node::OUTER
                    }]
                )
                .to_string()
            );
            let local = quote! {
                impl<const K: usize> Width<fn() -> u8, { 1 + 1 }> for Local<{ K }>
                where
                    [u8; { K }]: Sized,
                {
                    const W: usize = Self::A;
                }
                union Pair { a: [u8; Self::A] }
            };
            assert_eq!(
                replace_self_tokens(quote!({ #local union::N + Self::B }), &node).to_string(),
                quote!({ #local union::N + Node::B }).to_string()
            );
            assert_eq!(
                replace_self_tokens(quote!(union as usize + Self::B), &node).to_string(),
                "union as usize + Node :: B"
            );
            assert_eq!(
                replace_self_tokens(quote!(Self::B + union), &node).to_string(),
                "Node :: B + union"
            );
            assert_eq!(replace_self_tokens(quote!(u8), &node).to_string(), "u8");

            // `replace_model_self` aliases `Self` outside glob imports, grouped glob imports,
            // and macro invocations inside blocks while leaving arithmetic `*` unaliased.
            let glob = super::super::replace_model_self(
                quote!(
                    [u8; {
                        use defaults::*;
                        Self::MAX
                    }]
                ),
                &node,
            )
            .to_string();
            assert!(glob.contains("type __VerinOwner = Node ;"), "{glob}");
            let grouped_glob = super::super::replace_model_self(
                quote!(
                    [u8; {
                        use defaults::{a, *};
                        Self::MAX
                    }]
                ),
                &node,
            )
            .to_string();
            assert!(grouped_glob.contains("type __VerinOwner = Node ;"), "{grouped_glob}");
            let macro_import = super::super::replace_model_self(
                quote!(
                    [u8; {
                        with_other!();
                        Self::MAX
                    }]
                ),
                &node,
            )
            .to_string();
            assert!(macro_import.contains("type __VerinOwner = Node ;"), "{macro_import}");
            let forwarded_macro =
                proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(with_other!();));
            let forwarded = super::super::replace_model_self(
                quote!([u8; { #forwarded_macro Self::MAX }]),
                &node,
            )
            .to_string();
            assert!(forwarded.contains("type __VerinOwner = Node ;"), "{forwarded}");
            let mul = super::super::replace_model_self(
                quote!(
                    [u8; {
                        use other::{A, B};
                        if !(true) { 1 } else { 2 * Self::MAX }
                    }]
                ),
                &node,
            )
            .to_string();
            assert!(!mul.contains("__VerinOwner"), "{mul}");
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
            for bad in ["", "s", "ms", "f32", "f64", "foo", "u8y", "i32q", "usize_", "u160"] {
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
            for bad in ["s", "i32q", "usize_", "u160"] {
                let err = reject_non_rust_int_suffix(bad, Span::call_site(), "ctx").unwrap_err();
                assert_eq!(err.to_string(), format!("unexpected literal suffix `{bad}` in ctx"));
            }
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
            for bad in ["u8", "foo", "f16", "f32b", "f64x", "f320", "f64_"] {
                let err = reject_non_rust_float_suffix(bad, Span::call_site(), "ctx").unwrap_err();
                assert_eq!(err.to_string(), format!("unexpected literal suffix `{bad}` in ctx"));
            }
        }
    }

    mod reject_where_clause {
        use syn::ItemStruct;

        use super::super::reject_where_clause;

        #[test]
        fn accepts_absent_and_empty_where_clause_and_rejects_non_empty() {
            let plain: ItemStruct = syn::parse_quote!(
                struct A(u8);
            );
            assert!(reject_where_clause(&plain.generics, "#[verin::domain]").is_ok());

            let empty_where: ItemStruct = syn::parse_str("struct Empty(u8) where;").unwrap();
            assert!(empty_where.generics.where_clause.is_some());
            assert!(reject_where_clause(&empty_where.generics, "#[verin::domain]").is_ok());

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

    mod validate_int_lit_suffix {
        use proc_macro2::Span;

        use super::super::{IntSuffix, validate_int_lit_suffix};

        #[test]
        fn accepts_unsuffixed_and_in_range_and_rejects_overflow_neg_unsigned_and_unknown() {
            assert_eq!(
                validate_int_lit_suffix(0, false, "", Span::call_site(), "ctx").unwrap(),
                None
            );
            assert_eq!(
                validate_int_lit_suffix(0, true, "", Span::call_site(), "ctx").unwrap(),
                None
            );
            for (val, neg, suffix, expected) in [
                (i128::from(i8::MIN), true, "i8", IntSuffix::I8),
                (i128::from(i8::MAX), false, "i8", IntSuffix::I8),
                (i128::from(i16::MIN), true, "i16", IntSuffix::I16),
                (i128::from(i32::MAX), false, "i32", IntSuffix::I32),
                (i128::from(i64::MIN), true, "i64", IntSuffix::I64),
                (i128::MIN, true, "i128", IntSuffix::I128),
                (i128::from(i64::MAX), false, "isize", IntSuffix::Isize),
                (i128::from(i64::MIN), true, "isize", IntSuffix::Isize),
                (0, false, "u8", IntSuffix::U8),
                (i128::from(u8::MAX), false, "u8", IntSuffix::U8),
                (i128::from(u16::MAX), false, "u16", IntSuffix::U16),
                (i128::from(u32::MAX), false, "u32", IntSuffix::U32),
                (i128::from(u64::MAX), false, "u64", IntSuffix::U64),
                (i128::MAX, false, "u128", IntSuffix::U128),
                (i128::from(u64::MAX), false, "usize", IntSuffix::Usize),
            ] {
                let parsed = validate_int_lit_suffix(val, neg, suffix, Span::call_site(), "ctx")
                    .unwrap()
                    .unwrap();
                assert_eq!(parsed, expected);
                assert_eq!(parsed.as_str(), suffix);
                assert_ne!(format!("{parsed:?}"), "");
            }
            for (val, neg, suffix, needle) in [
                (300, false, "u8", "overflows"),
                (128, false, "i8", "overflows"),
                (-129, true, "i8", "overflows"),
                (70_000, false, "u16", "overflows"),
                (40_000, false, "i16", "overflows"),
                (i128::from(u32::MAX) + 1, false, "u32", "overflows"),
                (i128::from(i32::MAX) + 1, false, "i32", "overflows"),
                (i128::from(u64::MAX) + 1, false, "u64", "overflows"),
                (i128::from(i64::MAX) + 1, false, "i64", "overflows"),
                (-1, true, "u8", "unary `-`"),
                (0, true, "u8", "unary `-`"),
                (0, true, "usize", "unary `-`"),
                (-1, true, "usize", "unary `-`"),
                (0, true, "u128", "unary `-`"),
                (1, false, "foo", "unexpected literal suffix"),
            ] {
                let err = validate_int_lit_suffix(val, neg, suffix, Span::call_site(), "ctx")
                    .unwrap_err()
                    .to_string();
                assert!(err.contains(needle), "expected `{needle}` in `{err}`");
            }
        }
    }

    mod validate_exact_int_suffix {
        use proc_macro2::Span;

        use super::super::{IntSuffix, validate_exact_int_suffix};

        #[test]
        fn accepts_empty_or_matching_suffix_and_rejects_mismatch_or_unknown() {
            assert!(
                validate_exact_int_suffix("", IntSuffix::U32, Span::call_site(), "ctx").is_ok()
            );
            assert!(
                validate_exact_int_suffix("u32", IntSuffix::U32, Span::call_site(), "ctx").is_ok()
            );
            let err = validate_exact_int_suffix("u8", IntSuffix::U32, Span::call_site(), "ctx")
                .unwrap_err();
            assert!(err.to_string().contains("does not match expected type `u32`"));
            assert!(
                validate_exact_int_suffix("foo", IntSuffix::U32, Span::call_site(), "ctx").is_err()
            );
        }
    }

    mod range_int_suffixes {
        use proc_macro2::Span;
        use quote::quote;

        use super::super::{IntSuffix, IntSuffixSpan, RangeIntSuffixes, emit_int_suffix_guard};

        #[test]
        fn preserves_endpoint_order_and_emits_typed_guards() {
            let lo = IntSuffixSpan { suffix: IntSuffix::U8, span: Span::call_site() };
            let hi = IntSuffixSpan { suffix: IntSuffix::U16, span: Span::call_site() };

            let empty = RangeIntSuffixes::default();
            assert!(empty.first().is_none());
            assert_eq!(empty.iter().count(), 0);

            let upper_only = RangeIntSuffixes::new(None, Some(hi));
            assert_eq!(upper_only.first().map(|e| e.suffix), Some(IntSuffix::U16));
            assert_eq!(
                upper_only.iter().map(|e| e.suffix).collect::<Vec<_>>(),
                vec![IntSuffix::U16]
            );

            let both = RangeIntSuffixes::new(Some(lo), Some(hi));
            assert_eq!(both.first().map(|e| e.suffix), Some(IntSuffix::U8));
            assert_eq!(
                both.iter().map(|e| e.suffix).collect::<Vec<_>>(),
                vec![IntSuffix::U8, IntSuffix::U16]
            );

            let guard = emit_int_suffix_guard(lo, &quote!(u16)).to_string();
            assert!(
                guard.contains("assert_int_suffix_carrier :: < u16 , :: core :: primitive :: u8"),
                "{guard}"
            );
        }
    }

    mod emit_int_suffix_guard {
        use proc_macro2::Span;
        use quote::quote;

        use super::super::{IntSuffix, IntSuffixSpan, emit_int_suffix_guard};

        #[test]
        fn emits_assert_int_suffix_carrier_const_guard() {
            let carrier = quote!(AliasU16);
            let entry = IntSuffixSpan { suffix: IntSuffix::U16, span: Span::call_site() };
            let rendered = emit_int_suffix_guard(entry, &carrier).to_string();
            assert!(
                rendered.contains(
                    "assert_int_suffix_carrier :: < AliasU16 , :: core :: primitive :: u16"
                ),
                "{rendered}"
            );
        }
    }

    mod reject_literal_attrs {
        use quote::quote;

        use super::super::{reject_literal_attrs, reject_range_attrs};

        #[test]
        fn finds_an_attribute_at_each_level() {
            let off = quote!(#[cfg(any())]);
            let group = |inner: proc_macro2::TokenStream| {
                proc_macro2::Group::new(proc_macro2::Delimiter::None, inner)
            };
            let (plain, marked) = (group(quote!(1)), group(quote!(#off 1)));
            for (expr, accepted) in [
                (quote!(1), true),
                (quote!(-1), true),
                (quote!(#plain), true),
                (quote!(MAX), true),
                (quote!(#off 1), false),
                (quote!(#off "text"), false),
                (quote!(#off -1), false),
                (quote!(-#off 1), false),
                (quote!(#off #plain), false),
                (quote!(#marked), false),
            ] {
                let parsed = syn::parse2(expr.clone()).unwrap();
                assert_eq!(reject_literal_attrs(&parsed).is_ok(), accepted, "{expr}");
                for range in
                    [quote!(#expr..=2), quote!(0..=#expr), quote!(#expr..), quote!(..=#expr)]
                {
                    let parsed = syn::parse2(range.clone()).unwrap();
                    assert_eq!(reject_range_attrs(&parsed).is_ok(), accepted, "{range}");
                }
            }
        }
    }

    mod is_transparent_repr {
        use super::super::is_transparent_repr;

        #[test]
        fn accepts_only_the_lone_hint() {
            for (attr, expected) in [
                (syn::parse_quote!(#[repr(transparent)]), true),
                (syn::parse_quote!(#[r#repr(transparent,)]), true),
                (syn::parse_quote!(#[repr(C)]), false),
                (syn::parse_quote!(#[repr(transparent, C)]), false),
                (syn::parse_quote!(#[repr(transparent, align(8))]), false),
                (syn::parse_quote!(#[repr]), false),
                (syn::parse_quote!(#[derive(transparent)]), false),
                (syn::parse_quote!(#[cfg_attr(all(), repr(transparent))]), false),
            ] {
                assert_eq!(is_transparent_repr(&attr), expected);
            }
        }
    }

    mod reject_conditional_member_attr {
        use syn::Attribute;

        use super::super::{BuiltinAttr, classify_builtin_attr, reject_conditional_member_attr};

        #[test]
        fn rejects_direct_cfg_and_nested_cfg_attr_and_allows_benign_attrs() {
            for (path, expected) in [
                (syn::parse_quote!(derive), BuiltinAttr::Derive),
                (syn::parse_quote!(r#derive), BuiltinAttr::Derive),
                (syn::parse_quote!(core::derive), BuiltinAttr::Derive),
                (syn::parse_quote!(::std::derive), BuiltinAttr::Derive),
                (syn::parse_quote!(core::prelude::v1::derive), BuiltinAttr::Derive),
                (syn::parse_quote!(::std::prelude::rust_2024::derive), BuiltinAttr::Derive),
                (syn::parse_quote!(cfg), BuiltinAttr::Cfg),
                (syn::parse_quote!(r#cfg), BuiltinAttr::Cfg),
                (syn::parse_quote!(cfg_attr), BuiltinAttr::CfgAttr),
                (syn::parse_quote!(r#cfg_attr), BuiltinAttr::CfgAttr),
                (syn::parse_quote!(::derive), BuiltinAttr::Other),
                (syn::parse_quote!(::cfg), BuiltinAttr::Other),
                (syn::parse_quote!(::cfg_attr), BuiltinAttr::Other),
                (syn::parse_quote!(rustfmt::derive), BuiltinAttr::Other),
                (syn::parse_quote!(rustfmt::r#cfg), BuiltinAttr::Other),
                (syn::parse_quote!(rustfmt::cfg_attr), BuiltinAttr::Other),
                (syn::parse_quote!(core::prelude::v2::derive), BuiltinAttr::Other),
                (syn::parse_quote!(core::prelude::v1::other), BuiltinAttr::Other),
                (syn::parse_quote!(core::other::v1::derive), BuiltinAttr::Other),
                (syn::parse_quote!(core::other), BuiltinAttr::Other),
            ] {
                let p: syn::Path = path;
                assert_eq!(classify_builtin_attr(&p), expected);
            }

            for bad in [
                syn::parse_quote!(#[cfg(test)]),
                syn::parse_quote!(#[r#cfg(test)]),
                syn::parse_quote!(#[cfg_attr(all(), cfg(test))]),
                syn::parse_quote!(#[r#cfg_attr(all(), r#cfg(test))]),
                syn::parse_quote!(#[cfg_attr(all(), cfg_attr(any(), cfg(test)))]),
                syn::parse_quote!(#[cfg_attr(all(), verin(1..=5))]),
                syn::parse_quote!(#[cfg_attr(all(), verin::check(A, "a", Self::ok))]),
            ] {
                let attr: Attribute = bad;
                assert!(reject_conditional_member_attr(&attr, "fields").is_err());
            }
            for ok in [
                syn::parse_quote!(#[doc = "hi"]),
                syn::parse_quote!(#[derive(Clone)]),
                syn::parse_quote!(#[allow(dead_code)]),
                syn::parse_quote!(#[cfg_attr(all(), allow(dead_code))]),
                syn::parse_quote!(#[cfg_attr]),
                syn::parse_quote!(#[cfg_attr(all(), 1 + 2)]),
                syn::parse_quote!(#[rustfmt::r#cfg(any())]),
                syn::parse_quote!(#[rustfmt::cfg_attr(all(), cfg(any()))]),
                syn::parse_quote!(#[rustfmt::cfg_attr(all(), verin(1..=5))]),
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

    mod is_macro_invocation_head {
        use proc_macro2::{Delimiter, Group, Punct, Spacing, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::is_macro_invocation_head;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn rejects_keywords_labels_non_bangs_and_none_groups(
                suffix in 1_u32..500_u32,
                kw_idx in 0_usize..4_usize,
            ) {
                const KWS: [&str; 4] = ["if", "while", "break", "return"];
                let mac = format_ident!("mac_{suffix}");
                let kw = format_ident!("{}", KWS[kw_idx]);
                let bang = Punct::new('!', Spacing::Alone);
                let plus = Punct::new('+', Spacing::Alone);
                let quote_tt = TokenTree::Punct(Punct::new('\'', Spacing::Joint));
                let plus_tt = TokenTree::Punct(plus.clone());
                let paren = Group::new(Delimiter::Parenthesis, TokenStream::new());
                let none = Group::new(Delimiter::None, TokenStream::new());

                prop_assert!(is_macro_invocation_head(None, &mac, &bang, &paren));
                prop_assert!(is_macro_invocation_head(Some(&plus_tt), &mac, &bang, &paren));
                prop_assert!(!is_macro_invocation_head(None, &mac, &plus, &paren));
                prop_assert!(!is_macro_invocation_head(None, &mac, &bang, &none));
                prop_assert!(!is_macro_invocation_head(None, &kw, &bang, &paren));
                prop_assert!(!is_macro_invocation_head(Some(&quote_tt), &mac, &bang, &paren));
            }
        }
    }

    mod visit_expr_mut {
        use proptest::prelude::*;

        use super::super::test_support::forwarded_operands;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parenthesizes_compound_forwarded_operands_for_any_literals(
                a in 1_u16..100,
                b in 1_u16..100,
            ) {
                prop_assert_eq!(
                    forwarded_operands(&format!("{a} + {b}")),
                    format!("[u8 ; ({a} + {b}) * 2]")
                );
                prop_assert_eq!(
                    forwarded_operands(&format!("{a}")),
                    format!("[u8 ; {a} * 2]")
                );
            }
        }
    }

    mod none_group_needs_parens {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::none_group_needs_parens;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn distinguishes_compound_expressions_from_atoms(a in 0_u32..100_u32, b in 0_u32..100_u32) {
                let id = format_ident!("v_{a}");
                prop_assert!(none_group_needs_parens(&quote!(#a + #b), &[]));
                prop_assert!(!none_group_needs_parens(&quote!(#id), &[]));
                prop_assert!(!none_group_needs_parens(&quote!(#a), &[]));
                prop_assert!(!none_group_needs_parens(&quote!((#a + #b)), &[]));
                prop_assert!(!none_group_needs_parens(&quote!((#a, #b)), &[]));
                prop_assert!(!none_group_needs_parens(&quote!([#a, #b]), &[]));
                let blk = quote!({ #a });
                prop_assert!(!none_group_needs_parens(&blk, &[]));
                prop_assert!(!none_group_needs_parens(&quote!(foo!(#a)), &[]));
                prop_assert!(!none_group_needs_parens(&quote!(pub struct), &[]));
            }
        }
    }

    mod name_owner {
        use proptest::test_runner::{Config, TestRunner};
        use quote::{format_ident, quote};

        use super::super::name_owner;

        #[test]
        fn refuses_only_shadowed_owner_in_self_scope() {
            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let flag = proptest::bool::ANY;
            let input = (0_usize..4, flag, flag, flag, flag);
            TestRunner::new(config)
                .run(&input, |(depth, same, says_self, block, import)| {
                    let owner = format_ident!("Tag");
                    let item = format_ident!("{}", if same { "Tag" } else { "Other" });
                    let start = format_ident!("{}", if says_self { "Self" } else { "Tag" });
                    let item = if import {
                        quote!(use other::{Width, Thing as #item};)
                    } else {
                        quote!(struct #item;)
                    };
                    let forwarded =
                        proc_macro2::Group::new(proc_macro2::Delimiter::None, item.clone());
                    let scope = quote!({ #forwarded (Self::MIN) });
                    proptest::prop_assert_eq!(name_owner(scope, &owner).is_err(), same);
                    let mut tokens = quote!(#item #start::MIN);
                    for _ in 0..depth {
                        tokens = quote!((#tokens));
                    }
                    let tokens = if block { quote!({ #tokens }) } else { quote!([#tokens]) };
                    for sibling in
                        [quote!(({ #item 1 })), quote!(union::Tag::A), quote!(stringify!(#item))]
                    {
                        let valid = quote!({ #sibling; Self::MIN });
                        let expected = quote!({ #sibling; Tag::MIN });
                        proptest::prop_assert_eq!(
                            name_owner(valid, &owner).unwrap().to_string(),
                            expected.to_string()
                        );
                    }
                    let named = name_owner(tokens.clone(), &owner).map(|t| t.to_string());
                    proptest::prop_assert_eq!(named.is_err(), same && says_self && block);
                    if let Ok(named) = named {
                        proptest::prop_assert_eq!(named, tokens.to_string().replace("Self", "Tag"));
                    }
                    Ok(())
                })
                .unwrap();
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
            fn rewrites_self_in_nested_types_and_preserves_macros_and_impls(n in 1_u32..500_u32) {
                let name = format_ident!("Rec{n}");
                let rec = replace_self_tokens(quote!(Option<Box<Self>>), &name).to_string();
                let arr = replace_self_tokens(quote!([u8; Self::SIZE]), &name).to_string();
                let neg = replace_self_tokens(
                    quote!([u8; if !(Self::FLAG) { 1 } else { 2 }]),
                    &name,
                )
                .to_string();
                let lbl = replace_self_tokens(
                    quote!([u8; if 'done: loop { break 'done !(Self::FLAG); } { 1 } else { 2 }]),
                    &name,
                )
                .to_string();
                let mac = replace_self_tokens(quote!([u8; stringify!(Self).len()]), &name).to_string();
                let mac_def = replace_self_tokens(
                    quote!([u8; { macro_rules! width { (Self) => { 2 }; ($other:ident) => { 3 } } width!(Self) }]),
                    &name,
                )
                .to_string();
                let nested = replace_self_tokens(
                    quote!([u8; { struct TupleLocal([u8; Self::K]); trait LocalTrait where Self: Sized { fn f(&self) -> Self; } struct Local; let _ = { Self::C }; impl<T> Local<T> { const S: usize = Self::A; } Self::B }]),
                    &name,
                )
                .to_string();
                let plain = replace_self_tokens(quote!(u16), &name).to_string();
                let non_mdef_self =
                    replace_self_tokens(quote!(foo + bar(Self)), &name).to_string();
                let expected_non_mdef_self = format!("foo + bar ({name})");
                prop_assert_eq!(non_mdef_self, expected_non_mdef_self);
                let expected_rec = format!("Option < Box < {name} >>");
                let expected_arr = format!("[u8 ; {name} :: SIZE]");
                let expected_neg = format!("[u8 ; if ! ({name} :: FLAG) {{ 1 }} else {{ 2 }}]");
                let expected_lbl = format!(
                    "[u8 ; if 'done : loop {{ break 'done ! ({name} :: FLAG) ; }} {{ 1 }} else {{ 2 }}]"
                );
                let expected_nested = format!(
                    "[u8 ; {{ struct TupleLocal ([u8 ; Self :: K]) ; trait LocalTrait where Self : Sized {{ fn f (& self) -> Self ; }} struct Local ; let _ = {{ {name} :: C }} ; impl < T > Local < T > {{ const S : usize = Self :: A ; }} {name} :: B }}]"
                );
                prop_assert_eq!(rec, expected_rec);
                prop_assert_eq!(arr, expected_arr);
                prop_assert_eq!(neg, expected_neg);
                prop_assert_eq!(lbl, expected_lbl);
                prop_assert_eq!(mac, "[u8 ; stringify ! (Self) . len ()]");
                prop_assert_eq!(
                    mac_def,
                    "[u8 ; { macro_rules ! width { (Self) => { 2 } ; ($ other : ident) => { 3 } } width ! (Self) }]"
                );
                prop_assert_eq!(nested, expected_nested);
                prop_assert_eq!(plain, "u16");
                let local = quote! {
                    impl Width<fn() -> u8, { #n }> for Local<{ #n }> { const W: usize = Self::A; }
                    union Pair { a: [u8; Self::A] }
                };
                prop_assert_eq!(
                    replace_self_tokens(quote!({ #local union::N + Self::B * #n }), &name)
                        .to_string(),
                    quote!({ #local union::N + #name::B * #n }).to_string()
                );
                prop_assert_eq!(
                    replace_self_tokens(quote!(union as usize + Self::B + union), &name)
                        .to_string(),
                    quote!(union as usize + #name::B + union).to_string()
                );
            }
        }
    }

    mod peel_type_wrappers {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::peel_type_wrappers;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn peels_arbitrary_mix_of_parens_and_none_groups(n in 1_u32..200_u32) {
                let id = format_ident!("W{n}");
                let g = Group::new(Delimiter::None, quote!((#id)));
                let wrapped: syn::Type =
                    syn::parse2(TokenStream::from(TokenTree::Group(g))).unwrap();
                let peeled = peel_type_wrappers(&wrapped);
                prop_assert!(matches!(peeled, syn::Type::Path(_)));
                prop_assert_eq!(quote!(#peeled).to_string(), id.to_string());
            }
        }
    }

    mod canonical_type_key {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::canonical_type_key;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn equalizes_plain_paren_raw_and_grouped_spellings(n in 1_u32..200_u32) {
                let id = format_ident!("Wide{n}");
                let raw_id = format_ident!("r#Wide{n}");
                let plain: syn::Type = syn::parse_quote!(#id);
                let paren: syn::Type = syn::parse_quote!((#id));
                let raw: syn::Type = syn::parse_quote!(#raw_id);
                let g = Group::new(Delimiter::None, quote!(#id));
                let grouped: syn::Type =
                    syn::parse2(TokenStream::from(TokenTree::Group(g))).unwrap();
                let expected = format!("I:{id}|");
                prop_assert_eq!(canonical_type_key(&plain), expected.as_str());
                prop_assert_eq!(canonical_type_key(&paren), expected.as_str());
                prop_assert_eq!(canonical_type_key(&raw), expected.as_str());
                prop_assert_eq!(canonical_type_key(&grouped), expected.as_str());

                let inner_g = Group::new(Delimiter::None, quote!(#raw_id));
                let composite: syn::Type =
                    syn::parse2(quote!(([#inner_g; { if !{ false } { 1 } else { 2 } }], u8)))
                        .unwrap();
                let expected_comp = format!("G:[I:{id}|P:;:a|");
                prop_assert!(canonical_type_key(&composite).contains(&expected_comp));

                let value = n % 2 == 0;
                let name = format_ident!("r#{value}");
                let literal: syn::Type = syn::parse_quote!(#id<{ #value }>);
                let constant: syn::Type = syn::parse_quote!(#id<{ #name }>);
                prop_assert_ne!(canonical_type_key(&literal), canonical_type_key(&constant));

                // Macro args preserve token boundaries, punct spacing, rawness, literals, and None groups.
                let mac_raw: syn::Type = syn::parse_quote!(pick!(#raw_id));
                let mac_plain: syn::Type = syn::parse_quote!(pick!(#id));
                prop_assert_ne!(canonical_type_key(&mac_raw), canonical_type_key(&mac_plain));

                let mac_none = Group::new(Delimiter::None, quote!(#id));
                let mac_grouped: syn::Type = syn::parse2(quote!(pick!(#mac_none))).unwrap();
                prop_assert_ne!(canonical_type_key(&mac_grouped), canonical_type_key(&mac_plain));

                let mac_joint: syn::Type = syn::parse_quote!(pick!(=> #n));
                let mac_alone: syn::Type = syn::parse_quote!(pick!(= > #n));
                prop_assert_ne!(canonical_type_key(&mac_joint), canonical_type_key(&mac_alone));

                let mdef_raw: syn::Type =
                    syn::parse_quote!([u8; { macro_rules! w { (#raw_id) => { 1 } } w!(#raw_id) }]);
                let mdef_plain: syn::Type =
                    syn::parse_quote!([u8; { macro_rules! w { (#id) => { 1 } } w!(#id) }]);
                let non_mdef: syn::Type = syn::parse_quote!([u8; { foo + bar(#n) }]);
                prop_assert!(canonical_type_key(&non_mdef).contains("I:foo|P:+:a|I:bar|"));
                prop_assert_ne!(canonical_type_key(&mdef_raw), canonical_type_key(&mdef_plain));
            }
        }
    }

    mod fresh_hygienic_ident {
        use std::collections::BTreeSet;

        use proptest::prelude::*;

        use super::super::fresh_hygienic_ident;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_returns_ident_absent_from_reserved(
                n in 1_u32..200_u32,
                collisions in 0_usize..4_usize,
            ) {
                let base = format!("__verin_p{n}");
                let mut reserved = BTreeSet::new();
                let mut cur = base.clone();
                for _ in 0..collisions {
                    reserved.insert(cur.clone());
                    cur.push('_');
                }
                let allocated = fresh_hygienic_ident(&base, &reserved).to_string();
                prop_assert!(!reserved.contains(&allocated));
                prop_assert_eq!(allocated, cur);
            }
        }
    }

    mod emit_local_masks {
        use proptest::prelude::*;

        use super::super::{emit_local_masks, hygienic_ident};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_one_fn_mask_per_identifier(n in 1_u32..200_u32) {
                prop_assert!(emit_local_masks(&[]).is_empty());
                let a = hygienic_ident(&format!("__verin_a{n}"));
                let b = hygienic_ident(&format!("__verin_b{n}"));
                let rendered = emit_local_masks(&[&a, &b]).to_string();
                let expected_a = format!("fn __verin_a{n} () {{ }}");
                let expected_b = format!("fn __verin_b{n} () {{ }}");
                prop_assert!(rendered.contains(&expected_a));
                prop_assert!(rendered.contains(&expected_b));
                prop_assert!(!rendered.contains("allow"));
            }
        }
    }

    mod deprecated_helpers {
        use proptest::prelude::*;
        use quote::quote;

        use super::super::{
            deprecated_allow_attr, extract_deprecated_attrs, has_deprecated_attr,
            wrap_deprecated_allow,
        };

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn deprecated_helpers_respect_flag_and_non_empty_tokens(is_dep in any::<bool>(), non_empty in any::<bool>()) {
                let attrs: Vec<syn::Attribute> = if is_dep {
                    vec![syn::parse_quote!(#[deprecated])]
                } else {
                    vec![syn::parse_quote!(#[doc = "ok"])]
                };
                prop_assert_eq!(has_deprecated_attr(&attrs), is_dep);
                prop_assert_eq!(extract_deprecated_attrs(&attrs).len(), usize::from(is_dep));
                prop_assert_eq!(deprecated_allow_attr(is_dep).is_empty(), !is_dep);
                let body = if non_empty { quote!(const X: u8 = 1;) } else { quote!() };
                let wrapped = wrap_deprecated_allow(is_dep, body);
                prop_assert_eq!(wrapped.to_string().contains("allow (deprecated)"), is_dep && non_empty);
            }
        }
    }

    mod parse_cfg_attr_metas {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::parse_cfg_attr_metas;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_nested_attrs_after_literal_or_ident_condition(n in 1_u32..200_u32) {
                let flag = format_ident!("f_{n}");
                prop_assert_eq!(
                    parse_cfg_attr_metas(quote!(true, cfg(#flag), derive(Deserialize))).len(),
                    2
                );
                prop_assert_eq!(parse_cfg_attr_metas(quote!(#flag, allow(dead_code))).len(), 1);
                prop_assert_eq!(
                    parse_cfg_attr_metas(quote!(feature = "a", allow(dead_code))).len(),
                    1
                );
                prop_assert!(parse_cfg_attr_metas(quote!(true)).is_empty());
                prop_assert!(parse_cfg_attr_metas(quote!(#flag, 1 + 2)).is_empty());
            }
        }
    }

    mod drain_tokens {
        use proptest::prelude::*;
        use quote::quote;

        use super::super::drain_tokens;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn drains_empty_and_arbitrary_token_sequences(a in 0_u32..500_u32, b in 0_u32..500_u32) {
                let empty = syn::parse::Parser::parse2(
                    |input: syn::parse::ParseStream<'_>| Ok(drain_tokens(input)),
                    quote!(),
                )
                .unwrap();
                prop_assert!(empty.is_empty());

                let drained = syn::parse::Parser::parse2(
                    |input: syn::parse::ParseStream<'_>| Ok(drain_tokens(input)),
                    quote!(#a, #b),
                )
                .unwrap();
                let expected = format!("{a}u32 , {b}u32");
                prop_assert_eq!(drained.to_string(), expected);
            }
        }
    }

    mod peel_expr_group {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::quote;

        use super::super::peel_expr_group;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn peels_arbitrary_nesting_depth_to_inner_expr(depth in 0_usize..4_usize, n in 0_u32..500_u32) {
                let mut ts = quote!(#n);
                for _ in 0..depth {
                    ts = TokenStream::from(TokenTree::Group(Group::new(Delimiter::None, ts)));
                }
                let expr: syn::Expr = syn::parse2(ts).unwrap();
                let peeled = peel_expr_group(&expr);
                prop_assert!(matches!(peeled, syn::Expr::Lit(_)));
                let expected = format!("{n}u32");
                prop_assert_eq!(quote!(#peeled).to_string(), expected);
            }
        }
    }

    mod peel_outer_none_groups {
        use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::peel_outer_none_groups;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn peels_only_outer_wrappers_and_keeps_inner_none_groups(
                depth in 0_usize..4_usize,
                n in 1_u32..200_u32,
            ) {
                let id = format_ident!("f{n}");
                let inner = Group::new(Delimiter::None, quote!(#n + 1));
                let brace = Group::new(Delimiter::Brace, TokenStream::from(TokenTree::Group(inner)));
                let base: TokenStream = [
                    TokenTree::Ident(id.clone()),
                    TokenTree::Group(brace),
                ]
                .into_iter()
                .collect();
                let mut ts = base;
                for _ in 0..depth {
                    ts = TokenStream::from(TokenTree::Group(Group::new(Delimiter::None, ts)));
                }
                let peeled = peel_outer_none_groups(ts);
                let expected = format!("{id} {{ {n}u32 + 1 }}");
                prop_assert_eq!(peeled.to_string(), expected);
                prop_assert!(matches!(peeled.clone().into_iter().next(), Some(TokenTree::Ident(_))));
                let dbg = format!("{peeled:?}");
                prop_assert!(dbg.contains("None"));

                let paren = TokenStream::from(TokenTree::Group(Group::new(
                    Delimiter::Parenthesis,
                    quote!(#n),
                )));
                let kept = peel_outer_none_groups(paren);
                let expected_paren = format!("({n}u32)");
                prop_assert_eq!(kept.to_string(), expected_paren);
                prop_assert!(matches!(
                    kept.into_iter().next(),
                    Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
                ));
            }
        }
    }

    mod preserve_expr_none_groups {
        use proc_macro2::{Delimiter, Group, Punct, Spacing, TokenStream, TokenTree};
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::preserve_expr_none_groups;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_compound_precedence_and_macro_opacity(
                a in 1_u8..50_u8,
                b in 1_u8..50_u8,
                c in 1_u8..50_u8,
            ) {
                let add_group = Group::new(Delimiter::None, quote!(#a + #b));
                let mul_ts: TokenStream = [
                    TokenTree::Group(add_group.clone()),
                    TokenTree::Punct(Punct::new('*', Spacing::Alone)),
                    TokenTree::Literal(proc_macro2::Literal::u8_unsuffixed(c)),
                ]
                .into_iter()
                .collect();
                let preserved = preserve_expr_none_groups(mul_ts);
                let expected = format!("({a}u8 + {b}u8) * {c}");
                prop_assert_eq!(preserved.to_string(), expected);

                let non_mac_ts: TokenStream = [
                    TokenTree::Ident(format_ident!("x")),
                    TokenTree::Punct(Punct::new('+', Spacing::Alone)),
                    TokenTree::Group(add_group.clone()),
                ]
                .into_iter()
                .collect();
                let expected_non_mac = format!("x + ({a}u8 + {b}u8)");
                prop_assert_eq!(preserve_expr_none_groups(non_mac_ts).to_string(), expected_non_mac);

                let if_not_ref: TokenStream = [
                    TokenTree::Ident(format_ident!("if")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Group(Group::new(Delimiter::None, quote!(&Limit))),
                ]
                .into_iter()
                .collect();
                prop_assert_eq!(
                    preserve_expr_none_groups(if_not_ref).to_string(),
                    "if ! (& Limit)"
                );

                let non_delim_bang: TokenStream = [
                    TokenTree::Ident(format_ident!("foo")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Group(add_group.clone()),
                ]
                .into_iter()
                .collect();
                let expected_non_delim = format!("foo ! ({a}u8 + {b}u8)");
                prop_assert_eq!(
                    preserve_expr_none_groups(non_delim_bang).to_string(),
                    expected_non_delim
                );

                let mac_def_ts: TokenStream = [
                    TokenTree::Ident(format_ident!("macro_rules")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Ident(format_ident!("width")),
                    TokenTree::Group(Group::new(
                        Delimiter::Brace,
                        TokenStream::from(TokenTree::Group(add_group.clone())),
                    )),
                ]
                .into_iter()
                .collect();
                let expected_mac_def = format!("macro_rules ! width {{ {a}u8 + {b}u8 }}");
                prop_assert_eq!(preserve_expr_none_groups(mac_def_ts).to_string(), expected_mac_def);

                let mac_def_none_ts: TokenStream = [
                    TokenTree::Ident(format_ident!("macro_rules")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Ident(format_ident!("width")),
                    TokenTree::Group(add_group.clone()),
                ]
                .into_iter()
                .collect();
                let expected_mac_none = format!("macro_rules ! width ({a}u8 + {b}u8)");
                prop_assert_eq!(
                    preserve_expr_none_groups(mac_def_none_ts).to_string(),
                    expected_mac_none
                );

                let quoted_mac_def: TokenStream = [
                    TokenTree::Punct(Punct::new('\'', Spacing::Joint)),
                    TokenTree::Ident(format_ident!("macro_rules")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Ident(format_ident!("width")),
                    TokenTree::Group(Group::new(
                        Delimiter::Brace,
                        TokenStream::from(TokenTree::Group(add_group.clone())),
                    )),
                ]
                .into_iter()
                .collect();
                let expected_quoted = format!("'macro_rules ! width {{ ({a}u8 + {b}u8) }}");
                prop_assert_eq!(
                    preserve_expr_none_groups(quoted_mac_def).to_string(),
                    expected_quoted
                );

                let mac_plus_def: TokenStream = [
                    TokenTree::Ident(format_ident!("macro_rules")),
                    TokenTree::Punct(Punct::new('+', Spacing::Alone)),
                    TokenTree::Ident(format_ident!("width")),
                    TokenTree::Group(Group::new(
                        Delimiter::Brace,
                        TokenStream::from(TokenTree::Group(add_group.clone())),
                    )),
                ]
                .into_iter()
                .collect();
                let expected_plus = format!("macro_rules + width {{ ({a}u8 + {b}u8) }}");
                prop_assert_eq!(preserve_expr_none_groups(mac_plus_def).to_string(), expected_plus);

                let mac_ts: TokenStream = [
                    TokenTree::Ident(format_ident!("select")),
                    TokenTree::Punct(Punct::new('!', Spacing::Alone)),
                    TokenTree::Group(Group::new(
                        Delimiter::Parenthesis,
                        TokenStream::from(TokenTree::Group(add_group)),
                    )),
                ]
                .into_iter()
                .collect();
                let preserved_mac = preserve_expr_none_groups(mac_ts);
                let dbg = format!("{preserved_mac:?}");
                prop_assert!(dbg.contains("None"));
                let expected_mac = format!("select ! ({a}u8 + {b}u8)");
                prop_assert_eq!(preserved_mac.to_string(), expected_mac);

                let atom = Group::new(Delimiter::None, quote!(#a));
                let non_expr = Group::new(Delimiter::None, quote!(fn(u8) -> u8));
                let ref_group = Group::new(Delimiter::None, quote!(&Limit));
                let neg_var = Group::new(Delimiter::None, quote!(-x));
                let neg_lit = Group::new(Delimiter::None, quote!(-#b));
                let cast = Group::new(Delimiter::None, quote!(#a as u16));
                let range = Group::new(Delimiter::None, quote!(#a..#b));
                let closure = Group::new(Delimiter::None, quote!(|x: u8| x));
                let assign = Group::new(Delimiter::None, quote!(x = #c));
                let brace = TokenStream::from(TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    [
                        TokenTree::Group(atom),
                        TokenTree::Group(non_expr),
                        TokenTree::Group(ref_group),
                        TokenTree::Group(neg_var),
                        TokenTree::Group(neg_lit),
                        TokenTree::Group(cast),
                        TokenTree::Group(range),
                        TokenTree::Group(closure),
                        TokenTree::Group(assign),
                    ]
                    .into_iter()
                    .collect(),
                )));
                let preserved_brace = preserve_expr_none_groups(brace);
                let expected_brace = format!(
                    "{{ {a}u8 fn (u8) -> u8 (& Limit) (- x) - {b}u8 ({a}u8 as u16) ({a}u8 .. {b}u8) (| x : u8 | x) (x = {c}u8) }}"
                );
                prop_assert_eq!(preserved_brace.to_string(), expected_brace);
            }
        }
    }

    const INT_SUFFIXES: &[&str] =
        &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize"];

    fn check_extended_suffixes(prefixes: &'static [&'static str], check: impl Fn(&str)) {
        use proptest::test_runner::{Config, TestRunner};

        let mut runner = TestRunner::new(Config {
            cases: 32,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        });
        let prefixes = proptest::sample::select(prefixes);
        runner
            .run(&(prefixes, "[a-z0-9_]{1,4}"), |(prefix, tail)| {
                check(&format!("{prefix}{tail}"));
                Ok(())
            })
            .unwrap();
    }

    mod is_rust_float_suffix {
        use proptest::prelude::*;

        use super::super::is_rust_float_suffix;

        #[test]
        fn rejects_trailing_characters() {
            super::check_extended_suffixes(&["f32", "f64"], |suffix| {
                assert!(!is_rust_float_suffix(suffix));
            });
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_exact_rust_float_suffixes(
                idx in 0_usize..2_usize,
                bad in proptest::string::string_regex("[a-z]{1,4}").expect("valid pattern"),
            ) {
                let valid = ["f32", "f64"];
                prop_assert!(is_rust_float_suffix(valid[idx]));
                let is_valid = valid.contains(&bad.as_str());
                prop_assert_eq!(is_rust_float_suffix(&bad), is_valid);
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

        #[test]
        fn rejects_trailing_characters() {
            super::check_extended_suffixes(super::INT_SUFFIXES, |suffix| {
                assert!(!is_rust_int_suffix(suffix));
            });
        }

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

        #[test]
        fn rejects_trailing_characters() {
            super::check_extended_suffixes(super::INT_SUFFIXES, |suffix| {
                let err = reject_non_rust_int_suffix(suffix, Span::call_site(), "ctx").unwrap_err();
                assert_eq!(err.to_string(), format!("unexpected literal suffix `{suffix}` in ctx"));
            });
        }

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

        #[test]
        fn rejects_trailing_characters() {
            super::check_extended_suffixes(&["f32", "f64"], |suffix| {
                let err =
                    reject_non_rust_float_suffix(suffix, Span::call_site(), "ctx").unwrap_err();
                assert_eq!(err.to_string(), format!("unexpected literal suffix `{suffix}` in ctx"));
            });
        }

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
                let empty_where: ItemStruct = syn::parse_quote!(struct #name(u8) where;);
                let constrained: ItemStruct = syn::parse_quote!(struct #name(u8) where u8: Copy;);
                prop_assert!(reject_where_clause(&plain.generics, "#[verin::domain]").is_ok());
                prop_assert!(reject_where_clause(&empty_where.generics, "#[verin::domain]").is_ok());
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
                let inert_cfg: Attribute = syn::parse_quote!(#[rustfmt::r#cfg(#flag)]);
                let inert_cfg_attr: Attribute =
                    syn::parse_quote!(#[rustfmt::cfg_attr(#flag, cfg(test))]);
                let bare_cfg_attr: Attribute = syn::parse_quote!(#[cfg_attr]);
                let bad_tokens: Attribute = syn::parse_quote!(#[cfg_attr(#flag, 1 + 2)]);
                prop_assert!(reject_conditional_member_attr(&direct, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&nested_cfg, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&nested_verin, "fields").is_err());
                prop_assert!(reject_conditional_member_attr(&benign, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&inert_cfg, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&inert_cfg_attr, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&bare_cfg_attr, "fields").is_ok());
                prop_assert!(reject_conditional_member_attr(&bad_tokens, "fields").is_ok());
            }
        }
    }

    mod validate_int_lit_suffix {
        use proc_macro2::Span;
        use proptest::prelude::*;

        use super::super::{IntSuffix, validate_int_lit_suffix};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn validates_u8_i8_usize_and_unknown_suffixes(
                ok_u8 in any::<u8>(),
                over_u8 in 256_i128..100_000_i128,
                ok_i8 in any::<i8>(),
                bad_id in "[a-z]{3,6}",
            ) {
                prop_assert_eq!(
                    validate_int_lit_suffix(i128::from(ok_u8), false, "u8", Span::call_site(), "ctx").unwrap(),
                    Some(IntSuffix::U8)
                );
                prop_assert!(
                    validate_int_lit_suffix(over_u8, false, "u8", Span::call_site(), "ctx").is_err()
                );
                prop_assert!(
                    validate_int_lit_suffix(-i128::from(ok_u8), true, "u8", Span::call_site(), "ctx").is_err()
                );
                prop_assert!(
                    validate_int_lit_suffix(-i128::from(ok_u8), true, "usize", Span::call_site(), "ctx").is_err()
                );
                prop_assert_eq!(
                    validate_int_lit_suffix(i128::from(ok_i8), ok_i8 < 0, "i8", Span::call_site(), "ctx").unwrap(),
                    Some(IntSuffix::I8)
                );
                let bad = format!("x{bad_id}");
                prop_assert!(validate_int_lit_suffix(1, false, &bad, Span::call_site(), "ctx").is_err());
            }
        }
    }

    mod validate_exact_int_suffix {
        use proc_macro2::Span;
        use proptest::prelude::*;

        use super::super::{IntSuffix, validate_exact_int_suffix};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_empty_and_matching_and_rejects_mismatched_suffix(bad_id in "[a-z]{3,6}") {
                prop_assert!(validate_exact_int_suffix("", IntSuffix::U32, Span::call_site(), "ctx").is_ok());
                prop_assert!(validate_exact_int_suffix("u32", IntSuffix::U32, Span::call_site(), "ctx").is_ok());
                prop_assert!(validate_exact_int_suffix("u8", IntSuffix::U32, Span::call_site(), "ctx").is_err());
                let bad = format!("x{bad_id}");
                prop_assert!(validate_exact_int_suffix(&bad, IntSuffix::U32, Span::call_site(), "ctx").is_err());
            }
        }
    }
}
