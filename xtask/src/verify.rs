//! AST and token-stream hygiene verifier for `verin`:
//! 1. Zero `#[coverage(...)]` or `#[cfg_attr(..., coverage(...))]` annotations
//!    anywhere in workspace crates or downstream consumers (including macro bodies).
//! 2. Zero `from_proven` references outside `crates/verin-core/src/kernel/`
//!    (including inside `verus!` and other macro bodies).
//! 3. Zero `unsafe` keywords, blocks, functions, traits, or impls anywhere in
//!    library, macro, or consumer source code (including macro bodies).
//! 4. Check explicit public `*Gate` names in `src/` without expanding macros or resolving aliases.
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

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use verin::TotalMap;
use walkdir::WalkDir;

use crate::cmd::{RepoRelPath, parse_repo_rel_path};

type TcbCounts = BTreeMap<(RepoRelPath, TcbDirective), NonZeroUsize>;
type TcbManifest = BTreeMap<(TcbFile, TcbDirective), PinnedSiteCount>;

const TCB_LEDGER: &str = "docs/verification.md";
const TCB_TABLE_HEADER: &str = "| File | Directive | Count | Purpose |";
const TCB_TABLE_RULE: &str = "| --- | --- | --- | --- |";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FromProvenPolicy {
    Forbid,
    AllowInKernel,
}

enum ScanMode<'a> {
    Full { proven_policy: FromProvenPolicy, tcb_counts: &'a mut TcbCounts },
    CoverageOnly,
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
    #[verin(wire = "tests/feature_matrix/src")]
    FeatureMatrix,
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
        (TcbFile::KernelTraits | TcbFile::VerusEmit, TcbDirective::Body) => {
            Some(PinnedSiteCount::const_new::<1>())
        }
        (TcbFile::VerusProofs, TcbDirective::Body) => Some(PinnedSiteCount::const_new::<7>()),
        (TcbFile::VerusProofs, TcbDirective::TraitSpecification) => {
            Some(PinnedSiteCount::const_new::<6>())
        }
        (TcbFile::VerusProofs, TcbDirective::TypeSpecification) => {
            Some(PinnedSiteCount::const_new::<47>())
        }
        (TcbFile::VerusEmit, TcbDirective::TypeSpecification) => {
            Some(PinnedSiteCount::const_new::<2>())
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

/// Returns whether any `#[doc(...)]` attribute contains a bare `hidden` entry,
/// parsing each entry as a full `syn::Meta` so valued entries (`alias = ...` or
/// `alias(...)`) do not stop scanning before `hidden`. Malformed lists fail closed.
fn has_doc_hidden(attrs: &[syn::Attribute]) -> bool {
    let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
    attrs.iter().any(|attr| {
        path_is_ident_raw(attr.path(), "doc")
            && attr.parse_args_with(parser).is_ok_and(|entries| {
                entries.iter().any(|entry| {
                    matches!(entry, syn::Meta::Path(path) if path_is_ident_raw(path, "hidden"))
                })
            })
    })
}

// Check the names written at the export site. Private alias chains and macro
// expansions require name resolution and are outside this syntax check.
fn check_export(
    path_str: &str,
    ident: &syn::Ident,
    alias: Option<&syn::Ident>,
    errors: &mut Vec<String>,
) {
    let name = ident_name(ident);
    let rename = alias.map(ident_name);
    if name.ends_with("Gate") || rename.as_ref().is_some_and(|s| s.ends_with("Gate")) {
        let export = match rename {
            Some(alias) => format!("{name} as {alias}"),
            None => name,
        };
        errors.push(format!(
            "{path_str}: forbidden public `*Gate` export `{export}` (keep inside `__private`)"
        ));
    }
}

fn check_public_use_tree(
    path_str: &str,
    tree: &syn::UseTree,
    parent: Option<&syn::Ident>,
    errors: &mut Vec<String>,
) {
    fn source<'a>(ident: &'a syn::Ident, parent: Option<&'a syn::Ident>) -> &'a syn::Ident {
        if ident == "self" { parent.unwrap_or(ident) } else { ident }
    }
    match tree {
        syn::UseTree::Path(p) => check_public_use_tree(path_str, &p.tree, Some(&p.ident), errors),
        syn::UseTree::Name(n) => check_export(path_str, source(&n.ident, parent), None, errors),
        syn::UseTree::Rename(r) => {
            check_export(path_str, source(&r.ident, parent), Some(&r.rename), errors);
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                check_public_use_tree(path_str, item, parent, errors);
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
        if let syn::Item::ExternCrate(e) = item {
            if matches!(e.vis, syn::Visibility::Public(_)) && !has_doc_hidden(&e.attrs) {
                check_export(path_str, &e.ident, e.rename.as_ref().map(|(_, alias)| alias), errors);
            }
            continue;
        }
        if let syn::Item::Use(item_use) = item {
            if matches!(item_use.vis, syn::Visibility::Public(_))
                && !has_doc_hidden(&item_use.attrs)
            {
                check_public_use_tree(path_str, &item_use.tree, None, errors);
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
        check_conditional_clone(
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
        check_conditional_clone(
            &self.file,
            &node.ident,
            &node.attrs,
            &[VerinItemMacro::Domain, VerinItemMacro::Model],
            &mut self.errors,
        );
        visit::visit_item_struct(self, node);
    }
}

/// Builtin attribute classification for derive-order checks.
enum BuiltinAttr {
    CfgAttr,
    Derive,
    Other,
}

/// Only bare `cfg_attr` activates attributes; outside known tool namespaces,
/// any path ending in `derive` may re-export the builtin.
fn classify_builtin_attr(path: &syn::Path) -> BuiltinAttr {
    let segs: Vec<String> = path.segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    match skip_crate_local(&segs) {
        ["cfg_attr"] => BuiltinAttr::CfgAttr,
        [root, _, ..] if is_tool_root(root) => BuiltinAttr::Other,
        [.., "derive"] => BuiltinAttr::Derive,
        _ => BuiltinAttr::Other,
    }
}

fn flatten_meta_in_order(meta: &syn::Meta, out: &mut Vec<syn::Meta>) {
    if let syn::Meta::List(list) = meta
        && matches!(classify_builtin_attr(&list.path), BuiltinAttr::CfgAttr)
    {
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
    out.push(meta.clone());
}

/// Drops leading `crate`, `self`, and `super` segments so crate-local
/// re-exports are classified by their remaining path.
fn skip_crate_local<S: AsRef<str>>(segs: &[S]) -> &[S] {
    let local =
        segs.iter().take_while(|seg| matches!(seg.as_ref(), "crate" | "self" | "super")).count();
    let (_, rest) = segs.split_at(local);
    rest
}

/// Known inert tool attribute roots whose nested paths are metadata.
fn is_tool_root(root: &str) -> bool {
    matches!(root, "clippy" | "miri" | "rust_analyzer" | "rustfmt" | "verifier" | "verus")
}

fn parse_verin_item_meta(meta: &syn::Meta, allowed: &[VerinItemMacro]) -> Option<VerinItemMacro> {
    let segs: Vec<String> = meta.path().segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    let candidate = match skip_crate_local(&segs) {
        [name] => name.as_str(),
        [root, _, ..] if is_tool_root(root) => return None,
        [.., root, name] if root == "verin" => name.as_str(),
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
    if matches!(classify_builtin_attr(&list.path), BuiltinAttr::Derive) {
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
                        "{file}: forbidden `{trait_name}` derive placed above `#[verin::{macro_name}]` on `{item_ident}` (remove the derive; if this name is another derive, rename its import, or use a `self::` path if the import is at module level)"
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

/// Whether an attribute inside a `cfg_attr` cannot alter later derives.
///
/// Permits standard derives, Verin macros, known tool attributes, and built-in
/// item attributes. Crate-local paths to `derive` could name an arbitrary macro
/// and are rejected.
fn keeps_later_derives(meta: &syn::Meta, allowed_macros: &[VerinItemMacro]) -> bool {
    let path = meta.path();
    let segs: Vec<String> = path.segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    // A path through another module can be a macro that only shares the name.
    if let [_] | ["verin", _] = skip_crate_local(&segs)
        && parse_verin_item_meta(meta, allowed_macros).is_some()
    {
        return true;
    }
    match segs.as_slice() {
        ["verin", "check"] => true,
        [root, _, ..] if is_tool_root(root) => path.leading_colon.is_none(),
        [
            "allow" | "cfg" | "deny" | "deprecated" | "doc" | "expect" | "forbid" | "must_use"
            | "non_exhaustive" | "repr" | "warn",
        ] => path.leading_colon.is_none(),
        // A possible re-export can also be an unrelated attribute macro.
        ["derive"]
        | ["core" | "std", "derive"]
        | [
            "core" | "std",
            "prelude",
            "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024" | "rust_future",
            "derive",
        ] => true,
        _ => false,
    }
}

/// Whether an attribute is a derive mentioning `Clone` under any path.
fn derives_clone(meta: &syn::Meta) -> bool {
    let parser = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
    matches!(classify_builtin_attr(meta.path()), BuiltinAttr::Derive)
        && meta.require_list().and_then(|list| list.parse_args_with(parser)).is_ok_and(|paths| {
            paths
                .iter()
                .any(|path| path.segments.last().is_some_and(|s| ident_name(&s.ident) == "Clone"))
        })
}

/// Reject any `cfg_attr` on a Verin item that could cause plain Rust and Verus
/// to disagree on `Clone`.
fn check_conditional_clone(
    file: &str,
    item_ident: &syn::Ident,
    attrs: &[syn::Attribute],
    allowed_macros: &[VerinItemMacro],
    errors: &mut Vec<String>,
) {
    let mut flat = Vec::with_capacity(attrs.len());
    for attr in attrs {
        let conditional = matches!(classify_builtin_attr(attr.path()), BuiltinAttr::CfgAttr);
        let mut metas = Vec::new();
        flatten_meta_in_order(&attr.meta, &mut metas);
        flat.extend(metas.into_iter().map(|meta| (conditional, meta)));
    }
    if !flat.iter().any(|(_, meta)| parse_verin_item_meta(meta, allowed_macros).is_some()) {
        return;
    }
    let mut clone_follows = false;
    for (conditional, meta) in flat.iter().rev() {
        let clone = derives_clone(meta);
        if *conditional && clone {
            errors.push(format!(
                "{file}: forbidden `Clone` derive in a `cfg_attr` on Verin item `{item_ident}` (plain Rust and Verus could disagree about `Clone`; remove the condition and keep the paths of the derive)"
            ));
        } else if *conditional && clone_follows && !keeps_later_derives(meta, allowed_macros) {
            errors.push(format!(
                "{file}: forbidden attribute in a `cfg_attr` before the `Clone` derive on Verin item `{item_ident}` (it could remove the derive for only one of plain Rust and Verus; move it below `#[derive(Clone)]`)"
            ));
        }
        clone_follows |= clone;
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

/// Scans one attribute body (`path`, `path(...)`, or `path = ...`). A cfg
/// predicate activates nothing, so `cfg(...)` is skipped and
/// `cfg_attr(predicate, attrs...)` scans only the attributes it activates.
/// A body with a macro fragment is not parsed; see `scan_fragment_attr`.
/// Attributes embedded inside arguments are scanned separately by
/// `scan_code_tokens`.
fn scan_attr_meta(
    file: &RepoRelPath,
    stream: TokenStream,
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    if has_fragment(stream.clone()) {
        scan_fragment_attr(file, stream, mode, errors);
        return;
    }
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    if let [TokenTree::Ident(id), TokenTree::Group(args)] = tokens.as_slice()
        && args.delimiter() == Delimiter::Parenthesis
    {
        match ident_name(id).as_str() {
            "cfg" => return,
            "cfg_attr" => {
                let args: Vec<TokenTree> = args.stream().into_iter().collect();
                for activated in args.split(is_comma).skip(1) {
                    scan_attr_meta(file, activated.iter().cloned().collect(), mode, errors);
                }
                return;
            }
            _ => {}
        }
    }
    scan_attr_head(file, &tokens, mode, errors);
}

fn is_comma(token: &TokenTree) -> bool {
    matches!(token, TokenTree::Punct(p) if p.as_char() == ',')
}

/// Whether a token stream holds a `$` anywhere, including inside groups.
fn has_fragment(stream: TokenStream) -> bool {
    stream.into_iter().any(|token| match token {
        TokenTree::Punct(p) => p.as_char() == '$',
        TokenTree::Group(group) => has_fragment(group.stream()),
        TokenTree::Ident(_) | TokenTree::Literal(_) => false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepSep {
    None,
    Hash,
    Bang,
    Other,
}

struct ParsedRepetition<'a> {
    body: TokenStream,
    nullable: bool,
    can_repeat: bool,
    sep: RepSep,
    tail: &'a [TokenTree],
}

fn is_rep_op(ch: char, allow_optional: bool) -> bool {
    matches!(ch, '*' | '+') || (allow_optional && ch == '?')
}

fn is_two_char_punct(c0: char, c1: char) -> bool {
    matches!(
        (c0, c1),
        ('+' | '-' | '*' | '/' | '%' | '^' | '&' | '|' | '=' | '!' | '<' | '>', '=')
            | ('&', '&')
            | ('|', '|')
            | ('<', '<' | '-')
            | ('>' | '-' | '=', '>')
            | ('.', '.')
            | (':', ':')
    )
}

fn is_three_char_punct(c0: char, c1: char, c2: char) -> bool {
    matches!((c0, c1, c2), ('.', '.', '=' | '.') | ('<', '<', '=') | ('>', '>', '='))
}

/// Whether `group` is the `[doc = "..."]` bracket group produced by
/// `proc_macro2` for a doc comment (`/** ... */`, `/// ...`, `/*! ... */`,
/// `//! ...`), which `rustc` accepts as a single-token repetition separator.
fn is_doc_attr_group(group: &proc_macro2::Group) -> bool {
    if group.delimiter() != Delimiter::Bracket {
        return false;
    }
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    matches!(
        tokens.as_slice(),
        [TokenTree::Ident(id), TokenTree::Punct(eq), TokenTree::Literal(_)]
            if ident_name(id) == "doc" && eq.as_char() == '='
    )
}

/// Parses a multi-token Rust repetition separator (3-char or 2-char joint
/// punctuation, lifetime `'a`, or outer/inner doc comment `#[doc = ...]` /
/// `#![doc = ...]`) followed by `*` or `+`, returning `(nullable, tail)`.
fn parse_multi_token_sep(tail: &[TokenTree]) -> Option<(bool, &[TokenTree])> {
    // 1. 3-character Rust punctuation separator (`..=`, `...`, `<<=`, `>>=`).
    if let [
        TokenTree::Punct(p0),
        TokenTree::Punct(p1),
        TokenTree::Punct(p2),
        TokenTree::Punct(op),
        after @ ..,
    ] = tail
        && p0.spacing() == Spacing::Joint
        && p1.spacing() == Spacing::Joint
        && is_three_char_punct(p0.as_char(), p1.as_char(), p2.as_char())
        && is_rep_op(op.as_char(), false)
    {
        return Some((op.as_char() == '*', after));
    }
    // 2. 2-character Rust punctuation separator (`+=`, `=>`, `::`, `->`, etc.).
    if let [TokenTree::Punct(p0), TokenTree::Punct(p1), TokenTree::Punct(op), after @ ..] = tail
        && p0.spacing() == Spacing::Joint
        && is_two_char_punct(p0.as_char(), p1.as_char())
        && is_rep_op(op.as_char(), false)
    {
        return Some((op.as_char() == '*', after));
    }
    // 3. Lifetime separator (`'a`).
    if let [TokenTree::Punct(tick), TokenTree::Ident(_), TokenTree::Punct(op), after @ ..] = tail
        && tick.as_char() == '\''
        && tick.spacing() == Spacing::Joint
        && is_rep_op(op.as_char(), false)
    {
        return Some((op.as_char() == '*', after));
    }
    // 4. Outer (`/** ... */`, `/// ...`) or inner (`/*! ... */`, `//! ...`) doc comment separator.
    if let [TokenTree::Punct(hash), TokenTree::Group(doc), TokenTree::Punct(op), after @ ..] = tail
        && hash.as_char() == '#'
        && is_doc_attr_group(doc)
        && is_rep_op(op.as_char(), false)
    {
        return Some((op.as_char() == '*', after));
    }
    if let [
        TokenTree::Punct(hash),
        TokenTree::Punct(bang),
        TokenTree::Group(doc),
        TokenTree::Punct(op),
        after @ ..,
    ] = tail
        && hash.as_char() == '#'
        && bang.as_char() == '!'
        && is_doc_attr_group(doc)
        && is_rep_op(op.as_char(), false)
    {
        return Some((op.as_char() == '*', after));
    }
    None
}

/// Parses a `macro_rules!` repetition `$( ... ) <op>` (`*`, `+`, `?`) or
/// `$( ... ) <sep> <op>` (`*`, `+`) where `<sep>` is a known single Rust
/// non-delimiter separator token (lifetime `'a`, doc comment, ident, literal,
/// or exact 1/2/3-char Rust punctuation token other than `*`, `+`, `?`).
///
/// Multi-character tokens starting with `+` or `*` (such as `+=` in
/// `$($x)+=*`) are matched before a bare operator, while `$($x)**` parses the
/// first `*` as the operator and leaves the second `*` in `tail` just as
/// `rustc` does. Unrecognized separators return `None` so callers fail closed.
fn parse_repetition(tokens: &[TokenTree]) -> Option<ParsedRepetition<'_>> {
    let [TokenTree::Punct(dollar), TokenTree::Group(rep), tail @ ..] = tokens else {
        return None;
    };
    if dollar.as_char() != '$' || rep.delimiter() != Delimiter::Parenthesis {
        return None;
    }
    if let Some((nullable, after)) = parse_multi_token_sep(tail) {
        return Some(ParsedRepetition {
            body: rep.stream(),
            nullable,
            can_repeat: true,
            sep: RepSep::Other,
            tail: after,
        });
    }
    // Bare operator with no separator (`*`, `+`, `?`).
    if let [TokenTree::Punct(op), after @ ..] = tail
        && is_rep_op(op.as_char(), true)
    {
        return Some(ParsedRepetition {
            body: rep.stream(),
            nullable: op.as_char() != '+',
            can_repeat: op.as_char() != '?',
            sep: RepSep::None,
            tail: after,
        });
    }
    // Single-token ident, literal, or 1-char punctuation separator before `*`/`+`.
    match tail {
        [TokenTree::Ident(_) | TokenTree::Literal(_), TokenTree::Punct(op), after @ ..]
            if is_rep_op(op.as_char(), false) =>
        {
            Some(ParsedRepetition {
                body: rep.stream(),
                nullable: op.as_char() == '*',
                can_repeat: true,
                sep: RepSep::Other,
                tail: after,
            })
        }
        [TokenTree::Punct(p), TokenTree::Punct(op), after @ ..]
            if !is_rep_op(p.as_char(), true) && is_rep_op(op.as_char(), false) =>
        {
            let sep = match p.as_char() {
                '#' => RepSep::Hash,
                '!' => RepSep::Bang,
                _ => RepSep::Other,
            };
            Some(ParsedRepetition {
                body: rep.stream(),
                nullable: op.as_char() == '*',
                can_repeat: true,
                sep,
                tail: after,
            })
        }
        _ => None,
    }
}

/// Whether a `macro_rules!` fragment specifier is guaranteed to emit at least
/// one token and cannot emit a bare `!` (unlike `vis`, `tt`, or `ty`).
fn is_solid_fragment_kind(kind: &str) -> bool {
    matches!(
        kind,
        "ident"
            | "literal"
            | "lifetime"
            | "block"
            | "item"
            | "meta"
            | "path"
            | "stmt"
            | "expr"
            | "expr_2021"
            | "pat"
            | "pat_param"
    )
}

/// Collects metavariable solidity bindings (`$name:kind`) from a `macro_rules!`
/// arm matcher. Conflicting bindings combine conservatively (`&=`).
fn collect_matcher_var_solidity(stream: TokenStream, out: &mut BTreeMap<String, bool>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut rest = tokens.as_slice();
    while let [first, after @ ..] = rest {
        if let [
            TokenTree::Punct(dollar),
            TokenTree::Ident(var),
            TokenTree::Punct(colon),
            TokenTree::Ident(kind),
            tail @ ..,
        ] = rest
            && dollar.as_char() == '$'
            && colon.as_char() == ':'
        {
            let solid = is_solid_fragment_kind(&ident_name(kind));
            out.entry(ident_name(var)).and_modify(|prev| *prev &= solid).or_insert(solid);
            rest = tail;
            continue;
        }
        if let TokenTree::Group(group) = first {
            collect_matcher_var_solidity(group.stream(), out);
        }
        rest = after;
    }
}

fn is_solid_var(name: &str, solid_vars: &BTreeMap<String, bool>) -> bool {
    solid_vars.get(name).copied().unwrap_or(false)
}

/// Fail-closed helper that collects every bracket group at any depth in
/// `tokens` when a `$( ... )` repetition has an unrecognized separator.
fn collect_all_bracket_groups(tokens: &[TokenTree], out: &mut Vec<TokenStream>) {
    for token in tokens {
        if let TokenTree::Group(group) = token {
            if group.delimiter() == Delimiter::Bracket {
                out.push(group.stream());
            } else {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                collect_all_bracket_groups(&inner, out);
            }
        }
    }
}

/// Whether `tokens` can expand to nothing (or only `!` / possibly-empty or `!`
/// metavariables / nullable or emptyable repetitions) so a preceding `#` can
/// still attach to a bracket group following `tokens`.
fn can_expand_empty(tokens: &[TokenTree], solid_vars: &BTreeMap<String, bool>) -> bool {
    let mut rest = tokens;
    while !rest.is_empty() {
        if let Some(rep) = parse_repetition(rest) {
            if !rep.nullable {
                let inner_tokens: Vec<TokenTree> = rep.body.into_iter().collect();
                if !can_expand_empty(&inner_tokens, solid_vars) {
                    return false;
                }
            }
            rest = rep.tail;
            continue;
        }
        match rest {
            [TokenTree::Punct(bang), tail @ ..] if bang.as_char() == '!' => {
                rest = tail;
            }
            [TokenTree::Punct(dollar), TokenTree::Ident(var), tail @ ..]
                if dollar.as_char() == '$' =>
            {
                if is_solid_var(&ident_name(var), solid_vars) {
                    return false;
                }
                rest = tail;
            }
            _ => return false,
        }
    }
    true
}

/// Whether a repetition body can end with a top-level `#` (or `#!`) that is not
/// attached to a bracket group and has only emptyable tokens after it, so it
/// could combine with a bracket group following the repetition (or starting the
/// next iteration of the same repetition).
///
/// Only top-level tokens and nested `macro_rules!` repetitions are scanned: a
/// `#` inside a non-repetition group such as `stringify!(# $tag)` stays inside
/// its delimiters and cannot attach to an outer `[...]`.
fn ends_with_unattached_hash(stream: TokenStream, solid_vars: &BTreeMap<String, bool>) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut rest = tokens.as_slice();
    while let [_, after @ ..] = rest {
        if let Some(rep) = parse_repetition(rest) {
            let body_tokens: Vec<TokenTree> = rep.body.clone().into_iter().collect();
            let emits_trailing_hash = ends_with_unattached_hash(rep.body, solid_vars)
                || (rep.sep == RepSep::Hash && can_expand_empty(&body_tokens, solid_vars));
            if emits_trailing_hash && can_expand_empty(rep.tail, solid_vars) {
                return true;
            }
            rest = rep.tail;
            continue;
        }
        if let [TokenTree::Punct(dollar), TokenTree::Group(rep), ..] = rest
            && dollar.as_char() == '$'
            && rep.delimiter() == Delimiter::Parenthesis
            && ends_with_unattached_hash(rep.stream(), solid_vars)
        {
            return true;
        }
        match rest {
            [TokenTree::Punct(p), TokenTree::Group(g), tail @ ..]
                if p.as_char() == '#' && g.delimiter() == Delimiter::Bracket =>
            {
                rest = tail;
            }
            [TokenTree::Punct(p), TokenTree::Punct(b), TokenTree::Group(g), tail @ ..]
                if p.as_char() == '#'
                    && b.as_char() == '!'
                    && g.delimiter() == Delimiter::Bracket =>
            {
                rest = tail;
            }
            [TokenTree::Punct(p), tail @ ..] if p.as_char() == '#' => {
                if can_expand_empty(tail, solid_vars) {
                    return true;
                }
                rest = tail;
            }
            _ => rest = after,
        }
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttrScan {
    HitBracket,
    CanBeEmpty,
    Blocked,
}

/// Collects every bracket group that could attach directly to a preceding `#`
/// (or repetition ending in `#`) across optional `!`, metavariables (`$x`),
/// and `macro_rules!` repetitions. Nullable repetitions (`*` / `?`) and
/// emptyable `+` repetitions keep scanning past the repetition so an optional
/// `$([allow($lint)])?` cannot hide a following `[coverage(off)]`. If a
/// `$( ... )` repetition has an unrecognized separator, fails closed by
/// scanning both the repetition body and all subsequent bracket groups.
fn collect_fragment_attr_bodies(
    tokens: &[TokenTree],
    solid_vars: &BTreeMap<String, bool>,
    out: &mut Vec<TokenStream>,
) -> AttrScan {
    let mut rest = tokens;
    while !rest.is_empty() {
        if let Some(rep) = parse_repetition(rest) {
            let inner_tokens: Vec<TokenTree> = rep.body.into_iter().collect();
            let outcome = collect_fragment_attr_bodies(&inner_tokens, solid_vars, out);
            if !rep.nullable && outcome != AttrScan::CanBeEmpty {
                return outcome;
            }
            rest = rep.tail;
            continue;
        }
        if let [TokenTree::Punct(dollar), TokenTree::Group(rep), tail @ ..] = rest
            && dollar.as_char() == '$'
            && rep.delimiter() == Delimiter::Parenthesis
        {
            let inner_tokens: Vec<TokenTree> = rep.stream().into_iter().collect();
            let _ = collect_fragment_attr_bodies(&inner_tokens, solid_vars, out);
            collect_all_bracket_groups(tail, out);
            return AttrScan::HitBracket;
        }
        match rest {
            [TokenTree::Group(group), ..] if group.delimiter() == Delimiter::Bracket => {
                out.push(group.stream());
                return AttrScan::HitBracket;
            }
            [TokenTree::Punct(bang), tail @ ..] if bang.as_char() == '!' => {
                rest = tail;
            }
            [TokenTree::Punct(dollar), TokenTree::Ident(var), tail @ ..]
                if dollar.as_char() == '$' =>
            {
                if is_solid_var(&ident_name(var), solid_vars) {
                    return AttrScan::Blocked;
                }
                rest = tail;
            }
            _ => return AttrScan::Blocked,
        }
    }
    AttrScan::CanBeEmpty
}

/// Finds every candidate attribute body after `#` (or `#!`) when a `$` fragment
/// comes first, as in `# $($a)* [...]`, `#! $x [...]`,
/// `# $([...] fn f() {})+`, or `# $([allow($lint)])? [coverage(off)]`.
fn fragment_attr_bodies(
    after_hash: &[TokenTree],
    solid_vars: &BTreeMap<String, bool>,
) -> Vec<TokenStream> {
    let after_bang = match after_hash {
        [TokenTree::Punct(bang), rest @ ..] if bang.as_char() == '!' => rest,
        _ => after_hash,
    };
    if !matches!(after_bang.first(), Some(TokenTree::Punct(p)) if p.as_char() == '$') {
        return Vec::new();
    }
    let mut out = Vec::new();
    let _ = collect_fragment_attr_bodies(after_bang, solid_vars, &mut out);
    out
}

/// Fails closed on an attribute body with a macro fragment (`$name` or
/// `$( ... )`). A fragment can expand to nothing or to any tokens, so the
/// shape of such a body is not known. Every `coverage` name and every
/// verifier directive name in it, at any depth, gets the diagnostic the
/// directive would get. The name right after a `$` is a metavariable, not
/// an expanded token, so it is skipped.
fn scan_fragment_attr(
    file: &RepoRelPath,
    stream: TokenStream,
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    let mut after_dollar = false;
    for token in stream {
        match &token {
            TokenTree::Group(group) => scan_fragment_attr(file, group.stream(), mode, errors),
            TokenTree::Ident(ident) if !after_dollar => match ident_name(ident).as_str() {
                "coverage" => errors.push(coverage_diagnostic(file)),
                name => {
                    if let ScanMode::Full { tcb_counts, .. } = mode {
                        record_verifier_directive(file, name, tcb_counts, errors);
                    }
                }
            },
            _ => {}
        }
        after_dollar = matches!(&token, TokenTree::Punct(p) if p.as_char() == '$');
    }
}

fn coverage_diagnostic(file: &RepoRelPath) -> String {
    format!(
        "{}: forbidden `coverage(...)` attribute (including inside `cfg_attr` or macro bodies)",
        file.as_inner()
    )
}

/// Classifies one attribute by its leading path (after optional leading
/// punctuation such as `::`). Only single-segment `coverage` and leading
/// `verifier` count; names inside tool paths or attribute arguments are inert
/// metadata.
fn scan_attr_head(
    file: &RepoRelPath,
    tokens: &[TokenTree],
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    let is_colon = |tt: &TokenTree| match tt {
        TokenTree::Punct(p) => p.as_char() == ':',
        _ => false,
    };
    let is_lead_punct = |tt: &&TokenTree| matches!(tt, TokenTree::Punct(_));
    let (_, path) = tokens.split_at(tokens.iter().take_while(is_lead_punct).count());
    let [TokenTree::Ident(head), after @ ..] = path else {
        return;
    };
    match ident_name(head).as_str() {
        "coverage" => {
            if !after.first().is_some_and(is_colon) {
                errors.push(coverage_diagnostic(file));
            }
        }
        "verifier" => {
            if let ScanMode::Full { tcb_counts, .. } = mode {
                match after {
                    [TokenTree::Punct(p1), TokenTree::Punct(p2), TokenTree::Ident(dir), ..]
                        if p1.as_char() == ':' && p2.as_char() == ':' =>
                    {
                        record_verifier_directive(file, &ident_name(dir), tcb_counts, errors);
                    }
                    [TokenTree::Group(group), ..] => {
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
                    }
                    _ => {}
                }
            }
        }
        _ => {}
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

fn scan_code_tokens(
    file: &RepoRelPath,
    scope: TokenScope,
    stream: TokenStream,
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    scan_code_tokens_with_vars(file, scope, stream, &BTreeMap::new(), mode, errors);
}

fn scan_macro_rules_arms(
    file: &RepoRelPath,
    rules: TokenStream,
    outer_vars: &BTreeMap<String, bool>,
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    let tokens: Vec<TokenTree> = rules.into_iter().collect();
    let mut rest = tokens.as_slice();
    while !rest.is_empty() {
        if let [
            TokenTree::Group(matcher),
            TokenTree::Punct(eq),
            TokenTree::Punct(gt),
            TokenTree::Group(body),
            after_arm @ ..,
        ] = rest
            && eq.as_char() == '='
            && eq.spacing() == Spacing::Joint
            && gt.as_char() == '>'
        {
            scan_code_tokens_with_vars(
                file,
                TokenScope::TopLevel,
                matcher.stream(),
                outer_vars,
                mode,
                errors,
            );
            let mut arm_vars = outer_vars.clone();
            collect_matcher_var_solidity(matcher.stream(), &mut arm_vars);
            scan_code_tokens_with_vars(
                file,
                TokenScope::TopLevel,
                body.stream(),
                &arm_vars,
                mode,
                errors,
            );
            rest = match after_arm {
                [TokenTree::Punct(semi), tail @ ..] if semi.as_char() == ';' => tail,
                _ => after_arm,
            };
            continue;
        }
        let remainder: TokenStream = rest.iter().cloned().collect();
        scan_code_tokens_with_vars(file, TokenScope::TopLevel, remainder, outer_vars, mode, errors);
        break;
    }
}

fn check_forbidden_ident(
    file_str: &str,
    proven_policy: FromProvenPolicy,
    name: &str,
    errors: &mut Vec<String>,
) {
    match name {
        "unsafe" => {
            errors.push(format!("{file_str}: forbidden `unsafe` keyword in code or macro body"));
        }
        "from_proven" if proven_policy == FromProvenPolicy::Forbid => {
            errors.push(format!(
                "{file_str}: forbidden `from_proven` reference outside crates/verin-core/src/kernel/"
            ));
        }
        other => {
            if let Ok(tok) = ForbiddenSoundnessToken::parse(other) {
                let msgs = soundness_token_messages();
                errors.push(format!("{file_str}: {}", msgs[tok]));
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn scan_code_tokens_with_vars(
    file: &RepoRelPath,
    scope: TokenScope,
    stream: TokenStream,
    solid_vars: &BTreeMap<String, bool>,
    mode: &mut ScanMode<'_>,
    errors: &mut Vec<String>,
) {
    let file_str = file.as_inner();
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut rest = tokens.as_slice();
    while let [first, after @ ..] = rest {
        // Track per-arm `macro_rules!` matcher fragment kinds so guaranteed
        // non-empty, non-`!` variables (such as `$x:ident`) do not false-
        // positive as emptyable in `$($x)#* [coverage]`, while `vis`/`tt`/`ty`
        // and unbound fragments stay fail-closed.
        if let [
            TokenTree::Ident(kw),
            TokenTree::Punct(bang),
            TokenTree::Ident(macro_name),
            TokenTree::Group(rules),
            tail @ ..,
        ] = rest
            && ident_name(kw) == "macro_rules"
            && bang.as_char() == '!'
        {
            if let ScanMode::Full { proven_policy, .. } = mode {
                check_forbidden_ident(file_str, *proven_policy, &ident_name(macro_name), errors);
            }
            scan_macro_rules_arms(file, rules.stream(), solid_vars, mode, errors);
            rest = tail;
            continue;
        }
        // `# $($a)* [...]` or `#! $x [...]`: a fragment may expand to nothing.
        // Only the candidate bodies are scanned here; the tokens after `#` are
        // still scanned below as code, so none are skipped.
        if let [TokenTree::Punct(p), after_hash @ ..] = rest
            && p.as_char() == '#'
        {
            for body in fragment_attr_bodies(after_hash, solid_vars) {
                scan_fragment_attr(file, body, mode, errors);
            }
        }
        // `$(fn $name() {} #)* [...]`, `$(... )#*`, and self-wrapping
        // repetitions: a repetition that ends with a top-level unattached `#`
        // (or uses `#` as its separator) may emit an attribute prefix before a
        // following bracket group (including after an empty last iteration for
        // `#`-separated repetitions) or into the start of the next iteration
        // when the separator is empty, `#`, or `!`. Unrecognized `$(...)`
        // separators fail closed by scanning all following bracket groups.
        if let Some(rep) = parse_repetition(rest) {
            let trailing_hash = ends_with_unattached_hash(rep.body.clone(), solid_vars);
            let rep_tokens: Vec<TokenTree> = rep.body.into_iter().collect();
            let mut bodies = Vec::new();
            if trailing_hash
                || (rep.sep == RepSep::Hash && can_expand_empty(&rep_tokens, solid_vars))
            {
                let _ = collect_fragment_attr_bodies(rep.tail, solid_vars, &mut bodies);
            }
            if rep.sep == RepSep::Hash
                || (rep.can_repeat
                    && trailing_hash
                    && matches!(rep.sep, RepSep::None | RepSep::Bang))
            {
                let _ = collect_fragment_attr_bodies(&rep_tokens, solid_vars, &mut bodies);
            }
            for body in bodies {
                scan_fragment_attr(file, body, mode, errors);
            }
        } else if let [TokenTree::Punct(dollar), TokenTree::Group(rep), tail @ ..] = rest
            && dollar.as_char() == '$'
            && rep.delimiter() == Delimiter::Parenthesis
            && ends_with_unattached_hash(rep.stream(), solid_vars)
        {
            let mut bodies = Vec::new();
            collect_all_bracket_groups(tail, &mut bodies);
            for body in bodies {
                scan_fragment_attr(file, body, mode, errors);
            }
        }
        // Outer attribute `#[...]` or inner attribute `#![...]`.
        match rest {
            [TokenTree::Punct(p), TokenTree::Group(group), tail @ ..]
                if p.as_char() == '#' && group.delimiter() == Delimiter::Bracket =>
            {
                scan_attr_meta(file, group.stream(), mode, errors);
                scan_code_tokens_with_vars(
                    file,
                    TokenScope::TopLevel,
                    group.stream(),
                    solid_vars,
                    mode,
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
                scan_attr_meta(file, group.stream(), mode, errors);
                scan_code_tokens_with_vars(
                    file,
                    TokenScope::TopLevel,
                    group.stream(),
                    solid_vars,
                    mode,
                    errors,
                );
                rest = tail;
                continue;
            }
            _ => {}
        }

        match first {
            TokenTree::Ident(id) => {
                if let ScanMode::Full { proven_policy, .. } = *mode {
                    let raw_ident = id.to_string();
                    let name = ident_name(id);
                    match name.as_str() {
                        "trait" if raw_ident == "trait" => {
                            if let Some((header, body, tail)) = split_trait_header_and_body(after) {
                                let header_stream: TokenStream = header.iter().cloned().collect();
                                scan_code_tokens_with_vars(
                                    file,
                                    TokenScope::TopLevel,
                                    header_stream,
                                    solid_vars,
                                    mode,
                                    errors,
                                );
                                scan_code_tokens_with_vars(
                                    file,
                                    TokenScope::TraitBody,
                                    body.stream(),
                                    solid_vars,
                                    mode,
                                    errors,
                                );
                                rest = tail;
                                continue;
                            }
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
                        other => check_forbidden_ident(file_str, proven_policy, other, errors),
                    }
                }
            }
            TokenTree::Group(group) => {
                scan_code_tokens_with_vars(
                    file,
                    TokenScope::TopLevel,
                    group.stream(),
                    solid_vars,
                    mode,
                    errors,
                );
            }
            _ => {}
        }
        rest = after;
    }
}

fn check_coverage_only_source(file: &RepoRelPath, source: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let stream = match TokenStream::from_str(source) {
        Ok(stream) => stream,
        Err(err) => {
            errors.push(format!("{}: failed to lex token stream: {err}", file.as_inner()));
            return errors;
        }
    };
    scan_code_tokens(file, TokenScope::TopLevel, stream, &mut ScanMode::CoverageOnly, &mut errors);
    errors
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
    let mut mode = ScanMode::Full { proven_policy, tcb_counts };
    scan_code_tokens(file, TokenScope::TopLevel, stream, &mut mode, &mut errors);
    errors
}

fn pinned_tcb_manifest() -> TcbManifest {
    let mut manifest = BTreeMap::new();
    for &file in TcbFile::members() {
        for &directive in TcbDirective::members() {
            if let Some(count) = pinned_tcb_count(file, directive) {
                manifest.insert((file, directive), count);
            }
        }
    }
    manifest
}

/// Parses a single ledger row: ``| `FILE` | `verifier::NAME` (...) | COUNT | purpose |``.
fn parse_ledger_row(row: &str) -> Option<((TcbFile, TcbDirective), PinnedSiteCount)> {
    let cells: Vec<&str> = row.split('|').map(str::trim).collect();
    let ["", file, directive, count, _, ""] = cells.as_slice() else {
        return None;
    };
    let file = file.strip_prefix('`')?.strip_suffix('`')?;
    let (directive, _) = directive.strip_prefix("`verifier::")?.split_once('`')?;
    let key = (TcbFile::parse(file).ok()?, TcbDirective::parse(directive).ok()?);
    Some((key, PinnedSiteCount::try_new(count.parse().ok()?).ok()?))
}

/// Parses the single `TCB_TABLE_HEADER` table in `docs/verification.md`.
///
/// Every non-empty line immediately after `TCB_TABLE_RULE` must be a valid,
/// non-duplicate row until the first blank line.
fn parse_tcb_ledger(text: &str) -> Result<TcbManifest, String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut tables = lines.split(|line| *line == TCB_TABLE_HEADER).skip(1);
    let (Some([TCB_TABLE_RULE, rows @ ..]), None) = (tables.next(), tables.next()) else {
        return Err(format!("expected one `{TCB_TABLE_HEADER}` table"));
    };
    let mut manifest = BTreeMap::new();
    for row in rows.iter().take_while(|line| !line.is_empty()) {
        let (key, count) =
            parse_ledger_row(row).ok_or_else(|| format!("malformed TCB manifest row `{row}`"))?;
        if manifest.insert(key, count).is_some() {
            return Err(format!("duplicate TCB manifest row `{row}`"));
        }
    }
    Ok(manifest)
}

/// Verifies that the TCB table in `docs/verification.md` matches `pinned_tcb_count`.
fn check_tcb_ledger(repo_root: &Path, errors: &mut Vec<String>) {
    let ledger = match fs::read_to_string(repo_root.join(TCB_LEDGER))
        .map_err(|err| format!("failed to read file: {err}"))
        .and_then(|text| parse_tcb_ledger(&text))
    {
        Ok(ledger) => ledger,
        Err(err) => {
            errors.push(format!("{TCB_LEDGER}: {err}"));
            return;
        }
    };
    let pinned = pinned_tcb_manifest();
    let sites = |manifest: &TcbManifest, key| manifest.get(&key).map_or(0, |n| *n.as_inner());
    for &file in TcbFile::members() {
        for &directive in TcbDirective::members() {
            let key = (file, directive);
            let (listed, expected) = (sites(&ledger, key), sites(&pinned, key));
            if listed != expected {
                errors.push(format!(
                    "{TCB_LEDGER}: `{}` has {listed} `verifier::{}` sites, but xtask/src/verify.rs pins {expected}",
                    file.as_str(),
                    directive.as_str()
                ));
            }
        }
    }
}

fn check_tcb_manifest(observed: &TcbCounts, errors: &mut Vec<String>) {
    let expected: BTreeMap<(&'static str, TcbDirective), PinnedSiteCount> = pinned_tcb_manifest()
        .into_iter()
        .map(|((file, directive), count)| ((file.as_str(), directive), count))
        .collect();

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

fn audit_coverage_file(repo_root: &Path, path: &Path, errors: &mut Vec<String>) {
    let rel = match parse_repo_rel_path(repo_root, path) {
        Ok(r) => r,
        Err(err) => {
            errors.push(err);
            return;
        }
    };
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            errors.push(format!("{}: failed to read file: {err}", rel.as_inner()));
            return;
        }
    };
    errors.extend(check_coverage_only_source(&rel, &source));
}

fn audit_coverage_targets(repo_root: &Path, errors: &mut Vec<String>) {
    let root_build = repo_root.join("build.rs");
    if root_build.is_file() {
        audit_coverage_file(repo_root, &root_build, errors);
    }
    let skip_dirs = [
        repo_root.join("tests/ui"),
        repo_root.join("tests/verus_consumer/src"),
        repo_root.join("tests/plain_consumer/src"),
        repo_root.join("tests/no_std_consumer/src"),
        repo_root.join("tests/feature_matrix/src"),
    ];
    for root_str in ["tests", "examples"] {
        let root_path = repo_root.join(root_str);
        if !root_path.exists() {
            continue;
        }
        let walk = WalkDir::new(&root_path).into_iter().filter_entry(|e| {
            !skip_dirs.iter().any(|s| s == e.path()) && e.file_name() != "target"
        });
        for entry_res in walk {
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    errors.push(format!("{root_str}: directory walk failed: {err}"));
                    continue;
                }
            };
            let path = entry.path();
            if entry.path_is_symlink() && path.is_dir() {
                errors.push(format!(
                    "{root_str}: forbidden directory symlink `{}` (its files would not be audited)",
                    path.display()
                ));
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            audit_coverage_file(repo_root, path, errors);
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
            // WalkDir does not follow directory symlinks, whereas `mod name;` would.
            if entry.path_is_symlink() && path.is_dir() {
                all_errors.push(format!(
                    "{root_str}: forbidden directory symlink `{}` (its files would not be audited)",
                    path.display()
                ));
                continue;
            }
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

    audit_coverage_targets(repo_root, &mut all_errors);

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
    check_tcb_ledger(repo_root, &mut all_errors);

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
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        use super::super::run;
        use crate::cmd::test_support::{create_valid_fixture_repo, verus_directives, write_file};

        #[test]
        fn checks_public_import_names() {
            let repo = create_valid_fixture_repo("verin_import");
            for (src, name) in [
                ("pub use a::BadGate;", "BadGate"),
                ("pub use a::{BadGate::{self}};", "BadGate"),
                ("pub use a::BadGate::{self as Value};", "BadGate as Value"),
                ("pub use a::Value::{self as BadGate};", "Value as BadGate"),
                ("pub extern crate value as BadGate;", "value as BadGate"),
                ("pub extern crate BadGate;", "BadGate"),
            ] {
                write_file(repo.path(), "src/import.rs", src);
                assert!(run(repo.path()).unwrap_err().contains(&format!("export `{name}`")));
            }
            for src in [
                "pub use a::BadGate::{Value};",
                "pub use a::Value::{self};",
                "use a::BadGate as B; use B as C; pub use C as Value;",
                "extern crate value as BadGate;",
                "#[doc(hidden)] pub extern crate value as BadGate;",
            ] {
                write_file(repo.path(), "src/import.rs", src);
                run(repo.path()).unwrap();
            }
        }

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
                "macro_rules! m { ($a:tt) => { # $a fn f() { unsafe {} } const A: [u8; 0] = []; }; }",
                "unsafe",
            ),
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
        fn audits_coverage_attributes_in_tests_examples_and_build_script() {
            // Skips tests/ui, target/, non-.rs files, and absent examples/ cleanly;
            // allows Verus test fixtures inside integration tests while forbidding coverage attrs.
            let clean = create_valid_fixture_repo("verin_v_cov_clean");
            write_file(
                clean.path(),
                "tests/fixture.rs",
                concat!(
                    "macro_rules! m { ($x:ident) => { #[verifier::external_body] #[$x] fn f() {} }; }\n",
                    "#[test]\nfn ok() {}\n",
                ),
            );
            write_file(clean.path(), "tests/README.md", "ignored\n");
            write_file(
                clean.path(),
                "tests/ui/compile_fail.rs",
                "#[coverage(off)]\nfn broken( { \"unterminated\n",
            );
            write_file(
                clean.path(),
                "tests/plain_consumer/target/gen.rs",
                "#[coverage(off)]\nfn generated() {}\n",
            );
            fs::remove_dir_all(clean.path().join("examples")).unwrap();
            run(clean.path()).unwrap();

            for (rel, snippet, needle) in [
                (
                    "tests/zz_unused.rs",
                    "#![feature(coverage_attribute)]\n#[coverage(off)]\npub fn uncovered() {}\n",
                    "tests/zz_unused.rs: forbidden `coverage(...)` attribute",
                ),
                (
                    "tests/macro_cov.rs",
                    "macro_rules! hide { ($x:ident) => { #[cfg_attr(all(), coverage(off))] fn $x() {} }; }\n",
                    "tests/macro_cov.rs: forbidden `coverage(...)` attribute",
                ),
                (
                    "examples/demo.rs",
                    "#[cfg_attr(all(), coverage(off))]\nfn main() {}\n",
                    "examples/demo.rs: forbidden `coverage(...)` attribute",
                ),
                (
                    "build.rs",
                    "#[coverage(off)]\nfn main() {}\n",
                    "build.rs: forbidden `coverage(...)` attribute",
                ),
                (
                    "tests/bad_lex.rs",
                    "fn f() { let s = \"unterminated; }\n",
                    "tests/bad_lex.rs: failed to lex",
                ),
            ] {
                expect_violation(rel, snippet, needle);
            }

            // Directory walk error, symlinked dir, oversized path, and unreadable file in tests/.
            let fs_err = create_valid_fixture_repo("verin_v_cov_fs");
            let long_rel =
                format!("tests/{}/{}/{}.rs", "a".repeat(200), "b".repeat(200), "c".repeat(120));
            write_file(fs_err.path(), &long_rel, "fn ok() {}\n");
            let unreadable = fs_err.path().join("tests/unreadable.rs");
            fs::write(&unreadable, "fn ok() {}\n").unwrap();
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
            let locked = fs_err.path().join("tests/locked_dir");
            fs::create_dir_all(&locked).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            let outside = fs_err.path().join("outside_tests");
            fs::create_dir_all(&outside).unwrap();
            symlink(&outside, fs_err.path().join("tests/linked_dir")).unwrap();

            let err = run(fs_err.path()).unwrap_err();
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            for needle in [
                "invalid repository-relative path",
                "tests/unreadable.rs: failed to read file",
                "tests: directory walk failed",
                "tests: forbidden directory symlink",
            ] {
                assert!(err.contains(needle), "missing `{needle}` in:\n{err}");
            }
        }

        /// `(snippet, exact number of forbidden-coverage diagnostics)`.
        const CFG_COVERAGE_CASES: &[(&str, usize)] = &[
            // `coverage` used only as a cfg predicate activates nothing.
            ("#[cfg_attr(coverage, allow(dead_code))] fn f() {}", 0),
            ("#[cfg_attr(all(coverage, unix), allow(dead_code))] fn f() {}", 0),
            ("#[cfg_attr(any(not(r#coverage), feature = \"coverage\"), inline)] fn f() {}", 0),
            ("#[cfg_attr(unix, cfg_attr(coverage, allow(dead_code)))] fn f() {}", 0),
            ("#![cfg_attr(coverage, allow(dead_code))]", 0),
            ("#[cfg(coverage)] fn f() {}", 0),
            ("#[r#cfg(not(coverage))] fn f() {}", 0),
            ("#[cfg_attr(coverage,)] fn f() {}", 0),
            (
                "macro_rules! m { ($($t:tt)*) => {}; }\nm!(#[cfg_attr(coverage, allow(dead_code))] fn f() {});",
                0,
            ),
            ("#[cfg_attr(cov, allow(dead_code))] fn f() {}", 0),
            // Real `coverage(...)` attributes are counted exactly once.
            ("#[coverage(off)] fn f() {}", 1),
            ("#![coverage(off)]", 1),
            ("#[cfg_attr(cov, coverage(off))] fn f() {}", 1),
            ("#[cfg_attr(coverage, coverage(off))] fn f() {}", 1),
            ("#[r#cfg_attr(all(coverage, unix), allow(dead_code), coverage(off))] fn f() {}", 1),
            ("#[cfg_attr(coverage, cfg_attr(not(coverage), r#coverage(off)))] fn f() {}", 1),
            ("#[cfg_attr(coverage, cfg(coverage), coverage(off), inline)] fn f() {}", 1),
            (
                "macro_rules! m { ($($t:tt)*) => {}; }\nm!(#[cfg_attr(coverage, coverage(off))] fn f() {});",
                1,
            ),
            // Non-parenthesized `cfg`/`cfg_attr` is an ordinary attribute whose arguments are inert.
            ("#[cfg[coverage]] fn f() {}", 0),
            ("#[cfg_attr{coverage, allow(dead_code)}] fn f() {}", 0),
            ("#[cfg_attr[cov, coverage(off)]] fn f() {}", 0),
            // Embedded attributes are scanned once, as attributes.
            ("#[doc = stringify!(#[cfg(coverage)] fn example() {})] fn f() {}", 0),
            ("#[doc = stringify!(#![cfg_attr(coverage, inline)])] fn f() {}", 0),
            ("#[doc = stringify!(#[coverage(off)] fn example() {})] fn f() {}", 1),
            ("#[cfg_attr(unix, doc = stringify!(#![coverage(off)]))] fn f() {}", 1),
            (
                "#[doc = stringify!(#(coverage) #!(coverage) #=[coverage] -> (coverage))] fn f() {}",
                0,
            ),
            ("#[allow(dead_code)] #[cfg_attr(cov, coverage(off), coverage(on))] fn f() {}", 2),
        ];

        const CFG_VERIFIER_CASE: &str =
            "verus! { #[cfg_attr(verifier, cfg_attr(coverage, verifier::external))] fn f() {} }";

        fn coverage_diagnostics(err: &str, rel: &str) -> usize {
            let prefix = format!("{rel}: forbidden `coverage(...)` attribute");
            err.lines().filter(|line| line.starts_with(&prefix)).count()
        }

        #[test]
        fn counts_activated_coverage_attributes_once_and_ignores_cfg_predicates() {
            let repo = create_valid_fixture_repo("verin_v_cfg_cov");
            for (i, &(snippet, _)) in CFG_COVERAGE_CASES.iter().enumerate() {
                write_file(repo.path(), &format!("crates/verin-core/src/cfg_{i}.rs"), snippet);
            }
            let verifier_rel = "tests/verus_consumer/src/cfg_verifier.rs";
            write_file(repo.path(), verifier_rel, CFG_VERIFIER_CASE);
            let err = run(repo.path()).unwrap_err();
            let verifier_lines: Vec<&str> =
                err.lines().filter(|line| line.starts_with(&format!("{verifier_rel}:"))).collect();
            assert_eq!(
                verifier_lines,
                [format!(
                    "{verifier_rel}: forbidden Verus TCB/soundness directive `verifier::external`"
                )],
                "got:\n{err}"
            );
            for (i, &(snippet, expected)) in CFG_COVERAGE_CASES.iter().enumerate() {
                let rel = format!("crates/verin-core/src/cfg_{i}.rs");
                assert_eq!(
                    coverage_diagnostics(&err, &rel),
                    expected,
                    "snippet `{snippet}`, got:\n{err}"
                );
            }
        }

        #[test]
        fn accepts_repo_whose_only_coverage_tokens_are_cfg_predicates() {
            let repo = create_valid_fixture_repo("verin_v_cfg_cov_ok");
            write_file(
                repo.path(),
                "tests/plain_consumer/src/sibling.rs",
                "#[cfg_attr(coverage, allow(dead_code))]\n#[cfg_attr(all(coverage, unix), inline)]\n#[cfg(not(coverage))]\nfn f() {}\n",
            );
            run(repo.path()).unwrap();
        }

        /// `(snippet, exact external_body count, exact forbidden-external diagnostics)`.
        const TOOL_DIRECTIVE_CASES: &[(&str, usize, usize)] = &[
            ("#[clippy::verifier::external_body] #[clippy::verifier::external] fn f() {}", 0, 0),
            ("#[r#clippy::r#verifier(external_body)] #[a::b::verifier(external)] fn f() {}", 0, 0),
            ("#![clippy::verifier::external_body]", 0, 0),
            (
                "#[clippy::tag(verifier::external_body)] #[rustfmt::skip(verifier(external))] fn f() {}",
                0,
                0,
            ),
            ("#[clippy::tag(wrapper(verifier::external_body))] fn f() {}", 0, 0),
            (
                "#[allow(verifier::external_body)] #[t::a(:+ verifier::external)] #[t::b(-> verifier::external)] fn f() {}",
                0,
                0,
            ),
            (
                "#[cfg_attr(unix, clippy::tag(verifier::external_body), clippy::verifier::external)] fn f() {}",
                0,
                0,
            ),
            (
                "verus! { #[clippy::verifier::external_body] #[tool::tag(verifier(external))] fn f() {} }",
                0,
                0,
            ),
            (
                "#[clippy::tag(\"verifier::external_body\")] #[doc = \"verifier::external\"] fn f() {}",
                0,
                0,
            ),
            ("#[verifier::external_body] fn f() {}", 1, 0),
            ("#[verifier(external_body)] fn f() {}", 1, 0),
            ("#[r#verifier::r#external_body] fn f() {}", 1, 0),
            ("#![verifier::external_body]", 1, 0),
            ("#[::verifier::external_body] fn f() {}", 1, 0),
            ("#[cfg_attr(unix, verifier::external_body)] fn f() {}", 1, 0),
            ("#[cfg_attr(a, cfg_attr(b, ::verifier(external_body)))] fn f() {}", 1, 0),
            (
                "verus! { #[clippy::verifier::external_body] #[verifier::external_body] #[clippy::tag(verifier::external_body)] fn f() {} }",
                1,
                0,
            ),
            ("#[tool::wrap(#[verifier::external_body] fn g() {})] fn f() {}", 1, 0),
            (
                "macro_rules! m { ($($tool:ident)?) => { #[cfg_attr(all(), $($tool::)? verifier::external)] fn f() {} }; }",
                0,
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)?) => { #[cfg_attr(all(), verifier $(::external($x))?)] fn f() {} }; }",
                0,
                1,
            ),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a,)* cfg_attr(all(), verifier::external))] fn f() {} }; }",
                0,
                1,
            ),
            (
                "macro_rules! m { ($($a:meta),+) => { #[cfg_attr(all(), $($a,)+ cfg_attr(all(), verifier::external))] fn f() {} }; }",
                0,
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[cfg_attr(all(), $($a)* verifier::external)] #[$($a)* verifier::external] fn f() {} }; }",
                0,
                2,
            ),
            (
                "macro_rules! m { ($tool:ident) => { #[$tool::verifier::external] #[cfg_attr(all(), $tool::verifier::external)] fn f() {} }; }",
                0,
                2,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[$($a)* cfg_attr(all(), verifier::external)] #[cfg_attr(all(), $($a)* cfg_attr(all(), verifier::external))] fn f() {} }; }",
                0,
                2,
            ),
            (
                "macro_rules! m { ($tool:ident) => { #[$tool::cfg_attr(all(), verifier::external)] fn f() {} }; }",
                0,
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[cfg_attr(all(), verifier::external) $($a)*] #[verifier::$($a)* external] fn f() {} }; }",
                0,
                2,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { # $($a)* [verifier::external] #[$($a)* verifier::external_body] fn f() {} }; }",
                1,
                1,
            ),
            ("#[verifier::external] fn f() {}", 0, 1),
            ("#[verifier(external)] fn f() {}", 0, 1),
            ("#[::verifier::external] fn f() {}", 0, 1),
            (
                "#[cfg_attr(unix, clippy::tag(verifier::external), verifier::external)] fn f() {}",
                0,
                1,
            ),
        ];

        fn tool_directive_diagnostics(rel: &str, body: usize, forbidden: usize) -> Vec<String> {
            let forbidden_line =
                format!("{rel}: forbidden Verus TCB/soundness directive `verifier::external`");
            let mut lines: Vec<String> = std::iter::repeat_n(forbidden_line, forbidden).collect();
            if body > 0 {
                lines.push(format!(
                    "{rel}: unrecorded Verus TCB directive `verifier::external_body` ({body} occurrence(s)) outside docs/verification.md manifest"
                ));
            }
            lines
        }

        #[test]
        fn parse_repetition_handles_rust_separators_and_rejects_invalid_joint_punct() {
            use proc_macro2::{TokenStream, TokenTree};
            use std::str::FromStr as _;

            let lex = |src: &str| -> Vec<TokenTree> {
                TokenStream::from_str(src).unwrap().into_iter().collect()
            };
            // Non-Rust joint punctuation (`@%`) must be rejected so callers fail closed.
            assert!(super::super::parse_repetition(&lex("$($x)@%* [coverage(off)]")).is_none());
            // Outer and inner doc comments (block and line) are valid Rust separators (`RepSep::Other`).
            let outer_tokens = lex("$($x)/** sep */* [coverage(off)]");
            let outer_doc = super::super::parse_repetition(&outer_tokens).unwrap();
            assert_eq!(outer_doc.sep, super::super::RepSep::Other);
            assert!(outer_doc.nullable);
            let inner_tokens = lex("$($x)/*! sep */+ [coverage(off)]");
            let inner_doc = super::super::parse_repetition(&inner_tokens).unwrap();
            assert_eq!(inner_doc.sep, super::super::RepSep::Other);
            assert!(!inner_doc.nullable);
            let outer_line_tokens = lex("$($x)\n/// sep\n* [coverage(off)]");
            assert_eq!(
                super::super::parse_repetition(&outer_line_tokens).unwrap().sep,
                super::super::RepSep::Other
            );
            let inner_line_tokens = lex("$($x)\n//! sep\n+ [coverage(off)]");
            assert_eq!(
                super::super::parse_repetition(&inner_line_tokens).unwrap().sep,
                super::super::RepSep::Other
            );
            // Forbidden macro names must still be checked when `macro_rules!` arms are parsed.
            let repo = create_valid_fixture_repo("verin_v_macro_name");
            write_file(
                repo.path(),
                "crates/verin-core/src/macro_name.rs",
                "macro_rules! admit { () => {}; }\nmacro_rules! assume { () => {}; }\nmacro_rules! from_proven { () => {}; }\n",
            );
            let err = run(repo.path()).unwrap_err();
            assert!(err.contains("forbidden Verus soundness escape `admit`"), "{err}");
            assert!(err.contains("forbidden Verus soundness escape `assume`"), "{err}");
            assert!(err.contains("forbidden `from_proven` reference"), "{err}");
            // Lifetime and multi-char `+`-prefix separators parse as `RepSep::Other`.
            assert_eq!(
                super::super::parse_repetition(&lex("$($x)'a*")).unwrap().sep,
                super::super::RepSep::Other
            );
            assert_eq!(
                super::super::parse_repetition(&lex("$($x)+=*")).unwrap().sep,
                super::super::RepSep::Other
            );
            // `$($x)**` treats the first `*` as the operator and leaves the second in `tail`.
            let star_tokens = lex("$($x)**");
            let star_star = super::super::parse_repetition(&star_tokens).unwrap();
            assert_eq!(star_star.sep, super::super::RepSep::None);
            assert_eq!(star_star.tail.len(), 1);
        }

        #[test]
        fn counts_and_forbids_only_leading_verifier_paths_not_tool_metadata() {
            let repo = create_valid_fixture_repo("verin_v_tool_dir");
            for (i, &(snippet, _, _)) in TOOL_DIRECTIVE_CASES.iter().enumerate() {
                write_file(repo.path(), &format!("tests/verus_consumer/src/tool_{i}.rs"), snippet);
            }
            let err = run(repo.path()).unwrap_err();
            for (i, &(snippet, body, forbidden)) in TOOL_DIRECTIVE_CASES.iter().enumerate() {
                let rel = format!("tests/verus_consumer/src/tool_{i}.rs");
                let prefix = format!("{rel}:");
                let got: Vec<&str> = err.lines().filter(|line| line.starts_with(&prefix)).collect();
                assert_eq!(
                    got,
                    tool_directive_diagnostics(&rel, body, forbidden),
                    "snippet `{snippet}`, got:\n{err}"
                );
            }
        }

        /// `(snippet, exact number of forbidden-coverage diagnostics)`.
        const TOOL_COVERAGE_CASES: &[(&str, usize)] = &[
            (
                "#[clippy::coverage(off)] #[r#clippy::r#coverage(off)] #[clippy::a::coverage(off)] fn f() {}",
                0,
            ),
            ("#![clippy::coverage(off)]\n#![allow(coverage)]", 0),
            (
                "#[clippy::tag(coverage)] #[rustfmt::skip(coverage(off))] #[clippy::tag(::coverage(off))] fn f() {}",
                0,
            ),
            (
                "#[allow(coverage)] #[warn(clippy::coverage)] #[clippy::a(:+ coverage(off))] fn f() {}",
                0,
            ),
            ("#[coverage::tag] #[::coverage::tag(off)] fn f() {}", 0),
            (
                "macro_rules! m { ($coverage:meta) => { #[$coverage] #[cfg_attr(unix, $coverage)] fn f() {} }; }",
                0,
            ),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a,)* clippy::coverage(off))] #[cfg_attr(unix, $($a),*, doc = stringify!(coverage))] fn f() {} }; }",
                2,
            ),
            (
                "macro_rules! m { ($($a:ident)*) => { $(#![allow(dead_code)] #[allow(dead_code)] fn $a() {})* fn g() { let _ = [0]; } }; }",
                0,
            ),
            (
                "macro_rules! tags { ($($tag:ident),*) => {{ $(let _ = stringify!(# $tag);)* let coverage = 1; [coverage] }}; }",
                0,
            ),
            ("macro_rules! dsl { ($(# $tag:ident;)* [coverage]) => {}; }", 0),
            (
                "macro_rules! blocked_inner { ($($($a:ident)*)*) => { other_macro! { $( $(fn $a() {} #)* [allow(dead_code)] )* [coverage] } }; }",
                0,
            ),
            ("macro_rules! noop { ($($t:tt)*) => {}; } noop! { $(# foo) [1] + [coverage] }", 0),
            ("macro_rules! m { ($($a:tt)*) => { # $($a)=>* [coverage(off)] fn hidden() {} }; }", 1),
            (
                "macro_rules! m { ($($a:ident)*) => { $(fn $a() {} #)=>* [coverage(off)] fn hidden() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($(($($a:ident)*))*) => { $( $(fn $a() {} #)=>* )* [coverage(off)] fn hidden() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($(($($f:ident)?))*) => { $( $([coverage(off)] fn $f() {})? )#* }; }",
                1,
            ),
            (
                "macro_rules! m { ($(($($a:ident)?; $($b:ident)?))*) => { $( $([coverage(off)] fn $b() {})? $(fn $a() {} #)? )* }; }",
                1,
            ),
            ("macro_rules! m { ($($x:tt)*) => { # $($x)'a* [coverage(off)] fn f() {} }; }", 1),
            ("macro_rules! m { ($($x:tt)*) => { # $($x)+=* [coverage(off)] fn f() {} }; }", 1),
            (
                "macro_rules! m { ($(($($x:ident)?))*) => { $($(fn $x() {})?)#* [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($(($($a:ident)?; $($b:ident)?))*) => { mod inner { $( $([coverage(off)] fn $b() {})? $(#![allow($a)] #)? )!* } }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)*) => { $(fn $x() {} #)/** separator */* [coverage(off)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)*) => { $(fn $x() {} #)/*! separator */* [coverage(off)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)*) => { $(fn $x() {} #)\n/// separator\n* [coverage(off)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)*) => { $(fn $x() {} #)\n//! separator\n* [coverage(off)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:tt)*) => { # $($x)/** separator */* [coverage(off)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($x:ident)*) => { $(fn $x() {} #)@%* [coverage(off)] fn f() {} }; }",
                1,
            ),
            ("macro_rules! m { ($($x:ident)*) => { stringify!($($x)#* [coverage]) }; }", 0),
            (
                "macro_rules! m { (a $($x:ident)*) => { stringify!($($x)#* [coverage]) }; (b $x:tt) => { mod inner { # $x [coverage(off)] } }; }",
                1,
            ),
            (
                "macro_rules! m { (b $x:tt) => { mod inner { # $x [coverage(off)] } }; (a $($x:ident)*) => { stringify!($($x)#* [coverage]) }; }",
                1,
            ),
            ("macro_rules! m { ($a:tt) => { mod inner { # $a [coverage(off)] } }; }", 1),
            ("macro_rules! tags { ($($x:ident),*) => { stringify!($([coverage] $x #),*) }; }", 0),
            ("macro_rules! m { ($($x:tt)*) => { stringify!(# $($x)** [coverage]) }; }", 0),
            ("macro_rules! m { ($($x:tt)*) => { # $($x)@%* [coverage(off)] fn f() {} }; }", 1),
            (
                "macro_rules! m { ($($a:ident)*) => { $($(fn $a() {})*)* fn g() { let coverage = 1; let _ = [coverage]; } }; }",
                0,
            ),
            ("macro_rules! m { ($($a:ident)+) => { # $(fn $a() {})+ [coverage(off)] }; }", 0),
            (
                "macro_rules! m { ($($lint:ident),*) => { # $([allow($lint)]),* [coverage(off)] fn g() {} }; }",
                1,
            ),
            ("#[cfg_attr(unix, clippy::coverage(off), clippy::tag(coverage))] fn f() {}", 0),
            ("verus! { #[clippy::coverage(off)] #[rustfmt::skip(coverage(off))] fn f() {} }", 0),
            ("#[clippy::tag(#[clippy::coverage(off)] fn g() {})] fn f() {}", 0),
            (
                "#[doc(alias = \"coverage\")] #[clippy::tag(\"coverage(off)\")] #[doc = \"coverage\"] fn f() {}",
                0,
            ),
            ("#[coverage(off)] fn f() {}", 1),
            ("#[r#coverage(off)] fn f() {}", 1),
            ("#[::coverage(off)] fn f() {}", 1),
            ("#![coverage(off)]", 1),
            ("#![::coverage(on)]", 1),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a,)* cfg_attr(all(), coverage(off), clippy::coverage(off)))] fn f() {} }; }",
                2,
            ),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a,)* coverage(off))] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a),*, coverage(off))] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $(coverage(off), $a)*)] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[cfg_attr(all(), $($a)* coverage(off))] #[$($a)* coverage(off)] fn f() {} }; }",
                2,
            ),
            (
                "macro_rules! m { ($tool:ident) => { #[$tool::coverage(off)] #[cfg_attr(all(), $tool::coverage(off))] fn f() {} }; }",
                2,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[$($a)* cfg_attr(all(), coverage(off))] #[cfg_attr(all(), $($a)* cfg_attr(all(), coverage(off)))] fn f() {} }; }",
                2,
            ),
            (
                "macro_rules! m { ($tool:ident) => { #[$tool::cfg_attr(all(), coverage(off))] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { #[cfg_attr(all(), coverage(off)) $($a)*] fn f() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { # $($a)* [coverage(off)] #! $($a)* [coverage(off)] fn f() {} }; }",
                2,
            ),
            ("macro_rules! m { ($a:tt) => { # $a }; }", 0),
            ("macro_rules! m { ($($name:ident)+) => { # $([coverage(off)] fn $name() {})+ }; }", 1),
            (
                "macro_rules! m { ($($name:ident)*) => { $(fn $name() {} #)* [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($name:ident)* ; $($lint:ident)?) => { $(fn $name() {} #)* $([allow($lint)])? [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($lint:ident)?) => { # $([allow($lint)])? [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($a:tt)*) => { $(#[allow(dead_code)] # $a)* [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($name:ident)*) => { $(fn $name() {} #)* ! [coverage(off)] }; }",
                1,
            ),
            (
                "macro_rules! m { ($(($($x:tt)*))+) => { # $($($x)*)+ [coverage(off)] fn g() {} }; }",
                1,
            ),
            (
                "macro_rules! m { ($($name:ident)*) => { $($(fn $name() {} #)?)* [coverage(off)] fn g() {} }; }",
                1,
            ),
            ("#[cfg_attr(unix, coverage(off))] fn f() {}", 1),
            ("#[cfg_attr(a, cfg_attr(b, ::coverage(off)))] fn f() {}", 1),
            ("#[cfg_attr(unix, clippy::tag(coverage), r#coverage(off))] fn f() {}", 1),
            (
                "verus! { #[clippy::coverage(off)] #[coverage(off)] #[clippy::tag(coverage)] fn f() {} }",
                1,
            ),
            (
                "macro_rules! m { ($($t:tt)*) => {}; }\nm!(#[clippy::coverage(off)] #[coverage(off)] fn f() {});",
                1,
            ),
            ("#[clippy::tag(#[coverage(off)] fn g() {})] fn f() {}", 1),
            (
                "#[cfg_attr(unix, rustfmt::skip(#[cfg_attr(cov, coverage(off))] fn g() {}))] fn f() {}",
                1,
            ),
        ];

        #[test]
        fn optional_tool_paths() {
            let repo = create_valid_fixture_repo("verin_optional_tool");
            let rel = "src/item.rs";
            for (attr, expected) in [
                ("cfg_attr(all(), $($tool::)? coverage(off))", 1),
                ("cfg_attr(all(), $($tool::)* coverage(off))", 1),
                ("cfg_attr(all(), $($tool::)+ coverage(off))", 1),
                ("cfg_attr(all(), clippy::$($tool::)? coverage(off))", 1),
                ("cfg_attr(all(), $($tool::)? clippy::coverage(off))", 1),
                ("cfg_attr(all(), $($tool::)? cfg_attr(all(), coverage(off)))", 1),
                ("cfg_attr(all(), $(coverage(off), $tool,)? coverage(off))", 2),
                ("$($tool::)? coverage(off)", 1),
                ("cfg_attr(all(), coverage $(::$tool)?(off))", 1),
                ("cfg_attr(all(), coverage $($tool)?)", 1),
                ("cfg_attr(all(), $($tool),*, doc = stringify!(coverage), coverage(off))", 2),
                ("cfg_attr(all(), coverage $(::$tool, coverage(off))?)", 2),
                ("cfg_attr(all(), coverage $(::$tool)+(off))", 1),
                ("cfg_attr(all(), $(::coverage($tool))?)", 1),
                ("cfg_attr(all(), $(coverage(off), $tool::)? coverage(off))", 2),
            ] {
                let source =
                    format!("macro_rules! m {{ ($($tool:tt)*) => {{ #[{attr}] fn f() {{}} }}; }}");
                write_file(repo.path(), rel, &source);
                let errors = run(repo.path()).err().unwrap_or_default();
                assert_eq!(coverage_diagnostics(&errors, rel), expected, "{attr}");
            }
        }

        #[test]
        fn optional_directive_paths() {
            let repo = create_valid_fixture_repo("verin_optional_directive");
            let rel = "src/item.rs";
            for (attr, expected) in [
                ("verifier $(::$tool)? ::external", 1),
                ("cfg_attr(all(), verifier $(::$tool)* ::external)", 1),
                ("verifier $(::$tool)? (external)", 1),
                ("verifier $(::inline)? ::external", 1),
                ("verifier $(::external)?", 1),
                ("cfg_attr(all(), verifier $(::external, $tool)? ::tag)", 1),
                ("verifier $(::$tool),* ::external", 1),
                ("verifier $(::$tool)=>* ::external", 1),
                ("verifier::$($tool::),* external", 1),
                ("verifier $(::$tool),+ ::external", 1),
                ("cfg_attr(all(), verifier $(::inline, $tool)? ::external)", 1),
                ("cfg_attr(all(), verifier $(::inline, $tool),* ::external)", 1),
                ("cfg_attr(all(), clippy::verifier $(::inline, $tool)? ::external)", 1),
                ("verifier $(::$tool)+ ::external", 1),
                ("clippy $(::$tool)? ::external", 1),
            ] {
                let source =
                    format!("macro_rules! m {{ ($($tool:tt)*) => {{ #[{attr}] fn f() {{}} }}; }}");
                write_file(repo.path(), rel, &source);
                let errors = run(repo.path()).err().unwrap_or_default();
                let diagnostic = "src/item.rs: forbidden Verus TCB/soundness directive";
                assert_eq!(errors.matches(diagnostic).count(), expected, "{attr}");
            }
        }

        #[test]
        fn forbids_only_leading_coverage_paths_not_tool_metadata() {
            let repo = create_valid_fixture_repo("verin_v_tool_cov");
            for (i, &(snippet, _)) in TOOL_COVERAGE_CASES.iter().enumerate() {
                write_file(repo.path(), &format!("tests/verus_consumer/src/cov_{i}.rs"), snippet);
            }
            let err = run(repo.path()).unwrap_err();
            for (i, &(snippet, expected)) in TOOL_COVERAGE_CASES.iter().enumerate() {
                let rel = format!("tests/verus_consumer/src/cov_{i}.rs");
                let prefix = format!("{rel}:");
                let got: Vec<&str> = err.lines().filter(|line| line.starts_with(&prefix)).collect();
                let line = format!(
                    "{rel}: forbidden `coverage(...)` attribute (including inside `cfg_attr` or macro bodies)"
                );
                assert_eq!(got, vec![line.as_str(); expected], "snippet `{snippet}`, got:\n{err}");
            }
        }

        type DeriveDiagnostic = (&'static str, &'static str, &'static str);

        const ITEM_MACRO_PATH_CASES: &[(&str, &[DeriveDiagnostic])] = &[
            (
                "mod helpers { pub use ::verin; }\n#[derive(Default)]\n#[helpers::verin::model]\npub struct Export { n: u8 }",
                &[("Default", "model", "Export")],
            ),
            ("#[derive(Default)]\n#[clippy::verin::model]\npub struct Plain(pub u8);", &[]),
            (
                "#[derive(Default)]\n#[cfg_attr(all(), clippy::verin::model)]\npub struct PlainCond(pub u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::verin::model]\nstruct SerdeModel(u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::verin::domain]\nstruct SerdeDomain(u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::verin::closed_set]\nenum SerdeSet { V }",
                &[],
            ),
            (
                "#[derive(serde::Deserialize)]\n#[cfg_attr(all(), r#rustfmt::r#verin::r#domain)]\nstruct RawTool(u8);",
                &[],
            ),
            ("#[derive(Default)]\n#[clippy::model]\npub struct ToolModel(u8);", &[]),
            ("#[derive(serde::Deserialize)]\n#[clippy::other::domain]\nstruct Renamed(u8);", &[]),
            ("#[derive(Default, serde::Deserialize)]\npub struct Neutral(u8);", &[]),
            (
                "use other::model;\n#[derive(serde::Deserialize)]\n#[model]\npub enum OtherModel { A }",
                &[],
            ),
            (
                "#[derive(serde::Deserialize)]\n#[clippy::verin::model]\n#[verin::domain(1..=2)]\npub struct Paired(u8);",
                &[("Deserialize", "domain", "Paired")],
            ),
            (
                "#[derive(serde::Deserialize)]\n#[cfg_attr(all(), clippy::verin::model)]\n#[cfg_attr(all(), ::verin::domain(1..=2))]\npub struct PairedCond(u8);",
                &[("Deserialize", "domain", "PairedCond")],
            ),
            (
                "#[derive(Default)]\n#[clippy::verin::model]\npub struct Dummy(u8);\n#[derive(Default)]\n#[verin::model]\npub struct Genuine { q: u8 }",
                &[("Default", "model", "Genuine")],
            ),
            (
                "#[derive(serde::Deserialize)]\n#[::verin::closed_set]\npub enum RootSet { A }",
                &[("Deserialize", "closed_set", "RootSet")],
            ),
            (
                "use verin::domain;\n#[derive(Deserialize)]\n#[domain(1..=2)]\npub struct Bare(u8);",
                &[("Deserialize", "domain", "Bare")],
            ),
            (
                "#[derive(Deserialize)]\n#[r#verin::r#model]\npub struct RawModel { q: u8 }",
                &[("Deserialize", "model", "RawModel")],
            ),
            (
                "extern crate verin;\n#[derive(Default)]\n#[crate::verin::model]\npub struct CrateModel { q: u8 }",
                &[("Default", "model", "CrateModel")],
            ),
            (
                "use verin::domain;\n#[derive(Deserialize)]\n#[self::domain(1..=2)]\npub struct SelfDomain(u8);",
                &[("Deserialize", "domain", "SelfDomain")],
            ),
            (
                "#[derive(Deserialize)]\n#[super::super::verin::closed_set]\npub enum SuperSet { A }",
                &[("Deserialize", "closed_set", "SuperSet")],
            ),
            ("#[derive(Default)]\n#[crate::clippy::verin::model]\npub struct CrateTool(u8);", &[]),
        ];

        fn assert_exact_derive_order_diagnostics(
            fixture: &str,
            stem: &str,
            cases: &[(&str, &[DeriveDiagnostic])],
        ) {
            let repo = create_valid_fixture_repo(fixture);
            for (i, &(snippet, _)) in cases.iter().enumerate() {
                write_file(
                    repo.path(),
                    &format!("tests/plain_consumer/src/{stem}_{i}.rs"),
                    snippet,
                );
            }
            let err = run(repo.path()).unwrap_err();
            for (i, &(snippet, expected)) in cases.iter().enumerate() {
                let rel = format!("tests/plain_consumer/src/{stem}_{i}.rs");
                let prefix = format!("{rel}:");
                let got: Vec<&str> = err.lines().filter(|line| line.starts_with(&prefix)).collect();
                let want: Vec<String> = expected
                    .iter()
                    .map(|&(derive, mac, item)| {
                        format!(
                            "{rel}: forbidden `{derive}` derive placed above `#[verin::{mac}]` on `{item}` (remove the derive; if this name is another derive, rename its import, or use a `self::` path if the import is at module level)"
                        )
                    })
                    .collect();
                assert_eq!(got, want, "snippet `{snippet}`, got:\n{err}");
            }
        }

        #[test]
        fn recognizes_verin_item_reexports_not_tool_metadata() {
            assert_exact_derive_order_diagnostics(
                "verin_v_item_path",
                "path",
                ITEM_MACRO_PATH_CASES,
            );
        }

        const BUILTIN_ATTR_PATH_CASES: &[(&str, &[DeriveDiagnostic])] = &[
            (
                "mod helpers { pub use core::derive; }\n#[crate::helpers::derive(Default)]\n#[verin::model]\npub struct Export { n: u8 }",
                &[("Default", "model", "Export")],
            ),
            ("#[rustfmt::derive(Default)]\n#[verin::model]\npub struct Count { n: u8 }", &[]),
            (
                "#[rustfmt::r#derive(serde::r#Deserialize)]\n#[verin::domain(1..=5)]\n#[derive(Debug)]\npub struct Score(u8);",
                &[],
            ),
            (
                "#[rustfmt::cfg_attr(all(), derive(Deserialize))]\n#[verin::closed_set]\n#[derive(Clone, Copy)]\npub enum Status { Good, Bad }",
                &[],
            ),
            (
                "#[clippy::derive(Default, serde::Deserialize)]\n#[r#clippy::r#cfg_attr(all(), derive(Default))]\n#[::verin::model]\npub struct ClippyModel { n: u8 }",
                &[],
            ),
            (
                "#[clippy::cfg_attr(all(), derive(serde::Deserialize))]\n#[verin::domain(1..=5)]\npub struct ClippyDomain(u8);",
                &[],
            ),
            (
                "#[cfg_attr(all(), clippy::derive(Default), r#rustfmt::r#derive(Deserialize))]\n#[verin::model]\npub struct ToolInside { n: u8 }",
                &[],
            ),
            (
                "#[rustfmt::cfg_attr(all(), cfg_attr(all(), derive(Default)), derive(Deserialize))]\n#[verin::model]\npub struct ToolOutside { n: u8 }",
                &[],
            ),
            (
                "#[derive(Default)]\n#[clippy::cfg_attr(all(), verin::model)]\npub struct PlainCond(pub u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::cfg_attr(all(), verin::model)]\nstruct SerdeModelCfg(u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::cfg_attr(all(), verin::domain)]\nstruct SerdeDomainCfg(u8);",
                &[],
            ),
            (
                "#[derive(serde::Deserialize, Debug, PartialEq, serde::Serialize)]\n#[clippy::cfg_attr(all(), verin::closed_set)]\nenum SerdeSetCfg { V }",
                &[],
            ),
            (
                "#[a::cfg_attr(all(), derive(Default))]\n#[verin::model]\nstruct Other { n: u8 }",
                &[],
            ),
            // Caller renames a derive or qualifies it with `self::` as advised.
            (
                "#[derive(Renamed, self::Default, self::core::default::Default)]\n#[verin::model]\npub struct Local { n: u8 }\n#[derive(self::Deserialize, self::serde::Deserialize)]\n#[verin::domain(1..=5)]\npub struct LocalDomain(u8);",
                &[],
            ),
            (
                "#[verin::model]\npub struct Stripped { n: u8 }\n#[verin::domain(1..=5)]\npub struct StrippedDomain(u8);\n#[verin::closed_set]\npub enum StrippedSet { A }",
                &[],
            ),
            (
                "#[verin::model]\n#[derive(Debug, Clone)]\npub struct Clean { n: u8 }\n#[derive(Default, serde::Deserialize)]\npub struct Neutral(u8);",
                &[],
            ),
            (
                "#[rustfmt::derive(Default)]\n#[clippy::cfg_attr(all(), derive(Default))]\n#[derive(Default)]\n#[verin::model]\npub struct Mixed { n: u8 }",
                &[("Default", "model", "Mixed")],
            ),
            (
                "#[cfg_attr(all(), clippy::derive(Default), derive(serde::Deserialize))]\n#[verin::domain(1..=5)]\npub struct MixedCond(u8);",
                &[("Deserialize", "domain", "MixedCond")],
            ),
            (
                "#[r#cfg_attr(all(), cfg_attr(all(), core::prelude::v1::derive(Default)))]\n#[verin::model]\npub struct Prelude { n: u8 }",
                &[("Default", "model", "Prelude")],
            ),
            (
                "#[::std::prelude::rust_2024::r#derive(serde::Deserialize)]\n#[verin::domain(1..=5)]\npub struct StdPrelude(u8);",
                &[("Deserialize", "domain", "StdPrelude")],
            ),
            (
                "#[core::derive(Deserialize)]\n#[verin::closed_set]\npub enum CoreRoot { A }",
                &[("Deserialize", "closed_set", "CoreRoot")],
            ),
            (
                "#[cfg_attr(feature = \"std\", derive(serde::Deserialize))]\n#[verin::closed_set]\npub enum KeyValue { A }",
                &[("Deserialize", "closed_set", "KeyValue")],
            ),
            (
                "#[::derive(Default)]\n#[::cfg_attr(all(), derive(serde::Deserialize))]\n#[verin::model]\npub struct Rooted { n: u8 }",
                &[("Default", "model", "Rooted"), ("Deserialize", "model", "Rooted")],
            ),
            (
                "#[derive(serde::Deserialize)]\n#[clippy::cfg_attr(all(), verin::model)]\n#[cfg_attr(all(), verin::domain(1..=2))]\npub struct PairedToolCfg(u8);",
                &[("Deserialize", "domain", "PairedToolCfg")],
            ),
            (
                "#[std::derive(Default)]\n#[core::prelude::rust_future::derive(serde::Deserialize)]\n#[verin::model]\npub struct Future { n: u8 }",
                &[("Default", "model", "Future"), ("Deserialize", "model", "Future")],
            ),
            (
                "pub use core::prelude::v1::derive;\n#[crate::derive(Default)]\n#[verin::model]\npub struct Reexport { n: u8 }",
                &[("Default", "model", "Reexport")],
            ),
        ];

        #[test]
        fn reads_derive_reexports_and_cfg_attr_not_tool_metadata() {
            assert_exact_derive_order_diagnostics(
                "verin_v_builtin_path",
                "builtin",
                BUILTIN_ATTR_PATH_CASES,
            );
        }

        type GateDiagnostic = (&'static str, &'static str);

        const DOC_HIDDEN_ENTRY_CASES: &[(&str, &[GateDiagnostic])] = &[
            ("#[doc(alias = \"a\", hidden)] pub use verin_core::EqUseGate;", &[]),
            ("#[doc(hidden, alias = \"a\")] pub use verin_core::EqUseGate;", &[]),
            ("#[doc(alias(\"a\", \"b\"), hidden)] pub use verin_core::ListUseGate;", &[]),
            ("#[doc(hidden, alias(\"a\", \"b\"))] pub use verin_core::ListUseGate;", &[]),
            ("#[doc(alias = \"a\", hidden)] pub struct EqItemGate;", &[]),
            ("#[r#doc(alias = \"a\", r#hidden)] pub struct RawItemGate;", &[]),
            ("#[doc(alias(\"a\", \"b\"), hidden)] pub struct ListItemGate;", &[]),
            ("#[doc(hidden, alias(\"a\", \"b\"))] pub struct ListItemGate;", &[]),
            ("#[doc(alias = \"m\", hidden)] pub mod eq_mod { pub struct InnerGate; }", &[]),
            ("#[doc(hidden, alias = \"m\")] pub mod eq_mod { pub struct InnerGate; }", &[]),
            ("#[doc(alias(\"m\", \"n\"), hidden)] pub mod list_mod { pub struct InnerGate; }", &[]),
            ("#[doc(hidden, alias(\"m\", \"n\"))] pub mod list_mod { pub struct InnerGate; }", &[]),
            ("#[doc(inline, hidden)] pub use verin_core::InlineGate;", &[]),
            ("#[doc(alias = \"a\", hidden, no_inline)] pub use verin_core::NoInlineGate;", &[]),
            (
                "#[doc(test(attr(deny(warnings))), hidden)] pub mod test_mod { pub struct InnerGate; }",
                &[],
            ),
            (
                "#[doc(hidden)] pub use verin_core::OnlyGate;\n#[doc(hidden)] pub struct OnlyItemGate;",
                &[],
            ),
            (
                "#[doc(alias = \"a\")] #[doc(hidden)] pub use verin_core::SplitGate;\n#[doc(alias(\"a\", \"b\"))] #[doc(hidden)] pub struct SplitItemGate;",
                &[],
            ),
            (
                "#[doc(alias = \"a\")] pub use verin_core::AliasGate;\n#[doc(alias(\"a\", \"b\"))] pub struct AliasItemGate;",
                &[("export", "AliasGate"), ("item", "AliasItemGate")],
            ),
            (
                "#[doc(alias = \"hidden\")] pub use verin_core::QuotedGate;\n#[doc(alias(\"hidden\"))] #[doc = \"hidden\"] pub struct QuotedItemGate;",
                &[("export", "QuotedGate"), ("item", "QuotedItemGate")],
            ),
            (
                "#[doc(inline)] pub use verin_core::VisibleGate;\npub struct VisibleItemGate;\n#[doc(alias = \"m\")] pub mod visible_mod { pub struct ScannedGate; }",
                &[("export", "VisibleGate"), ("item", "VisibleItemGate"), ("item", "ScannedGate")],
            ),
            (
                "#[doc(hidden, \"lit\")] pub use verin_core::LitGate;\n#[doc(hidden = \"x\")] pub struct ValueItemGate;",
                &[("export", "LitGate"), ("item", "ValueItemGate")],
            ),
        ];

        #[test]
        fn reads_every_doc_entry_for_hidden_not_only_those_before_a_value() {
            let repo = create_valid_fixture_repo("verin_v_doc_hidden");
            for (i, &(snippet, _)) in DOC_HIDDEN_ENTRY_CASES.iter().enumerate() {
                write_file(repo.path(), &format!("src/hidden_{i}.rs"), snippet);
            }
            let err = run(repo.path()).unwrap_err();
            for (i, &(snippet, expected)) in DOC_HIDDEN_ENTRY_CASES.iter().enumerate() {
                let rel = format!("src/hidden_{i}.rs");
                let prefix = format!("{rel}:");
                let got: Vec<&str> = err.lines().filter(|line| line.starts_with(&prefix)).collect();
                let want: Vec<String> = expected
                    .iter()
                    .map(|&(kind, name)| {
                        format!(
                            "{rel}: forbidden public `*Gate` {kind} `{name}` (keep inside `__private`)"
                        )
                    })
                    .collect();
                assert_eq!(got, want, "snippet `{snippet}`, got:\n{err}");
            }
        }

        #[test]
        fn rejects_cfg_attr_that_could_change_clone_on_verin_item() {
            let derive = "forbidden `Clone` derive in a `cfg_attr` on Verin item `Item` (plain Rust and Verus could disagree about `Clone`; remove the condition and keep the paths of the derive)";
            let before = "forbidden attribute in a `cfg_attr` before the `Clone` derive on Verin item `Item` (it could remove the derive for only one of plain Rust and Verus; move it below `#[derive(Clone)]`)";
            let model = "#[verin::model]";
            let clone = "#[derive(Clone)]";
            let cases: &[(&str, &[&str])] = &[
                // `Clone` in either direction, in each spelling, nested, above and below.
                ("#[verin::model] #[cfg_attr(verus_keep_ghost, derive(Clone))]", &[derive]),
                ("#[verin::model] #[cfg_attr(not(verus_keep_ghost), derive(Clone))]", &[derive]),
                (
                    "#[verin::domain(1..=2)] #[cfg_attr(a, cfg_attr(b, ::std::derive(Debug, ::core::clone::Clone)))]",
                    &[derive],
                ),
                ("#[r#cfg_attr(feature = \"a\", self::derive(r#Clone))] #[model]", &[derive]),
                ("#[cfg_attr(a, verin::model, derive(Clone))]", &[derive]),
                // An attribute before the derive, wherever the Verin attribute stands.
                (
                    "#[verin::model] #[cfg_attr(not(verus_keep_ghost), strip)] #[derive(Clone)]",
                    &[before],
                ),
                ("#[cfg_attr(a, other::strip)] #[verin::model] #[derive(Clone)]", &[before]),
                // A caller's own module can be called `verin` too.
                ("#[::verin::model] #[cfg_attr(a, verin::strip)] #[derive(Clone)]", &[before]),
                ("#[cfg_attr(a, self::model, crate::verin::model)] #[derive(Clone)]", &[]),
                (
                    "#[verin::model] #[cfg_attr(a, cfg_attr(b, strip(x)))] #[core::derive(Clone)]",
                    &[before],
                ),
                (
                    "#[verin::model] #[cfg_attr(a, ::rustfmt::skip, crate::rustfmt::skip)] #[derive(Clone)]",
                    &[before, before],
                ),
                (
                    "#[verin::model] #[cfg_attr(a, ::doc, r#strip = \"x\")] #[derive(Clone)]",
                    &[before, before],
                ),
                // Another module can hold any macro as `derive` or `verin::model`.
                (
                    "#[verin::model] #[cfg_attr(a, other::derive(Debug), helpers::verin::model)] #[derive(Clone)]",
                    &[before, before],
                ),
                (
                    "#[verin::model] #[cfg_attr(a, self::derive, crate::derive(Debug), super::core::derive(Debug))] #[::core::derive(Clone)]",
                    &[before, before, before],
                ),
                ("#[verin::model] #[cfg_attr(a, strip, derive(Clone))]", &[derive, before]),
                (
                    "#[verin::model] #[cfg_attr(a, ::core::derive(Debug), std::prelude::v1::derive(Debug))] #[derive(Clone)]",
                    &[],
                ),
                // These leave the derive alone.
                (
                    "#[verin::model] #[cfg_attr(a, allow(dead_code), doc = include_str!(\"x\"), rustfmt::skip, verifier::ext_equal, derive(Debug), ::verin::domain(1), verin::check(A, \"a\", f))] #[derive(Clone)]",
                    &[],
                ),
                ("#[cfg_attr(a, model, crate::verin::model)] #[derive(Clone)]", &[]),
                ("#[verin::model] #[derive(Clone)] #[cfg_attr(a, strip, serde(transparent))]", &[]),
                ("#[verin::model] #[cfg_attr(a, strip, serde(transparent))]", &[]),
                ("#[verin::model] #[strip] #[derive(Clone)]", &[]),
                ("#[verin::model] #[cfg_attr(a, derive(Debug, Copy), derive)]", &[]),
                (
                    "#[verin::model] #[clippy::cfg_attr(a, derive(Clone), strip)] #[derive(Clone)]",
                    &[],
                ),
                // No Verin item, or a macro that this item kind does not have.
                ("#[cfg_attr(a, strip, derive(Clone))]", &[]),
                ("#[closed_set] #[cfg_attr(a, derive(Clone))]", &[]),
            ];
            let repo = create_valid_fixture_repo("verin_v_cond_clone");
            for (i, &(attrs, _)) in cases.iter().enumerate() {
                write_file(
                    repo.path(),
                    &format!("tests/plain_consumer/src/clone_{i}.rs"),
                    &format!("{attrs} struct Item {{ n: u8 }}"),
                );
            }
            for (name, item) in [
                (
                    "set",
                    "#[verin::closed_set] #[cfg_attr(a, derive(Clone))] enum Item { A }".to_owned(),
                ),
                (
                    "inner",
                    format!(
                        "fn f() {{ {model} #[cfg_attr(a, strip)] {clone} struct Item {{ n: u8 }} }}"
                    ),
                ),
            ] {
                write_file(
                    repo.path(),
                    &format!("tests/plain_consumer/src/clone_{name}.rs"),
                    &item,
                );
            }
            let err = run(repo.path()).unwrap_err();
            let found = |name: &str| -> Vec<String> {
                let prefix = format!("tests/plain_consumer/src/clone_{name}.rs: ");
                err.lines()
                    .filter_map(|line| line.strip_prefix(&prefix))
                    .map(str::to_owned)
                    .collect()
            };
            for (i, &(attrs, expected)) in cases.iter().enumerate() {
                assert_eq!(found(&i.to_string()), expected, "attributes `{attrs}`, got:\n{err}");
            }
            assert_eq!(found("set"), [derive]);
            assert_eq!(found("inner"), [before]);
        }

        #[test]
        fn rejects_directory_symlinks_and_audits_linked_files() {
            let repo = create_valid_fixture_repo("verin_v_link");
            let root = repo.path();
            write_file(root, "src/lib.rs", "pub mod linked;\n");
            write_file(root, "shared/mod.rs", "pub unsafe fn unchecked() {}\n");
            symlink("../shared/mod.rs", root.join("src/linked.rs")).unwrap();
            let file_err = run(root).unwrap_err();
            assert!(file_err.contains("src/linked.rs: forbidden `unsafe`"));

            fs::remove_file(root.join("src/linked.rs")).unwrap();
            symlink("../shared", root.join("src/linked")).unwrap();
            let dir_err = run(root).unwrap_err();
            assert!(dir_err.contains("src: forbidden directory symlink"));
            assert!(dir_err.contains("src/linked`"));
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

        #[test]
        fn validates_documented_tcb_table_against_pinned_counts() {
            let repo = create_valid_fixture_repo("verin_v_ledger");
            let path = repo.path().join("docs/verification.md");
            let valid = fs::read_to_string(&path).unwrap();
            let row = "| `crates/verin-core/src/kernel/traits.rs` | `verifier::external_body` (`A`) | 1 | a |\n";
            let header = "| File | Directive | Count | Purpose |\n";
            let duplicate = row.repeat(2);
            let indented = format!("\n {row}\nEnd.");
            let copy = valid.replacen("# TCB\n\n", "", 1).replacen("| 47 |", "| 46 |", 1);
            let indented_copy = format!("\n {copy}");
            for (from, to, needle) in [
                (row, "", "has 0 `verifier::external_body` sites, but xtask/src/verify.rs pins 1"),
                ("| 47 |", "| 46 |", "has 46 `verifier::external_type_specification` sites"),
                ("external_trait_specification", "external_body", "duplicate TCB manifest row"),
                (row, duplicate.as_str(), "duplicate TCB manifest row"),
                ("kernel/traits.rs", "kernel/other.rs", "malformed TCB manifest row"),
                ("`verifier::external_body` (`A`) | 1", "`external_body` | 1", "malformed TCB"),
                ("`verifier::external_body` (`A`) | 1", "`verifier::opaque` | 1", "malformed TCB"),
                ("`crates/verin-core/src/kernel/traits.rs`", "traits.rs", "malformed TCB"),
                (
                    "| 1 | a |\n| `crates/verin-core/src/v",
                    "| 0 | a |\n| `crates/verin-core/src/v",
                    "malformed TCB",
                ),
                ("| 47 |", "| many |", "malformed TCB manifest row"),
                ("| 47 | a |", "| 47 |", "malformed TCB manifest row"),
                ("\n\nEnd.", indented.as_str(), "duplicate TCB manifest row"),
                ("\n\nEnd.", "\nEnd.", "malformed TCB manifest row `End.`"),
                ("# TCB\n", copy.as_str(), "expected one `| File"),
                ("# TCB\n", indented_copy.as_str(), "expected one `| File"),
                ("| --- |", "| -- |", "expected one `| File"),
                (header, "", "expected one `| File"),
            ] {
                assert!(valid.contains(from));
                fs::write(&path, valid.replacen(from, to, 1)).unwrap();
                let err = run(repo.path()).unwrap_err();
                assert!(err.contains(needle), "missing `{needle}` in:\n{err}");
                assert_eq!(err.lines().count(), 2, "{err}");
            }

            fs::write(&path, valid.repeat(2)).unwrap();
            assert!(run(repo.path()).unwrap_err().contains("expected one `| File"));
            fs::remove_file(&path).unwrap();
            let missing = run(repo.path()).unwrap_err();
            assert!(missing.contains("docs/verification.md: failed to read file"));
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run {
        use std::fs;
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        use proptest::collection::vec;
        use proptest::prelude::*;
        use proptest::sample::select;

        use super::super::{
            AuditRoot, ForbiddenSoundnessToken, ForbiddenVerifierDirective, TcbDirective,
            VerinItemMacro, run,
        };
        use crate::cmd::test_support::{create_valid_fixture_repo, verus_directives, write_file};

        #[test]
        fn optional_tool_paths() {
            use proptest::string::string_regex;
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_optional_tool_prop");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let strat = (
                string_regex("x[a-z]{1,8}").expect("valid pattern"),
                string_regex("[?*+]{1,5}").expect("valid pattern"),
            );
            runner
                .run(&strat, |(name, ops)| {
                    let prefix = ops
                        .chars()
                        .flat_map(|op| "$($tool::)".chars().chain([op]))
                        .collect::<String>();
                    let generated = format!("{prefix} coverage(off)");
                    let cases = [
                        (generated.as_str(), 2),
                        ("$($tool::)? verifier::external", 2),
                        ("$($tool::)? coverage(off)", 2),
                        ("$($tool::)* coverage(off)", 2),
                        ("$($tool::)+ coverage(off)", 2),
                        ("clippy::$($tool::)? coverage(off)", 2),
                        ("$(coverage(off), $tool,)? coverage(off)", 3),
                        ("coverage $(::$tool)?(off)", 2),
                        ("coverage $($tool)?", 2),
                        ("$($tool),*, doc = stringify!(coverage), coverage(off)", 3),
                        ("coverage $(::$tool, coverage(off))?", 3),
                        ("verifier $(::external($tool))?", 2),
                        ("coverage $(::$tool)+(off)", 2),
                        ("$(::coverage($tool))?", 2),
                        ("$(coverage(off), $tool::)? coverage(off)", 3),
                        ("$($tool::)? cfg_attr(all(), coverage(off))", 2),
                        ("verifier $(::$tool)? ::external", 2),
                        ("verifier $(::$tool)* (external)", 2),
                        ("verifier $(::inline)? ::external", 2),
                        ("verifier $(::external)?", 2),
                        ("verifier $(::external, $tool)? ::tag", 2),
                        ("verifier $(::$tool),* ::external", 2),
                        ("verifier $(::$tool)=>* ::external", 2),
                        ("verifier::$($tool::),* external", 2),
                        ("verifier $(::$tool),+ ::external", 2),
                        ("cfg_attr(all(), verifier $(::inline, $tool)? ::external)", 2),
                        ("cfg_attr(all(), verifier $(::inline, $tool),* ::external)", 2),
                        ("cfg_attr(all(), clippy::verifier $(::inline, $tool)? ::external)", 2),
                        ("verifier $(::$tool)+ ::external", 2),
                        ("clippy $(::$tool)? ::external", 2),
                    ];
                    for (i, (attr, _)) in cases.iter().enumerate() {
                        let source = format!(
                            "macro_rules! m {{ ($($tool:tt)*) => {{
                                #[cfg_attr({name}, {attr}, clippy::tag(coverage))]
                                fn f() {{}}
                            }}; }}"
                        );
                        write_file(repo.path(), &format!("src/item_{i}.rs"), &source);
                    }
                    let errors = run(repo.path()).unwrap_err();
                    for (i, (_, expected)) in cases.iter().enumerate() {
                        let diagnostic = format!("src/item_{i}.rs: forbidden");
                        prop_assert_eq!(errors.matches(&diagnostic).count(), *expected);
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn rejects_directory_symlinks() {
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_link_prop");
            write_file(repo.path(), "shared/mod.rs", "pub fn ok() {}\n");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(any::<AuditRoot>(), "x[a-z]{1,8}"), |(root, name)| {
                    let dir = repo.path().join(root.as_str());
                    let (linked_dir, linked_file) =
                        (dir.join(&name), dir.join(format!("{name}.rs")));
                    symlink(repo.path().join("shared"), &linked_dir).unwrap();
                    let refused = run(repo.path());
                    fs::remove_file(&linked_dir).unwrap();
                    symlink(repo.path().join("shared/mod.rs"), &linked_file).unwrap();
                    let accepted = run(repo.path());
                    fs::remove_file(&linked_file).unwrap();

                    let diagnostic = format!("{}: forbidden directory symlink", root.as_str());
                    prop_assert!(refused.unwrap_err().contains(&diagnostic));
                    prop_assert_eq!(accepted, Ok(()));
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn checks_nested_attributes_and_reexports() {
            use proptest::string::string_regex;
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_attribute_paths");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let name_strat = string_regex("x[a-z]{1,8}").expect("valid pattern");
            runner
                .run(&name_strat, |name| {
                    let rel = "src/item.rs";
                    for (source, diagnostic) in [
                        (
                            format!("macro_rules! m {{ ($($a:meta),*) => {{ #[cfg_attr(all(), $($a,)* cfg_attr({name}, coverage(off)))] fn f() {{}} }}; }}"),
                            "forbidden `coverage(...)`",
                        ),
                        (
                            format!("macro_rules! m {{ ($($a:meta),+) => {{ #[cfg_attr(all(), $($a,)+ cfg_attr({name}, verifier::external))] fn f() {{}} }}; }}"),
                            "forbidden Verus TCB/soundness directive `verifier::external`",
                        ),
                        (
                            format!("#[derive(Default)] #[{name}::verin::model] struct A {{ n: u8 }} #[derive(Default)] #[rustfmt::{name}::verin::model] struct B;"),
                            "forbidden `Default` derive placed above `#[verin::model]` on `A`",
                        ),
                        (
                            format!("#[cfg_attr(all(), crate::{name}::derive(Default), clippy::{name}::derive(Default))] #[verin::model] struct A {{ n: u8 }}"),
                            "forbidden `Default` derive placed above `#[verin::model]` on `A`",
                        ),
                    ] {
                        write_file(repo.path(), rel, &source);
                        let errors = run(repo.path()).unwrap_err();
                        prop_assert_eq!(errors.lines().count(), 2);
                        prop_assert!(errors.contains(diagnostic));
                    }
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn accepts_only_conditions_that_cannot_change_clone() {
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_cond_clone_prop");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("x[a-z]{1,8}", any::<bool>()), |(name, nested)| {
                    let wrap = |attr: &str| {
                        let inner = if nested {
                            format!("cfg_attr({name}, {attr})")
                        } else {
                            attr.to_owned()
                        };
                        format!("#[cfg_attr(not({name}), {inner})]")
                    };
                    // Attribute, whether it names `Clone`, whether it may stand before that derive.
                    for (attr, clones, keeps) in [
                        (format!("derive({name}::Clone)"), true, true),
                        (format!("derive({name}::Debug)"), false, true),
                        (format!("rustfmt::{name}"), false, true),
                        (format!("doc = \"{name}\""), false, true),
                        (format!("verin::check({name})"), false, true),
                        ("model".to_owned(), false, true),
                        (name.clone(), false, false),
                        (format!("{name}::derive(Debug)"), false, false),
                        ("core::derive(Debug)".to_owned(), false, true),
                        ("std::prelude::v1::derive(Debug)".to_owned(), false, true),
                        (format!("{name}::skip(x)"), false, false),
                        (format!("::rustfmt::{name}"), false, false),
                    ] {
                        let attr = wrap(&attr);
                        for (attrs, forbidden) in [
                            (format!("#[verin::model] {attr} #[derive(Clone)]"), clones || !keeps),
                            (format!("{attr} #[verin::model] #[derive(Clone)]"), clones || !keeps),
                            (format!("#[verin::model] #[derive(Clone)] {attr}"), clones),
                            (format!("#[verin::model] {attr}"), clones),
                            (format!("#[{name}] #[derive(Clone)]"), false),
                        ] {
                            write_file(
                                repo.path(),
                                "src/item.rs",
                                &format!("{attrs} struct S {{ n: u8 }}"),
                            );
                            prop_assert_eq!(run(repo.path()).is_err(), forbidden);
                        }
                    }
                    let set =
                        format!("#[verin::closed_set] {} enum S {{ A }}", wrap("derive(Clone)"));
                    write_file(repo.path(), "src/item.rs", &set);
                    prop_assert!(run(repo.path()).is_err());
                    Ok(())
                })
                .unwrap();
        }

        #[test]
        fn grouped_self_preserves_import_names() {
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_import_prop");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&"x[a-z]{1,8}", |prefix| {
                    for src in [
                        format!("extern crate {prefix} as BadGate;"),
                        format!("#[doc(hidden)] pub extern crate {prefix} as BadGate;"),
                        format!("use a::{prefix}Gate as B; use B as C; pub use C as Value;"),
                    ] {
                        write_file(repo.path(), "src/import.rs", &src);
                        prop_assert!(run(repo.path()).is_ok());
                    }
                    for (suffix, rename, forbidden) in [
                        ("Value", "", false),
                        ("Gate", "", true),
                        ("Gate", " as Value", true),
                        ("Value", " as AliasGate", true),
                    ] {
                        let name = format!("{prefix}{suffix}");
                        for src in [
                            format!("pub use a::{name}{rename};"),
                            format!("pub use a::{name}::{{self{rename}}};"),
                            format!("pub extern crate {name}{rename};"),
                        ] {
                            write_file(repo.path(), "src/import.rs", &src);
                            prop_assert_eq!(run(repo.path()).is_err(), forbidden);
                        }
                    }
                    Ok(())
                })
                .unwrap();
        }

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
                tcb in any::<TcbDirective>(),
                mac in any::<VerinItemMacro>(),
            ) {
                // Clean repo with rich valid Rust/Verus/doc-hidden/derives/traits passes.
                let clean = create_valid_fixture_repo("verin_vp_clean");
                write_file(
                    clean.path(),
                    "src/lib.rs",
                    &format!(
                        "#![allow(dead_code)]\n#[doc = \"d\"]\n#[allow(dead_code)] #[doc(alias = \"ok\")] pub struct DocOther;\n#[doc(hidden)] pub mod __private {{ pub use verin_core::WithinGate; pub struct InnerGate; }}\n#[doc(hidden)] pub use verin_core::HiddenGate;\n#[doc(alias = \"a\", hidden, no_inline)] pub use verin_core::AliasHiddenGate;\n#[doc(alias(\"a\", \"b\"), hidden)] pub mod __alias {{ pub struct AliasInnerGate; }}\nuse verin_core::PrivGate;\n#[doc(inline)] pub use verin_core::{{OkA, OkB as OkC}};\npub struct S_{ident};\npub enum E_{ident} {{ A }}\npub union U_{ident} {{ a: u8 }}\npub type T_{ident} = u8;\npub trait Tr_{ident} {{}}\npub trait Ta_{ident} = Clone;\npub const C_{ident}: u8 = 0;\npub static ST_{ident}: u8 = 0;\npub fn f_{ident}() {{}}\nstruct PrivGate2;\npub mod m_{ident} {{ pub fn ok() {{}} }}\npub mod ext_{ident};\nmod pm_{ident} {{ pub struct GGate; }}\nimpl S_{ident} {{}}\n"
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
                write_file(
                    clean.path(),
                    "tests/plain_consumer/src/tool_paths.rs",
                    &format!(
                        "#[derive(Default, serde::Deserialize)]\n#[clippy::verin::{m}]\n#[cfg_attr(all(), rustfmt::verin::{m})]\n#[clippy::{m}]\n#[clippy::cfg_attr(all(), verin::{m})]\npub struct Tool_{ident}(u8);\n#[derive(serde::Deserialize)]\n#[clippy::verin::{m}]\n#[rustfmt::cfg_attr(all(), verin::{m})]\npub enum ToolSet_{ident} {{ A }}\nuse other::model;\n#[derive(serde::Deserialize)]\n#[model]\npub enum Other_{ident} {{ A }}\n#[clippy::derive(Default, serde::Deserialize)]\n#[r#rustfmt::r#cfg_attr(all(), derive(Default), cfg_attr(all(), derive(serde::Deserialize)))]\n#[cfg_attr(all(), rustfmt::derive(Default, serde::Deserialize))]\n#[verin::{m}]\npub struct ToolDerive_{ident}(u8);\n#[rustfmt::derive(serde::Deserialize)]\n#[clippy::cfg_attr(all(), derive(serde::Deserialize))]\n#[verin::{m}]\npub enum ToolDeriveSet_{ident} {{ A }}\n",
                        m = mac.as_str(),
                    ),
                );
                write_file(clean.path(), "src/readme.txt", "ignored");
                let clean_result = run(clean.path());
                prop_assert!(clean_result.is_ok(), "{clean_result:?}");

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
                // Inert tool metadata with the same directives/coverage and an empty `cfg_attr`
                // list must not produce diagnostics.
                write_file(
                    r_dir.path(),
                    "tests/verus_consumer/src/inert.rs",
                    &format!(
                        concat!(
                            "verus! {{\n",
                            "#[clippy::verifier::{d}]\n",
                            "#[clippy::verifier::{t}]\n",
                            "#[clippy::tag(verifier::{t}, verifier({d}))]\n",
                            "#[cfg_attr(unix, rustfmt::skip(verifier::{d}))]\n",
                            "#[tool::a(:+ verifier::{t})]\n",
                            "#[tool::b(-> verifier::{d})]\n",
                            "#[clippy::coverage(off)]\n",
                            "#[rustfmt::skip(::coverage(off))]\n",
                            "#[cfg_attr(unix, allow(coverage))]\n",
                            "#[doc(alias = \"coverage\")]\n",
                            "#[coverage::tag]\n",
                            "#[cfg_attr(unix,)]\n",
                            "fn g_{ident}() {{}}\n",
                            "}}\n",
                        ),
                        d = dir.as_str(),
                        t = tcb.as_str(),
                        ident = ident,
                    ),
                );
                let dir_err = run(r_dir.path()).unwrap_err();
                let expected = format!(
                    "tests/verus_consumer/src/bad.rs: forbidden Verus TCB/soundness directive `verifier::{}`",
                    dir.as_str(),
                );
                prop_assert!(dir_err.lines().any(|line| line == expected), "{}", dir_err);
                prop_assert!(!dir_err.contains("tests/verus_consumer/src/inert.rs"), "{}", dir_err);

                // Exhaustive hygiene violations: coverage, verus_verify, verifier(...), unsafe,
                // from_proven, axiom, aliased/forbidden verus macros, bad verus!, bodiless spec fn,
                // public *Gate items, derives above verin macros, lex/parse errors.
                let snippets: &[(&str, &str, &str)] = &[
                    ("crates/verin-core/src/ex.rs", "#[coverage(off)] fn f() {}", "coverage"),
                    ("crates/verin-core/src/ex.rs", "#![coverage(off)]", "coverage"),
                    ("crates/verin-core/src/ex.rs", "#[cfg_attr(a, r#coverage(off))] fn f() {}", "coverage"),
                    ("crates/verin-core/src/ex.rs", "#[::coverage(off)] fn f() {}", "coverage"),
                    (
                        "crates/verin-core/src/ex.rs",
                        "macro_rules! m { ($($a:meta),*) => { #[cfg_attr(all(), $($a,)* coverage(off))] fn f() {} }; }",
                        "coverage",
                    ),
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
                    ("src/ex.rs", "#[doc(alias = \"hidden\")] pub use verin_core::AliasGate;", "`AliasGate`"),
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
                    ("src/ex.rs", "#[doc(hidden = \"x\")] pub struct ValueGate;", "`ValueGate`"),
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
                    ("tests/plain_consumer/src/ex.rs", "#[derive(serde::Deserialize)]\n#[clippy::verin::model]\n#[crate::verin::domain(1..=2)]\npub struct Mr(u8);", "`Deserialize` derive placed above `#[verin::domain]`"),
                    ("tests/plain_consumer/src/ex.rs", "#[clippy::derive(Deserialize)]\n#[core::prelude::v1::derive(Default)]\n#[verin::model]\npub struct Mpd { a: u8 }", "`Default`"),
                    ("tests/plain_consumer/src/ex.rs", "#[clippy::derive(Default)]\n#[::std::prelude::rust_future::r#derive(serde::Deserialize)]\n#[verin::model]\npub struct Mpf { a: u8 }", "`Deserialize`"),
                    ("tests/plain_consumer/src/ex.rs", "#[cfg_attr(feature = \"std\", rustfmt::derive(Deserialize), derive(Default))]\n#[verin::model]\npub struct Mkv { a: u8 }", "`Default`"),
                    ("tests/plain_consumer/src/ex.rs", "use core::prelude::v1::derive;\n#[rustfmt::cfg_attr(all(), derive(Default))]\n#[r#cfg_attr(all(), clippy::derive(Default), self::r#derive(Deserialize))]\n#[verin::closed_set]\npub enum Cd { A }", "`Deserialize`"),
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

        fn cfg_predicate() -> impl Strategy<Value = String> {
            select(vec![
                "coverage",
                "r#coverage",
                "cov",
                "unix",
                "coverage_nightly",
                "feature = \"coverage\"",
            ])
            .prop_map(str::to_owned)
            .prop_recursive(3, 12, 3, |inner| {
                prop_oneof![
                    vec(inner.clone(), 1..=3).prop_map(|ps| format!("all({})", ps.join(", "))),
                    vec(inner.clone(), 1..=3).prop_map(|ps| format!("any({})", ps.join(", "))),
                    inner.prop_map(|p| format!("not({p})")),
                ]
            })
        }

        fn cfg_attribute() -> impl Strategy<Value = (String, usize)> {
            let plain = select(vec![
                "allow(dead_code)",
                "inline",
                "doc = \"coverage\"",
                "cfg(coverage)",
                "cfg(not(coverage))",
                "cfg_attr{unix, inline}",
                "cfg[coverage]",
                "clippy::coverage(off)",
                "tool::tag(coverage)",
                "allow(coverage)",
                "doc(alias = \"coverage\")",
                "doc = stringify!(#[cfg(coverage)] #![cfg(coverage)] #(unix) #!(unix) #=[unix] -> (unix))",
            ])
            .prop_map(|s| (s.to_owned(), 0_usize));
            let real = select(vec![
                "coverage(off)",
                "r#coverage(off)",
                "coverage(on)",
                "::coverage(off)",
                "doc = stringify!(#[coverage(off)])",
            ])
            .prop_map(|s| (s.to_owned(), 1_usize));
            prop_oneof![plain, real].prop_recursive(3, 16, 3, |inner| {
                (cfg_predicate(), vec(inner, 0..=3)).prop_map(|(pred, items)| {
                    let list: Vec<&str> = items.iter().map(|(s, _)| s.as_str()).collect();
                    (
                        format!("cfg_attr({pred}, {})", list.join(", ")),
                        items.iter().map(|(_, n)| n).sum(),
                    )
                })
            })
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn counts_exactly_the_activated_coverage_attributes(
                attrs in vec((cfg_attribute(), 0_usize..4), 1..=6),
            ) {
                let repo = create_valid_fixture_repo("verin_vp_cfg_cov");
                for (i, ((body, _), position)) in attrs.iter().enumerate() {
                    let snippet = match position {
                        0 => format!("#[{body}] fn f() {{}}\n"),
                        1 => format!("#![{body}]\n"),
                        2 => format!("#[inline] #[{body}] #[allow(dead_code)] fn f() {{}}\n"),
                        _ => format!("macro_rules! m {{ ($($t:tt)*) => {{}}; }}\nm!(#[{body}] fn f() {{}});\n"),
                    };
                    write_file(repo.path(), &format!("tests/plain_consumer/src/p_{i}.rs"), &snippet);
                }
                let outcome = run(repo.path());
                let total: usize = attrs.iter().map(|((_, n), _)| n).sum();
                prop_assert_eq!(outcome.is_ok(), total == 0, "{:?}", outcome);
                let err = outcome.err().unwrap_or_default();
                for (i, ((body, expected), _)) in attrs.iter().enumerate() {
                    let prefix = format!("tests/plain_consumer/src/p_{i}.rs: forbidden `coverage(...)` attribute");
                    let got = err.lines().filter(|line| line.starts_with(&prefix)).count();
                    prop_assert_eq!(got, *expected, "attribute `{}` in:\n{}", body, err);
                }
            }
        }

        #[test]
        fn validates_documented_tcb_table() {
            use proptest::test_runner::{Config, TestRunner};

            let repo = create_valid_fixture_repo("verin_ledger_prop");
            let path = repo.path().join("docs/verification.md");
            let valid = fs::read_to_string(&path).unwrap();
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(1_usize..=1024, "[a-z]{1,8}"), |(count, word)| {
                    let run_with = |text: &str| {
                        fs::write(&path, text).unwrap();
                        run(repo.path())
                    };

                    let listed = run_with(&valid.replace("| 47 |", &format!("| {count} |")));
                    if count == 47 {
                        prop_assert_eq!(listed, Ok(()));
                    } else {
                        let diagnostic = format!("has {count} `verifier::external_type_spec");
                        prop_assert!(listed.unwrap_err().contains(&diagnostic));
                    }
                    for (from, to, diagnostic) in [
                        ("| 47 |", format!("| {word} |"), "malformed TCB manifest row"),
                        ("| 47 | a |", format!("| 47 | {word} | a |"), "malformed TCB"),
                        ("external_trait_specification", "external_body".to_owned(), "duplicate"),
                        ("\n\nEnd.", format!("\n {word}\n\nEnd."), "malformed TCB manifest row"),
                        ("# TCB\n\n", valid.replace("# TCB\n\n", ""), "expected one `| File"),
                        ("| File |", format!("| {word} |"), "expected one `| File"),
                    ] {
                        let err = run_with(&valid.replace(from, &to)).unwrap_err();
                        prop_assert!(err.contains(diagnostic));
                    }
                    fs::remove_file(&path).unwrap();
                    prop_assert!(run(repo.path()).unwrap_err().contains("failed to read file"));
                    Ok(())
                })
                .unwrap();
        }
    }
}
