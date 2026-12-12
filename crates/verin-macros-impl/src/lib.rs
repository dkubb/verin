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

/// Per-type emission policy for optional `serde` and `schemars` trait impls.
#[derive(Clone, Default)]
pub(crate) enum EmitControl {
    /// Emit whenever the corresponding `verin` feature is enabled.
    #[default]
    Default,
    /// Omit generated impls even when workspace feature unification enables the `verin` feature.
    Never,
    /// Wrap generated impls in `#[cfg(<meta>)]` evaluated in the downstream crate.
    Cfg(proc_macro2::TokenStream),
}

impl EmitControl {
    pub(crate) fn apply(&self, tokens: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
        if tokens.is_empty() {
            return tokens;
        }
        match self {
            Self::Default => tokens,
            Self::Never => proc_macro2::TokenStream::new(),
            Self::Cfg(meta) => quote::quote! {
                #[cfg(#meta)]
                const _: () = {
                    #tokens
                };
            },
        }
    }
}

/// Per-type `serde` and `schemars` emission controls parsed from macro attributes.
#[derive(Clone, Default)]
pub(crate) struct EmitControls {
    pub(crate) serde: EmitControl,
    pub(crate) schemars: EmitControl,
}

fn parse_cfg_meta_arg(
    input: syn::parse::ParseStream<'_>,
    clause: &str,
) -> syn::Result<proc_macro2::TokenStream> {
    let content;
    syn::parenthesized!(content in input);
    let meta: syn::Meta = content.parse()?;
    if !content.is_empty() {
        return Err(content.error(format!("unexpected extra tokens inside `{clause}(...)`")));
    }
    Ok(quote::quote!(#meta))
}

impl EmitControls {
    pub(crate) fn parse_clause(
        &mut self,
        ident: &syn::Ident,
        input: syn::parse::ParseStream<'_>,
        macro_name: &str,
    ) -> syn::Result<bool> {
        match ident.to_string().as_str() {
            "no_serde" => {
                if !matches!(self.serde, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_serde` / `serde_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.serde = EmitControl::Never;
                Ok(true)
            }
            "serde_cfg" => {
                if !matches!(self.serde, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_serde` / `serde_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.serde = EmitControl::Cfg(parse_cfg_meta_arg(input, "serde_cfg")?);
                Ok(true)
            }
            "no_schemars" => {
                if !matches!(self.schemars, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_schemars` / `schemars_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.schemars = EmitControl::Never;
                Ok(true)
            }
            "schemars_cfg" => {
                if !matches!(self.schemars, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_schemars` / `schemars_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.schemars = EmitControl::Cfg(parse_cfg_meta_arg(input, "schemars_cfg")?);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn parse_attr_options(
        attr: &proc_macro2::TokenStream,
        macro_name: &str,
    ) -> syn::Result<(bool, Self)> {
        if attr.is_empty() {
            return Ok((false, Self::default()));
        }
        let cleaned = peel_outer_none_groups(attr.clone());
        syn::parse::Parser::parse2(
            |input: syn::parse::ParseStream<'_>| {
                let mut no_proptest = false;
                let mut controls = Self::default();
                while !input.is_empty() {
                    let ident: syn::Ident = input.parse().map_err(|_| {
                        syn::Error::new(
                            proc_macro2::Span::call_site(),
                            format!(
                                "`{macro_name}` only accepts optional `no_proptest`, `no_serde`, `serde_cfg(...)`, `no_schemars`, or `schemars_cfg(...)`"
                            ),
                        )
                    })?;
                    if ident == "no_proptest" {
                        if no_proptest {
                            return Err(syn::Error::new(
                                ident.span(),
                                format!("duplicate `no_proptest` clause in `{macro_name}`"),
                            ));
                        }
                        no_proptest = true;
                    } else if !controls.parse_clause(&ident, input, macro_name)? {
                        return Err(syn::Error::new(
                            ident.span(),
                            format!(
                                "unrecognized `{macro_name}` argument `{ident}`; expected `no_proptest`, `no_serde`, `serde_cfg(...)`, `no_schemars`, or `schemars_cfg(...)`"
                            ),
                        ));
                    }
                    if !input.is_empty() {
                        let _: syn::Token![,] = input.parse()?;
                    }
                }
                Ok((no_proptest, controls))
            },
            cleaned,
        )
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

    mod emit_controls {
        use quote::quote;

        use super::super::{EmitControl, EmitControls};

        #[test]
        fn applies_default_never_cfg_and_empty_tokens() {
            let body = quote!(
                const X: u8 = 1;
            );
            assert_eq!(EmitControl::Default.apply(body.clone()).to_string(), body.to_string());
            assert!(EmitControl::Never.apply(body.clone()).is_empty());
            assert!(EmitControl::Cfg(quote!(feature = "serde")).apply(quote!()).is_empty());
            let gated = EmitControl::Cfg(quote!(feature = "serde")).apply(body).to_string();
            assert!(gated.contains("# [cfg (feature = \"serde\")]"));
            assert!(gated.contains("const X : u8 = 1 ;"));
        }

        #[test]
        fn parses_valid_options_and_rejects_conflicts_or_bad_syntax() {
            let (np, ec) = EmitControls::parse_attr_options(&quote!(), "#[m]").unwrap();
            assert!(!np);
            assert!(matches!(ec.serde, EmitControl::Default));
            assert!(matches!(ec.schemars, EmitControl::Default));

            let (np, ec) = EmitControls::parse_attr_options(
                &quote!(no_proptest, no_serde, schemars_cfg(feature = "schema"),),
                "#[m]",
            )
            .unwrap();
            assert!(np);
            assert!(matches!(ec.serde, EmitControl::Never));
            assert!(matches!(ec.schemars, EmitControl::Cfg(_)));

            let (np, ec) = EmitControls::parse_attr_options(
                &quote!(serde_cfg(all(feature = "serde", not(test))), no_schemars),
                "#[m]",
            )
            .unwrap();
            assert!(!np);
            assert!(matches!(ec.serde, EmitControl::Cfg(_)));
            assert!(matches!(ec.schemars, EmitControl::Never));

            for bad in [
                quote!(123),
                quote!(unknown),
                quote!(no_proptest, no_proptest),
                quote!(no_serde, no_serde),
                quote!(no_serde, serde_cfg(test)),
                quote!(serde_cfg(test), no_serde),
                quote!(serde_cfg(test), serde_cfg(test)),
                quote!(no_schemars, no_schemars),
                quote!(no_schemars, schemars_cfg(test)),
                quote!(schemars_cfg(test), no_schemars),
                quote!(schemars_cfg(test), schemars_cfg(test)),
                quote!(serde_cfg(test extra)),
                quote!(schemars_cfg(test extra)),
                quote!(serde_cfg()),
                quote!(no_serde no_schemars),
            ] {
                assert!(
                    EmitControls::parse_attr_options(&bad, "#[m]").is_err(),
                    "expected error for `{bad}`"
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod emit_controls {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::EmitControls;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_and_applies_controls_for_arbitrary_feature_names(
                suffix in 1_u32..500_u32,
                no_proptest in any::<bool>(),
            ) {
                let feat = format!("feat_{suffix}");
                let attr = if no_proptest {
                    quote!(no_proptest, serde_cfg(feature = #feat), no_schemars)
                } else {
                    quote!(no_serde, schemars_cfg(feature = #feat))
                };
                let (parsed_np, ec) =
                    EmitControls::parse_attr_options(&attr, "#[m]").unwrap();
                prop_assert_eq!(parsed_np, no_proptest);
                let marker = format_ident!("M{suffix}");
                let body = quote!(const #marker: u8 = 0;);
                if no_proptest {
                    let s = ec.serde.apply(body.clone()).to_string();
                    prop_assert!(s.contains(&feat));
                    prop_assert!(ec.schemars.apply(body).is_empty());
                } else {
                    prop_assert!(ec.serde.apply(body.clone()).is_empty());
                    let sc = ec.schemars.apply(body).to_string();
                    prop_assert!(sc.contains(&feat));
                }
            }
        }
    }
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
