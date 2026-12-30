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
mod container_path;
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
    ForwardedOperands, IntSuffix, IntSuffixSpan, RangeIntSuffixes, canonical_type_key,
    collect_generics_idents, deprecated_allow_attr, domain_allow, drain_tokens,
    emit_generic_self_alias, emit_int_suffix_guard, emit_local_masks, extract_deprecated_attrs,
    fresh_hygienic_ident, has_deprecated_attr, has_type_param, hygienic_ident,
    is_rust_float_suffix, is_rust_int_suffix, is_transparent_repr, name_owner, owner_binding,
    parse_cfg_attr_metas, peel_expr_group, peel_outer_none_groups, peel_type_group,
    peel_type_wrappers, preserve_expr_none_groups, reject_conditional_member_attr,
    reject_lit_suffix, reject_literal_attrs, reject_non_rust_float_suffix,
    reject_non_rust_int_suffix, reject_range_attrs, reject_where_clause, relax_deprecated_expect,
    replace_self_tokens, validate_exact_int_suffix, validate_int_lit_suffix, wrap_deprecated_allow,
    wrap_with_attrs,
};

/// Return the identifier name with any leading `r#` raw-identifier prefix stripped.
pub(crate) fn unraw_ident(ident: &syn::Ident) -> String {
    let raw = ident.to_string();
    raw.strip_prefix("r#").unwrap_or(&raw).to_owned()
}

/// Return `true` when `path` is a single unqualified path segment (no leading
/// `::`, no generic arguments) whose unraw identifier equals `target`.
pub(crate) fn path_is_unraw_ident(path: &syn::Path, target: &str) -> bool {
    path.leading_colon.is_none()
        && path.segments.len() == 1
        && path.segments[0].arguments.is_empty()
        && unraw_ident(&path.segments[0].ident) == target
}

/// Build a `where ...` clause combining optional existing predicates in `base`
/// with `extra` predicates. Returns an empty `TokenStream` when both are empty.
pub(crate) fn extend_where_clause(
    base: Option<&syn::WhereClause>,
    extra: &[proc_macro2::TokenStream],
) -> proc_macro2::TokenStream {
    let mut preds: Vec<proc_macro2::TokenStream> =
        base.map_or_default(|wc| wc.predicates.iter().map(|p| quote::quote!(#p)).collect());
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
    /// Omit macro-generated impls because the caller supplies handwritten
    /// impls; verifies the trait bounds on non-generic declarations when the
    /// feature is enabled.
    Manual,
    /// Wrap generated impls in `#[cfg(<meta>)]` evaluated in the downstream crate.
    Cfg(proc_macro2::TokenStream),
}

impl EmitControl {
    pub(crate) fn flag_expr(
        &self,
        flag: proc_macro2::TokenStream,
    ) -> Option<proc_macro2::TokenStream> {
        match self {
            Self::Default | Self::Manual => None,
            Self::Never => Some(flag),
            Self::Cfg(meta) => {
                let flag_const = crate::hygienic_ident("__verin_emit_flag");
                Some(quote::quote! {{
                    #[cfg(#meta)]
                    const #flag_const: ::core::primitive::u8 = 0;
                    #[cfg(not(#meta))]
                    const #flag_const: ::core::primitive::u8 = #flag;
                    #flag_const
                }})
            }
        }
    }

    pub(crate) fn apply_cfg(&self, tokens: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
        if tokens.is_empty() {
            return tokens;
        }
        match self {
            Self::Default => tokens,
            Self::Never | Self::Manual => proc_macro2::TokenStream::new(),
            Self::Cfg(meta) => quote::quote! {
                #[cfg(#meta)]
                const _: () = {
                    #tokens
                };
            },
        }
    }

    fn apply(
        &self,
        if_feature: &proc_macro2::TokenStream,
        tokens: proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        if tokens.is_empty() {
            return tokens;
        }
        match self {
            Self::Default => quote::quote! { #if_feature { #tokens } },
            Self::Never | Self::Manual => proc_macro2::TokenStream::new(),
            Self::Cfg(meta) => quote::quote! {
                #[cfg(#meta)]
                const _: () = {
                    #if_feature { #tokens }
                };
            },
        }
    }
}

/// Per-type emission policy for optional `proptest::Arbitrary` impls.
#[derive(Clone, Copy, Default)]
pub(crate) enum ProptestControl {
    /// Emit `Arbitrary` whenever `verin/proptest` is enabled.
    #[default]
    Default,
    /// Omit generated `Arbitrary`.
    Never,
    /// Omit macro-generated `Arbitrary` because the caller supplies a
    /// handwritten impl; verifies `Arbitrary` on non-generic declarations
    /// when `verin/proptest` is enabled.
    Manual,
}

impl ProptestControl {
    pub(crate) const fn skips_emit(self) -> bool {
        !matches!(self, Self::Default)
    }

    pub(crate) fn apply_manual_check(self, name: &syn::Ident) -> proc_macro2::TokenStream {
        if matches!(self, Self::Manual) {
            let check = crate::hygienic_ident("__verin_assert_manual_proptest");
            quote::quote! {
                ::verin::__verin_if_proptest! {
                    const _: () = {
                        fn #check()
                        where
                            #name: ::verin::__private::proptest::arbitrary::Arbitrary,
                        {
                        }
                        let _ = #check;
                    };
                }
            }
        } else {
            proc_macro2::TokenStream::new()
        }
    }

    pub(crate) fn apply(
        self,
        name: &syn::Ident,
        tokens: proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        match self {
            Self::Default => tokens,
            Self::Never => proc_macro2::TokenStream::new(),
            Self::Manual => self.apply_manual_check(name),
        }
    }
}

/// How a macro-generated `impl ::verin::Value` populates its hidden
/// JSON-uniqueness constants when `serde` emission is verin-owned.
pub(crate) enum ValueJsonUnique {
    /// Leave all JSON-uniqueness constants at their conservative `false` default.
    None,
    /// Distinct values serialize to unique, non-null JSON scalars and map keys.
    Key,
    /// Distinct values serialize to unique, non-null JSON values (not map keys).
    NonNull,
    /// Delegate all three JSON-uniqueness constants to the underlying carrier type.
    DelegateKey(proc_macro2::TokenStream),
}

/// How a macro-generated `impl ::verin::Value` populates its hidden
/// non-JSON-map-key constant when `serde` emission is verin-owned.
pub(crate) enum ValueNonJsonMapKey {
    /// Verin-generated `serde` serializes this type in a non-JSON-key shape
    /// (object/struct, sequence/array, or map).
    Forbidden,
    /// Delegate `__VERIN_NON_JSON_MAP_KEY` to the underlying carrier type.
    Delegate(proc_macro2::TokenStream),
}

/// Per-type `serde`, `schemars`, and `proptest` emission controls parsed from
/// macro attributes.
#[derive(Clone, Default)]
pub(crate) struct EmitControls {
    pub(crate) serde: EmitControl,
    pub(crate) schemars: EmitControl,
    pub(crate) proptest: ProptestControl,
}

fn parse_cfg_predicate(
    input: syn::parse::ParseStream<'_>,
    clause: &str,
) -> syn::Result<proc_macro2::TokenStream> {
    let content;
    syn::parenthesized!(content in input);
    // Normalize boolean cfg literals (`true`/`false`, stabilized in Rust 1.88)
    // to `all()`/`any()` for MSRV compatibility.
    let predicate = if content.peek(syn::LitBool) {
        let always = content.parse::<syn::LitBool>();
        always.map(|flag| if flag.value { quote::quote!(all()) } else { quote::quote!(any()) })
    } else {
        content.parse::<syn::Meta>().map(quote::ToTokens::into_token_stream)
    }?;
    if !content.is_empty() {
        return Err(content.error(format!("unexpected extra tokens inside `{clause}(...)`")));
    }
    Ok(predicate)
}

impl EmitControls {
    /// Emit `serde` impls gated by both this policy and the target `verin` crate's `serde` feature.
    pub(crate) fn apply_serde(&self, tokens: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
        self.serde.apply(&quote::quote!(::verin::__verin_if_serde!), tokens)
    }

    /// Emit a feature-gated compile-time `Serialize` + `Deserialize` check
    /// when `manual_serde` is selected on a non-generic type.
    pub(crate) fn apply_manual_serde_check(&self, name: &syn::Ident) -> proc_macro2::TokenStream {
        if matches!(self.serde, EmitControl::Manual) {
            let check = crate::hygienic_ident("__verin_assert_manual_serde");
            quote::quote! {
                ::verin::__verin_if_serde! {
                    const _: () = {
                        fn #check()
                        where
                            #name: ::verin::__private::serde::Serialize
                                + for<'de> ::verin::__private::serde::Deserialize<'de>,
                        {
                        }
                        let _ = #check;
                    };
                }
            }
        } else {
            proc_macro2::TokenStream::new()
        }
    }

    /// Emit wire-injectivity markers or guards gated only by `no_serde` / `serde_cfg(...)`,
    /// independent of whether the `serde` Cargo feature is enabled.
    pub(crate) fn apply_wire_injective(
        &self,
        tokens: proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        self.serde.apply_cfg(tokens)
    }

    /// Emit hidden JSON-uniqueness associated constants for a generated
    /// `impl ::verin::Value`, respecting `no_serde`, `manual_serde`, and
    /// `serde_cfg(...)`.
    pub(crate) fn value_json_unique_body(&self, mode: ValueJsonUnique) -> proc_macro2::TokenStream {
        let cfg_attr = match &self.serde {
            EmitControl::Default => proc_macro2::TokenStream::new(),
            EmitControl::Cfg(meta) => quote::quote! { #[cfg(#meta)] },
            EmitControl::Never | EmitControl::Manual => return proc_macro2::TokenStream::new(),
        };
        match mode {
            ValueJsonUnique::None => proc_macro2::TokenStream::new(),
            ValueJsonUnique::Key => quote::quote! {
                #cfg_attr
                const __VERIN_JSON_UNIQUE: ::core::primitive::bool = true;
                #cfg_attr
                const __VERIN_NON_NULL_JSON_UNIQUE: ::core::primitive::bool = true;
                #cfg_attr
                const __VERIN_JSON_KEY_UNIQUE: ::core::primitive::bool = true;
            },
            ValueJsonUnique::NonNull => quote::quote! {
                #cfg_attr
                const __VERIN_JSON_UNIQUE: ::core::primitive::bool = true;
                #cfg_attr
                const __VERIN_NON_NULL_JSON_UNIQUE: ::core::primitive::bool = true;
            },
            ValueJsonUnique::DelegateKey(ty) => quote::quote! {
                #cfg_attr
                const __VERIN_JSON_UNIQUE: ::core::primitive::bool =
                    <#ty as ::verin::Value>::__VERIN_JSON_UNIQUE;
                #cfg_attr
                const __VERIN_NON_NULL_JSON_UNIQUE: ::core::primitive::bool =
                    <#ty as ::verin::Value>::__VERIN_NON_NULL_JSON_UNIQUE;
                #cfg_attr
                const __VERIN_JSON_KEY_UNIQUE: ::core::primitive::bool =
                    <#ty as ::verin::Value>::__VERIN_JSON_KEY_UNIQUE;
            },
        }
    }

    /// Emit hidden non-JSON-map-key associated constant for a generated
    /// `impl ::verin::Value`, respecting `no_serde`, `manual_serde`, and
    /// `serde_cfg(...)`.
    pub(crate) fn value_non_json_map_key_body(
        &self,
        mode: ValueNonJsonMapKey,
    ) -> proc_macro2::TokenStream {
        let cfg_attr = match &self.serde {
            EmitControl::Default => proc_macro2::TokenStream::new(),
            EmitControl::Cfg(meta) => quote::quote! { #[cfg(#meta)] },
            EmitControl::Never | EmitControl::Manual => return proc_macro2::TokenStream::new(),
        };
        match mode {
            ValueNonJsonMapKey::Forbidden => quote::quote! {
                #cfg_attr
                const __VERIN_NON_JSON_MAP_KEY: ::core::primitive::bool = true;
            },
            ValueNonJsonMapKey::Delegate(ty) => quote::quote! {
                #cfg_attr
                const __VERIN_NON_JSON_MAP_KEY: ::core::primitive::bool =
                    <#ty as ::verin::Value>::__VERIN_NON_JSON_MAP_KEY;
            },
        }
    }

    /// Emit `const __VERIN_BOUNDARY_FLAGS: u8 = ...;` for a generated type's
    /// `impl ::verin::Value`, recording omitted capabilities, clearing bits
    /// replaced by `manual_*` on generic containers, and combining with
    /// optional `base_flags`.
    pub(crate) fn value_flags_body(
        &self,
        extra_omit_proptest: bool,
        base_flags: Option<proc_macro2::TokenStream>,
    ) -> proc_macro2::TokenStream {
        self.value_flags_const(
            &quote::quote!(__VERIN_BOUNDARY_FLAGS),
            extra_omit_proptest,
            base_flags,
        )
    }

    /// Emit stratified boundary-flag constants (`__VERIN_BOUNDARY_FLAGS` and
    /// `__VERIN_BOUNDARY_FLAGS_D0`..`__VERIN_BOUNDARY_FLAGS_D7`) for a
    /// generic collection domain wrapping `inner_ty`.
    pub(crate) fn value_flags_body_for_generic_inner(
        &self,
        inner_ty: &syn::Type,
    ) -> proc_macro2::TokenStream {
        const LEVELS: [&str; 9] = [
            "__VERIN_BOUNDARY_FLAGS",
            "__VERIN_BOUNDARY_FLAGS_D0",
            "__VERIN_BOUNDARY_FLAGS_D1",
            "__VERIN_BOUNDARY_FLAGS_D2",
            "__VERIN_BOUNDARY_FLAGS_D3",
            "__VERIN_BOUNDARY_FLAGS_D4",
            "__VERIN_BOUNDARY_FLAGS_D5",
            "__VERIN_BOUNDARY_FLAGS_D6",
            "__VERIN_BOUNDARY_FLAGS_D7",
        ];
        let items = LEVELS.iter().map(|level| {
            let ident = quote::format_ident!("{level}");
            self.value_flags_const(
                &quote::quote!(#ident),
                false,
                Some(quote::quote! { <#inner_ty as ::verin::Value>::#ident }),
            )
        });
        quote::quote! { #(#items)* }
    }

    fn value_flags_const(
        &self,
        const_name: &proc_macro2::TokenStream,
        extra_omit_proptest: bool,
        base_flags: Option<proc_macro2::TokenStream>,
    ) -> proc_macro2::TokenStream {
        let mut parts: Vec<proc_macro2::TokenStream> = Vec::new();
        if let Some(base) = base_flags {
            let mut clear_bits: Vec<proc_macro2::TokenStream> = Vec::new();
            if matches!(self.proptest, ProptestControl::Manual) {
                clear_bits.push(quote::quote!(::verin::__private::VALUE_FLAG_NO_PROPTEST));
            }
            if matches!(self.serde, EmitControl::Manual) {
                clear_bits.push(quote::quote!(::verin::__private::VALUE_FLAG_NO_SERDE));
                clear_bits.push(quote::quote!(::verin::__private::VALUE_FLAG_LOSSY_OPTION));
                clear_bits.push(quote::quote!(::verin::__private::VALUE_FLAG_NON_JSON_MAP_KEY));
            }
            if matches!(self.schemars, EmitControl::Manual) {
                clear_bits.push(quote::quote!(::verin::__private::VALUE_FLAG_NO_SCHEMARS));
            }
            if clear_bits.is_empty() {
                parts.push(base);
            } else {
                parts.push(quote::quote! { ((#base) & !(#(#clear_bits)|*)) });
            }
        }
        if extra_omit_proptest || matches!(self.proptest, ProptestControl::Never) {
            parts.push(quote::quote!(::verin::__private::VALUE_FLAG_NO_PROPTEST));
        }
        if let Some(serde_flag) =
            self.serde.flag_expr(quote::quote!(::verin::__private::VALUE_FLAG_NO_SERDE))
        {
            parts.push(serde_flag);
        }
        if let Some(schemars_flag) =
            self.schemars.flag_expr(quote::quote!(::verin::__private::VALUE_FLAG_NO_SCHEMARS))
        {
            parts.push(schemars_flag);
        }
        if parts.is_empty() {
            proc_macro2::TokenStream::new()
        } else {
            quote::quote! {
                const #const_name: ::core::primitive::u8 = #(#parts)|*;
            }
        }
    }

    /// Emit compile-time `Value` and feature-additivity checks for a model
    /// field or non-generic collection carrier.
    pub(crate) fn emit_field_check(
        &self,
        allow_raw_carrier: bool,
        forbid_borrowed_schemars: bool,
        ty: &proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        if allow_raw_carrier {
            return quote::quote! {
                let () = <#ty as ::verin::__private::AssertValue>::CHECK;
            };
        }
        let check_raw = quote::quote! {
            let () = <() as ::verin::__private::NoRawBoundaryCarrier<
                #ty,
                { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_RAW_CARRIER }
            >>::CHECK;
        };
        let check_owned = quote::quote! {
            let () = <() as ::verin::__private::OwnedBoundaryCarrier<
                #ty,
                { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_BORROWED }
            >>::CHECK;
        };
        let check_serde = quote::quote! {
            let () = <() as ::verin::__private::FieldSupportsSerde<
                #ty,
                { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SERDE }
            >>::CHECK;
            let () = <() as ::verin::__private::NoLossyOptionWire<
                #ty,
                { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_LOSSY_OPTION }
            >>::CHECK;
            let () = <() as ::verin::__private::JsonMapKeyCarrier<
                #ty,
                { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NON_JSON_MAP_KEY }
            >>::CHECK;
        };
        let check_schemars = if forbid_borrowed_schemars {
            quote::quote! {
                let () = <() as ::verin::__private::FieldSupportsSchemars<
                    #ty,
                    {
                        <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS
                            & (::verin::__private::VALUE_FLAG_NO_SCHEMARS
                                | ::verin::__private::VALUE_FLAG_BORROWED)
                    }
                >>::CHECK;
            }
        } else {
            quote::quote! {
                let () = <() as ::verin::__private::FieldSupportsSchemars<
                    #ty,
                    { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_SCHEMARS }
                >>::CHECK;
            }
        };
        if !self.proptest.skips_emit() {
            let serde_check = self.serde.apply_cfg(check_serde);
            let schemars_check = self.schemars.apply_cfg(check_schemars);
            return quote::quote! {
                #check_raw
                #check_owned
                let () = <() as ::verin::__private::FieldSupportsProptest<
                    #ty,
                    { <#ty as ::verin::Value>::__VERIN_BOUNDARY_FLAGS & ::verin::__private::VALUE_FLAG_NO_PROPTEST }
                >>::CHECK;
                #serde_check
                #schemars_check
            };
        }
        let raw_and_schemars = quote::quote! {
            #check_raw
            #check_schemars
        };
        let owned_and_serde = quote::quote! {
            #check_owned
            #check_serde
        };
        match (&self.schemars, &self.serde) {
            (EmitControl::Default, EmitControl::Default) => quote::quote! {
                #raw_and_schemars
                #owned_and_serde
            },
            (EmitControl::Default, EmitControl::Never | EmitControl::Manual) => raw_and_schemars,
            (EmitControl::Never | EmitControl::Manual, EmitControl::Default) => owned_and_serde,
            (
                EmitControl::Never | EmitControl::Manual,
                EmitControl::Never | EmitControl::Manual,
            ) => quote::quote! {
                let () = <#ty as ::verin::__private::AssertValue>::CHECK;
            },
            _ => {
                let schemars_check = self.schemars.apply_cfg(raw_and_schemars);
                let serde_check = self.serde.apply_cfg(owned_and_serde);
                quote::quote! {
                    let () = <#ty as ::verin::__private::AssertValue>::CHECK;
                    #schemars_check
                    #serde_check
                }
            }
        }
    }

    /// Emit `schemars` impls gated by both this policy and the target `verin` crate's `schemars` feature.
    pub(crate) fn apply_schemars(
        &self,
        tokens: proc_macro2::TokenStream,
    ) -> proc_macro2::TokenStream {
        self.schemars.apply(&quote::quote!(::verin::__verin_if_schemars!), tokens)
    }

    /// Emit a feature-gated compile-time `JsonSchema` check when
    /// `manual_schemars` is selected on a non-generic type.
    pub(crate) fn apply_manual_schemars_check(
        &self,
        name: &syn::Ident,
    ) -> proc_macro2::TokenStream {
        if matches!(self.schemars, EmitControl::Manual) {
            let check = crate::hygienic_ident("__verin_assert_manual_schemars");
            quote::quote! {
                ::verin::__verin_if_schemars! {
                    const _: () = {
                        fn #check()
                        where
                            #name: ::verin::__private::schemars::JsonSchema,
                        {
                        }
                        let _ = #check;
                    };
                }
            }
        } else {
            proc_macro2::TokenStream::new()
        }
    }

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
                            "duplicate or conflicting `no_serde` / `manual_serde` / `serde_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.serde = EmitControl::Never;
                Ok(true)
            }
            "manual_serde" => {
                if !matches!(self.serde, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_serde` / `manual_serde` / `serde_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.serde = EmitControl::Manual;
                Ok(true)
            }
            "serde_cfg" => {
                if !matches!(self.serde, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_serde` / `manual_serde` / `serde_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.serde = EmitControl::Cfg(parse_cfg_predicate(input, "serde_cfg")?);
                Ok(true)
            }
            "no_schemars" => {
                if !matches!(self.schemars, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_schemars` / `manual_schemars` / `schemars_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.schemars = EmitControl::Never;
                Ok(true)
            }
            "manual_schemars" => {
                if !matches!(self.schemars, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_schemars` / `manual_schemars` / `schemars_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.schemars = EmitControl::Manual;
                Ok(true)
            }
            "schemars_cfg" => {
                if !matches!(self.schemars, EmitControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_schemars` / `manual_schemars` / `schemars_cfg(...)` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.schemars = EmitControl::Cfg(parse_cfg_predicate(input, "schemars_cfg")?);
                Ok(true)
            }
            "no_proptest" => {
                if !matches!(self.proptest, ProptestControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.proptest = ProptestControl::Never;
                Ok(true)
            }
            "manual_proptest" => {
                if !matches!(self.proptest, ProptestControl::Default) {
                    return Err(syn::Error::new(
                        ident.span(),
                        format!(
                            "duplicate or conflicting `no_proptest` / `manual_proptest` clause in `{macro_name}`"
                        ),
                    ));
                }
                self.proptest = ProptestControl::Manual;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn parse_attr_options(
        attr: &proc_macro2::TokenStream,
        macro_name: &str,
    ) -> syn::Result<Self> {
        if attr.is_empty() {
            return Ok(Self::default());
        }
        let cleaned = peel_outer_none_groups(attr.clone());
        syn::parse::Parser::parse2(
            |input: syn::parse::ParseStream<'_>| {
                let mut controls = Self::default();
                while !input.is_empty() {
                    let ident: syn::Ident = input.parse().map_err(|_| {
                        syn::Error::new(
                            proc_macro2::Span::call_site(),
                            format!(
                                "`{macro_name}` only accepts optional `no_proptest`, `manual_proptest`, `no_serde`, `manual_serde`, `serde_cfg(...)`, `no_schemars`, `manual_schemars`, or `schemars_cfg(...)`"
                            ),
                        )
                    })?;
                    if !controls.parse_clause(&ident, input, macro_name)? {
                        return Err(syn::Error::new(
                            ident.span(),
                            format!(
                                "unrecognized `{macro_name}` argument `{ident}`; expected `no_proptest`, `manual_proptest`, `no_serde`, `manual_serde`, `serde_cfg(...)`, `no_schemars`, `manual_schemars`, or `schemars_cfg(...)`"
                            ),
                        ));
                    }
                    if !input.is_empty() {
                        let _: syn::Token![,] = input.parse()?;
                    }
                }
                Ok(controls)
            },
            cleaned,
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn syntax_errors(tokens: &proc_macro2::TokenStream) -> Vec<syn::Error> {
    use syn::visit_mut::VisitMut;
    use syn::{Expr, Path, Token, punctuated::Punctuated};

    #[derive(Default)]
    struct Syntax(Vec<syn::Error>);

    impl VisitMut for Syntax {
        fn visit_attribute_mut(&mut self, attr: &mut syn::Attribute) {
            if attr.path().is_ident("derive") {
                self.0.extend(
                    attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated).err(),
                );
            }
        }

        fn visit_macro_mut(&mut self, mac: &mut syn::Macro) {
            match mac.path.segments.last().unwrap().ident.to_string().as_str() {
                "__verin_if_not_verus"
                | "__verin_if_verus"
                | "__verin_if_proptest"
                | "__verin_if_schemars"
                | "__verin_if_serde"
                | "__verin_if_chrono_serde"
                | "__verin_if_decimal_serde"
                | "__verin_if_url_serde"
                | "__verin_if_uuid_serde" => {
                    // Only Rust wrapper macros are parsed here; inner `verus!` uses Verus syntax.
                    let file = mac.parse_body::<syn::File>();
                    let result = file.map(|mut file| self.visit_file_mut(&mut file));
                    self.0.extend(result.err());
                }
                "write" => {
                    let args = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated);
                    let format = args.and_then(|args| {
                        let second = args.iter().nth(1).map(quote::ToTokens::to_token_stream);
                        syn::parse2::<syn::LitStr>(second.unwrap_or_default())
                    });
                    self.0.extend(format.err());
                }
                _ => {}
            }
        }
    }

    let mut syntax = Syntax::default();
    syntax.visit_file_mut(&mut syn::parse_file(&tokens.to_string()).unwrap());
    syntax.0
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn check_emission_errors(serde: &str, schema: &str) {
    use quote::{format_ident, quote};

    for (name, feature, other) in [("serde", serde, schema), ("schemars", schema, serde)] {
        let off = format_ident!("no_{name}");
        let cfg = format_ident!("{name}_cfg");
        let enabled = quote!(#cfg(feature = #feature));
        let conflict = format!(
            "duplicate or conflicting `{off}` / `manual_{name}` / `{cfg}(...)` clause in `#[verin::model]`"
        );
        let error = |attr| {
            EmitControls::parse_attr_options(&attr, "#[verin::model]").err().unwrap().to_string()
        };
        assert_eq!(error(quote!(#off, #enabled)), conflict);
        assert_eq!(error(quote!(#enabled, #off)), conflict);
        assert_eq!(error(quote!(#enabled, #cfg(feature = #other))), conflict);
        assert_eq!(
            error(quote!(#cfg(feature = #feature, feature = #other))),
            format!("unexpected extra tokens inside `{cfg}(...)`")
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use super::super::syntax_errors;
        use quote::quote;

        #[test]
        fn checks_syntax_inside_rust_wrappers() {
            let valid = quote! {
                ::verin::__verin_if_verus! {
                    use a::B;
                    verus! { pub proof fn ok() {} }
                    ::verin::__verin_if_not_verus! {
                        #[derive(Clone, Copy)]
                        struct S;
                        impl S { fn f() { ::core::write!(out, "{}", 1); } }
                    }
                }
            };
            assert!(syntax_errors(&valid).is_empty());
            for bad in [
                quote!(__verin_if_verus! { __verin_if_not_verus! { impl S { pub const f() {} } } }),
                quote!(__verin_if_not_verus! { impl S { pub const f() {} } }),
                quote!(__verin_if_verus! { pub use a B; }),
                quote!(
                    #[derive(Clone Copy)]
                    struct S;
                ),
                quote!(
                    const _: () = {
                        write!(out, "{}" 1);
                    };
                ),
                quote!(
                    const _: () = {
                        write!(out);
                    };
                ),
            ] {
                assert_eq!(syntax_errors(&bad).len(), 1);
            }
        }
    }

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
        fn rejects_conflicting_and_malformed_options() {
            for (off, manual, cfg, twice) in [
                ("no_serde", "manual_serde", "serde_cfg", quote::quote!(no_serde, no_serde)),
                (
                    "no_schemars",
                    "manual_schemars",
                    "schemars_cfg",
                    quote::quote!(no_schemars, no_schemars),
                ),
            ] {
                let error =
                    EmitControls::parse_attr_options(&twice, "#[verin::model]").err().unwrap();
                assert_eq!(
                    error.to_string(),
                    format!(
                        "duplicate or conflicting `{off}` / `{manual}` / `{cfg}(...)` clause in `#[verin::model]`"
                    )
                );
            }
            super::super::check_emission_errors("read", "write");
        }

        #[test]
        fn applies_default_never_cfg_and_empty_tokens() {
            let body = quote!(
                const X: u8 = 1;
            );
            let controls = |serde: EmitControl| EmitControls {
                schemars: serde.clone(),
                serde,
                proptest: crate::ProptestControl::Default,
            };
            let both = |controls: EmitControls, tokens: &proc_macro2::TokenStream| {
                let serde = controls.apply_serde(tokens.clone()).to_string();
                [serde, controls.apply_schemars(tokens.clone()).to_string()]
            };
            let cfg = || controls(EmitControl::Cfg(quote!(feature = "on")));
            let serde = quote!(::verin::__verin_if_serde! { #body });
            let schemars = quote!(::verin::__verin_if_schemars! { #body });

            assert_eq!(
                both(controls(EmitControl::Default), &body),
                [serde.to_string(), schemars.to_string()]
            );
            assert_eq!(both(controls(EmitControl::Never), &body), ["", ""]);
            assert_eq!(both(cfg(), &quote!()), ["", ""]);
            assert_eq!(
                both(cfg(), &body),
                [serde, schemars].map(|item| {
                    quote!(#[cfg(feature = "on")] const _: () = { #item };).to_string()
                })
            );
        }

        #[test]
        fn matches_single_unqualified_unraw_path_idents() {
            for ok in [
                syn::parse_quote!(verin),
                syn::parse_quote!(r#verin),
                syn::parse_quote!(wire),
                syn::parse_quote!(r#wire),
            ] {
                let target =
                    if quote!(#ok).to_string().contains("wire") { "wire" } else { "verin" };
                assert!(crate::path_is_unraw_ident(&ok, target));
            }
            for no in [
                syn::parse_quote!(::verin),
                syn::parse_quote!(a::verin),
                syn::parse_quote!(verin::<u8>),
                syn::parse_quote!(other),
            ] {
                assert!(!crate::path_is_unraw_ident(&no, "verin"));
            }
        }

        #[test]
        fn parses_valid_options_and_rejects_conflicts_or_bad_syntax() {
            let ec = EmitControls::parse_attr_options(&quote!(), "#[m]").unwrap();
            assert!(!ec.proptest.skips_emit());
            assert!(matches!(ec.serde, EmitControl::Default));
            assert!(matches!(ec.schemars, EmitControl::Default));

            let ec = EmitControls::parse_attr_options(
                &quote!(no_proptest, no_serde, schemars_cfg(feature = "schema"),),
                "#[m]",
            )
            .unwrap();
            assert!(ec.proptest.skips_emit());
            assert!(matches!(ec.serde, EmitControl::Never));
            assert!(matches!(ec.schemars, EmitControl::Cfg(_)));

            let ec = EmitControls::parse_attr_options(
                &quote!(serde_cfg(all(feature = "serde", not(test))), no_schemars),
                "#[m]",
            )
            .unwrap();
            assert!(!ec.proptest.skips_emit());
            assert!(matches!(ec.serde, EmitControl::Cfg(_)));
            assert!(matches!(ec.schemars, EmitControl::Never));

            let ec = EmitControls::parse_attr_options(
                &quote!(serde_cfg(true), schemars_cfg(false)),
                "#[m]",
            )
            .unwrap();
            let item = quote!(
                struct X;
            );
            assert_eq!(
                ec.apply_serde(item.clone()).to_string(),
                quote!(
                    #[cfg(all())]
                    const _: () = {
                        ::verin::__verin_if_serde! { #item }
                    };
                )
                .to_string()
            );
            assert_eq!(
                ec.apply_schemars(item.clone()).to_string(),
                quote!(
                    #[cfg(any())]
                    const _: () = {
                        ::verin::__verin_if_schemars! { #item }
                    };
                )
                .to_string()
            );

            for bad in [
                quote!(123),
                quote!(serde_cfg(1)),
                quote!(serde_cfg(true, false)),
                quote!(unknown),
                quote!(no_proptest, no_proptest),
                quote!(manual_proptest, manual_proptest),
                quote!(no_proptest, manual_proptest),
                quote!(manual_proptest, no_proptest),
                quote!(no_serde, no_serde),
                quote!(manual_serde, manual_serde),
                quote!(no_serde, manual_serde),
                quote!(manual_serde, no_serde),
                quote!(manual_serde, serde_cfg(test)),
                quote!(serde_cfg(test), manual_serde),
                quote!(no_serde, serde_cfg(test)),
                quote!(serde_cfg(test), no_serde),
                quote!(serde_cfg(test), serde_cfg(test)),
                quote!(no_schemars, no_schemars),
                quote!(manual_schemars, manual_schemars),
                quote!(no_schemars, manual_schemars),
                quote!(manual_schemars, no_schemars),
                quote!(manual_schemars, schemars_cfg(test)),
                quote!(schemars_cfg(test), manual_schemars),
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

        #[test]
        fn applies_unconditional_cfg_policy_across_all_variants() {
            let empty = proc_macro2::TokenStream::new();
            let body = quote!(
                const X: u8 = 0;
            );
            let default_ec = EmitControls::default();
            assert!(default_ec.apply_wire_injective(empty.clone()).is_empty());
            assert_eq!(default_ec.apply_wire_injective(body.clone()).to_string(), body.to_string());

            let never_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest, no_serde), "#[m]").unwrap();
            assert!(never_ec.apply_wire_injective(body.clone()).is_empty());

            let cfg_ec = EmitControls::parse_attr_options(
                &quote!(no_proptest, serde_cfg(feature = "wire")),
                "#[m]",
            )
            .unwrap();
            let rendered = cfg_ec.apply_wire_injective(body).to_string();
            assert!(rendered.contains("# [cfg (feature = \"wire\")]"));
            assert!(rendered.contains("const X : u8 = 0 ;"));

            let ty = quote!(MyField);
            assert!(
                default_ec
                    .emit_field_check(true, false, &ty)
                    .to_string()
                    .contains("AssertValue > :: CHECK ;")
            );
            let both_default = default_ec.emit_field_check(false, false, &ty).to_string();
            assert!(both_default.contains("NoRawBoundaryCarrier < MyField"));
            assert!(both_default.contains("OwnedBoundaryCarrier < MyField"));
            assert!(both_default.contains("FieldSupportsProptest < MyField"));
            assert!(both_default.contains("FieldSupportsSerde < MyField"));
            assert!(both_default.contains("JsonMapKeyCarrier < MyField"));
            assert!(both_default.contains("FieldSupportsSchemars < MyField"));
            let no_prop_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest), "#[m]").unwrap();
            let both_no_prop = no_prop_ec.emit_field_check(false, false, &ty).to_string();
            assert!(both_no_prop.contains("NoRawBoundaryCarrier < MyField"));
            assert!(both_no_prop.contains("OwnedBoundaryCarrier < MyField"));
            assert!(both_no_prop.contains("FieldSupportsSerde < MyField"));
            assert!(both_no_prop.contains("JsonMapKeyCarrier < MyField"));
            assert!(both_no_prop.contains("FieldSupportsSchemars < MyField"));
            assert!(!both_no_prop.contains("FieldSupportsProptest"));
            assert!(
                never_ec
                    .emit_field_check(false, false, &ty)
                    .to_string()
                    .contains("NoRawBoundaryCarrier < MyField")
            );
            let no_schema_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest, no_schemars), "#[m]")
                    .unwrap();
            assert!(
                no_schema_ec
                    .emit_field_check(false, false, &ty)
                    .to_string()
                    .contains("OwnedBoundaryCarrier < MyField")
            );
            let neither_ec = EmitControls::parse_attr_options(
                &quote!(no_proptest, no_serde, no_schemars),
                "#[m]",
            )
            .unwrap();
            assert!(
                neither_ec
                    .emit_field_check(false, false, &ty)
                    .to_string()
                    .contains("AssertValue > :: CHECK ;")
            );
            let cfg_check = cfg_ec.emit_field_check(false, false, &ty).to_string();
            assert!(cfg_check.contains("NoRawBoundaryCarrier < MyField"));
            assert!(cfg_check.contains("OwnedBoundaryCarrier < MyField"));
            assert!(cfg_check.contains("# [cfg (feature = \"wire\")]"));

            let manual_prop = EmitControls::parse_attr_options(
                &quote!(manual_proptest, no_serde, no_schemars),
                "#[m]",
            )
            .unwrap();
            assert!(manual_prop.proptest.skips_emit());
            assert!(
                manual_prop
                    .emit_field_check(false, false, &ty)
                    .to_string()
                    .contains("AssertValue > :: CHECK ;")
            );
            let check = manual_prop.proptest.apply(&quote::format_ident!("MyDom"), quote!(body));
            assert!(check.to_string().contains("__verin_if_proptest"));
            assert!(check.to_string().contains("Arbitrary"));
            assert!(
                default_ec.proptest.apply_manual_check(&quote::format_ident!("MyDom")).is_empty()
            );
            assert_eq!(
                default_ec.proptest.apply(&quote::format_ident!("MyDom"), quote!(body)).to_string(),
                "body"
            );
            assert!(
                no_prop_ec.proptest.apply(&quote::format_ident!("MyDom"), quote!(body)).is_empty()
            );
        }

        #[test]
        fn emits_value_flags_for_proptest_controls() {
            let default_ec = EmitControls::default();
            assert!(default_ec.value_flags_body(false, None).is_empty());
            assert!(
                default_ec
                    .value_flags_body(true, Some(quote!(BASE)))
                    .to_string()
                    .contains("BASE | :: verin :: __private :: VALUE_FLAG_NO_PROPTEST")
            );
            let no_prop_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest), "#[m]").unwrap();
            assert!(
                no_prop_ec
                    .value_flags_body(false, None)
                    .to_string()
                    .contains("VALUE_FLAG_NO_PROPTEST")
            );
            let manual_prop_ec =
                EmitControls::parse_attr_options(&quote!(manual_proptest), "#[m]").unwrap();
            assert!(manual_prop_ec.value_flags_body(false, None).is_empty());
            let masked = manual_prop_ec.value_flags_body(false, Some(quote!(BASE))).to_string();
            assert!(
                masked.contains("(BASE) & ! (:: verin :: __private :: VALUE_FLAG_NO_PROPTEST)")
            );

            let no_serde_ec = EmitControls::parse_attr_options(&quote!(no_serde), "#[m]").unwrap();
            assert!(
                no_serde_ec
                    .value_flags_body(false, None)
                    .to_string()
                    .contains("VALUE_FLAG_NO_SERDE")
            );
            let cfg_serde_ec =
                EmitControls::parse_attr_options(&quote!(serde_cfg(feature = "w")), "#[m]")
                    .unwrap();
            let cfg_serde_flags = cfg_serde_ec.value_flags_body(false, None).to_string();
            assert!(cfg_serde_flags.contains("# [cfg (feature = \"w\")]"));
            assert!(cfg_serde_flags.contains("# [cfg (not (feature = \"w\"))]"));
            assert!(cfg_serde_flags.contains("VALUE_FLAG_NO_SERDE"));

            let manual_serde_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest, manual_serde), "#[m]")
                    .unwrap();
            assert!(
                manual_serde_ec
                    .value_flags_body(false, Some(quote!(BASE)))
                    .to_string()
                    .contains(
                        "(BASE) & ! (:: verin :: __private :: VALUE_FLAG_NO_SERDE | :: verin :: __private :: VALUE_FLAG_LOSSY_OPTION | :: verin :: __private :: VALUE_FLAG_NON_JSON_MAP_KEY)"
                    )
            );
            assert!(
                manual_serde_ec
                    .apply_wire_injective(quote!(
                        const X: u8 = 0;
                    ))
                    .is_empty()
            );
            assert!(
                manual_serde_ec
                    .apply_serde(quote!(
                        const X: u8 = 0;
                    ))
                    .is_empty()
            );
            let manual_serde_check = manual_serde_ec
                .apply_manual_serde_check(&quote::format_ident!("MyDom"))
                .to_string();
            assert!(manual_serde_check.contains("__verin_if_serde"));
            assert!(manual_serde_check.contains("Serialize"));
            assert!(manual_serde_check.contains("Deserialize"));
            assert!(default_ec.apply_manual_serde_check(&quote::format_ident!("MyDom")).is_empty());
            let manual_serde_field =
                manual_serde_ec.emit_field_check(false, false, &quote!(MyField)).to_string();
            assert!(manual_serde_field.contains("NoRawBoundaryCarrier < MyField"));
            assert!(!manual_serde_field.contains("OwnedBoundaryCarrier"));
            assert!(!manual_serde_field.contains("FieldSupportsSerde"));
            assert!(!manual_serde_field.contains("NoLossyOptionWire"));
            assert!(!manual_serde_field.contains("JsonMapKeyCarrier"));
        }

        #[test]
        fn emits_value_flags_for_schemars_controls() {
            let default_ec = EmitControls::default();
            let no_schema_ec =
                EmitControls::parse_attr_options(&quote!(no_schemars), "#[m]").unwrap();
            assert!(
                no_schema_ec
                    .value_flags_body(false, None)
                    .to_string()
                    .contains("VALUE_FLAG_NO_SCHEMARS")
            );
            let cfg_schema_ec =
                EmitControls::parse_attr_options(&quote!(schemars_cfg(feature = "s")), "#[m]")
                    .unwrap();
            let cfg_schema_flags = cfg_schema_ec.value_flags_body(false, None).to_string();
            assert!(cfg_schema_flags.contains("# [cfg (feature = \"s\")]"));
            assert!(cfg_schema_flags.contains("VALUE_FLAG_NO_SCHEMARS"));

            let manual_schema_ec =
                EmitControls::parse_attr_options(&quote!(no_proptest, manual_schemars), "#[m]")
                    .unwrap();
            assert!(
                manual_schema_ec
                    .value_flags_body(false, Some(quote!(BASE)))
                    .to_string()
                    .contains("(BASE) & ! (:: verin :: __private :: VALUE_FLAG_NO_SCHEMARS)")
            );
            let manual_schema_check = manual_schema_ec
                .apply_manual_schemars_check(&quote::format_ident!("MyDom"))
                .to_string();
            assert!(manual_schema_check.contains("__verin_if_schemars"));
            assert!(manual_schema_check.contains("JsonSchema"));
            assert!(
                default_ec.apply_manual_schemars_check(&quote::format_ident!("MyDom")).is_empty()
            );
            let manual_schema_field =
                manual_schema_ec.emit_field_check(false, false, &quote!(MyField)).to_string();
            assert!(manual_schema_field.contains("OwnedBoundaryCarrier < MyField"));
            assert!(manual_schema_field.contains("FieldSupportsSerde < MyField"));
            assert!(!manual_schema_field.contains("NoRawBoundaryCarrier"));
            assert!(!manual_schema_field.contains("FieldSupportsSchemars"));

            let no_prop_serde =
                EmitControls::parse_attr_options(&quote!(no_proptest, no_serde), "#[m]").unwrap();
            let borrowed_str_schema =
                no_prop_serde.emit_field_check(false, true, &quote!(MyField)).to_string();
            assert!(borrowed_str_schema.contains("FieldSupportsSchemars < MyField"));
            assert!(
                borrowed_str_schema.contains(
                    "VALUE_FLAG_NO_SCHEMARS | :: verin :: __private :: VALUE_FLAG_BORROWED"
                )
            );
        }

        #[test]
        fn emits_value_json_unique_body_for_all_modes_and_serde_controls() {
            use crate::ValueJsonUnique;

            let default_ec = EmitControls::default();
            let no_serde = EmitControls::parse_attr_options(&quote!(no_serde), "#[m]").unwrap();
            let manual_serde =
                EmitControls::parse_attr_options(&quote!(manual_serde), "#[m]").unwrap();
            let cfg_serde =
                EmitControls::parse_attr_options(&quote!(serde_cfg(feature = "s")), "#[m]")
                    .unwrap();

            assert!(default_ec.value_json_unique_body(ValueJsonUnique::None).is_empty());
            assert!(no_serde.value_json_unique_body(ValueJsonUnique::Key).is_empty());
            assert!(manual_serde.value_json_unique_body(ValueJsonUnique::Key).is_empty());

            let key_out = default_ec.value_json_unique_body(ValueJsonUnique::Key).to_string();
            assert!(key_out.contains("__VERIN_JSON_UNIQUE"));
            assert!(key_out.contains("__VERIN_NON_NULL_JSON_UNIQUE"));
            assert!(key_out.contains("__VERIN_JSON_KEY_UNIQUE"));

            let non_null_out =
                default_ec.value_json_unique_body(ValueJsonUnique::NonNull).to_string();
            assert!(non_null_out.contains("__VERIN_JSON_UNIQUE"));
            assert!(non_null_out.contains("__VERIN_NON_NULL_JSON_UNIQUE"));
            assert!(!non_null_out.contains("__VERIN_JSON_KEY_UNIQUE"));

            let del_key = default_ec
                .value_json_unique_body(ValueJsonUnique::DelegateKey(quote!(Raw)))
                .to_string();
            assert!(del_key.contains("< Raw as :: verin :: Value > :: __VERIN_JSON_KEY_UNIQUE"));

            let cfg_out = cfg_serde.value_json_unique_body(ValueJsonUnique::Key).to_string();
            assert!(cfg_out.contains("# [cfg (feature = \"s\")]"));
            assert!(cfg_out.contains("__VERIN_JSON_UNIQUE"));
        }

        #[test]
        fn emits_value_non_json_map_key_body_for_all_modes_and_serde_controls() {
            use crate::ValueNonJsonMapKey;

            let default_ec = EmitControls::default();
            let no_serde = EmitControls::parse_attr_options(&quote!(no_serde), "#[m]").unwrap();
            let manual_serde =
                EmitControls::parse_attr_options(&quote!(manual_serde), "#[m]").unwrap();
            let cfg_serde =
                EmitControls::parse_attr_options(&quote!(serde_cfg(feature = "s")), "#[m]")
                    .unwrap();

            assert!(no_serde.value_non_json_map_key_body(ValueNonJsonMapKey::Forbidden).is_empty());
            assert!(
                manual_serde.value_non_json_map_key_body(ValueNonJsonMapKey::Forbidden).is_empty()
            );

            let forbidden =
                default_ec.value_non_json_map_key_body(ValueNonJsonMapKey::Forbidden).to_string();
            assert!(forbidden.contains("__VERIN_NON_JSON_MAP_KEY"));
            assert!(forbidden.contains("= true"));

            let delegated = default_ec
                .value_non_json_map_key_body(ValueNonJsonMapKey::Delegate(quote!(Raw)))
                .to_string();
            assert!(delegated.contains("< Raw as :: verin :: Value > :: __VERIN_NON_JSON_MAP_KEY"));

            let cfg_out =
                cfg_serde.value_non_json_map_key_body(ValueNonJsonMapKey::Forbidden).to_string();
            assert!(cfg_out.contains("# [cfg (feature = \"s\")]"));
            assert!(cfg_out.contains("__VERIN_NON_JSON_MAP_KEY"));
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

        #[test]
        fn rejects_conflicting_and_malformed_options() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0..1000u16, 0..1000u16), |(a, b)| {
                super::super::check_emission_errors(&format!("read_{a}"), &format!("write_{b}"));
                Ok(())
            })
            .unwrap();
        }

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
                let ec = EmitControls::parse_attr_options(&attr, "#[m]").unwrap();
                prop_assert_eq!(ec.proptest.skips_emit(), no_proptest);
                let marker = format_ident!("M{suffix}");
                let body = quote!(const #marker: u8 = 0;);
                if no_proptest {
                    let s = ec.apply_serde(body.clone()).to_string();
                    prop_assert!(s.contains(&feat));
                    prop_assert!(ec.apply_schemars(body).is_empty());
                } else {
                    prop_assert!(ec.apply_serde(body.clone()).is_empty());
                    let sc = ec.apply_schemars(body).to_string();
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

    mod expand {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{closed_set, domain, model, value, verus_attr};

        fn check_expanded_ast(tokens: &proc_macro2::TokenStream) {
            let errors = super::super::syntax_errors(tokens);
            assert!(errors.is_empty(), "{errors:?}");
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn every_macro_family_emits_syntactically_valid_rust_ast() {
            use proptest::test_runner::{Config, TestRunner};

            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            let cases = (1_u32..500_u32, 1_u8..=40_u8, 0_u8..=40_u8, any::<bool>());
            runner
                .run(&cases, |(suffix, lo, span, use_cfg)| {
                    let hi = lo + span;
                    let lo_lit = proc_macro2::Literal::u8_unsuffixed(lo);
                    let hi_lit = proc_macro2::Literal::u8_unsuffixed(hi);
                    let dom_ty = format_ident!("Dom{suffix}");
                    let ref_ty = format_ident!("DomRef{suffix}");
                    let set_ty = format_ident!("Set{suffix}");
                    let mod_ty = format_ident!("Mod{suffix}");
                    let val_ty = format_ident!("Val{suffix}");
                    let fn_name = format_ident!("verified_fn_{suffix}");
                    let malformed = quote! {
                        __verin_if_not_verus! {
                            __verin_if_verus! { impl #mod_ty { pub const #fn_name() {} } }
                        }
                    };
                    prop_assert_eq!(super::super::syntax_errors(&malformed).len(), 1);
                    let emit_ctrl = if use_cfg {
                    quote!(, serde_cfg(feature = "wire"), schemars_cfg(feature = "schema"))
                } else {
                    quote!(, no_serde, no_schemars)
                };

                let domain_cases = [
                    (
                        quote!(#lo_lit..=#hi_lit #emit_ctrl),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(u8);),
                    ),
                    (
                        quote!(1..=#hi_lit #emit_ctrl),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(core::num::NonZeroU8);),
                    ),
                    (
                        quote!(-5..=#hi_lit),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(core::num::NonZero<i16>);),
                    ),
                    (
                        quote!(1..=MAX_BOUND),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(u16);),
                    ),
                    (
                        quote!(index_below(MAX_SLOTS)),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(usize);),
                    ),
                    (
                        quote!(250ms..=30s #emit_ctrl),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(core::time::Duration);),
                    ),
                    (
                        quote!(normalize(trim, ascii_uppercase), chars(1..=MAX_LEN), each_char(ascii_alphanumeric | '-'), borrowed = #ref_ty #emit_ctrl),
                        quote!(#[derive(Debug, Clone, PartialEq, Eq)] pub struct #dom_ty(String);),
                    ),
                    (
                        quote!(len(1..=MAX_ITEMS), distinct #emit_ctrl),
                        quote!(#[derive(Debug, Clone, PartialEq, Eq)] pub struct #dom_ty<Item>(Vec<Item>);),
                    ),
                    (
                        quote!(len_entries(0..=MAX_ITEMS) #emit_ctrl),
                        quote!(#[derive(Debug, Clone, PartialEq, Eq)] pub struct #dom_ty<K, V>(std::collections::BTreeMap<K, V>);),
                    ),
                    (
                        quote!(0.0..=1.0),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq)] pub struct #dom_ty(f64);),
                    ),
                    (
                        quote!(0.01..=99.99, max_scale = 2),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(rust_decimal::Decimal);),
                    ),
                    (
                        quote!(http_url),
                        quote!(#[derive(Debug, Clone, PartialEq, Eq)] pub struct #dom_ty(url::Url);),
                    ),
                    (
                        quote!(uuid_v7),
                        quote!(#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct #dom_ty(uuid::Uuid);),
                    ),
                ];
                for (attr, item) in domain_cases {
                    let expanded = domain::expand(attr, item).unwrap();
                    check_expanded_ast(&expanded);
                }

                let cs_attr = if use_cfg {
                    quote!(no_proptest, serde_cfg(feature = "wire"))
                } else {
                    quote!(no_serde, no_schemars)
                };
                let cs_expanded = closed_set::expand(
                    &cs_attr,
                    quote! {
                        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                        pub enum #set_ty {
                            #[verin(wire = "alpha")]
                            Alpha,
                            #[verin(wire = "beta")]
                            Beta,
                        }
                    },
                )
                .unwrap();
                check_expanded_ast(&cs_expanded);

                let composite_model = model::expand(
                    &cs_attr,
                    quote! {
                        #[derive(Debug, Clone, PartialEq, Eq)]
                        pub struct #mod_ty {
                            a: #dom_ty,
                            b: #set_ty,
                        }
                    },
                )
                .unwrap();
                check_expanded_ast(&composite_model);

                let checked_model = model::expand(
                    &quote!(),
                    quote! {
                        #[verin::check(Order, "lo must be <= hi", exec = Self::ordered, spec = Self::spec_ordered)]
                        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                        pub struct #mod_ty {
                            #[verin(0..=100)]
                            lo: u8,
                            #[verin(0..=100)]
                            hi: u8,
                        }
                    },
                )
                .unwrap();
                check_expanded_ast(&checked_model);

                let val_expanded = value::expand(quote! {
                    pub struct #val_ty<T> {
                        pub item: T,
                        pub count: u8,
                    }
                })
                .unwrap();
                check_expanded_ast(&val_expanded);

                let verus_expanded = verus_attr::expand(&quote! {
                    pub const LIMIT: usize = 8;
                    const _: () = ();
                    pub const extern "C" fn abi_id(v: u8) -> u8 { v }

                    pub ghost struct GhostState {
                        pub count: int,
                    }

                    pub struct Pair(ghost!(u8), tracked!(u8));

                    #[cfg(all())]
                    pub enum r#type {
                        Ready([u8; super::LIMIT]),
                        Done(usize),
                    }

                    pub fn #fn_name(n: usize, invariant: usize, sink: &mut usize) -> (out: usize)
                        requires n <= LIMIT,
                        ensures out == n,
                    {
                        let mut i = 0;
                        while i < n
                            invariant () == { () },
                            decreases n - i,
                        {
                            proof {
                                assert(i < n);
                            }
                            i += 1;
                        }
                        *sink = i;
                        for k in 0..invariant {
                            i += k;
                        }
                        i
                    }
                })
                .unwrap();
                check_expanded_ast(&verus_expanded);
                Ok(())
            })
            .unwrap();
        }
    }
}
