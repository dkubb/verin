//! AST and token-stream hygiene verifier for `verin`:
//! 1. Zero `#[coverage(...)]` or `#[cfg_attr(..., coverage(...))]` annotations
//!    anywhere in workspace crates or downstream consumers (including macro bodies).
//! 2. Zero `from_proven` references outside `crates/verin-core/src/kernel/`
//!    (including inside `verus!` and other macro bodies).
//! 3. Zero `unsafe` keywords, blocks, functions, traits, or impls anywhere in
//!    library, macro, or consumer source code (including macro bodies).
//! 4. Zero public `*Gate` exports at the `verin` crate root (`src/`).
//! 5. Zero `admit(...)`, `assume(...)`, `assume_(...)`, `assume_specification`,
//!    `uninterp`, `axiom fn`, `fndecl!`, `verus_verify`, `exec_spec_unverified`,
//!    `inline_air_stmt`, bodiless non-trait `spec fn`, or forbidden Verus
//!    directives (`external`, `external_fn_specification`, `assume_termination`,
//!    `exec_allows_no_decreases_clause`) anywhere; audited Verus TCB directives
//!    (`external_body`, `external_type_specification`,
//!    `external_trait_specification`) pinned by exact `(file, directive, count)`
//!    to the manifest in `docs/verification.md`.

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use std::str::FromStr;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use verin::TotalMap;
use walkdir::WalkDir;

use crate::cmd::{RepoRelPath, parse_repo_rel_path};

type TcbCounts = BTreeMap<(RepoRelPath, TcbDirective), NonZeroUsize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FromProvenPolicy {
    Forbid,
    AllowInKernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenScope {
    TopLevel,
    TraitBody,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TcbDirective {
    #[verin(wire = "external_body")]
    Body,
    #[verin(wire = "external_type_specification")]
    TypeSpecification,
    #[verin(wire = "external_trait_specification")]
    TraitSpecification,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TcbFile {
    #[verin(wire = "crates/verin-core/src/kernel/carrier.rs")]
    KernelCarrier,
    #[verin(wire = "crates/verin-core/src/kernel/traits.rs")]
    KernelTraits,
    #[verin(wire = "crates/verin-core/src/verus_proofs.rs")]
    VerusProofs,
    #[verin(wire = "crates/verin-macros-impl/src/verus_emit.rs")]
    VerusEmit,
}

#[verin::domain(1..=1024)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PinnedSiteCount(usize);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuditRoot {
    #[verin(wire = "src")]
    CrateRoot,
    #[verin(wire = "crates")]
    WorkspaceCrates,
    #[verin(wire = "tests/verus_consumer/src")]
    VerusConsumer,
    #[verin(wire = "tests/plain_consumer/src")]
    PlainConsumer,
    #[verin(wire = "tests/no_std_consumer/src")]
    NoStdConsumer,
    #[verin(wire = "xtask/src")]
    Xtask,
}

#[verin::domain(1..=4096)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AuditedFileCount(usize);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerusItemMacro {
    #[verin(wire = "verus")]
    Verus,
    #[verin(wire = "verus_")]
    VerusUnderscore,
    #[verin(wire = "verus_keep_ghost")]
    VerusKeepGhost,
    #[verin(wire = "verus_erase_ghost")]
    VerusEraseGhost,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForbiddenVerusMacro {
    #[verin(wire = "verus_impl")]
    VerusImpl,
    #[verin(wire = "verus_trait_impl")]
    VerusTraitImpl,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerinItemMacro {
    #[verin(wire = "closed_set")]
    ClosedSet,
    #[verin(wire = "domain")]
    Domain,
    #[verin(wire = "model")]
    Model,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForbiddenVerifierDirective {
    #[verin(wire = "external")]
    External,
    #[verin(wire = "external_derive")]
    ExternalDerive,
    #[verin(wire = "external_fn_specification")]
    ExternalFnSpecification,
    #[verin(wire = "external_trait_extension")]
    ExternalTraitExtension,
    #[verin(wire = "assume_termination")]
    AssumeTermination,
    #[verin(wire = "exec_allows_no_decreases_clause")]
    ExecAllowsNoDecreasesClause,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForbiddenSoundnessToken {
    #[verin(wire = "admit")]
    Admit,
    #[verin(wire = "assume")]
    Assume,
    #[verin(wire = "assume_")]
    AssumeUnderscore,
    #[verin(wire = "fndecl")]
    Fndecl,
    #[verin(wire = "exec_spec_unverified")]
    ExecSpecUnverified,
    #[verin(wire = "inline_air_stmt")]
    InlineAirStmt,
    #[verin(wire = "verus_verify")]
    VerusVerify,
    #[verin(wire = "assume_specification")]
    AssumeSpecification,
    #[verin(wire = "uninterp")]
    Uninterp,
}

fn soundness_token_messages() -> TotalMap<ForbiddenSoundnessToken, &'static str> {
    TotalMap::from_fn(|tok| match tok {
        ForbiddenSoundnessToken::Admit => "forbidden Verus soundness escape `admit`",
        ForbiddenSoundnessToken::Assume => "forbidden Verus soundness escape `assume`",
        ForbiddenSoundnessToken::AssumeUnderscore => "forbidden Verus soundness escape `assume_`",
        ForbiddenSoundnessToken::Fndecl => "forbidden Verus soundness escape `fndecl!`",
        ForbiddenSoundnessToken::ExecSpecUnverified => {
            "forbidden Verus TCB bypass `exec_spec_unverified`"
        }
        ForbiddenSoundnessToken::InlineAirStmt => {
            "forbidden Verus soundness escape `inline_air_stmt`"
        }
        ForbiddenSoundnessToken::VerusVerify => "forbidden Verus attribute/import `verus_verify`",
        ForbiddenSoundnessToken::AssumeSpecification => {
            "forbidden Verus soundness escape `assume_specification`"
        }
        ForbiddenSoundnessToken::Uninterp => "forbidden Verus soundness escape `uninterp`",
    })
}

/// Exact audited Verus TCB directive manifest matching `docs/verification.md`.
///
/// Key uniqueness is enforced by construction via exhaustive pattern matching.
/// Any addition, removal, or count drift fails verification until audited and
/// updated in both this manifest and `docs/verification.md`.
const fn pinned_tcb_count(file: TcbFile, directive: TcbDirective) -> Option<PinnedSiteCount> {
    match (file, directive) {
        (TcbFile::KernelCarrier, TcbDirective::Body) => Some(PinnedSiteCount::const_new::<3>()),
        (TcbFile::KernelTraits, TcbDirective::Body) => Some(PinnedSiteCount::const_new::<1>()),
        (TcbFile::VerusProofs, TcbDirective::Body) => Some(PinnedSiteCount::const_new::<7>()),
        (TcbFile::VerusProofs, TcbDirective::TraitSpecification) => {
            Some(PinnedSiteCount::const_new::<6>())
        }
        (TcbFile::VerusProofs, TcbDirective::TypeSpecification) => {
            Some(PinnedSiteCount::const_new::<47>())
        }
        (TcbFile::VerusEmit, TcbDirective::TypeSpecification) => {
            Some(PinnedSiteCount::const_new::<1>())
        }
        _ => None,
    }
}

struct HygieneVisitor {
    file: String,
    errors: Vec<String>,
}

fn ident_name(ident: &proc_macro2::Ident) -> String {
    let raw = ident.to_string();
    raw.strip_prefix("r#").unwrap_or(&raw).to_owned()
}

fn path_is_ident_raw(path: &syn::Path, target: &str) -> bool {
    path.get_ident().is_some_and(|id| ident_name(id) == target)
}

fn has_doc_hidden(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !path_is_ident_raw(attr.path(), "doc") {
            return false;
        }
        let mut found = false;
        drop(attr.parse_nested_meta(|meta| {
            if path_is_ident_raw(&meta.path, "hidden") {
                found = true;
            }
            Ok(())
        }));
        found
    })
}

fn check_public_use_tree(path_str: &str, tree: &syn::UseTree, errors: &mut Vec<String>) {
    match tree {
        syn::UseTree::Path(p) => check_public_use_tree(path_str, &p.tree, errors),
        syn::UseTree::Name(n) => {
            let name = ident_name(&n.ident);
            if name.ends_with("Gate") {
                errors.push(format!(
                    "{path_str}: forbidden public `*Gate` export `{name}` (keep inside `__private`)"
                ));
            }
        }
        syn::UseTree::Rename(r) => {
            let orig = ident_name(&r.ident);
            let rename = ident_name(&r.rename);
            if orig.ends_with("Gate") || rename.ends_with("Gate") {
                errors.push(format!(
                    "{path_str}: forbidden public `*Gate` export `{orig} as {rename}` (keep inside `__private`)"
                ));
            }
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                check_public_use_tree(path_str, item, errors);
            }
        }
        syn::UseTree::Glob(_) => {
            errors.push(format!(
                "{path_str}: forbidden public glob re-export (`pub use ...::*`) could leak `*Gate` types; list exports explicitly"
            ));
        }
    }
}

fn check_public_gate_name(
    path_str: &str,
    vis: &syn::Visibility,
    ident: &syn::Ident,
    errors: &mut Vec<String>,
) {
    if matches!(vis, syn::Visibility::Public(_)) {
        let name = ident_name(ident);
        if name.ends_with("Gate") {
            errors.push(format!(
                "{path_str}: forbidden public `*Gate` item `{name}` (keep inside `__private`)"
            ));
        }
    }
}

fn item_vis_ident_attrs(
    item: &syn::Item,
) -> Option<(&syn::Visibility, &syn::Ident, &[syn::Attribute])> {
    match item {
        syn::Item::Struct(s) => Some((&s.vis, &s.ident, &s.attrs)),
        syn::Item::Enum(e) => Some((&e.vis, &e.ident, &e.attrs)),
        syn::Item::Union(u) => Some((&u.vis, &u.ident, &u.attrs)),
        syn::Item::Type(t) => Some((&t.vis, &t.ident, &t.attrs)),
        syn::Item::Trait(t) => Some((&t.vis, &t.ident, &t.attrs)),
        syn::Item::TraitAlias(t) => Some((&t.vis, &t.ident, &t.attrs)),
        syn::Item::Const(c) => Some((&c.vis, &c.ident, &c.attrs)),
        syn::Item::Static(s) => Some((&s.vis, &s.ident, &s.attrs)),
        syn::Item::Fn(f) => Some((&f.vis, &f.sig.ident, &f.attrs)),
        syn::Item::Mod(m) => Some((&m.vis, &m.ident, &m.attrs)),
        _ => None,
    }
}

fn check_public_gate_items(path_str: &str, items: &[syn::Item], errors: &mut Vec<String>) {
    for item in items {
        if let syn::Item::Use(item_use) = item {
            if matches!(item_use.vis, syn::Visibility::Public(_))
                && !has_doc_hidden(&item_use.attrs)
            {
                check_public_use_tree(path_str, &item_use.tree, errors);
            }
            continue;
        }
        let Some((vis, ident, attrs)) = item_vis_ident_attrs(item) else {
            continue;
        };
        if has_doc_hidden(attrs) {
            continue;
        }
        check_public_gate_name(path_str, vis, ident, errors);
        if let syn::Item::Mod(m) = item
            && matches!(m.vis, syn::Visibility::Public(_))
            && let Some((_, mod_items)) = &m.content
        {
            check_public_gate_items(path_str, mod_items, errors);
        }
    }
}

struct VerusAstVisitor<'a> {
    file: &'a str,
    errors: &'a mut Vec<String>,
}

fn check_verus_macro_name(
    file: &str,
    ident: &proc_macro2::Ident,
    tokens: TokenStream,
    errors: &mut Vec<String>,
) {
    let name = ident_name(ident);
    if VerusItemMacro::parse(&name).is_ok() {
        audit_verus_macro_ast(file, tokens, errors);
    } else if let Ok(forbidden) = ForbiddenVerusMacro::parse(&name) {
        errors.push(format!(
            "{file}: forbidden un-audited Verus macro `{}!` (use `verus!` directly)",
            forbidden.as_str()
        ));
    }
}

impl<'ast> verus_syn::visit::Visit<'ast> for VerusAstVisitor<'_> {
    fn visit_item_fn(&mut self, node: &'ast verus_syn::ItemFn) {
        if matches!(node.sig.mode, verus_syn::FnMode::Spec(_) | verus_syn::FnMode::SpecChecked(_))
            && node.semi_token.is_some()
        {
            self.errors.push(format!(
                "{}: forbidden bodiless non-trait `spec fn` `{}` (uninterpreted Verus function)",
                self.file, node.sig.ident
            ));
        }
        verus_syn::visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast verus_syn::ImplItemFn) {
        if matches!(node.sig.mode, verus_syn::FnMode::Spec(_) | verus_syn::FnMode::SpecChecked(_))
            && node.semi_token.is_some()
        {
            self.errors.push(format!(
                "{}: forbidden bodiless non-trait `spec fn` `{}` (uninterpreted Verus function)",
                self.file, node.sig.ident
            ));
        }
        verus_syn::visit::visit_impl_item_fn(self, node);
    }

    fn visit_macro(&mut self, mac: &'ast verus_syn::Macro) {
        for seg in mac.path.segments.iter().rev().take(1) {
            check_verus_macro_name(self.file, &seg.ident, mac.tokens.clone(), self.errors);
        }
        verus_syn::visit::visit_macro(self, mac);
    }
}

fn audit_verus_macro_ast(file: &str, tokens: TokenStream, errors: &mut Vec<String>) {
    match verus_syn::parse2::<verus_syn::File>(tokens) {
        Ok(verus_file) => {
            let mut visitor = VerusAstVisitor { file, errors };
            verus_syn::visit::visit_file(&mut visitor, &verus_file);
        }
        Err(err) => {
            errors.push(format!("{file}: failed to parse `verus!` block with verus_syn: {err}"));
        }
    }
}

impl<'ast> Visit<'ast> for HygieneVisitor {
    fn visit_use_rename(&mut self, node: &'ast syn::UseRename) {
        let orig = ident_name(&node.ident);
        if VerusItemMacro::parse(&orig).is_ok() || ForbiddenVerusMacro::parse(&orig).is_ok() {
            self.errors.push(format!(
                "{}: forbidden aliased Verus macro import `{orig} as {}` (cannot bypass AST audit)",
                self.file, node.rename
            ));
        }
        visit::visit_use_rename(self, node);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        for seg in mac.path.segments.iter().rev().take(1) {
            check_verus_macro_name(&self.file, &seg.ident, mac.tokens.clone(), &mut self.errors);
        }
        visit::visit_macro(self, mac);
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        check_forbidden_derives_above_verin_macro(
            &self.file,
            &node.ident,
            &node.attrs,
            &[VerinItemMacro::ClosedSet],
            &mut self.errors,
        );
        visit::visit_item_enum(self, node);
    }

    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        check_forbidden_derives_above_verin_macro(
            &self.file,
            &node.ident,
            &node.attrs,
            &[VerinItemMacro::Domain, VerinItemMacro::Model],
            &mut self.errors,
        );
        visit::visit_item_struct(self, node);
    }
}

fn flatten_meta_in_order(meta: &syn::Meta, out: &mut Vec<syn::Meta>) {
    if let syn::Meta::List(list) = meta {
        let last_ident = list.path.segments.last().map(|seg| ident_name(&seg.ident));
        if last_ident.as_deref() == Some("cfg_attr") {
            let mut iter = list.tokens.clone().into_iter();
            for tt in &mut iter {
                if matches!(tt, TokenTree::Punct(ref p) if p.as_char() == ',') {
                    break;
                }
            }
            let rest: TokenStream = iter.collect();
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            if let Ok(items) = syn::parse::Parser::parse2(parser, rest) {
                for nested in &items {
                    flatten_meta_in_order(nested, out);
                }
            }
            return;
        }
    }
    out.push(meta.clone());
}

fn parse_verin_item_meta(meta: &syn::Meta, allowed: &[VerinItemMacro]) -> Option<VerinItemMacro> {
    let segs: Vec<String> = meta.path().segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    let candidate = match segs.as_slice() {
        [name] => name.as_str(),
        [.., prefix, name] if prefix == "verin" => name.as_str(),
        _ => return None,
    };
    let parsed = VerinItemMacro::parse(candidate).ok()?;
    allowed.contains(&parsed).then_some(parsed)
}

fn is_canonical_default_derive(path: &syn::Path) -> bool {
    let segs: Vec<String> = path.segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => only == "Default",
        [root, mid, leaf]
            if matches!(root.as_str(), "core" | "std") && mid == "default" && leaf == "Default" =>
        {
            true
        }
        [root, prelude, edition, leaf]
            if matches!(root.as_str(), "core" | "std")
                && prelude == "prelude"
                && matches!(
                    edition.as_str(),
                    "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024"
                )
                && leaf == "Default" =>
        {
            true
        }
        _ => false,
    }
}

fn is_canonical_deserialize_derive(path: &syn::Path) -> bool {
    let segs: Vec<String> = path.segments.iter().map(|seg| ident_name(&seg.ident)).collect();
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

fn scan_meta_for_forbidden_derive(
    file: &str,
    item_ident: &syn::Ident,
    verin_macro: VerinItemMacro,
    meta: &syn::Meta,
    errors: &mut Vec<String>,
) {
    let syn::Meta::List(list) = meta else {
        return;
    };
    let last_ident = list.path.segments.last().map(|seg| ident_name(&seg.ident));
    if last_ident.as_deref() == Some("derive") {
        let parser = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
        if let Ok(paths) = syn::parse::Parser::parse2(parser, list.tokens.clone()) {
            for path in paths {
                let forbidden = if is_canonical_deserialize_derive(&path) {
                    Some("Deserialize")
                } else if verin_macro == VerinItemMacro::Model && is_canonical_default_derive(&path)
                {
                    Some("Default")
                } else {
                    None
                };
                if let Some(trait_name) = forbidden {
                    let macro_name = verin_macro.as_str();
                    errors.push(format!(
                        "{file}: forbidden `{trait_name}` derive placed above `#[verin::{macro_name}]` on `{item_ident}` (place `#[verin::{macro_name}]` as the outermost attribute)"
                    ));
                }
            }
        }
    }
}

fn check_forbidden_derives_above_verin_macro(
    file: &str,
    item_ident: &syn::Ident,
    attrs: &[syn::Attribute],
    allowed_macros: &[VerinItemMacro],
    errors: &mut Vec<String>,
) {
    let mut flat = Vec::with_capacity(attrs.len());
    for attr in attrs {
        flatten_meta_in_order(&attr.meta, &mut flat);
    }
    for (idx, meta) in flat.iter().enumerate() {
        let mut active_after: Option<VerinItemMacro> = None;
        for later in &flat[idx + 1..] {
            if let Some(m) = parse_verin_item_meta(later, allowed_macros) {
                active_after = match active_after {
                    Some(VerinItemMacro::Model) => Some(VerinItemMacro::Model),
                    _ => Some(m),
                };
            }
        }
        if let Some(verin_macro) = active_after {
            scan_meta_for_forbidden_derive(file, item_ident, verin_macro, meta, errors);
        }
    }
}

fn record_verifier_directive(
    file: &RepoRelPath,
    directive: &str,
    tcb_counts: &mut TcbCounts,
    errors: &mut Vec<String>,
) {
    if let Ok(forbidden) = ForbiddenVerifierDirective::parse(directive) {
        errors.push(format!(
            "{}: forbidden Verus TCB/soundness directive `verifier::{}`",
            file.as_inner(),
            forbidden.as_str()
        ));
    } else if let Ok(audited) = TcbDirective::try_from(directive) {
        tcb_counts
            .entry((file.clone(), audited))
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(NonZeroUsize::MIN);
    }
}

fn scan_attr_tokens(
    file: &RepoRelPath,
    stream: TokenStream,
    tcb_counts: &mut TcbCounts,
    errors: &mut Vec<String>,
) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut rest = tokens.as_slice();
    while let [first, after @ ..] = rest {
        match first {
            TokenTree::Ident(id) => match ident_name(id).as_str() {
                "coverage" => {
                    errors.push(format!(
                        "{}: forbidden `coverage(...)` attribute (including inside `cfg_attr` or macro bodies)",
                        file.as_inner()
                    ));
                    rest = after;
                }
                "verifier" => match after {
                    [
                        TokenTree::Punct(p1),
                        TokenTree::Punct(p2),
                        TokenTree::Ident(dir),
                        tail @ ..,
                    ] if p1.as_char() == ':' && p2.as_char() == ':' => {
                        record_verifier_directive(file, &ident_name(dir), tcb_counts, errors);
                        rest = tail;
                    }
                    [TokenTree::Group(group), tail @ ..] => {
                        for inner in group.stream() {
                            if let TokenTree::Ident(dir) = inner {
                                record_verifier_directive(
                                    file,
                                    &ident_name(&dir),
                                    tcb_counts,
                                    errors,
                                );
                            }
                        }
                        rest = tail;
                    }
                    _ => rest = after,
                },
                _ => rest = after,
            },
            TokenTree::Group(group) => {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
                rest = after;
            }
            _ => rest = after,
        }
    }
}

fn split_trait_header_and_body(
    after_trait: &[TokenTree],
) -> Option<(&[TokenTree], &proc_macro2::Group, &[TokenTree])> {
    if !matches!(after_trait.first(), Some(TokenTree::Ident(_))) {
        return None;
    }
    let mut angle_depth: usize = 0;
    let mut prev_dash = false;
    for (idx, tok) in after_trait.iter().enumerate().skip(1) {
        match tok {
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
            TokenTree::Punct(p) if p.as_char() == ';' => return None,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && angle_depth == 0 => {
                return Some((&after_trait[..idx], g, &after_trait[idx + 1..]));
            }
            TokenTree::Punct(p) => prev_dash = p.as_char() == '-',
            _ => prev_dash = false,
        }
    }
    None
}

fn token_continues_spec_decl(next: Option<&TokenTree>) -> bool {
    match next {
        Some(TokenTree::Punct(p)) => matches!(
            p.as_char(),
            ';' | ','
                | ':'
                | '.'
                | '@'
                | '?'
                | '+'
                | '-'
                | '*'
                | '/'
                | '%'
                | '&'
                | '|'
                | '^'
                | '='
                | '!'
                | '<'
                | '>'
        ),
        Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Ident(next_id)) => matches!(
            ident_name(next_id).as_str(),
            "recommends"
                | "decreases"
                | "when"
                | "via"
                | "where"
                | "requires"
                | "ensures"
                | "returns"
                | "default_ensures"
                | "opens_invariants"
                | "no_unwind"
                | "else"
                | "is"
                | "matches"
                | "as"
                | "by"
                | "with"
                | "atomic"
        ),
        _ => false,
    }
}

fn has_bodiless_spec_fn(after_spec: &[TokenTree]) -> bool {
    let tail = match after_spec {
        [TokenTree::Ident(next), rest @ ..] if ident_name(next) == "fn" => rest,
        [TokenTree::Group(g), TokenTree::Ident(next), rest @ ..]
            if g.delimiter() == Delimiter::Parenthesis && ident_name(next) == "fn" =>
        {
            rest
        }
        _ => return false,
    };
    for (idx, tok) in tail.iter().enumerate() {
        match tok {
            TokenTree::Punct(p) if p.as_char() == ';' => return true,
            TokenTree::Group(g)
                if g.delimiter() == Delimiter::Brace
                    && !token_continues_spec_decl(tail.get(idx + 1)) =>
            {
                return false;
            }
            _ => {}
        }
    }
    false
}

#[allow(clippy::too_many_lines)]
fn scan_code_tokens(
    file: &RepoRelPath,
    proven_policy: FromProvenPolicy,
    scope: TokenScope,
    stream: TokenStream,
    tcb_counts: &mut TcbCounts,
    errors: &mut Vec<String>,
) {
    let file_str = file.as_inner();
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut rest = tokens.as_slice();
    while let [first, after @ ..] = rest {
        // Outer attribute `#[...]` or inner attribute `#![...]`.
        match rest {
            [TokenTree::Punct(p), TokenTree::Group(group), tail @ ..]
                if p.as_char() == '#' && group.delimiter() == Delimiter::Bracket =>
            {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
                scan_code_tokens(
                    file,
                    proven_policy,
                    TokenScope::TopLevel,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
                rest = tail;
                continue;
            }
            [TokenTree::Punct(p), TokenTree::Punct(bang), TokenTree::Group(group), tail @ ..]
                if p.as_char() == '#'
                    && bang.as_char() == '!'
                    && group.delimiter() == Delimiter::Bracket =>
            {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
                scan_code_tokens(
                    file,
                    proven_policy,
                    TokenScope::TopLevel,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
                rest = tail;
                continue;
            }
            _ => {}
        }

        match first {
            TokenTree::Ident(id) => {
                let raw_ident = id.to_string();
                let name = ident_name(id);
                match name.as_str() {
                    "trait" if raw_ident == "trait" => {
                        if let Some((header, body, tail)) = split_trait_header_and_body(after) {
                            let header_stream: TokenStream = header.iter().cloned().collect();
                            scan_code_tokens(
                                file,
                                proven_policy,
                                TokenScope::TopLevel,
                                header_stream,
                                tcb_counts,
                                errors,
                            );
                            scan_code_tokens(
                                file,
                                proven_policy,
                                TokenScope::TraitBody,
                                body.stream(),
                                tcb_counts,
                                errors,
                            );
                            rest = tail;
                            continue;
                        }
                    }
                    "unsafe" => {
                        errors.push(format!(
                            "{file_str}: forbidden `unsafe` keyword in code or macro body"
                        ));
                    }
                    "from_proven" if proven_policy == FromProvenPolicy::Forbid => {
                        errors.push(format!(
                            "{file_str}: forbidden `from_proven` reference outside crates/verin-core/src/kernel/"
                        ));
                    }
                    "spec" if scope == TokenScope::TopLevel => {
                        if has_bodiless_spec_fn(after) {
                            errors.push(format!(
                                "{file_str}: forbidden bodiless non-trait `spec fn` (uninterpreted Verus function)"
                            ));
                        }
                    }
                    "axiom" => {
                        if matches!(
                            after.first(),
                            Some(TokenTree::Ident(next))
                                if matches!(ident_name(next).as_str(), "fn" | "proof" | "spec")
                        ) {
                            errors.push(format!(
                                "{file_str}: forbidden Verus soundness escape `axiom fn`"
                            ));
                        }
                    }
                    other => {
                        if let Ok(tok) = ForbiddenSoundnessToken::parse(other) {
                            let msgs = soundness_token_messages();
                            errors.push(format!("{file_str}: {}", msgs[tok]));
                        }
                    }
                }
            }
            TokenTree::Group(group) => {
                scan_code_tokens(
                    file,
                    proven_policy,
                    TokenScope::TopLevel,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
            }
            _ => {}
        }
        rest = after;
    }
}

fn check_source(file: &RepoRelPath, source: &str, tcb_counts: &mut TcbCounts) -> Vec<String> {
    let path_str = file.as_inner();
    let mut errors = Vec::new();
    let stream = match TokenStream::from_str(source) {
        Ok(stream) => stream,
        Err(err) => {
            errors.push(format!("{path_str}: failed to lex token stream: {err}"));
            return errors;
        }
    };
    let parsed = match syn::parse2::<syn::File>(stream.clone()) {
        Ok(f) => f,
        Err(err) => {
            errors.push(format!("{path_str}: failed to parse Rust AST: {err}"));
            return errors;
        }
    };
    let proven_policy = if path_str.starts_with("crates/verin-core/src/kernel/") {
        FromProvenPolicy::AllowInKernel
    } else {
        FromProvenPolicy::Forbid
    };
    let mut visitor = HygieneVisitor { file: path_str.to_owned(), errors: Vec::new() };
    if path_str.starts_with("src/") {
        check_public_gate_items(path_str, &parsed.items, &mut visitor.errors);
    }
    visitor.visit_file(&parsed);
    errors.extend(visitor.errors);
    scan_code_tokens(file, proven_policy, TokenScope::TopLevel, stream, tcb_counts, &mut errors);
    errors
}

fn check_tcb_manifest(observed: &TcbCounts, errors: &mut Vec<String>) {
    let mut expected: BTreeMap<(&'static str, TcbDirective), PinnedSiteCount> = BTreeMap::new();
    for &file in TcbFile::members() {
        for &directive in TcbDirective::members() {
            if let Some(count) = pinned_tcb_count(file, directive) {
                expected.insert((file.as_str(), directive), count);
            }
        }
    }

    for ((file, directive), &actual) in observed {
        let dir_name = directive.as_str();
        let file_str = file.as_inner().as_str();
        match expected.get(&(file_str, *directive)) {
            None => {
                errors.push(format!(
                    "{file_str}: unrecorded Verus TCB directive `verifier::{dir_name}` ({actual} occurrence(s)) outside docs/verification.md manifest"
                ));
            }
            Some(&pinned) if actual.get() != *pinned.as_inner() => {
                errors.push(format!(
                    "{file_str}: Verus TCB directive `verifier::{dir_name}` count drift (expected {}, found {actual}; audit and update xtask/src/verify.rs + docs/verification.md)",
                    pinned.as_inner()
                ));
            }
            Some(_) => {}
        }
    }

    for (&(file, directive), &pinned) in &expected {
        if !observed.keys().any(|(obs_file, obs_dir)| {
            obs_file.as_inner().as_str() == file && *obs_dir == directive
        }) {
            errors.push(format!(
                "{file}: stale TCB manifest entry `verifier::{}` (expected {}, found 0)",
                directive.as_str(),
                pinned.as_inner()
            ));
        }
    }
}

/// Runs all AST hygiene and Verus TCB manifest checks across the repository.
pub fn run(repo_root: &Path) -> Result<(), String> {
    let mut all_errors = Vec::new();
    let mut tcb_counts: TcbCounts = BTreeMap::new();

    let per_root: TotalMap<AuditRoot, usize> = TotalMap::from_fn(|root: AuditRoot| {
        let root_str = root.as_str();
        let root_path = repo_root.join(root_str);
        if !root_path.exists() {
            all_errors.push(format!("missing required audit root `{root_str}`"));
            return 0;
        }
        let mut root_files = 0_usize;
        for entry_res in WalkDir::new(&root_path) {
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    all_errors.push(format!("{root_str}: directory walk failed: {err}"));
                    continue;
                }
            };
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let rel = match parse_repo_rel_path(repo_root, path) {
                Ok(r) => r,
                Err(err) => {
                    all_errors.push(err);
                    continue;
                }
            };
            let path_str = rel.as_inner();
            let source = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(err) => {
                    all_errors.push(format!("{path_str}: failed to read file: {err}"));
                    continue;
                }
            };
            all_errors.extend(check_source(&rel, &source, &mut tcb_counts));
            root_files += 1;
        }
        root_files
    });

    let checked_files: usize = AuditRoot::members()
        .iter()
        .filter_map(|&root| {
            let count = per_root[root];
            match AuditedFileCount::try_new(count) {
                Ok(valid) => Some(*valid.as_inner()),
                Err(err) => {
                    all_errors.push(format!(
                        "audit root `{}` audited {count} Rust files (expected 1..=4096): {err}",
                        root.as_str()
                    ));
                    None
                }
            }
        })
        .sum();

    check_tcb_manifest(&tcb_counts, &mut all_errors);

    if !all_errors.is_empty() {
        return Err(format!("VERIFY ERRORS:\n{}", all_errors.join("\n")));
    }

    let total_tcb: usize = tcb_counts.values().map(|n| n.get()).sum();
    println!(
        "verify: {checked_files} Rust files checked across {} roots, {total_tcb} pinned TCB sites verified — 0 hygiene violations",
        AuditRoot::members().len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    mod run {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        use super::super::run;
        use crate::cmd::test_support::{create_valid_fixture_repo, verus_directives, write_file};

        fn expect_violation(rel: &str, snippet: &str, needle: &str) {
            let repo = create_valid_fixture_repo("verin_v_viol");
            write_file(repo.path(), rel, snippet);
            let err = run(repo.path()).unwrap_err();
            assert!(
                err.contains(needle),
                "expected `{needle}` for {rel} snippet `{snippet}`, got:\n{err}"
            );
        }

        #[test]
        fn accepts_clean_repo_with_valid_syntax_comments_traits_and_doc_hidden_gates() {
            let repo = create_valid_fixture_repo("verin_v_clean");
            // Cover clean non-gate items, doc(hidden), private items, valid traits, nested verus,
            // kernel from_proven, valid derives below verin macro, non-verin attrs, inner attrs,
            // non-rs files, and valid bodied spec fn.
            write_file(
                repo.path(),
                "src/lib.rs",
                concat!(
                    "#![allow(dead_code)]\n",
                    "#[doc = \"docs\"]\n",
                    "#[allow(dead_code)]\n",
                    "#[doc(alias = \"ok\")]\n",
                    "pub struct DocOther;\n",
                    "#[doc(hidden)] pub mod __private { pub use verin_core::WithinGate; pub struct InternalGate; }\n",
                    "#[doc(hidden)] pub use verin_core::HiddenGate;\n",
                    "use verin_core::PrivateGate;\n",
                    "pub use verin_core::{OkType, OkOrig as OkAlias};\n",
                    "pub struct CleanStruct;\n",
                    "pub enum CleanEnum { A }\n",
                    "pub union CleanUnion { a: u8 }\n",
                    "pub type CleanType = u8;\n",
                    "pub trait CleanTrait {}\n",
                    "pub trait CleanAlias = Clone;\n",
                    "pub const CLEAN_CONST: u8 = 0;\n",
                    "pub static CLEAN_STATIC: u8 = 0;\n",
                    "pub fn clean_fn() {}\n",
                    "struct PrivateGate;\n",
                    "pub mod sub { pub fn inner_ok() {} }\n",
                    "pub mod ext_mod;\n",
                    "mod private_mod { pub struct HiddenGate; }\n",
                    "impl CleanStruct {}\n",
                ),
            );
            write_file(
                repo.path(),
                "crates/verin-core/src/kernel/ok.rs",
                "pub fn kernel_ok() { let _ = from_proven; }\n",
            );
            write_file(
                repo.path(),
                "tests/verus_consumer/src/lib.rs",
                concat!(
                    "// assume(false) admit() unsafe from_proven\n",
                    "use core::fmt::Debug as Dbg;\n",
                    "#[allow(dead_code)]\n",
                    "#[other::macro_attr]\n",
                    "#[verin::closed_set]\n",
                    "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n",
                    "pub enum CleanTier { Free }\n",
                    "#[derive(Debug, Default)]\n",
                    "#[verin::domain(1..=10)]\n",
                    "pub struct SmallOk(u8);\n",
                    "#[cfg_attr(all(), allow(dead_code))]\n",
                    "#[derive(Debug)]\n",
                    "#[verin::model]\n",
                    "pub struct ModelOk { qty: u8 }\n",
                    "#[derive(123)]\n",
                    "#[cfg_attr(all(), 123)]\n",
                    "#[verin::domain(1..=10)]\n",
                    "pub struct MalformedMeta(u8);\n",
                    "#[derive(Deserialize)]\n",
                    "#[my_crate::domain]\n",
                    "pub struct NonVerinAttr;\n",
                    "#[derive(Debug)]\n",
                    "pub struct PlainStruct;\n",
                    "macro_rules! noop { ($($t:tt)*) => {}; }\n",
                    "noop!();\n",
                    "verus! {\n",
                    "    #[verifier::opaque]\n",
                    "    pub open spec fn opaque_ok(x: int) -> bool { x > 0 }\n",
                    "    #[verifier(inline, 123)]\n",
                    "    pub open spec fn inline_ok(x: int) -> bool { x > 0 }\n",
                    "    #[verifier = \"x\"]\n",
                    "    pub fn attr_other() {}\n",
                    "    pub trait Good<F: Fn() -> (), const N: usize = { 0 }> { spec fn ok(x: int) -> bool; }\n",
                    "    pub open spec fn body_ok(x: int) -> bool { x > 0 }\n",
                    "    pub open spec(checked) fn checked_ok(x: int) -> bool { x > 0 }\n",
                    "    impl CleanTier { pub open spec fn m(x: int) -> bool { x > 0 } pub fn exec_m() {} }\n",
                    "    fn spec_not_fn() { let spec = 1; let axiom = 2; let _ = (spec, axiom); }\n",
                    "    noop!(#[verifier:+external] #[verifier+:external] #(coverage) +[coverage] #+[coverage] #!(coverage) +![coverage] trait SemiTrait; trait +; spec other; spec[checked] fn f(); spec(checked) other; spec fn no_end);\n",
                    "    noop!(trait EofTrait);\n",
                    "}\n",
                ),
            );
            write_file(repo.path(), "src/notes.txt", "not rust");
            run(repo.path()).unwrap();
        }

        const VIOLATION_CASES: &[(&str, &str, &str)] = &[
            // Coverage & verifier attributes (outer, inner, cfg_attr, macro body, raw idents, all forms).
            ("crates/verin-core/src/ex.rs", "#[coverage(off)] fn f() {}", "coverage"),
            ("crates/verin-core/src/ex.rs", "#![coverage(off)]", "coverage"),
            (
                "crates/verin-core/src/ex.rs",
                "#[cfg_attr(coverage_nightly, coverage(off))] fn f() {}",
                "coverage",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "#[cfg_attr(a, cfg_attr(b, r#coverage(off)))] fn f() {}",
                "coverage",
            ),
            ("tests/verus_consumer/src/ex.rs", "verus! { #[coverage(off)] fn f() {} }", "coverage"),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier::external] fn f() {} }",
                "verifier::external",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier::external_derive(PartialEq)] struct S; }",
                "verifier::external_derive",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { #[verifier::external_fn_specification] fn ex_f() {} }",
                "verifier::external_fn_specification",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier::external_trait_extension(Ext via ExtSpec)] trait T {} }",
                "verifier::external_trait_extension",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier::assume_termination] fn f() {} }",
                "verifier::assume_termination",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier::exec_allows_no_decreases_clause] fn f() {} }",
                "verifier::exec_allows_no_decreases_clause",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier(external_body)] fn f() {} }",
                "unrecorded",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier[external]] fn f() {} }",
                "verifier::external",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[verifier{external}] fn f() {} }",
                "verifier::external",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[cfg_attr(verus_keep_ghost, verifier(external_body))] fn f() {} }",
                "unrecorded",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { #[r#verifier::r#external_body] fn f() {} }",
                "unrecorded",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "#[verus_verify(external_body)] fn f() {}",
                "verus_verify",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "use vstd::prelude::verus_verify as vv;",
                "verus_verify",
            ),
            // Soundness tokens, unsafe, from_proven, axiom.
            ("tests/verus_consumer/src/ex.rs", "verus! { fn f() { unsafe {} } }", "unsafe"),
            (
                "tests/verus_consumer/src/ex.rs",
                "fn f() { let _ = Refined::r#from_proven(1); }",
                "from_proven",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { proof fn f() { assume(false); } }",
                "`assume`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { proof fn f() { r#assume_(false); } }",
                "`assume_`",
            ),
            ("tests/verus_consumer/src/ex.rs", "verus! { proof fn f() { (admit)(); } }", "`admit`"),
            ("crates/verin-core/src/ex.rs", "fndecl!(spec fn magic(x: int) -> int);", "`fndecl!`"),
            (
                "tests/verus_consumer/src/ex.rs",
                "vstd::contrib::exec_spec::exec_spec_unverified! { fn f() {} }",
                "`exec_spec_unverified`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { proof fn f() { inline_air_stmt!(\"(assume false)\"); } }",
                "`inline_air_stmt`",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { pub assume_specification [ core::mem::size_of::<u8> ] () -> usize; }",
                "`assume_specification`",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { pub uninterp\nspec fn magic(x: int) -> int; }",
                "`uninterp`",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { pub axiom fn bad_axiom() ensures false; }",
                "`axiom fn`",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { pub axiom proof fn bad_p() {} }",
                "`axiom fn`",
            ),
            (
                "crates/verin-core/src/ex.rs",
                "verus! { pub axiom spec fn bad_s() -> bool { true } }",
                "`axiom fn`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "#[verus_spec(with Tracked({ assume(false); }))] fn f() {}",
                "`assume`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "#![verus_spec(with Ghost({ admit(); }))]",
                "`admit`",
            ),
            // Verus macro aliasing, forbidden macros, bad verus! parse, nested macros, bodiless spec fn.
            (
                "tests/verus_consumer/src/ex.rs",
                "use vstd::prelude::verus as v;",
                "aliased Verus macro",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "use vstd::prelude::verus_impl as vi;",
                "aliased Verus macro",
            ),
            ("tests/verus_consumer/src/ex.rs", "verus_impl! { impl Foo {} }", "verus_impl!"),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus_trait_impl! { impl T for Foo {} }",
                "verus_trait_impl!",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { verus_impl! { impl Foo {} } }",
                "verus_impl!",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { fn 123() {} }",
                "failed to parse `verus!`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { spec fn magic(x: int) -> int; }",
                "`magic`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "verus! { impl Foo { pub open spec(checked) fn impl_magic(x: int) -> int; } }",
                "`impl_magic`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "custom_macro! { pub open spec fn magic(x: int) -> int recommends { x }@ >= 0; }",
                "bodiless non-trait `spec fn`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "custom_macro! { pub open spec(checked) fn m(f: spec_fn(int) -> bool) -> int recommends { f }(0); }",
                "bodiless non-trait `spec fn`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "custom_macro! { pub open spec fn m(o: Option<int>) -> int recommends if true { o } else { o } is Some; }",
                "bodiless non-trait `spec fn`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "custom_macro! { mod r#trait { pub open spec fn m(x: int) -> int; } }",
                "bodiless non-trait `spec fn`",
            ),
            (
                "tests/verus_consumer/src/ex.rs",
                "custom_macro! { trait SemiTrait; impl Foo { pub open spec fn after_semi(x: int) -> int; } }",
                "bodiless non-trait `spec fn`",
            ),
            // Public *Gate exports in src/ across all item & use forms.
            ("src/ex.rs", "pub use verin_core::WithinGate;", "`WithinGate`"),
            ("src/ex.rs", "pub use verin_core::{OkA, BadGate};", "`BadGate`"),
            (
                "src/ex.rs",
                "pub use verin_core::WithinGate as PublicGuard;",
                "WithinGate as PublicGuard",
            ),
            ("src/ex.rs", "pub use verin_core::OkA as LeakedGate;", "OkA as LeakedGate"),
            ("src/ex.rs", "pub use verin_core::*;", "glob re-export"),
            ("src/ex.rs", "pub mod prelude { pub use crate::*; }", "glob re-export"),
            ("src/ex.rs", "pub struct r#LeakGate;", "`LeakGate`"),
            ("src/ex.rs", "pub enum EnumGate { A }", "`EnumGate`"),
            ("src/ex.rs", "pub union UnionGate { a: u8 }", "`UnionGate`"),
            ("src/ex.rs", "pub type TypeGate = ();", "`TypeGate`"),
            ("src/ex.rs", "pub trait TraitGate {}", "`TraitGate`"),
            ("src/ex.rs", "pub trait AliasGate = Clone;", "`AliasGate`"),
            ("src/ex.rs", "pub const ConstGate: u8 = 0;", "`ConstGate`"),
            ("src/ex.rs", "pub static StaticGate: u8 = 0;", "`StaticGate`"),
            ("src/ex.rs", "pub fn fn_Gate() {}", "`fn_Gate`"),
            ("src/ex.rs", "pub mod ModGate {}", "`ModGate`"),
            // Derives placed above #[verin::*] macros.
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(Debug, serde::Deserialize)]\n#[verin::closed_set]\npub enum Tier { Free }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(all(), derive(r#Deserialize))]\n#[closed_set]\npub enum Tier { Free }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(true, derive(Deserialize))]\n#[verin::closed_set]\npub enum TierTrue { Free }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(true, derive(serde::Deserialize), verin::closed_set)]\npub enum TierInlineCond { Free }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(true, cfg_attr(all(), derive(Deserialize)), verin::domain(1..=10))]\npub struct DomainInlineCond(u8);",
                "`Deserialize` derive placed above `#[verin::domain]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(true, cfg_attr(true, derive(Default)))]\n#[verin::model]\npub struct OrderTrue { qty: u8 }",
                "`Default` derive placed above `#[verin::model]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(Deserialize)]\n#[verin::domain(1..=10)]\npub struct Small(u8);",
                "`Deserialize` derive placed above `#[verin::domain]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(all(), cfg_attr(all(), derive(Default)))]\n#[verin::model]\npub struct Order { qty: u8 }",
                "`Default` derive placed above `#[verin::model]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(core::default::Default)]\n#[verin::model]\npub struct OrderCore { qty: u8 }",
                "`Default` derive placed above `#[verin::model]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(::std::prelude::v1::Default)]\n#[verin::model]\npub struct OrderPrelude { qty: u8 }",
                "`Default` derive placed above `#[verin::model]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(serde_derive::Deserialize)]\n#[verin::domain(1..=10)]\npub struct DeCrate(u8);",
                "`Deserialize` derive placed above `#[verin::domain]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[derive(serde::de::Deserialize)]\n#[verin::closed_set]\npub enum DeMod { A }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(any(), verin::closed_set)]\n#[derive(serde::Deserialize)]\n#[verin::closed_set]\npub enum Concealed { Enabled }",
                "`Deserialize` derive placed above `#[verin::closed_set]`",
            ),
            (
                "tests/plain_consumer/src/ex.rs",
                "#[cfg_attr(any(), verin::model)]\n#[derive(Default)]\n#[verin::model]\npub struct ConcealedModel { qty: u8 }",
                "`Default` derive placed above `#[verin::model]`",
            ),
            // Lex and AST parse errors.
            ("src/bad_lex.rs", "pub fn f() { let s = \"unclosed; }", "failed to lex"),
            ("src/bad_ast.rs", "pub fn 123() {}", "failed to parse Rust AST"),
        ];

        #[test]
        fn rejects_all_soundness_hygiene_derive_and_gate_violations() {
            for &(rel, snippet, needle) in VIOLATION_CASES {
                expect_violation(rel, snippet, needle);
            }
        }

        #[test]
        fn rejects_tcb_drift_missing_roots_empty_roots_and_filesystem_errors() {
            // TCB count drift + stale TCB entry.
            let repo = create_valid_fixture_repo("verin_v_tcb");
            write_file(
                repo.path(),
                "crates/verin-core/src/kernel/traits.rs",
                &verus_directives(2, 0, 0),
            );
            assert!(run(repo.path()).unwrap_err().contains("count drift"));

            write_file(repo.path(), "crates/verin-core/src/kernel/traits.rs", "pub fn ok() {}\n");
            assert!(run(repo.path()).unwrap_err().contains("stale TCB manifest entry"));

            // Missing audit root + empty audit root (0 .rs files).
            let empty_repo = create_valid_fixture_repo("verin_v_roots");
            fs::remove_dir_all(empty_repo.path().join("xtask/src")).unwrap();
            fs::remove_file(empty_repo.path().join("src/lib.rs")).unwrap();
            let err = run(empty_repo.path()).unwrap_err();
            assert!(err.contains("missing required audit root `xtask/src`"));
            assert!(err.contains("audited 0 Rust files"));

            // Oversized relative path (>512 bytes) + unreadable .rs entry (directory ending in .rs)
            // + WalkDir error on unreadable subdirectory (chmod 000, restored before drop).
            let io_repo = create_valid_fixture_repo("verin_v_io");
            let long_rel =
                format!("src/{}/{}/{}.rs", "a".repeat(200), "b".repeat(200), "c".repeat(120));
            write_file(io_repo.path(), &long_rel, "pub fn ok() {}\n");
            fs::create_dir_all(io_repo.path().join("src/dir_not_file.rs")).unwrap();
            let locked = io_repo.path().join("src/locked_dir");
            fs::create_dir_all(&locked).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            let io_err = run(io_repo.path()).unwrap_err();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(io_err.contains("invalid repository-relative path"));
            assert!(io_err.contains("failed to read file"));
            assert!(io_err.contains("directory walk failed"));
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        use proptest::prelude::*;

        use super::super::{ForbiddenSoundnessToken, ForbiddenVerifierDirective, run};
        use crate::cmd::test_support::{create_valid_fixture_repo, verus_directives, write_file};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn verifies_clean_repos_and_rejects_every_hygiene_and_tcb_violation(
                ident in proptest::string::string_regex("[a-z][a-z0-9_]{1,10}")
                    .expect("valid pattern"),
                extra_tcb in 2usize..=5usize,
                tok in any::<ForbiddenSoundnessToken>(),
                dir in any::<ForbiddenVerifierDirective>(),
            ) {
                // Clean repo with rich valid Rust/Verus/doc-hidden/derives/traits passes.
                let clean = create_valid_fixture_repo("verin_vp_clean");
                write_file(
                    clean.path(),
                    "src/lib.rs",
                    &format!(
                        "#![allow(dead_code)]\n#[doc = \"d\"]\n#[allow(dead_code)] #[doc(alias = \"ok\")] pub struct DocOther;\n#[doc(hidden)] pub mod __private {{ pub use verin_core::WithinGate; pub struct InnerGate; }}\n#[doc(hidden)] pub use verin_core::HiddenGate;\nuse verin_core::PrivGate;\npub use verin_core::{{OkA, OkB as OkC}};\npub struct S_{ident};\npub enum E_{ident} {{ A }}\npub union U_{ident} {{ a: u8 }}\npub type T_{ident} = u8;\npub trait Tr_{ident} {{}}\npub trait Ta_{ident} = Clone;\npub const C_{ident}: u8 = 0;\npub static ST_{ident}: u8 = 0;\npub fn f_{ident}() {{}}\nstruct PrivGate2;\npub mod m_{ident} {{ pub fn ok() {{}} }}\npub mod ext_{ident};\nmod pm_{ident} {{ pub struct GGate; }}\nimpl S_{ident} {{}}\n"
                    ),
                );
                write_file(
                    clean.path(),
                    "crates/verin-core/src/kernel/ok.rs",
                    "pub fn k() { let _ = from_proven; }\n",
                );
                write_file(
                    clean.path(),
                    "tests/verus_consumer/src/lib.rs",
                    concat!(
                        "use core::fmt::Debug as Dbg;\n",
                        "#[allow(dead_code)]\n#[other::attr]\n#[verin::closed_set]\n#[derive(Debug)]\npub enum Tier { Free }\n",
                        "#[derive(Debug, Default)]\n#[verin::domain(1..=10)]\npub struct Small(u8);\n",
                        "#[derive(crate::tags::Default, crate::tags::Deserialize, ::Default, ::Deserialize, other::Deserialize, serde::other::Deserialize, serde::de::Other, other::de::Deserialize, fake::default::Default, core::other::Default, core::default::Other, fake::prelude::v1::Default, core::other::v1::Default, core::prelude::v2::Default, core::prelude::v1::Other)]\n#[verin::model]\npub struct AliasedModel { q: u8 }\n",
                        "#[derive(crate::tags::Deserialize)]\n#[verin::domain(1..=10)]\npub struct AliasedDomain(u8);\n",
                        "#[derive(crate::tags::Deserialize)]\n#[verin::closed_set]\npub enum AliasedSet { A }\n",
                        "#[cfg_attr(all(), allow(dead_code))]\n#[derive(Debug)]\n#[verin::model]\npub struct M { q: u8 }\n",
                        "#[derive(123)]\n#[cfg_attr(all(), 123)]\n#[verin::domain(1..=10)]\npub struct BadMeta(u8);\n",
                        "#[derive(Deserialize)]\n#[my_crate::domain]\npub struct Other;\n",
                        "#[derive(Debug)]\npub struct Plain;\n",
                        "macro_rules! noop { ($($t:tt)*) => {}; }\nnoop!();\n",
                        "verus! {\n",
                        "    #[verifier::opaque] pub open spec fn oq(x: int) -> bool { x > 0 }\n",
                        "    #[verifier(inline, 123)] pub open spec fn inl(x: int) -> bool { x > 0 }\n",
                        "    #[verifier = \"x\"] pub fn av() {}\n",
                        "    pub trait Good<F: Fn() -> (), const N: usize = { 0 }> { spec fn ok(x: int) -> bool; }\n",
                        "    pub open spec fn b(x: int) -> bool { x > 0 }\n",
                        "    pub open spec(checked) fn c(x: int) -> bool { x > 0 }\n",
                        "    impl Tier { pub open spec fn m(x: int) -> bool { x > 0 } pub fn e() {} }\n",
                        "    fn f() { let spec = 1; let axiom = 2; let _ = (spec, axiom); }\n",
                        "    noop!(#[verifier:+external] #[verifier+:external] #(coverage) +[coverage] #+[coverage] #!(coverage) +![coverage] trait SemiTrait; trait +; spec other; spec[checked] fn f(); spec(checked) other; spec fn no_end);\n",
                        "    noop!(trait EofTrait);\n",
                        "}\n",
                    ),
                );
                write_file(clean.path(), "src/readme.txt", "ignored");
                prop_assert!(run(clean.path()).is_ok());

                // Every soundness token and every forbidden verifier directive is rejected.
                let r_tok = create_valid_fixture_repo("verin_vp_tok");
                write_file(
                    r_tok.path(),
                    "tests/verus_consumer/src/bad.rs",
                    &format!("verus! {{ fn f_{ident}() {{ {}(); }} }}\n", tok.as_str()),
                );
                prop_assert!(run(r_tok.path()).unwrap_err().contains(tok.as_str()));

                let r_dir = create_valid_fixture_repo("verin_vp_dir");
                write_file(
                    r_dir.path(),
                    "tests/verus_consumer/src/bad.rs",
                    &format!("verus! {{ #[verifier::{}] fn f_{ident}() {{}} }}\n", dir.as_str()),
                );
                prop_assert!(run(r_dir.path()).unwrap_err().contains(dir.as_str()));

                // Exhaustive hygiene violations: coverage, verus_verify, verifier(...), unsafe,
                // from_proven, axiom, aliased/forbidden verus macros, bad verus!, bodiless spec fn,
                // public *Gate items, derives above verin macros, lex/parse errors.
                let snippets: &[(&str, &str, &str)] = &[
                    ("crates/verin-core/src/ex.rs", "#[coverage(off)] fn f() {}", "coverage"),
                    ("crates/verin-core/src/ex.rs", "#![coverage(off)]", "coverage"),
                    ("crates/verin-core/src/ex.rs", "#[cfg_attr(a, r#coverage(off))] fn f() {}", "coverage"),
                    ("tests/verus_consumer/src/ex.rs", "#[verus_verify(external)] fn f() {}", "verus_verify"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { #[verifier(external_body)] fn f() {} }", "unrecorded"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { fn f() { unsafe {} } }", "unsafe"),
                    ("tests/verus_consumer/src/ex.rs", "fn f() { let _ = Refined::r#from_proven(1); }", "from_proven"),
                    ("crates/verin-core/src/ex.rs", "verus! { pub axiom fn a() ensures false; }", "`axiom fn`"),
                    ("crates/verin-core/src/ex.rs", "verus! { pub axiom proof fn a() {} }", "`axiom fn`"),
                    ("crates/verin-core/src/ex.rs", "verus! { pub axiom spec fn a() -> bool { true } }", "`axiom fn`"),
                    ("tests/verus_consumer/src/ex.rs", "#[verus_spec(with Tracked({ assume(false); }))] fn f() {}", "`assume`"),
                    ("tests/verus_consumer/src/ex.rs", "#![verus_spec(with Ghost({ admit(); }))]", "`admit`"),
                    ("tests/verus_consumer/src/ex.rs", "use vstd::prelude::verus as v;", "aliased Verus macro"),
                    ("tests/verus_consumer/src/ex.rs", "use vstd::prelude::verus_impl as vi;", "aliased Verus macro"),
                    ("tests/verus_consumer/src/ex.rs", "verus_impl! { impl F {} }", "verus_impl!"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { verus_trait_impl! { impl T for F {} } }", "verus_trait_impl!"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { fn 123() {} }", "failed to parse `verus!`"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { spec fn magic(x: int) -> int; }", "`magic`"),
                    ("tests/verus_consumer/src/ex.rs", "verus! { impl F { pub open spec(checked) fn im(x: int) -> int; } }", "`im`"),
                    ("tests/verus_consumer/src/ex.rs", "custom! { pub open spec fn m(x: u8) -> int recommends { x }@ >= 0; }", "bodiless"),
                    ("tests/verus_consumer/src/ex.rs", "custom! { pub open spec(checked) fn m(f: spec_fn(int)->bool) -> int recommends { f }(0); }", "bodiless"),
                    ("tests/verus_consumer/src/ex.rs", "custom! { pub open spec fn m(o: Option<int>) -> int recommends if true { o } else { o } is Some; }", "bodiless"),
                    ("tests/verus_consumer/src/ex.rs", "custom! { mod r#trait { pub open spec fn m(x: int) -> int; } }", "bodiless"),
                    ("tests/verus_consumer/src/ex.rs", "custom! { trait SemiTrait; impl Foo { pub open spec fn after_semi(x: int) -> int; } }", "bodiless"),
                    ("src/ex.rs", "pub use verin_core::WithinGate;", "`WithinGate`"),
                    ("src/ex.rs", "pub use verin_core::{OkA, BadGate};", "`BadGate`"),
                    ("src/ex.rs", "pub use verin_core::WithinGate as PubG;", "WithinGate as PubG"),
                    ("src/ex.rs", "pub use verin_core::OkA as BadGate;", "OkA as BadGate"),
                    ("src/ex.rs", "pub use verin_core::*;", "glob re-export"),
                    ("src/ex.rs", "pub mod p { pub use crate::*; }", "glob re-export"),
                    ("src/ex.rs", "pub struct r#LeakGate;", "`LeakGate`"),
                    ("src/ex.rs", "pub enum EGate { A }", "`EGate`"),
                    ("src/ex.rs", "pub union UGate { a: u8 }", "`UGate`"),
                    ("src/ex.rs", "pub type TGate = ();", "`TGate`"),
                    ("src/ex.rs", "pub trait TrGate {}", "`TrGate`"),
                    ("src/ex.rs", "pub trait AliasGate = Clone;", "`AliasGate`"),
                    ("src/ex.rs", "pub const CGate: u8 = 0;", "`CGate`"),
                    ("src/ex.rs", "pub static SGate: u8 = 0;", "`SGate`"),
                    ("src/ex.rs", "pub fn fGate() {}", "`fGate`"),
                    ("src/ex.rs", "pub mod MGate {}", "`MGate`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(Deserialize)]\n#[verin::closed_set]\npub enum T { A }", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[cfg_attr(all(), derive(Deserialize))]\n#[domain(1..=2)]\npub struct S(u8);", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[cfg_attr(true, derive(Deserialize))]\n#[domain(1..=2)]\npub struct STrue(u8);", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[cfg_attr(true, derive(serde::Deserialize), verin::closed_set)]\npub enum CondSet { A }", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[cfg_attr(true, cfg_attr(all(), derive(Deserialize)), verin::domain(1..=2))]\npub struct NestedCond(u8);", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(Default)]\n#[verin::model]\npub struct M { a: u8 }", "`Default`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(core::default::Default)]\n#[verin::model]\npub struct Mc { a: u8 }", "`Default`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(::std::prelude::v1::Default)]\n#[verin::model]\npub struct Mp { a: u8 }", "`Default`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(serde_derive::Deserialize)]\n#[verin::domain(1..=2)]\npub struct Sd(u8);", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[derive(serde::de::Deserialize)]\n#[verin::closed_set]\npub enum Sdm { A }", "`Deserialize`"),
                    ("src/bad_lex.rs", "pub fn f() { \"unclosed }", "failed to lex"),
                    ("src/bad_ast.rs", "pub fn 123() {}", "failed to parse Rust AST"),
                ];
                let batch = create_valid_fixture_repo("verin_vp_batch");
                let mut expected_hits = Vec::with_capacity(snippets.len());
                for (i, &(rel, snippet, needle)) in snippets.iter().enumerate() {
                    let unique_rel = rel.replace(".rs", &format!("_{i}.rs"));
                    write_file(batch.path(), &unique_rel, snippet);
                    expected_hits.push((unique_rel, needle));
                }
                let batch_err = run(batch.path()).unwrap_err();
                for (unique_rel, needle) in expected_hits {
                    prop_assert!(
                        batch_err.lines().any(|line| line.contains(&unique_rel) && line.contains(needle)),
                        "missing `{unique_rel}` with `{needle}` in:\n{batch_err}"
                    );
                }

                // TCB drift, stale manifest, missing/empty roots, and filesystem errors.
                let r_tcb = create_valid_fixture_repo("verin_vp_tcb");
                write_file(
                    r_tcb.path(),
                    "crates/verin-core/src/kernel/traits.rs",
                    &verus_directives(extra_tcb, 0, 0),
                );
                prop_assert!(run(r_tcb.path()).unwrap_err().contains("count drift"));
                write_file(r_tcb.path(), "crates/verin-core/src/kernel/traits.rs", "pub fn ok() {}\n");
                prop_assert!(run(r_tcb.path()).unwrap_err().contains("stale TCB manifest entry"));

                let r_io = create_valid_fixture_repo("verin_vp_io");
                fs::remove_dir_all(r_io.path().join("xtask/src")).unwrap();
                fs::remove_file(r_io.path().join("src/lib.rs")).unwrap();
                let long_rel = format!("crates/{}/{}/{}.rs", "a".repeat(200), "b".repeat(200), "c".repeat(120));
                write_file(r_io.path(), &long_rel, "pub fn ok() {}\n");
                fs::create_dir_all(r_io.path().join("crates/dir_not_file.rs")).unwrap();
                let locked = r_io.path().join("crates/locked_dir");
                fs::create_dir_all(&locked).unwrap();
                fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
                let io_err = run(r_io.path()).unwrap_err();
                fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
                prop_assert!(io_err.contains("missing required audit root"));
                prop_assert!(io_err.contains("audited 0 Rust files"));
                prop_assert!(io_err.contains("invalid repository-relative path"));
                prop_assert!(io_err.contains("failed to read file"));
                prop_assert!(io_err.contains("directory walk failed"));
            }
        }
    }
}
