#!/usr/bin/env rust-script
//! ```cargo
//! [dependencies]
//! syn = { version = "2.0", features = ["full", "visit"] }
//! walkdir = "2.5"
//! ```
//!
//! AST hygiene verifier for `verin`:
//! 1. Zero `#[coverage(off)]` annotations anywhere in the workspace.
//! 2. Zero `from_proven` references outside `crates/verin-core/src/kernel/`.
//! 3. Zero `unsafe` blocks, functions, traits, or impls anywhere in library/macro code.
//! 4. Zero public `*Gate` exports at the `verin` crate root (`src/lib.rs`).

use std::fs;
use std::path::Path;
use std::process::ExitCode;
use syn::visit::{self, Visit};
use walkdir::WalkDir;

struct HygieneVisitor {
    file: String,
    allow_from_proven: bool,
    errors: Vec<String>,
}

fn collect_use_idents(tree: &syn::UseTree, out: &mut Vec<String>) {
    match tree {
        syn::UseTree::Path(p) => collect_use_idents(&p.tree, out),
        syn::UseTree::Name(n) => out.push(n.ident.to_string()),
        syn::UseTree::Rename(r) => out.push(r.rename.to_string()),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_use_idents(item, out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

impl HygieneVisitor {
    fn check_attrs(&mut self, attrs: &[syn::Attribute]) {
        for attr in attrs {
            let path = attr.path();
            if path.is_ident("coverage") {
                self.errors.push(format!(
                    "{}: forbidden #[coverage(...)] attribute (verin enforces 0 coverage(off) sites)",
                    self.file
                ));
            }
        }
    }
}

impl<'ast> Visit<'ast> for HygieneVisitor {
    fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
        self.check_attrs(std::slice::from_ref(attr));
        visit::visit_attribute(self, attr);
    }

    fn visit_expr_unsafe(&mut self, node: &'ast syn::ExprUnsafe) {
        self.errors.push(format!("{}: forbidden unsafe block", self.file));
        visit::visit_expr_unsafe(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if node.sig.unsafety.is_some() {
            self.errors.push(format!(
                "{}: forbidden unsafe fn `{}`",
                self.file, node.sig.ident
            ));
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
            self.errors.push(format!(
                "{}: forbidden unsafe trait `{}`",
                self.file, node.ident
            ));
        }
        visit::visit_item_trait(self, node);
    }

    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        if !self.allow_from_proven && ident == "from_proven" {
            self.errors.push(format!(
                "{}: forbidden `from_proven` reference outside crates/verin-core/src/kernel/",
                self.file
            ));
        }
        visit::visit_ident(self, ident);
    }
}

fn main() -> ExitCode {
    let roots = ["src", "crates"];
    let mut all_errors = Vec::new();
    let mut checked_files = 0usize;

    for root in roots {
        if !Path::new(root).exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "rs"))
        {
            let path = entry.path();
            let path_str = path.to_string_lossy().replace('\\', "/");
            let source = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(err) => {
                    all_errors.push(format!("{path_str}: failed to read file: {err}"));
                    continue;
                }
            };
            let parsed = match syn::parse_file(&source) {
                Ok(f) => f,
                Err(err) => {
                    all_errors.push(format!("{path_str}: failed to parse Rust AST: {err}"));
                    continue;
                }
            };
            let allow_from_proven = path_str.starts_with("crates/verin-core/src/kernel/");
            let check_public_gates = path_str == "src/lib.rs";
            let mut visitor = HygieneVisitor {
                file: path_str.clone(),
                allow_from_proven,
                errors: Vec::new(),
            };
            if check_public_gates {
                for item in &parsed.items {
                    if let syn::Item::Use(item_use) = item {
                        if matches!(item_use.vis, syn::Visibility::Public(_)) {
                            let mut idents = Vec::new();
                            collect_use_idents(&item_use.tree, &mut idents);
                            for name in idents {
                                if name.ends_with("Gate") {
                                    visitor.errors.push(format!(
                                        "{}: forbidden top-level public `*Gate` export `{name}` (keep inside `__private`)",
                                        path_str
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            visitor.visit_file(&parsed);
            all_errors.extend(visitor.errors);
            checked_files += 1;
        }
    }

    if !all_errors.is_empty() {
        for err in &all_errors {
            eprintln!("VERIFY ERROR: {err}");
        }
        return ExitCode::FAILURE;
    }

    println!("verify: {checked_files} Rust files checked — 0 hygiene violations");
    ExitCode::SUCCESS
}
