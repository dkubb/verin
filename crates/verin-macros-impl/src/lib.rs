//! `verin-macros-impl` — pure `proc-macro2` / `syn` expansion engine for `verin-macros`.
//!
//! Keeping all parsing, validation, and code generation in a regular library
//! crate (separate from the thin `proc-macro = true` shims in `verin-macros`)
//! makes every macro expansion path directly inspectable by `cargo-mutants` and
//! `rti --mutate` as well as standard `cargo test` and LLVM coverage gates.

#![forbid(unsafe_code)]

mod bounds;
/// Expansion engine for `#[verin::closed_set]`.
pub mod closed_set;
/// Expansion engine for `#[verin::domain]`.
pub mod domain;
mod domain_boundary;
mod domain_collection;
mod domain_duration;
mod domain_str;
/// Expansion engine for `#[verin::model]`.
pub mod model;
mod parse_util;
mod schema_emit;
mod serde_emit;
/// Expansion engine for `#[derive(verin::Value)]`.
pub mod value;
/// Expansion engine for `verin::verus!`.
pub mod verus_attr;
mod verus_emit;

pub(crate) use parse_util::{
    canonical_type_key, drain_tokens, emit_local_masks, fresh_hygienic_ident, hygienic_ident,
    is_rust_float_suffix, is_rust_int_suffix, lift_relative_paths_for_child_mod,
    parse_cfg_attr_metas, peel_expr_group, peel_outer_none_groups, peel_type_group,
    peel_type_wrappers, preserve_expr_none_groups, reject_conditional_member_attr,
    reject_lit_suffix, reject_non_rust_float_suffix, reject_non_rust_int_suffix,
    reject_where_clause, replace_self_tokens,
};

/// Return the identifier name with any leading `r#` raw-identifier prefix stripped.
pub(crate) fn unraw_ident(ident: &syn::Ident) -> String {
    let raw = ident.to_string();
    raw.strip_prefix("r#").unwrap_or(&raw).to_owned()
}

/// Build a `where ...` clause combining optional existing predicates in `base`
/// with `extra` predicates. Returns an empty `TokenStream` when both are empty.
pub(crate) fn extend_where_clause(
    base: Option<&syn::WhereClause>,
    extra: &[proc_macro2::TokenStream],
) -> proc_macro2::TokenStream {
    let mut preds: Vec<proc_macro2::TokenStream> = base
        .map(|wc| wc.predicates.iter().map(|p| quote::quote!(#p)).collect())
        .unwrap_or_default();
    preds.extend(extra.iter().cloned());
    if preds.is_empty() {
        proc_macro2::TokenStream::new()
    } else {
        quote::quote! { where #(#preds),* }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod unraw_ident {
        use quote::format_ident;

        use super::super::unraw_ident;

        #[test]
        fn strips_raw_prefix_and_preserves_plain_identifiers() {
            assert_eq!(unraw_ident(&format_ident!("r#type")), "type");
            assert_eq!(unraw_ident(&format_ident!("r#match")), "match");
            assert_eq!(unraw_ident(&format_ident!("quantity")), "quantity");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod unraw_ident {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::unraw_ident;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn strips_raw_prefix_for_keywords_and_preserves_plain_idents(
                kw_idx in 0_usize..4_usize,
                suffix in 1_u32..1000_u32,
            ) {
                const KWS: [&str; 4] = ["type", "match", "async", "fn"];
                let kw = KWS[kw_idx];
                let raw_ident = format_ident!("r#{kw}");
                let plain_ident = format_ident!("field_{suffix}");
                prop_assert_eq!(unraw_ident(&raw_ident), kw);
                prop_assert_eq!(unraw_ident(&plain_ident), format!("field_{suffix}"));
            }
        }
    }
}
