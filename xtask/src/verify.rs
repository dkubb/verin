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
use std::path::Path;
use std::str::FromStr;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde::{Deserialize, Serialize};
use syn::visit::{self, Visit};
use verin::TotalMap;
use walkdir::WalkDir;

use crate::cmd::parse_repo_rel_path;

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

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, verin::Value,
)]
struct TcbSiteKey {
    file: TcbFile,
    directive: TcbDirective,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, verin::Value)]
struct ManifestEntry {
    key: TcbSiteKey,
    count: PinnedSiteCount,
}

impl ManifestEntry {
    const fn new(file: TcbFile, directive: TcbDirective, count: PinnedSiteCount) -> Self {
        Self { key: TcbSiteKey { file, directive }, count }
    }

    const fn key(&self) -> &TcbSiteKey {
        &self.key
    }
}

#[verin::domain(len(1..=64), distinct_by(ManifestEntry::key))]
#[derive(Debug, Clone)]
struct TcbManifest(Vec<ManifestEntry>);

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
/// Any addition, removal, or count drift fails verification until audited and
/// updated in both this manifest and `docs/verification.md`.
const TCB_MANIFEST: &[ManifestEntry] = &[
    ManifestEntry::new(
        TcbFile::KernelCarrier,
        TcbDirective::Body,
        PinnedSiteCount::const_new::<3>(),
    ),
    ManifestEntry::new(
        TcbFile::KernelTraits,
        TcbDirective::Body,
        PinnedSiteCount::const_new::<1>(),
    ),
    ManifestEntry::new(TcbFile::VerusProofs, TcbDirective::Body, PinnedSiteCount::const_new::<7>()),
    ManifestEntry::new(
        TcbFile::VerusProofs,
        TcbDirective::TraitSpecification,
        PinnedSiteCount::const_new::<6>(),
    ),
    ManifestEntry::new(
        TcbFile::VerusProofs,
        TcbDirective::TypeSpecification,
        PinnedSiteCount::const_new::<47>(),
    ),
    ManifestEntry::new(
        TcbFile::VerusEmit,
        TcbDirective::TypeSpecification,
        PinnedSiteCount::const_new::<5>(),
    ),
];

struct HygieneVisitor {
    file: String,
    allow_from_proven: bool,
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

fn check_public_gate_items(path_str: &str, items: &[syn::Item], errors: &mut Vec<String>) {
    for item in items {
        match item {
            syn::Item::Use(item_use) => {
                if matches!(item_use.vis, syn::Visibility::Public(_))
                    && !has_doc_hidden(&item_use.attrs)
                {
                    check_public_use_tree(path_str, &item_use.tree, errors);
                }
            }
            syn::Item::Struct(s) if !has_doc_hidden(&s.attrs) => {
                check_public_gate_name(path_str, &s.vis, &s.ident, errors);
            }
            syn::Item::Enum(e) if !has_doc_hidden(&e.attrs) => {
                check_public_gate_name(path_str, &e.vis, &e.ident, errors);
            }
            syn::Item::Union(u) if !has_doc_hidden(&u.attrs) => {
                check_public_gate_name(path_str, &u.vis, &u.ident, errors);
            }
            syn::Item::Type(t) if !has_doc_hidden(&t.attrs) => {
                check_public_gate_name(path_str, &t.vis, &t.ident, errors);
            }
            syn::Item::Trait(t) if !has_doc_hidden(&t.attrs) => {
                check_public_gate_name(path_str, &t.vis, &t.ident, errors);
            }
            syn::Item::TraitAlias(t) if !has_doc_hidden(&t.attrs) => {
                check_public_gate_name(path_str, &t.vis, &t.ident, errors);
            }
            syn::Item::Const(c) if !has_doc_hidden(&c.attrs) => {
                check_public_gate_name(path_str, &c.vis, &c.ident, errors);
            }
            syn::Item::Static(s) if !has_doc_hidden(&s.attrs) => {
                check_public_gate_name(path_str, &s.vis, &s.ident, errors);
            }
            syn::Item::Fn(f) if !has_doc_hidden(&f.attrs) => {
                check_public_gate_name(path_str, &f.vis, &f.sig.ident, errors);
            }
            syn::Item::Mod(m) if !has_doc_hidden(&m.attrs) => {
                check_public_gate_name(path_str, &m.vis, &m.ident, errors);
                if matches!(m.vis, syn::Visibility::Public(_))
                    && let Some((_, mod_items)) = &m.content
                {
                    check_public_gate_items(path_str, mod_items, errors);
                }
            }
            _ => {}
        }
    }
}

impl HygieneVisitor {
    fn check_attrs(&mut self, attrs: &[syn::Attribute]) {
        for attr in attrs {
            if path_is_ident_raw(attr.path(), "coverage") {
                self.errors.push(format!(
                    "{}: forbidden #[coverage(...)] attribute (verin enforces 0 coverage(off) sites)",
                    self.file
                ));
            }
        }
    }
}

struct VerusAstVisitor<'a> {
    file: &'a str,
    errors: &'a mut Vec<String>,
}

fn check_verus_macro_name(
    file: &str,
    last_ident: Option<&proc_macro2::Ident>,
    tokens: TokenStream,
    errors: &mut Vec<String>,
) {
    let Some(ident) = last_ident else {
        return;
    };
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
        check_verus_macro_name(
            self.file,
            mac.path.segments.last().map(|seg| &seg.ident),
            mac.tokens.clone(),
            self.errors,
        );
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
    fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
        self.check_attrs(std::slice::from_ref(attr));
        visit::visit_attribute(self, attr);
    }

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
        check_verus_macro_name(
            &self.file,
            mac.path.segments.last().map(|seg| &seg.ident),
            mac.tokens.clone(),
            &mut self.errors,
        );
        visit::visit_macro(self, mac);
    }

    fn visit_expr_unsafe(&mut self, node: &'ast syn::ExprUnsafe) {
        self.errors.push(format!("{}: forbidden unsafe block", self.file));
        visit::visit_expr_unsafe(self, node);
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

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if matches!(node.sig.safety, syn::Safety::Unsafe(_)) {
            self.errors.push(format!("{}: forbidden unsafe fn `{}`", self.file, node.sig.ident));
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if node.unsafety.is_some() {
            self.errors.push(format!("{}: forbidden unsafe impl", self.file));
        }
        visit::visit_item_impl(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        if node.unsafety.is_some() {
            self.errors.push(format!("{}: forbidden unsafe trait `{}`", self.file, node.ident));
        }
        visit::visit_item_trait(self, node);
    }

    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        if !self.allow_from_proven && ident_name(ident) == "from_proven" {
            self.errors.push(format!(
                "{}: forbidden `from_proven` reference outside crates/verin-core/src/kernel/",
                self.file
            ));
        }
        visit::visit_ident(self, ident);
    }
}

fn parse_verin_item_macro(
    attr: &syn::Attribute,
    allowed: &[VerinItemMacro],
) -> Option<VerinItemMacro> {
    let segs: Vec<String> = attr.path().segments.iter().map(|seg| ident_name(&seg.ident)).collect();
    let candidate = match segs.as_slice() {
        [name] => name.as_str(),
        [.., prefix, name] if prefix == "verin" => name.as_str(),
        _ => return None,
    };
    let parsed = VerinItemMacro::parse(candidate).ok()?;
    allowed.contains(&parsed).then_some(parsed)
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
    match last_ident.as_deref() {
        Some("derive") => {
            let parser = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
            if let Ok(paths) = syn::parse::Parser::parse2(parser, list.tokens.clone()) {
                for path in paths {
                    let trait_name = path.segments.last().map(|seg| ident_name(&seg.ident));
                    let forbidden = match trait_name.as_deref() {
                        Some("Deserialize") => Some("Deserialize"),
                        Some("Default") if verin_macro == VerinItemMacro::Model => Some("Default"),
                        _ => None,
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
        Some("cfg_attr") => {
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            if let Ok(items) = syn::parse::Parser::parse2(parser, list.tokens.clone()) {
                for nested in items.iter().skip(1) {
                    scan_meta_for_forbidden_derive(file, item_ident, verin_macro, nested, errors);
                }
            }
        }
        _ => {}
    }
}

fn check_forbidden_derives_above_verin_macro(
    file: &str,
    item_ident: &syn::Ident,
    attrs: &[syn::Attribute],
    allowed_macros: &[VerinItemMacro],
    errors: &mut Vec<String>,
) {
    let Some((verin_idx, verin_macro)) = attrs
        .iter()
        .enumerate()
        .find_map(|(idx, attr)| parse_verin_item_macro(attr, allowed_macros).map(|m| (idx, m)))
    else {
        return;
    };
    for attr in &attrs[..verin_idx] {
        scan_meta_for_forbidden_derive(file, item_ident, verin_macro, &attr.meta, errors);
    }
}

fn record_verifier_directive(
    file: &str,
    directive: &str,
    tcb_counts: &mut BTreeMap<(String, TcbDirective), usize>,
    errors: &mut Vec<String>,
) {
    if let Ok(forbidden) = ForbiddenVerifierDirective::parse(directive) {
        errors.push(format!(
            "{file}: forbidden Verus TCB/soundness directive `verifier::{}`",
            forbidden.as_str()
        ));
    } else if let Ok(audited) = TcbDirective::try_from(directive) {
        *tcb_counts.entry((file.to_owned(), audited)).or_insert(0) += 1;
    }
}

fn scan_attr_tokens(
    file: &str,
    stream: TokenStream,
    tcb_counts: &mut BTreeMap<(String, TcbDirective), usize>,
    errors: &mut Vec<String>,
) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            TokenTree::Ident(id) => {
                let name = ident_name(id);
                if name == "coverage" {
                    errors.push(format!(
                        "{file}: forbidden `coverage(...)` attribute (including inside `cfg_attr` or macro bodies)"
                    ));
                } else if name == "verus_verify" {
                    errors.push(format!(
                        "{file}: forbidden Verus attribute `verus_verify` (use audited `verifier::...` directives only)"
                    ));
                } else if name == "verifier" {
                    // Path form: `verifier::directive`
                    if let (
                        Some(TokenTree::Punct(p1)),
                        Some(TokenTree::Punct(p2)),
                        Some(TokenTree::Ident(dir)),
                    ) = (tokens.get(i + 1), tokens.get(i + 2), tokens.get(i + 3))
                        && p1.as_char() == ':'
                        && p2.as_char() == ':'
                    {
                        record_verifier_directive(file, &ident_name(dir), tcb_counts, errors);
                        i += 4;
                        continue;
                    }
                    // Delimited form: `verifier(...)`, `verifier[...]`, or `verifier{...}`
                    if let Some(TokenTree::Group(group)) = tokens.get(i + 1)
                        && matches!(
                            group.delimiter(),
                            Delimiter::Parenthesis | Delimiter::Bracket | Delimiter::Brace
                        )
                    {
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
                        i += 2;
                        continue;
                    }
                }
            }
            TokenTree::Group(group) => {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
            }
            _ => {}
        }
        i += 1;
    }
}

#[allow(clippy::too_many_lines)]
fn scan_code_tokens(
    file: &str,
    allow_from_proven: bool,
    in_trait_body: bool,
    stream: TokenStream,
    tcb_counts: &mut BTreeMap<(String, TcbDirective), usize>,
    errors: &mut Vec<String>,
) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        // Outer attribute `#[...]` or inner attribute `#![...]`.
        // Audit both attribute directives AND embedded proof/code expressions.
        if let TokenTree::Punct(p) = &tokens[i]
            && p.as_char() == '#'
        {
            if let Some(TokenTree::Group(group)) = tokens.get(i + 1)
                && group.delimiter() == Delimiter::Bracket
            {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
                scan_code_tokens(
                    file,
                    allow_from_proven,
                    false,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
                i += 2;
                continue;
            }
            if let (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(group))) =
                (tokens.get(i + 1), tokens.get(i + 2))
                && bang.as_char() == '!'
                && group.delimiter() == Delimiter::Bracket
            {
                scan_attr_tokens(file, group.stream(), tcb_counts, errors);
                scan_code_tokens(
                    file,
                    allow_from_proven,
                    false,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
                i += 3;
                continue;
            }
        }

        match &tokens[i] {
            TokenTree::Ident(id) => {
                let raw_ident = id.to_string();
                let name = ident_name(id);
                match name.as_str() {
                    "trait" if raw_ident == "trait" => {
                        if matches!(tokens.get(i + 1), Some(TokenTree::Ident(_))) {
                            let mut j = i + 2;
                            let mut angle_depth: usize = 0;
                            let mut consumed = false;
                            while j < tokens.len() {
                                match &tokens[j] {
                                    TokenTree::Punct(p) if p.as_char() == '<' => {
                                        angle_depth += 1;
                                        j += 1;
                                    }
                                    TokenTree::Punct(p) if p.as_char() == '>' => {
                                        let is_arrow = matches!(
                                            tokens.get(j.saturating_sub(1)),
                                            Some(TokenTree::Punct(prev)) if prev.as_char() == '-'
                                        );
                                        if !is_arrow {
                                            angle_depth = angle_depth.saturating_sub(1);
                                        }
                                        j += 1;
                                    }
                                    TokenTree::Punct(p)
                                        if p.as_char() == ';' && angle_depth == 0 =>
                                    {
                                        break;
                                    }
                                    TokenTree::Group(g)
                                        if g.delimiter() == Delimiter::Brace
                                            && angle_depth == 0 =>
                                    {
                                        let header: TokenStream =
                                            tokens[i + 1..j].iter().cloned().collect();
                                        scan_code_tokens(
                                            file,
                                            allow_from_proven,
                                            false,
                                            header,
                                            tcb_counts,
                                            errors,
                                        );
                                        scan_code_tokens(
                                            file,
                                            allow_from_proven,
                                            true,
                                            g.stream(),
                                            tcb_counts,
                                            errors,
                                        );
                                        i = j + 1;
                                        consumed = true;
                                        break;
                                    }
                                    _ => j += 1,
                                }
                            }
                            if consumed {
                                continue;
                            }
                        }
                    }
                    "unsafe" => {
                        errors.push(format!(
                            "{file}: forbidden `unsafe` keyword in code or macro body"
                        ));
                    }
                    "from_proven" if !allow_from_proven => {
                        errors.push(format!(
                            "{file}: forbidden `from_proven` reference outside crates/verin-core/src/kernel/"
                        ));
                    }
                    other if ForbiddenSoundnessToken::parse(other).is_ok() => {
                        if let Ok(tok) = ForbiddenSoundnessToken::parse(other) {
                            let msgs = soundness_token_messages();
                            errors.push(format!("{file}: {}", msgs[tok]));
                        }
                    }
                    "spec" if !in_trait_body => {
                        let fn_start = if matches!(
                            tokens.get(i + 1),
                            Some(TokenTree::Ident(next)) if ident_name(next) == "fn"
                        ) {
                            Some(i + 2)
                        } else if matches!(
                            (tokens.get(i + 1), tokens.get(i + 2)),
                            (Some(TokenTree::Group(g)), Some(TokenTree::Ident(next)))
                                if g.delimiter() == Delimiter::Parenthesis
                                    && ident_name(next) == "fn"
                        ) {
                            Some(i + 3)
                        } else {
                            None
                        };
                        if let Some(mut j) = fn_start {
                            while j < tokens.len() {
                                match &tokens[j] {
                                    TokenTree::Punct(p) if p.as_char() == ';' => {
                                        errors.push(format!(
                                            "{file}: forbidden bodiless non-trait `spec fn` (uninterpreted Verus function)"
                                        ));
                                        break;
                                    }
                                    TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                                        let continues_decl = match tokens.get(j + 1) {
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
                                            Some(TokenTree::Group(next_g)) => matches!(
                                                next_g.delimiter(),
                                                Delimiter::Brace
                                                    | Delimiter::Bracket
                                                    | Delimiter::Parenthesis
                                            ),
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
                                        };
                                        if !continues_decl {
                                            break;
                                        }
                                        j += 1;
                                    }
                                    _ => j += 1,
                                }
                            }
                        }
                    }
                    "axiom" => {
                        if matches!(
                            tokens.get(i + 1),
                            Some(TokenTree::Ident(next))
                                if matches!(ident_name(next).as_str(), "fn" | "proof" | "spec")
                        ) {
                            errors.push(format!(
                                "{file}: forbidden Verus soundness escape `axiom fn`"
                            ));
                        }
                    }
                    _ => {}
                }
            }
            TokenTree::Group(group) => {
                scan_code_tokens(
                    file,
                    allow_from_proven,
                    false,
                    group.stream(),
                    tcb_counts,
                    errors,
                );
            }
            _ => {}
        }
        i += 1;
    }
}

fn check_source(
    path_str: &str,
    source: &str,
    tcb_counts: &mut BTreeMap<(String, TcbDirective), usize>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let parsed = match syn::parse_file(source) {
        Ok(f) => f,
        Err(err) => {
            errors.push(format!("{path_str}: failed to parse Rust AST: {err}"));
            return errors;
        }
    };
    let allow_from_proven = path_str.starts_with("crates/verin-core/src/kernel/");
    let check_public_gates = path_str.starts_with("src/");
    let mut visitor =
        HygieneVisitor { file: path_str.to_owned(), allow_from_proven, errors: Vec::new() };
    if check_public_gates {
        check_public_gate_items(path_str, &parsed.items, &mut visitor.errors);
    }
    visitor.visit_file(&parsed);
    errors.extend(visitor.errors);

    match TokenStream::from_str(source) {
        Ok(stream) => {
            scan_code_tokens(path_str, allow_from_proven, false, stream, tcb_counts, &mut errors);
        }
        Err(err) => {
            errors.push(format!("{path_str}: failed to lex token stream: {err}"));
        }
    }
    errors
}

fn check_tcb_manifest(
    observed: &BTreeMap<(String, TcbDirective), usize>,
    errors: &mut Vec<String>,
) {
    let manifest = match TcbManifest::try_new(TCB_MANIFEST.to_vec()) {
        Ok(m) => m,
        Err(err) => {
            errors.push(format!("invalid TCB_MANIFEST configuration: {err}"));
            return;
        }
    };
    let mut expected: BTreeMap<(String, TcbDirective), PinnedSiteCount> = BTreeMap::new();
    for entry in manifest.as_inner() {
        expected.insert((entry.key.file.as_str().to_owned(), entry.key.directive), entry.count);
    }

    for ((file, directive), &actual) in observed {
        let dir_name = directive.as_str();
        match expected.get(&(file.clone(), *directive)) {
            None => {
                errors.push(format!(
                    "{file}: unrecorded Verus TCB directive `verifier::{dir_name}` ({actual} occurrence(s)) outside docs/verification.md manifest"
                ));
            }
            Some(&pinned) if actual != *pinned.as_inner() => {
                errors.push(format!(
                    "{file}: Verus TCB directive `verifier::{dir_name}` count drift (expected {}, found {actual}; audit and update xtask/src/verify.rs + docs/verification.md)",
                    pinned.as_inner()
                ));
            }
            Some(_) => {}
        }
    }

    for ((file, directive), &pinned) in &expected {
        if !observed.contains_key(&(file.clone(), *directive)) {
            errors.push(format!(
                "{file}: stale TCB manifest entry `verifier::{}` (expected {}, found 0)",
                directive.as_str(),
                pinned.as_inner()
            ));
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run_self_tests() -> Result<(), Vec<String>> {
    let mut failures = Vec::new();
    let cases: &[(&str, &str, &str)] = &[
        (
            "cfg_attr_coverage_off",
            "crates/verin-core/src/example.rs",
            "#[cfg_attr(coverage_nightly, coverage(off))] fn f() {}",
        ),
        (
            "nested_cfg_attr_coverage_off",
            "crates/verin-core/src/example.rs",
            "#[cfg_attr(a, cfg_attr(b, coverage(off)))] fn f() {}",
        ),
        (
            "macro_body_coverage_off",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[coverage(off)] fn f() {} }",
        ),
        ("macro_body_unsafe", "tests/verus_consumer/src/lib.rs", "verus! { fn f() { unsafe {} } }"),
        (
            "macro_body_from_proven",
            "tests/verus_consumer/src/lib.rs",
            "verus! { fn f() { let _ = Refined::from_proven(1); } }",
        ),
        (
            "macro_body_assume",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { assume (false); } }",
        ),
        (
            "macro_body_admit",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { admit(); } }",
        ),
        (
            "assume_specification",
            "crates/verin-core/src/example.rs",
            "verus! { pub assume_specification [ core::mem::size_of::<u8> ] () -> usize; }",
        ),
        (
            "axiom_fn",
            "crates/verin-core/src/example.rs",
            "verus! { pub axiom fn bad_axiom() ensures false; }",
        ),
        (
            "uninterp_multiline",
            "crates/verin-core/src/example.rs",
            "verus! { pub uninterp\nspec fn magic(x: int) -> int; }",
        ),
        (
            "verifier_paren_external_body",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[verifier(external_body)] fn f() {} }",
        ),
        (
            "verifier_external_fn_specification",
            "crates/verin-core/src/verus_proofs.rs",
            "verus! { #[verifier::external_fn_specification] fn ex_f() {} }",
        ),
        (
            "verifier_external",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[verifier(external)] fn f() {} }",
        ),
        (
            "cfg_attr_verifier_external_body",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[cfg_attr(verus_keep_ghost, verifier(external_body))] fn f() {} }",
        ),
        (
            "assume_underscore_intrinsic",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { assume_(false); } }",
        ),
        (
            "verus_verify_external_body",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_verify(external_body)] fn f() {}",
        ),
        (
            "verus_verify_external",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_verify(external)] fn f() {}",
        ),
        (
            "verus_verify_bracket_delim",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_verify[external_body]] fn f() {}",
        ),
        (
            "verus_verify_brace_delim",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_verify{external}] fn f() {}",
        ),
        (
            "verus_verify_aliased_import",
            "tests/verus_consumer/src/lib.rs",
            "use vstd::prelude::verus_verify as vv;",
        ),
        (
            "verifier_bracket_delim",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[verifier[external_body]] fn f() {} }",
        ),
        (
            "attr_body_verus_spec_assume",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_spec(with Tracked({ assume(false); }))] fn f() {}",
        ),
        (
            "attr_body_verus_spec_admit",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_spec(with Ghost({ admit(); }))] fn f() {}",
        ),
        (
            "attr_body_verus_spec_unsafe",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_spec(with Tracked({ unsafe {} }))] fn f() {}",
        ),
        (
            "attr_body_verus_spec_from_proven",
            "tests/verus_consumer/src/lib.rs",
            "#[verus_spec(with Tracked({ Refined::from_proven(1) }))] fn f() {}",
        ),
        (
            "bodiless_free_spec_fn",
            "tests/verus_consumer/src/lib.rs",
            "verus! { spec fn magic(x: int) -> int; }",
        ),
        (
            "bodiless_impl_spec_fn",
            "tests/verus_consumer/src/lib.rs",
            "verus! { impl Foo { pub open spec fn magic(x: int) -> int; } }",
        ),
        (
            "bodiless_spec_checked_fn",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec(checked) fn magic(x: int) -> int; }",
        ),
        (
            "bodiless_spec_fn_with_recommends_brace",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(x: int) -> int recommends { true }; }",
        ),
        (
            "bodiless_spec_fn_if_else",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(x: int) -> int recommends if x > 0 { true } else { true }; }",
        ),
        (
            "bodiless_spec_fn_is",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(o: Option<int>) -> int recommends { o } is Some; }",
        ),
        (
            "bodiless_spec_fn_matches",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(o: Option<int>) -> int recommends { o } matches Some(_); }",
        ),
        (
            "bodiless_spec_fn_index",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(s: Seq<bool>) -> int recommends { s }[0]; }",
        ),
        (
            "bodiless_spec_fn_call",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(f: spec_fn(int) -> bool) -> int recommends { f }(0); }",
        ),
        (
            "bodiless_spec_fn_xor",
            "tests/verus_consumer/src/lib.rs",
            "verus! { pub open spec fn magic(x: u8) -> int recommends { x } ^ 0u8 == 0u8; }",
        ),
        (
            "bodiless_spec_fn_view_at_in_verus_keep_ghost",
            "tests/verus_consumer/src/lib.rs",
            "vstd::prelude::verus_keep_ghost! { pub open spec fn magic(x: u8) -> int recommends { x }@ >= 0; }",
        ),
        (
            "bodiless_spec_fn_view_at_unknown_macro",
            "tests/verus_consumer/src/lib.rs",
            "custom_macro! { pub open spec fn magic(x: u8) -> int recommends { x }@ >= 0; }",
        ),
        (
            "aliased_verus_macro_import",
            "tests/verus_consumer/src/lib.rs",
            "use vstd::prelude::verus as v;",
        ),
        (
            "forbidden_verus_impl_macro",
            "tests/verus_consumer/src/lib.rs",
            "verus_impl! { impl Foo {} }",
        ),
        (
            "verifier_external_derive",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[verifier::external_derive(PartialEq)] struct S; }",
        ),
        (
            "verifier_external_trait_extension",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[verifier::external_trait_extension(Ext via ExtSpec)] trait T {} }",
        ),
        (
            "exec_spec_unverified_macro",
            "tests/verus_consumer/src/lib.rs",
            "vstd::contrib::exec_spec::exec_spec_unverified! { fn f() {} }",
        ),
        (
            "exec_spec_unverified_import",
            "tests/verus_consumer/src/lib.rs",
            "use vstd::contrib::exec_spec::exec_spec_unverified as esu;",
        ),
        (
            "inline_air_stmt",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { inline_air_stmt!(\"(assume false)\"); } }",
        ),
        (
            "raw_trait_ident_spoof",
            "tests/verus_consumer/src/lib.rs",
            "verus! { mod r#trait { pub open spec fn magic(x: int) -> int; } }",
        ),
        (
            "fndecl_macro",
            "crates/verin-core/src/example.rs",
            "fndecl!(spec fn magic(x: int) -> int);",
        ),
        (
            "raw_ident_coverage",
            "crates/verin-core/src/example.rs",
            "#[cfg_attr(coverage_nightly, r#coverage(off))] fn f() {}",
        ),
        (
            "raw_ident_verifier_directive",
            "tests/verus_consumer/src/lib.rs",
            "verus! { #[r#verifier::r#external_body] fn f() {} }",
        ),
        (
            "raw_ident_from_proven",
            "tests/verus_consumer/src/lib.rs",
            "fn f() { let _ = Refined::r#from_proven(1); }",
        ),
        (
            "raw_ident_assume_underscore",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { r#assume_(false); } }",
        ),
        ("raw_ident_public_gate", "src/lib.rs", "pub struct r#LeakGate;"),
        (
            "aliased_admit_import",
            "tests/verus_consumer/src/lib.rs",
            "use vstd::prelude::admit as ok;",
        ),
        (
            "parenthesized_admit_call",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { (admit)(); } }",
        ),
        (
            "turbofish_assume_call",
            "tests/verus_consumer/src/lib.rs",
            "verus! { proof fn f() { assume::<>(false); } }",
        ),
        ("renamed_gate_reexport", "src/lib.rs", "pub use verin_core::WithinGate as PublicGuard;"),
        (
            "underscore_renamed_gate_reexport",
            "src/lib.rs",
            "pub use verin_core::kernel::Gate as _;",
        ),
        ("out_of_line_src_module_glob", "src/extra.rs", "pub use verin_core::*;"),
        ("out_of_line_src_module_gate", "src/extra.rs", "pub struct ExtraGate;"),
        ("public_glob_reexport_in_root", "src/lib.rs", "pub use verin_core::*;"),
        ("public_glob_reexport_in_pub_mod", "src/lib.rs", "pub mod prelude { pub use crate::*; }"),
        ("public_struct_gate_in_root", "src/lib.rs", "pub struct SecretGate;"),
        ("public_type_gate_in_root", "src/lib.rs", "pub type SecretGate = ();"),
        ("public_trait_gate_in_root", "src/lib.rs", "pub trait SecretGate {}"),
        ("public_fn_gate_in_root", "src/lib.rs", "pub fn leak_Gate() {}"),
        (
            "derive_deserialize_above_closed_set",
            "tests/plain_consumer/src/lib.rs",
            "#[derive(Debug, serde::Deserialize)]\n#[verin::closed_set]\npub enum Tier { Free }",
        ),
        (
            "cfg_attr_deserialize_above_closed_set",
            "tests/plain_consumer/src/lib.rs",
            "#[cfg_attr(all(), derive(r#Deserialize))]\n#[verin::closed_set]\npub enum Tier { Free }",
        ),
        (
            "derive_deserialize_above_domain",
            "tests/plain_consumer/src/lib.rs",
            "#[derive(Deserialize)]\n#[verin::domain(1..=10)]\npub struct Small(u8);",
        ),
        (
            "derive_default_above_model",
            "tests/plain_consumer/src/lib.rs",
            "#[cfg_attr(all(), cfg_attr(all(), derive(Default)))]\n#[verin::model]\npub struct Order { qty: u8 }",
        ),
    ];

    for &(label, file, snippet) in cases {
        let mut counts = BTreeMap::new();
        let mut errs = check_source(file, snippet, &mut counts);
        if !counts.is_empty() {
            check_tcb_manifest(&counts, &mut errs);
        }
        if errs.is_empty() {
            failures
                .push(format!("self-test `{label}` failed: expected violation for `{snippet}`"));
        }
    }

    let mut drift_counts = BTreeMap::new();
    let mut drift_errs = check_source(
        "crates/verin-core/src/kernel/traits.rs",
        "verus! { #[verifier::external_body] fn a() {} #[verifier::external_body] fn b() {} }",
        &mut drift_counts,
    );
    check_tcb_manifest(&drift_counts, &mut drift_errs);
    if !drift_errs.iter().any(|e| e.contains("count drift")) {
        failures.push(format!(
            "self-test `tcb_count_drift` failed: expected count drift error, got {drift_errs:?}"
        ));
    }

    let mut clean_counts = BTreeMap::new();
    let clean_errs = check_source(
        "tests/verus_consumer/src/lib.rs",
        "// assume(false) admit() unsafe from_proven\npub fn ok() -> &'static str { \"assume(false)\" }\n#[verin::closed_set]\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum CleanTier { Free }\nverus! { pub trait Good<F: Fn() -> (), const N: usize = { 0 }> { spec fn ok(x: int) -> bool; } pub open spec fn body_ok(x: int) -> bool { x > 0 } }",
        &mut clean_counts,
    );
    if !clean_errs.is_empty() || !clean_counts.is_empty() {
        failures.push(format!(
            "self-test `clean_comments_and_strings` failed: unexpected errors {clean_errs:?} / counts {clean_counts:?}"
        ));
    }

    let mut hidden_counts = BTreeMap::new();
    let hidden_errs = check_source(
        "src/lib.rs",
        "#[doc(hidden)] pub mod __private { pub use verin_core::WithinGate; pub struct InternalGate; }",
        &mut hidden_counts,
    );
    if !hidden_errs.is_empty() {
        failures.push(format!(
            "self-test `doc_hidden_private_gate_allowed` failed: unexpected errors {hidden_errs:?}"
        ));
    }

    if failures.is_empty() { Ok(()) } else { Err(failures) }
}

/// Runs all AST hygiene and Verus TCB manifest checks across the repository.
pub fn run(repo_root: &Path) -> Result<(), String> {
    if let Err(failures) = run_self_tests() {
        return Err(format!("VERIFY SELF-TEST ERRORS:\n{}", failures.join("\n")));
    }

    let mut all_errors = Vec::new();
    let mut tcb_counts: BTreeMap<(String, TcbDirective), usize> = BTreeMap::new();
    let mut per_root_counts: Vec<(AuditRoot, AuditedFileCount)> = Vec::new();

    for &root in AuditRoot::members() {
        let root_str = root.as_str();
        let root_path = repo_root.join(root_str);
        if !root_path.exists() {
            all_errors.push(format!("missing required audit root `{root_str}`"));
            continue;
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
            all_errors.extend(check_source(path_str, &source, &mut tcb_counts));
            root_files += 1;
        }
        match AuditedFileCount::try_new(root_files) {
            Ok(count) => per_root_counts.push((root, count)),
            Err(err) => {
                all_errors.push(format!(
                    "audit root `{root_str}` audited {root_files} Rust files (expected 1..=4096): {err}"
                ));
            }
        }
    }

    let root_totals = match TotalMap::<AuditRoot, AuditedFileCount>::try_new(per_root_counts) {
        Ok(map) => Some(map),
        Err(err) => {
            all_errors.push(format!("incomplete audit root coverage: {err}"));
            None
        }
    };

    check_tcb_manifest(&tcb_counts, &mut all_errors);

    if !all_errors.is_empty() {
        return Err(format!("VERIFY ERRORS:\n{}", all_errors.join("\n")));
    }

    let checked_files: usize =
        root_totals.map_or(0, |m| AuditRoot::members().iter().map(|&r| *m[r].as_inner()).sum());
    let total_tcb: usize = tcb_counts.values().sum();
    println!(
        "verify: {checked_files} Rust files checked across {} roots, {total_tcb} pinned TCB sites verified — 0 hygiene violations",
        AuditRoot::members().len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    mod run_self_tests {
        use super::super::run_self_tests;

        #[test]
        fn hygiene_and_tcb_self_tests_pass() {
            run_self_tests().unwrap();
        }
    }

    mod tcb_manifest {
        mod try_new {
            use super::super::super::{
                ManifestEntry, PinnedSiteCount, TCB_MANIFEST, TcbDirective, TcbFile, TcbManifest,
            };

            #[test]
            fn accepts_canonical_and_rejects_duplicates() {
                assert!(TcbManifest::try_new(TCB_MANIFEST.to_vec()).is_ok());
                let dup = ManifestEntry::new(
                    TcbFile::KernelTraits,
                    TcbDirective::Body,
                    PinnedSiteCount::const_new::<1>(),
                );
                assert!(TcbManifest::try_new(vec![dup, dup]).is_err());
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run_self_tests {
        use proptest::prelude::*;

        use super::super::run_self_tests;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 4,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn hygiene_self_tests_pass_deterministically(_seed in 0u8..4u8) {
                prop_assert!(run_self_tests().is_ok());
            }
        }
    }

    mod tcb_manifest {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::{
                ManifestEntry, PinnedSiteCount, TcbDirective, TcbFile, TcbManifest,
            };

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_single_entry_and_rejects_duplicate_key(
                    file_idx in 0usize..TcbFile::members().len(),
                    dir_idx in 0usize..TcbDirective::members().len(),
                    count in 1usize..=1024usize,
                ) {
                    let entry = ManifestEntry::new(
                        TcbFile::members()[file_idx],
                        TcbDirective::members()[dir_idx],
                        PinnedSiteCount::try_new(count).unwrap(),
                    );
                    prop_assert!(TcbManifest::try_new(vec![entry]).is_ok());
                    prop_assert!(TcbManifest::try_new(vec![entry, entry]).is_err());
                }
            }
        }
    }
}
