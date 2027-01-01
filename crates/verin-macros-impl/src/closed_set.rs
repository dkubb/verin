//! Implementation of `#[verin::closed_set]` for unit-variant enums.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{Expr, ExprLit, Fields, Ident, ItemEnum, Lit, Meta, Token};

use crate::schema_emit::{emit_closed_set_arbitrary, emit_closed_set_json_schema};
use crate::serde_emit::{emit_closed_set_serde, emit_wire_injective};
use crate::verus_emit::{verus_anon_trait_imports, verus_ext_eq, verus_implies};

fn parse_closed_set_options(attr: &TokenStream) -> syn::Result<(bool, crate::EmitControls)> {
    if attr.is_empty() {
        return Ok((false, crate::EmitControls::default()));
    }
    let cleaned = crate::parse_util::peel_outer_none_groups(attr.clone());
    syn::parse::Parser::parse2(
        |input: syn::parse::ParseStream<'_>| {
            let mut spec_wire_bytes = false;
            let mut controls = crate::EmitControls::default();
            while !input.is_empty() {
                let ident: syn::Ident = input.parse().map_err(|_| {
                    syn::Error::new(
                        proc_macro2::Span::call_site(),
                        "`#[verin::closed_set]` only accepts optional `no_proptest`, `manual_proptest`, `spec_wire_bytes`, `no_serde`, `manual_serde`, `serde_cfg(...)`, `no_schemars`, `manual_schemars`, or `schemars_cfg(...)`",
                    )
                })?;
                if ident == "spec_wire_bytes" {
                    if spec_wire_bytes {
                        return Err(syn::Error::new(
                            ident.span(),
                            "duplicate `spec_wire_bytes` clause in `#[verin::closed_set]`",
                        ));
                    }
                    spec_wire_bytes = true;
                } else if !controls.parse_clause(&ident, input, "#[verin::closed_set]")? {
                    return Err(syn::Error::new(
                        ident.span(),
                        "`#[verin::closed_set]` only accepts optional `no_proptest`, `manual_proptest`, `spec_wire_bytes`, `no_serde`, `manual_serde`, `serde_cfg(...)`, `no_schemars`, `manual_schemars`, or `schemars_cfg(...)`",
                    ));
                }
                if !input.is_empty() {
                    let _comma: Token![,] = input.parse()?;
                }
            }
            Ok((spec_wire_bytes, controls))
        },
        cleaned,
    )
}

/// Expand `#[verin::closed_set]` on a unit-variant enum.
///
/// Each variant defaults to its Rust identifier name on the wire unless
/// overridden with a single `#[verin(wire = "...")]` attribute. Accepts
/// optional `no_proptest`, `spec_wire_bytes`, `no_serde`, `serde_cfg(...)`,
/// `no_schemars`, and `schemars_cfg(...)` clauses.
///
/// # Errors
///
/// Returns a [`syn::Error`] if unknown, duplicate, or conflicting attribute
/// clauses are passed, the item is not a generic-free enum of unit variants, a
/// variant collides with a generated inherent method or carries `#[cfg(...)]`
/// or a malformed/duplicate `#[verin(wire = "...")]` clause, or two variants
/// share the same wire name.
#[allow(clippy::too_many_lines)]
pub fn expand(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let (emit_inherent_spec_wire_bytes, emit) = parse_closed_set_options(attr)?;

    let mut item_enum: ItemEnum = syn::parse2(item)?;
    crate::ForwardedOperands.visit_item_enum_mut(&mut item_enum);
    for attr in &item_enum.attrs {
        crate::model::reject_forbidden_derive(
            attr,
            crate::model::DefaultDerivePolicy::Allow,
            crate::model::SerializeDerivePolicy::Forbid,
            "#[verin::closed_set]",
        )?;
    }
    if !item_enum.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_enum.generics.span(),
            "`#[verin::closed_set]` does not support generic enums",
        ));
    }
    crate::reject_where_clause(&item_enum.generics, "#[verin::closed_set]")?;
    let mut entries = Vec::with_capacity(item_enum.variants.len());
    let mut seen_wires = BTreeSet::new();

    for variant in &mut item_enum.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.fields.span(),
                "`#[verin::closed_set]` only supports unit variants",
            ));
        }
        let variant_name = crate::unraw_ident(&variant.ident);
        if matches!(
            variant_name.as_str(),
            "as_str"
                | "members"
                | "parse"
                | "refined_index"
                | "verus_index"
                | "verus_from_index"
                | "verus_as_bytes"
                | "verus_parse_bytes"
        ) {
            return Err(syn::Error::new(
                variant.ident.span(),
                format!(
                    "`#[verin::closed_set]` variant `{variant_name}` collides with generated inherent method `{variant_name}`"
                ),
            ));
        }

        let mut wire: Option<String> = None;
        let mut retained_attrs = Vec::with_capacity(variant.attrs.len());
        for attr in variant.attrs.drain(..) {
            if crate::path_is_unraw_ident(attr.path(), "verin") {
                let parsed = parse_wire_attr(&attr)?;
                if wire.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "duplicate `#[verin(wire = ...)]` attribute on variant",
                    ));
                }
                wire = Some(parsed);
            } else {
                crate::reject_conditional_member_attr(&attr, "`#[verin::closed_set]` variants")?;
                retained_attrs.push(attr);
            }
        }
        variant.attrs = retained_attrs;

        let wire_str = wire.unwrap_or_else(|| crate::unraw_ident(&variant.ident));
        if !seen_wires.insert((wire_str.len(), wire_str.clone())) {
            return Err(syn::Error::new(
                variant.ident.span(),
                format!("duplicate `#[verin::closed_set]` wire value {wire_str:?}"),
            ));
        }
        entries.push((variant.ident.clone(), wire_str));
    }

    let Some(((first_ident, first_wire), rest_entries)) = entries.split_first() else {
        return Err(syn::Error::new(
            item_enum.ident.span(),
            "`#[verin::closed_set]` requires at least one unit variant",
        ));
    };
    let count = entries.len();
    let count_u128 = count as u128;

    item_enum.attrs.push(syn::parse_quote!(#[allow(clippy::exhaustive_enums)]));
    let vis = &item_enum.vis;
    let name = &item_enum.ident;
    let idents: Vec<_> = entries.iter().map(|(id, _)| id).collect();
    let wires: Vec<_> = entries.iter().map(|(_, w)| w).collect();
    let wire_byte_lits: Vec<TokenStream> = wires
        .iter()
        .map(|w| {
            let bytes = w.as_bytes();
            quote!(&[#(#bytes),*])
        })
        .collect();
    let wire_seq_exprs: Vec<TokenStream> = wires
        .iter()
        .map(|w| {
            let bytes = w.as_bytes();
            quote!((&[#(#bytes),*])@)
        })
        .collect();
    let wire_entries: Vec<(&Ident, &[u8])> =
        entries.iter().map(|(id, w)| (id, w.as_bytes())).collect();
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    for id in &idents {
        reserved.insert(crate::unraw_ident(id));
    }
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let idx_var = crate::fresh_hygienic_ident("__verin_idx", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_v", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let out_var = crate::fresh_hygienic_ident("__verin_out", &reserved);
    let a_var = crate::fresh_hygienic_ident("__verin_a", &reserved);
    let b_var = crate::fresh_hygienic_ident("__verin_b", &reserved);
    let lhs_bytes_var = crate::fresh_hygienic_ident("__verin_sa", &reserved);
    let parsed_var = crate::fresh_hygienic_ident("__verin_parsed", &reserved);
    let w_var = crate::fresh_hygienic_ident("__verin_w", &reserved);
    let local_masks = crate::emit_local_masks(&[&raw_var, &idx_var, &val_var, &fmt_var]);
    let eq_var = crate::verus_emit::eq_param(&reserved);
    let verus_masks = crate::emit_local_masks(&[
        &raw_var,
        &idx_var,
        &val_var,
        &out_var,
        &a_var,
        &b_var,
        &lhs_bytes_var,
        &parsed_var,
        &w_var,
        &eq_var,
    ]);
    let decode_tree_expr = emit_wire_decode_tree(name, &lhs_bytes_var, first_ident, &wire_entries);
    let (left_inverse_helpers, left_inverse_body) = if idents.len() <= 8 {
        (
            quote! {},
            quote! {
                match #val_var {
                    #(#name::#idents => {})*
                }
            },
        )
    } else {
        let mut helpers = Vec::new();
        let mut dispatch_arms = Vec::new();
        for (chunk_idx, chunk) in idents.chunks(8).enumerate() {
            let helper_fn = crate::fresh_hygienic_ident(
                &format!("__verin_lemma_wire_left_inverse_{chunk_idx}"),
                &reserved,
            );
            helpers.push(quote! {
                pub proof fn #helper_fn(#val_var: #name)
                    requires
                        #(#val_var == #name::#chunk)||*,
                    ensures
                        __verin_decode_wire(
                            <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var)
                        ) == #val_var,
                {
                    match #val_var {
                        #(#name::#chunk => {})*
                        _ => {}
                    }
                }
            });
            dispatch_arms.push(quote! {
                #(#name::#chunk)|* => #helper_fn(#val_var),
            });
        }
        (
            quote! { #(#helpers)* },
            quote! {
                hide(<#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes);
                hide(__verin_decode_wire);
                match #val_var {
                    #(#dispatch_arms)*
                }
            },
        )
    };
    let indices: Vec<usize> = (0..count).collect();
    let spec_member_body = idents.iter().zip(indices.iter()).rev().fold(
        quote!(Self::#first_ident),
        |acc, (id, idx)| {
            quote!(if #idx_var == (#idx as ::verin::__private::vstd::prelude::nat) { Self::#id } else { #acc })
        },
    );
    let max_wire_bytes = rest_entries.iter().fold(first_wire.len(), |acc, (_, w)| acc.max(w.len()));
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let serde_impls = emit.apply_serde(emit_closed_set_serde(name, max_wire_bytes));
    let manual_serde = emit.apply_manual_serde_check(name);
    let serde_impls = quote! { #wire_impls #serde_impls #manual_serde };
    let schema_impls = emit.apply_schemars(emit_closed_set_json_schema(name));
    let manual_schemars = emit.apply_manual_schemars_check(name);
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let arb_impls = emit.proptest.apply(name, emit_closed_set_arbitrary(name));
    let value_flags = emit.value_flags_body(false, None);
    let value_json_unique = emit.value_json_unique_body(crate::ValueJsonUnique::Key);
    let imp = verus_implies();
    let ext_eq = verus_ext_eq();
    let anon_traits = verus_anon_trait_imports();
    let view_spec_vis = crate::verus_emit::trait_open_spec_vis(vis);
    let wire_method_vis = crate::verus_emit::open_spec_vis(vis);
    let has_spec_wire_bytes_variant =
        entries.iter().any(|(id, _)| crate::unraw_ident(id) == "spec_wire_bytes");
    if emit_inherent_spec_wire_bytes && has_spec_wire_bytes_variant {
        return Err(syn::Error::new(
            item_enum.ident.span(),
            "`#[verin::closed_set(spec_wire_bytes)]` cannot emit inherent `spec_wire_bytes` because a variant is named `spec_wire_bytes`; omit `spec_wire_bytes` and use `verin::verus_spec::VerusClosedSet::spec_wire_bytes`",
        ));
    }
    let spec_wire_bytes_method = if emit_inherent_spec_wire_bytes {
        quote! {
            /// Canonical wire bytes for this variant in Verus specifications.
            #wire_method_vis spec fn spec_wire_bytes(self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::u8> {
                match self {
                    #(Self::#idents => #wire_seq_exprs,)*
                }
            }
        }
    } else {
        quote! {}
    };

    let eq_spec = crate::verus_emit::emit_eq_spec(
        vis,
        name,
        &item_enum.attrs,
        &quote!(true),
        &eq_var,
        &quote!(*self == *#eq_var),
    );
    let is_deprecated = crate::has_deprecated_attr(&item_enum.attrs);
    let allow_dep = crate::deprecated_allow_attr(is_deprecated);
    let variant_allow: TokenStream = item_enum
        .variants
        .iter()
        .map(|variant| crate::parse_util::member_allow(&variant.attrs))
        .collect();
    let serde_impls = crate::wrap_deprecated_allow(is_deprecated, serde_impls);
    let schema_impls = crate::wrap_deprecated_allow(is_deprecated, schema_impls);
    let arb_impls = crate::wrap_deprecated_allow(is_deprecated, arb_impls);
    Ok(quote! {
        ::verin::__verin_if_not_verus! {
            #item_enum
        }

        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #item_enum
            }

            #allow_dep
            #variant_allow
            const _: () = {
                #anon_traits
                #verus_masks

                ::verin::__private::verus! {
                    impl ::verin::__private::vstd::view::View for #name {
                        type V = ::verin::__private::vstd::prelude::int;

                        #view_spec_vis spec fn view(&self) -> ::verin::__private::vstd::prelude::int {
                            match self {
                                #(Self::#idents => #indices as ::verin::__private::vstd::prelude::int,)*
                            }
                        }
                    }

                    #eq_spec

                    impl ::verin::__private::__verus_internal::VerusClosedSet for #name {
                        #view_spec_vis spec fn spec_count() -> ::verin::__private::vstd::prelude::nat {
                            #count as ::verin::__private::vstd::prelude::nat
                        }

                        #view_spec_vis spec fn spec_index(self) -> ::verin::__private::vstd::prelude::nat {
                            match self {
                                #(Self::#idents => #indices as ::verin::__private::vstd::prelude::nat,)*
                            }
                        }

                        #view_spec_vis spec fn spec_member(#idx_var: ::verin::__private::vstd::prelude::nat) -> Self {
                            #spec_member_body
                        }

                        #view_spec_vis spec fn spec_wire_bytes(self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::u8> {
                            match self {
                                #(Self::#idents => #wire_seq_exprs,)*
                            }
                        }

                        fn verus_count() -> (#out_var: ::core::primitive::usize) {
                            #count
                        }

                        fn verus_index(self) -> (#out_var: ::core::primitive::usize) {
                            match self {
                                #(Self::#idents => #indices,)*
                            }
                        }

                        fn verus_member(#idx_var: ::core::primitive::usize) -> (#out_var: Self) {
                            match #idx_var {
                                #(#indices => Self::#idents,)*
                                _ => {
                                    proof {
                                        assert(false);
                                    }
                                    ::verin::__private::vstd::pervasive::unreached()
                                }
                            }
                        }
                    }

                    impl #name {
                        #spec_wire_bytes_method

                        /// Verified zero-based variant index in `0..COUNT`.
                        #[inline]
                        #[must_use]
                        #vis const fn verus_index(&self) -> (#out_var: ::core::primitive::usize)
                            ensures
                                (#out_var as ::verin::__private::vstd::prelude::int) == self@,
                                0 <= (#out_var as ::verin::__private::vstd::prelude::int)
                                    && (#out_var as ::verin::__private::vstd::prelude::int) < (#count as ::verin::__private::vstd::prelude::int),
                        {
                            match self {
                                #(Self::#idents => #indices,)*
                            }
                        }

                        /// Verified checked lookup from zero-based index to variant.
                        #[inline]
                        #[must_use]
                        #vis const fn verus_from_index(#idx_var: ::core::primitive::usize) -> (#out_var: ::core::option::Option<Self>)
                            ensures
                                #out_var matches ::core::option::Option::Some(#val_var) #imp (#val_var@ == #idx_var as ::verin::__private::vstd::prelude::int && #idx_var < #count),
                                #out_var.is_none() #imp #idx_var >= #count,
                        {
                            match #idx_var {
                                #(#indices => ::core::option::Option::Some(Self::#idents),)*
                                _ => ::core::option::Option::None,
                            }
                        }

                        /// Verified canonical wire bytes for this variant.
                        #[inline]
                        #[must_use]
                        #vis const fn verus_as_bytes(&self) -> (#out_var: &'static [::core::primitive::u8])
                            ensures
                                #out_var@ #ext_eq <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(*self),
                        {
                            match self {
                                #(Self::#idents => #wire_byte_lits,)*
                            }
                        }

                        /// Verified proof-carrying zero-based index in `0..COUNT`.
                        #[inline]
                        #[must_use]
                        #vis const fn refined_index(self) -> (#out_var: ::verin::Refined<::core::primitive::usize, ::verin::IndexBelow<#count>>)
                            ensures
                                #out_var.spec_inner() as ::verin::__private::vstd::prelude::nat
                                    == <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_index(self),
                                (#out_var.spec_inner() as ::verin::__private::vstd::prelude::nat)
                                    < <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_count(),
                        {
                            let #idx_var = Self::verus_index(&self);
                            match ::verin::Refined::<::core::primitive::usize, ::verin::IndexBelow<#count>>::const_try_new(#idx_var) {
                                ::core::result::Result::Ok(#val_var) => #val_var,
                                ::core::result::Result::Err(_) => {
                                    proof {
                                        assert(false);
                                    }
                                    loop
                                        invariant
                                            false,
                                        decreases 0int,
                                    {}
                                }
                            }
                        }

                        /// Verified canonical wire-byte parser matching `VerusClosedSet::spec_wire_bytes`.
                        #[inline]
                        #[must_use]
                        #vis fn verus_parse_bytes(#raw_var: &[::core::primitive::u8]) -> (#out_var: ::core::option::Option<Self>)
                            ensures
                                #out_var matches ::core::option::Option::Some(#val_var) #imp #raw_var@ #ext_eq <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var),
                                #out_var.is_none() #imp forall|#val_var: Self| #raw_var@ != <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var),
                        {
                            hide(<#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes);
                            #(
                                if ::verin::bytes_eq(#raw_var, Self::verus_as_bytes(&Self::#idents)) {
                                    return ::core::option::Option::Some(Self::#idents);
                                }
                            )*
                            proof {
                                assert forall|#val_var: Self| #raw_var@ != <Self as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var) by {
                                    match #val_var {
                                        #(Self::#idents => {})*
                                    }
                                };
                            }
                            ::core::option::Option::None
                        }
                    }

                    // Public only inside this anonymous const; Verus erases private free
                    // proofs to stubs carrying caller-visible `allow(unused_imports)`.
                    /// Auto-generated bijection proof: `spec_member(v.spec_index()) == v`.
                    pub proof fn __verin_lemma_index_bijection(#val_var: #name)
                        ensures
                            <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_index(#val_var)
                                < <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_count(),
                            <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_member(
                                <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_index(#val_var)
                            ) == #val_var,
                    {
                    }

                    /// Auto-generated O(N) decision tree inverting `spec_wire_bytes`.
                    pub closed spec fn __verin_decode_wire(
                        #lhs_bytes_var: ::verin::__private::vstd::seq::Seq<::core::primitive::u8>,
                    ) -> #name {
                        #decode_tree_expr
                    }

                    #left_inverse_helpers

                    /// Auto-generated linear left-inverse proof for `__verin_decode_wire`.
                    pub proof fn __verin_lemma_wire_left_inverse(#val_var: #name)
                        ensures
                            __verin_decode_wire(
                                <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var)
                            ) == #val_var,
                    {
                        #left_inverse_body
                    }

                    /// Auto-generated injectivity proof: distinct variants have distinct wire bytes.
                    pub proof fn __verin_lemma_wire_injective(#a_var: #name, #b_var: #name)
                        requires
                            <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#a_var)
                                #ext_eq <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#b_var),
                        ensures
                            #a_var == #b_var,
                    {
                        __verin_lemma_wire_left_inverse(#a_var);
                        __verin_lemma_wire_left_inverse(#b_var);
                        assert(
                            <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#a_var)
                                == <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#b_var)
                        );
                    }

                    /// Auto-generated round-trip proof: `verus_parse_bytes(v.verus_as_bytes()) == Some(v)`.
                    fn __verin_proof_wire_roundtrip(#val_var: #name) -> (#out_var: ::core::option::Option<#name>)
                        ensures
                            #out_var == ::core::option::Option::Some(#val_var),
                    {
                        let #raw_var = #name::verus_as_bytes(&#val_var);
                        let #parsed_var = #name::verus_parse_bytes(#raw_var);
                        proof {
                            match #parsed_var {
                                ::core::option::Option::Some(#w_var) => __verin_lemma_wire_injective(#val_var, #w_var),
                                ::core::option::Option::None => assert(
                                    #raw_var@ != <#name as ::verin::__private::__verus_internal::VerusClosedSet>::spec_wire_bytes(#val_var)
                                ),
                            }
                        }
                        #parsed_var
                    }
                }
            };
        }

        #allow_dep
        impl ::verin::__private::ValueSeal for #name {}

        #allow_dep
        impl ::verin::Value for #name {
            #value_flags
            #value_json_unique
            const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                ::core::option::Option::Some(#count_u128);
        }

        #allow_dep
        #variant_allow
        const _: () = {
            #local_masks

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Canonical wire string for this variant.
                #[inline]
                #[must_use]
                #vis const fn as_str(self) -> &'static ::core::primitive::str {
                    match self {
                        #(Self::#idents => #wires,)*
                    }
                }

                /// All variants in declaration order.
                #[inline]
                #[must_use]
                #vis const fn members() -> &'static [Self] {
                    &[#(Self::#idents,)*]
                }

                /// Parse a canonical wire string into a member of `Self`.
                ///
                /// # Errors
                ///
                /// Returns [`::verin::ClosedSetError`] when `raw` does not match any variant.
                #[inline]
                #vis fn parse(
                    #raw_var: &::core::primitive::str,
                ) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                    match #raw_var {
                        #(#wires => ::core::result::Result::Ok(Self::#idents),)*
                        _ => ::core::result::Result::Err(::verin::ClosedSetError::new(#raw_var)),
                    }
                }
            }

            ::verin::__verin_if_not_verus! {
                impl #name {
                    /// Proof-carrying zero-based index in `0..COUNT`.
                    #[inline]
                    #[must_use]
                    #vis const fn refined_index(
                        self,
                    ) -> ::verin::Refined<::core::primitive::usize, ::verin::IndexBelow<#count>> {
                        match self {
                            #(Self::#idents => {
                                const IDX: ::verin::Refined<
                                    ::core::primitive::usize,
                                    ::verin::IndexBelow<#count>,
                                > = match ::verin::Refined::<
                                    ::core::primitive::usize,
                                    ::verin::IndexBelow<#count>,
                                >::const_try_new(#indices) {
                                    ::core::result::Result::Ok(#val_var) => #val_var,
                                    ::core::result::Result::Err(_) => ::core::panic!("closed_set index < COUNT"),
                                };
                                IDX
                            })*
                        }
                    }

                    /// Zero-based variant index in `0..COUNT` (dual-mode parity with Verus).
                    #[inline]
                    #[must_use]
                    #vis const fn verus_index(&self) -> ::core::primitive::usize {
                        match self {
                            #(Self::#idents => #indices,)*
                        }
                    }

                    /// Checked lookup from zero-based index to variant (dual-mode parity with Verus).
                    #[inline]
                    #[must_use]
                    #vis const fn verus_from_index(
                        #idx_var: ::core::primitive::usize,
                    ) -> ::core::option::Option<Self> {
                        match #idx_var {
                            #(#indices => ::core::option::Option::Some(Self::#idents),)*
                            _ => ::core::option::Option::None,
                        }
                    }

                    /// Canonical wire bytes for this variant (dual-mode parity with Verus).
                    #[inline]
                    #[must_use]
                    #vis const fn verus_as_bytes(&self) -> &'static [::core::primitive::u8] {
                        ::core::primitive::str::as_bytes(Self::as_str(*self))
                    }

                    /// Canonical wire-byte parser (dual-mode parity with Verus).
                    #[inline]
                    #[must_use]
                    #vis fn verus_parse_bytes(
                        #raw_var: &[::core::primitive::u8],
                    ) -> ::core::option::Option<Self> {
                        #(
                            if ::verin::bytes_eq(#raw_var, #wire_byte_lits) {
                                return ::core::option::Option::Some(Self::#idents);
                            }
                        )*
                        ::core::option::Option::None
                    }
                }
            }

            impl ::verin::ClosedSet for #name {
                const COUNT: ::core::primitive::usize = #count;

                #[inline]
                fn index(self) -> ::core::primitive::usize {
                    match self {
                        #(Self::#idents => #indices,)*
                    }
                }

                #[inline]
                fn as_str(self) -> &'static ::core::primitive::str {
                    Self::as_str(self)
                }

                #[inline]
                fn members() -> &'static [Self] {
                    Self::members()
                }

                #[inline]
                fn parse(
                    #raw_var: &::core::primitive::str,
                ) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                    Self::parse(#raw_var)
                }
            }

            impl ::core::convert::AsRef<::core::primitive::str> for #name {
                #[inline]
                fn as_ref(&self) -> &::core::primitive::str {
                    Self::as_str(*self)
                }
            }

            impl ::core::fmt::Display for #name {
                #[inline]
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    ::core::fmt::Formatter::write_str(#fmt_var, Self::as_str(*self))
                }
            }

            impl ::core::convert::TryFrom<&::core::primitive::str> for #name {
                type Error = ::verin::ClosedSetError<Self>;

                #[inline]
                fn try_from(
                    #raw_var: &::core::primitive::str,
                ) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                    Self::parse(#raw_var)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ClosedSetError<Self>;

                #[inline]
                fn from_str(
                    #raw_var: &::core::primitive::str,
                ) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                    Self::parse(#raw_var)
                }
            }
        };

        #serde_impls
        #schema_impls
        #arb_impls
    })
}

fn parse_wire_attr(attr: &syn::Attribute) -> syn::Result<String> {
    let Meta::List(list) = &attr.meta else {
        return Err(syn::Error::new(attr.span(), "expected `#[verin(wire = \"...\")]`"));
    };
    let mut wire = None;
    list.parse_nested_meta(|meta| {
        if crate::path_is_unraw_ident(&meta.path, "wire") {
            if wire.is_some() {
                return Err(meta.error("duplicate `wire` attribute on closed_set variant"));
            }
            let _: Token![=] = meta.input.parse()?;
            let expr: Expr = meta.input.parse()?;
            crate::reject_literal_attrs(&expr)?;
            if let Expr::Lit(ExprLit { lit: Lit::Str(lit), .. }) = crate::peel_expr_group(&expr) {
                crate::reject_lit_suffix(lit.suffix(), lit.span(), "`#[verin(wire = ...)]`")?;
                wire = Some(lit.value());
                Ok(())
            } else {
                Err(syn::Error::new(expr.span(), "expected string literal for `wire = \"...\"`"))
            }
        } else {
            Err(meta.error("expected `wire = \"...\"` inside `#[verin(...)]`"))
        }
    })?;
    wire.ok_or_else(|| syn::Error::new(attr.span(), "expected `#[verin(wire = \"...\")]`"))
}

type WireEntry<'a> = (&'a Ident, &'a [u8]);

fn emit_same_len_decode_tree(
    name: &Ident,
    s_var: &Ident,
    fallback: &Ident,
    group: &[WireEntry<'_>],
) -> TokenStream {
    if let [(id, _)] = group {
        return quote!(#name::#id);
    }
    #[cfg(test)]
    WIRE_PAIRS.with(|count| count.set(count.get() + 1));
    let first = group[0].1;
    let last = group[group.len() - 1].1;
    let pos = first.iter().zip(last.iter()).take_while(|(x, y)| x == y).count();
    let mut buckets: BTreeMap<u8, Vec<WireEntry<'_>>> = BTreeMap::new();
    for &(id, bytes) in group {
        buckets.entry(bytes[pos]).or_default().push((id, bytes));
    }
    let arms = buckets.into_iter().map(|(byte, sub)| {
        let body = emit_same_len_decode_tree(name, s_var, fallback, &sub);
        quote!(#byte => #body,)
    });
    quote! {
        match #s_var[#pos as ::verin::__private::vstd::prelude::int] {
            #(#arms)*
            _ => #name::#fallback,
        }
    }
}

fn emit_wire_decode_tree(
    name: &Ident,
    s_var: &Ident,
    fallback: &Ident,
    entries: &[WireEntry<'_>],
) -> TokenStream {
    let mut by_len: BTreeMap<usize, Vec<WireEntry<'_>>> = BTreeMap::new();
    for &(id, bytes) in entries {
        by_len.entry(bytes.len()).or_default().push((id, bytes));
    }
    for group in by_len.values_mut() {
        group.sort_by_key(|&(_, bytes)| bytes);
    }
    let groups: Vec<(usize, Vec<WireEntry<'_>>)> = by_len.into_iter().collect();
    if let [(_, group)] = groups.as_slice() {
        return emit_same_len_decode_tree(name, s_var, fallback, group);
    }
    groups.into_iter().rev().fold(quote!(#name::#fallback), |acc, (len, group)| {
        let body = emit_same_len_decode_tree(name, s_var, fallback, &group);
        quote! {
            if #s_var.len() == (#len as ::verin::__private::vstd::prelude::nat) {
                #body
            } else {
                #acc
            }
        }
    })
}

#[cfg(test)]
std::thread_local! {
    static WIRE_PAIRS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn check_wire_pairs(labels: &[&str]) {
    let variants = labels.iter().enumerate().map(|(i, label)| {
        let id = quote::format_ident!("V{i}");
        quote!(#[verin(wire = #label)] #id)
    });
    WIRE_PAIRS.with(|n| n.set(0));
    let out = expand(&quote!(), quote!(enum Code { #(#variants),* })).unwrap().to_string();
    assert!(WIRE_PAIRS.with(core::cell::Cell::get) < labels.len());
    let mut expected = BTreeSet::new();
    for (i, a) in labels.iter().enumerate() {
        for b in &labels[..i] {
            if a.len() == b.len() {
                expected.insert(a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count());
            }
        }
    }
    let offsets: BTreeSet<_> = out
        .split("match __verin_sa [")
        .skip(1)
        .filter_map(|tail| {
            tail.split_once("usize as :: verin :: __private :: vstd :: prelude :: int]")
                .and_then(|(n, _)| n.parse::<usize>().ok())
        })
        .collect();
    assert_eq!(offsets, expected);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn refuses_an_attribute_on_a_wire_label() {
            let item = quote! {
                enum Mode {
                    #[verin(wire = #[cfg(any())] "disabled")]
                    Active,
                }
            };
            let error = expand(&quote!(), item).unwrap_err().to_string();
            assert_eq!(error, "attributes are not supported on a literal");
        }

        #[test]
        fn compares_neighbours_for_wire_proofs() {
            super::super::check_wire_pairs(&["ab", "a", "aa", "aaa", "猫", "aaé", "", "éx", "éy"]);
        }

        #[test]
        fn emits_exact_variant_count_as_value_max_cardinality() {
            let one = expand(
                &quote!(),
                quote!(
                    enum Solo {
                        Only,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(one.contains(
                "const __VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some (1u128)"
            ));
            let three = expand(
                &quote!(),
                quote!(
                    enum Tri {
                        A,
                        B,
                        C,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(three.contains(
                "const __VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some (3u128)"
            ));
        }

        /// Extracts brace-delimited bodies following `header` in token-stream string output.
        fn extract_impl_bodies<'a>(rendered: &'a str, header: &str) -> Vec<&'a str> {
            let mut bodies = Vec::new();
            let mut rest = rendered;
            while let Some(pos) = rest.find(header) {
                let after = &rest[pos + header.len()..];
                let mut depth = 1usize;
                let mut end = None;
                for (i, ch) in after.char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let end_idx = end.expect("balanced impl braces");
                bodies.push(&after[..end_idx]);
                rest = &after[end_idx + 1..];
            }
            bodies
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_public_and_private_closed_sets() {
            let pub_out = expand(
                &quote!(),
                quote!(
                    #[derive(Clone, Copy, Default)]
                    #[clippy::cfg_attr(all(), derive(Deserialize))]
                    pub enum Color {
                        /// Documented variant exercising retained attributes.
                        #[clippy::cfg_attr(all(), cfg(any()))]
                        #[verin(wire = "red")]
                        Red,
                        Blue,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(pub_out.contains("impl :: verin :: ClosedSet for Color"));
            assert!(pub_out.contains("const COUNT : :: core :: primitive :: usize = 2usize"));
            assert!(pub_out.contains("\"red\""));
            assert!(pub_out.contains("\"Blue\""));
            assert!(pub_out.contains("open spec fn view"));
            assert!(!pub_out.contains("pub open spec fn spec_wire_bytes"));
            assert_eq!(pub_out.matches("pub proof fn __verin_lemma_").count(), 3);
            assert!(pub_out.contains("pub const fn refined_index"));

            let cond_dep = expand(
                &quote!(),
                quote!(
                    pub enum Choice {
                        Live,
                        #[cfg_attr(any(), deprecated)]
                        Old,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!cond_dep.contains("# [allow (deprecated)]"));
            assert_eq!(cond_dep.matches("# [cfg_attr (any () , allow (deprecated))]").count(), 2);

            let opt_in_out = expand(
                &quote!(spec_wire_bytes),
                quote!(
                    pub enum ColorOptIn {
                        #[verin(wire = "red")]
                        Red,
                        Blue,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(opt_in_out.contains("pub open spec fn spec_wire_bytes"));

            let colliding_wire_bytes_out = expand(
                &quote!(),
                quote!(
                    pub enum WireCollision {
                        #[verin(wire = "a")]
                        spec_wire_bytes,
                        #[verin(wire = "b")]
                        Other,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!colliding_wire_bytes_out.contains("pub open spec fn spec_wire_bytes"));
            assert!(
                expand(
                    &quote!(spec_wire_bytes),
                    quote!(
                        pub enum WireCollision {
                            #[verin(wire = "a")]
                            spec_wire_bytes,
                            #[verin(wire = "b")]
                            Other,
                        }
                    ),
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(no_serde, no_serde),
                    quote!(
                        pub enum E {
                            A,
                        }
                    ),
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(spec_wire_bytes, spec_wire_bytes),
                    quote!(
                        pub enum E {
                            A,
                        }
                    )
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(no_proptest, no_proptest),
                    quote!(
                        pub enum E {
                            A,
                        }
                    )
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(123),
                    quote!(
                        pub enum E {
                            A,
                        }
                    )
                )
                .is_err()
            );
            assert!(
                expand(
                    &quote!(no_proptest spec_wire_bytes),
                    quote!(
                        pub enum E {
                            A,
                        }
                    )
                )
                .is_err()
            );

            let priv_out = expand(
                &quote!(),
                quote!(
                    enum PrivSet {
                        #[r#verin(r#wire = "a")]
                        A,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(priv_out.contains("impl :: verin :: ClosedSet for PrivSet"));
            assert!(priv_out.contains("closed spec fn view"));

            let crate_out = expand(
                &quote!(spec_wire_bytes),
                quote!(
                    pub(crate) enum CrateSet {
                        #[r#verin(r#wire = "ax")]
                        A,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(crate_out.contains("open (crate) spec fn view"));
            assert!(crate_out.contains("open (crate) spec fn spec_wire_bytes"));
            assert!(!crate_out.contains("r#verin"));

            // Multibyte UTF-8 labels must use UTF-8 byte length (4 for "🦀", 2 for "é"), not char count (1).
            let utf8_out = expand(
                &quote!(),
                quote!(
                    pub enum EmojiSet {
                        #[verin(wire = "é")]
                        EAcute,
                        #[verin(wire = "🦀")]
                        Crab,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(utf8_out.contains("\"🦀\""));
            assert!(!utf8_out.contains("match __verin_sa ["));
            #[cfg(feature = "serde")]
            assert!(utf8_out.contains("4usize"));

            let dep_enum = expand(
                &quote!(),
                quote!(
                    #[deprecated]
                    pub enum DepSet {
                        A,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(dep_enum.contains("# [allow (deprecated)]"));
            let dep_var = expand(
                &quote!(),
                quote!(
                    pub enum DepVarSet {
                        A,
                        #[deprecated]
                        Old,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(dep_var.contains("# [allow (deprecated)]"));

            // Separate trait (`VerusClosedSet`) vs inherent (`impl #name`) ownership across
            // visibilities (including multi-segment `pub(in crate::outer)`), opt-in
            // `spec_wire_bytes`, and normal/raw/colliding variants (L199).
            let vis_cases = [
                (quote!(pub), "open", "pub open spec fn"),
                (quote!(pub(crate)), "open (crate)", "pub open (crate) spec fn"),
                (quote!(pub(super)), "open (super)", "pub open (super) spec fn"),
                (
                    quote!(pub(in crate::outer)),
                    "open (in crate :: outer)",
                    "pub open (in crate :: outer) spec fn",
                ),
                (quote!(pub(self)), "closed", "spec fn"),
                (quote!(pub(in self)), "closed", "spec fn"),
                (quote!(), "closed", "spec fn"),
            ];
            for (v, trait_vis, inherent_vis) in &vis_cases {
                let trait_hdr =
                    "impl :: verin :: __private :: __verus_internal :: VerusClosedSet for VisSet {";
                let inherent_hdr = "impl VisSet {";
                for opt_in in [false, true] {
                    let attr = if opt_in { quote!(spec_wire_bytes) } else { quote!() };
                    let rendered = expand(
                        &attr,
                        quote!(
                            #v enum VisSet {
                                #[verin(wire = "a")]
                                A,
                                #[verin(wire = "b")]
                                B,
                            }
                        ),
                    )
                    .unwrap()
                    .to_string();
                    let trait_bodies = extract_impl_bodies(&rendered, trait_hdr);
                    assert_eq!(trait_bodies.len(), 1);
                    assert!(
                        trait_bodies[0].contains(&format!("{trait_vis} spec fn spec_wire_bytes"))
                    );

                    let inherent_bodies = extract_impl_bodies(&rendered, inherent_hdr);
                    let has_inherent_wire = inherent_bodies
                        .iter()
                        .any(|b| b.contains(&format!("{inherent_vis} spec_wire_bytes")));
                    let has_any_inherent_wire =
                        inherent_bodies.iter().any(|b| b.contains("spec fn spec_wire_bytes"));
                    assert_eq!(has_inherent_wire, opt_in);
                    assert_eq!(has_any_inherent_wire, opt_in);
                }

                // Colliding variant (`spec_wire_bytes` or `r#spec_wire_bytes`) keeps the trait
                // method without emitting an inherent method, and rejects `spec_wire_bytes`.
                for variant in [quote!(spec_wire_bytes), quote!(r#spec_wire_bytes)] {
                    let plain = expand(
                        &quote!(),
                        quote!(
                            #v enum VisSet {
                                #[verin(wire = "a")]
                                #variant,
                                #[verin(wire = "b")]
                                Other,
                            }
                        ),
                    )
                    .unwrap()
                    .to_string();
                    let trait_bodies = extract_impl_bodies(&plain, trait_hdr);
                    assert_eq!(trait_bodies.len(), 1);
                    assert!(
                        trait_bodies[0].contains(&format!("{trait_vis} spec fn spec_wire_bytes"))
                    );
                    let inherent_bodies = extract_impl_bodies(&plain, inherent_hdr);
                    assert!(!inherent_bodies.iter().any(|b| b.contains("spec fn spec_wire_bytes")));

                    assert!(
                        expand(
                            &quote!(spec_wire_bytes),
                            quote!(
                                #v enum VisSet {
                                    #[verin(wire = "a")]
                                    #variant,
                                    #[verin(wire = "b")]
                                    Other,
                                }
                            ),
                        )
                        .is_err()
                    );
                }
            }

            // Fixed equal-length wire regressions for first, middle, last, and multi-byte UTF-8 differing byte (L200).
            for (w0, w1, expected_idx, len) in [
                ("aa", "ba", 0usize, 2usize),
                ("aba", "aca", 1, 3),
                ("aa", "ab", 1, 2),
                ("é", "ê", 1, 2),
            ] {
                let rendered = expand(
                    &quote!(),
                    quote!(
                        pub enum FixedDiff {
                            #[verin(wire = #w0)]
                            A,
                            #[verin(wire = #w1)]
                            B,
                            #[verin(wire = "z")]
                            Z,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                for idx in 0..len {
                    let needle = format!(
                        "match __verin_sa [{idx}usize as :: verin :: __private :: vstd :: prelude :: int]"
                    );
                    assert_eq!(rendered.contains(&needle), idx == expected_idx);
                }
                assert!(!rendered.contains("mod __verin_verus_"));
                assert!(!rendered.contains("use vstd :: prelude :: *"));
            }

            let gated = expand(
                &quote!(no_proptest, serde_cfg(feature = "s"), no_schemars),
                quote!(
                    pub enum Gated {
                        A,
                    }
                ),
            )
            .unwrap()
            .to_string();
            assert!(!gated.contains("Arbitrary for Gated"));
            assert!(!gated.contains("JsonSchema for Gated"));
            #[cfg(feature = "serde")]
            assert!(gated.contains("# [cfg (feature = \"s\")]"));
        }

        #[test]
        fn rejects_invalid_enum_shapes() {
            for (attr, item) in [
                (
                    quote!(extra),
                    quote!(
                        pub enum E {
                            A,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        fn not_enum() {}
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum G<T> {
                            A,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum Empty {}
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum NonUnit {
                            A(u8),
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum WithWhere
                        where
                            u8: Copy,
                        {
                            A,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum MethodCollision {
                            as_str,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum MethodCollisionMembers {
                            members,
                        }
                    ),
                ),
                (
                    quote!(),
                    quote!(
                        pub enum MethodCollisionParse {
                            parse,
                        }
                    ),
                ),
            ] {
                assert!(expand(&attr, item).is_err());
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rejects_invalid_and_duplicate_wire_attributes() {
            for item in [
                quote!(
                    pub enum Dup {
                        #[verin(wire = "x")]
                        A,
                        #[verin(wire = "x")]
                        B,
                    }
                ),
                // Nonadjacent duplicate wire label.
                quote!(
                    pub enum DupNonAdjacent {
                        #[verin(wire = "x")]
                        A,
                        Middle,
                        #[verin(wire = "x")]
                        B,
                    }
                ),
                // Explicit vs implicit collision in both orders, plus raw identifier `r#type`.
                quote!(
                    pub enum DupExplicitThenImplicit {
                        #[verin(wire = "Second")]
                        First,
                        Second,
                    }
                ),
                quote!(
                    pub enum DupImplicitThenExplicit {
                        First,
                        #[verin(wire = "First")]
                        Second,
                    }
                ),
                quote!(
                    pub enum DupRawIdent {
                        #[verin(wire = "type")]
                        A,
                        r#type,
                    }
                ),
                quote!(
                    pub enum DupAttr {
                        #[verin(wire = "x")]
                        #[verin(wire = "y")]
                        A,
                    }
                ),
                quote!(
                    pub enum DupGroupedConflict {
                        #[verin(wire = "first", wire = "economy")]
                        Seat,
                    }
                ),
                quote!(
                    pub enum DupGroupedReversed {
                        #[verin(wire = "economy", wire = "first")]
                        Seat,
                    }
                ),
                quote!(
                    pub enum DupGroupedSame {
                        #[verin(wire = "first", wire = "first")]
                        Seat,
                    }
                ),
                quote!(
                    pub enum BadAttr {
                        #[verin]
                        A,
                    }
                ),
                quote!(
                    pub enum BadKey {
                        #[verin(other = "x")]
                        A,
                    }
                ),
                quote!(
                    pub enum CfgVariant {
                        #[cfg(feature = "extra")]
                        A,
                    }
                ),
                quote!(
                    pub enum BadVal {
                        #[verin(wire = 123)]
                        A,
                    }
                ),
                quote!(
                    pub enum EmptyList {
                        #[verin()]
                        A,
                    }
                ),
                quote!(
                    pub enum NoEq {
                        #[verin(wire)]
                        A,
                    }
                ),
                quote!(
                    pub enum BadExpr {
                        #[verin(wire = )]
                        A,
                    }
                ),
                quote!(
                    #[derive(Debug, Deserialize)]
                    pub enum BadDeriveDe {
                        A,
                    }
                ),
                quote!(
                    #[cfg_attr(all(), derive(serde::Deserialize))]
                    pub enum BadCfgDe {
                        A,
                    }
                ),
                quote!(
                    pub enum NestedCfgVariant {
                        #[cfg_attr(all(), cfg(feature = "extra"))]
                        A,
                    }
                ),
                quote!(
                    pub enum CfgAttrVerinVariant {
                        #[cfg_attr(all(), verin(wire = "a"))]
                        A,
                    }
                ),
                quote!(
                    pub enum SuffixedWire {
                        #[verin(wire = "x"junk)]
                        A,
                    }
                ),
            ] {
                assert!(expand(&quote!(), item).is_err());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod expand {
        use proptest::prelude::*;

        #[test]
        fn compares_neighbours_for_wire_proofs() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&proptest::collection::vec("[abé]{0,5}", 4..16), |mut labels| {
                for (i, label) in labels.iter_mut().enumerate() {
                    label.push_str(&i.to_string());
                }
                let labels: Vec<_> = labels.iter().map(String::as_str).collect();
                super::super::check_wire_pairs(&labels);
                Ok(())
            })
            .unwrap();
        }
        use quote::{format_ident, quote};
        use verin_core::{And, AsciiLowercase, EachChar, LenChars, Refined, StrRule};

        use super::super::expand;

        #[cfg(feature = "serde")]
        #[test]
        fn limits_labels_by_longest_utf8_spelling_in_any_position() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1..=16usize, 0..3usize), |(width, position)| {
                let longest = "🦀".repeat(width);
                let mut wires = ["x", "é", "abc"];
                wires[position] = &longest;
                let [a, b, c] = wires;
                let output = expand(
                    &quote!(),
                    quote!(
                        enum Label {
                            #[verin(wire = #a)]
                            A,
                            #[verin(wire = #b)]
                            B,
                            #[verin(wire = #c)]
                            C,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let cap = format!(
                    "deserialize_closed_set_with_label (__verin_deserializer , {}usize ,",
                    longest.len()
                );
                prop_assert!(output.contains(&cap));
                Ok(())
            })
            .unwrap();
        }

        type LowerWire = Refined<String, StrRule<And<LenChars<1, 6>, EachChar<AsciiLowercase>>>>;

        /// Extracts brace-delimited bodies following `header` in token-stream string output.
        fn extract_impl_bodies<'a>(rendered: &'a str, header: &str) -> Vec<&'a str> {
            let mut bodies = Vec::new();
            let mut rest = rendered;
            while let Some(pos) = rest.find(header) {
                let after = &rest[pos + header.len()..];
                let mut depth = 1usize;
                let mut end = None;
                for (i, ch) in after.char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let end_idx = end.expect("balanced impl braces");
                bodies.push(&after[..end_idx]);
                rest = &after[end_idx + 1..];
            }
            bodies
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn valid_sets_emit_closed_set_and_duplicate_wires_fail(
                suffix in 1u32..500u32,
                vis_idx in 0usize..6usize,
                prefix_chars in proptest::collection::vec(any::<char>(), 0..=4),
                (a, b) in (any::<char>(), any::<char>()),
                suffix_chars in proptest::collection::vec(any::<char>(), 0..=4),
                wire_a in any::<LowerWire>(),
                wire_b in any::<LowerWire>(),
            ) {
                let wire_a = wire_a.into_inner();
                let wire_b = wire_b.into_inner();
                let name = format_ident!("Set{suffix}");
                let vis_cases: [(proc_macro2::TokenStream, &str, &str, &str, bool); 6] = [
                    (quote!(pub), "open", "pub open spec fn", "pub const fn refined_index", true),
                    (
                        quote!(pub(crate)),
                        "open (crate)",
                        "pub open (crate) spec fn",
                        "pub (crate) const fn refined_index",
                        false,
                    ),
                    (
                        quote!(pub(super)),
                        "open (super)",
                        "pub open (super) spec fn",
                        "pub (super) const fn refined_index",
                        false,
                    ),
                    (
                        quote!(pub(self)),
                        "closed",
                        "spec fn",
                        "pub (self) const fn refined_index",
                        false,
                    ),
                    (
                        quote!(pub(in self)),
                        "closed",
                        "spec fn",
                        "pub (in self) const fn refined_index",
                        false,
                    ),
                    (quote!(), "closed", "spec fn", "const fn refined_index", false),
                ];
                let (ref vis, trait_vis, inherent_vis, refined_sig, is_pub) = vis_cases[vis_idx];
                let trait_hdr = format!(
                    "impl :: verin :: __private :: __verus_internal :: VerusClosedSet for {name} {{"
                );
                let inherent_hdr = format!("impl {name} {{");

                let distinct_out = expand(
                    &quote!(),
                    quote!(
                        #[derive(Default)]
                        #vis enum #name {
                            /// Retained doc attr.
                            #[verin(wire = #wire_a)]
                            First,
                            Second,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let expected_impl = format!("impl :: verin :: ClosedSet for {name}");
                prop_assert!(distinct_out.contains(&expected_impl));
                let trait_view_sig = format!("{trait_vis} spec fn view");
                let trait_wire_sig = format!("{trait_vis} spec fn spec_wire_bytes");
                let inherent_wire_sig = format!("{inherent_vis} spec_wire_bytes");
                prop_assert!(distinct_out.contains(&trait_view_sig));
                prop_assert!(distinct_out.contains(refined_sig));
                prop_assert_eq!(distinct_out.contains("pub const fn refined_index"), is_pub);
                // Trait `spec_wire_bytes` is always emitted; inherent `spec_wire_bytes` is omitted
                // unless opted in via `#[verin::closed_set(spec_wire_bytes)]` (L199).
                let distinct_trait = extract_impl_bodies(&distinct_out, &trait_hdr);
                prop_assert_eq!(distinct_trait.len(), 1);
                prop_assert!(distinct_trait[0].contains(&trait_wire_sig));
                let distinct_inherent = extract_impl_bodies(&distinct_out, &inherent_hdr);
                prop_assert!(
                    !distinct_inherent.iter().any(|b| b.contains("spec fn spec_wire_bytes"))
                );

                let gated_out = expand(
                    &quote!(no_proptest, spec_wire_bytes, no_serde, schemars_cfg(feature = "schema")),
                    quote!(
                        #vis enum #name {
                            #[verin(wire = #wire_a)]
                            First,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                prop_assert!(!gated_out.contains("Arbitrary for"));
                prop_assert!(!gated_out.contains("Serialize for"));
                let gated_trait = extract_impl_bodies(&gated_out, &trait_hdr);
                prop_assert_eq!(gated_trait.len(), 1);
                prop_assert!(gated_trait[0].contains(&trait_wire_sig));
                let gated_inherent = extract_impl_bodies(&gated_out, &inherent_hdr);
                prop_assert!(gated_inherent.iter().any(|b| b.contains(&inherent_wire_sig)));

                // Exercise duplicate, unequal-length, equal-length (including 1-byte), and
                // independently drawn wire pairs through the same trait and proof-offset checks
                // so every branch executes deterministically regardless of proptest RNG (L200).
                let wire_longer = format!("{wire_a}z");
                let mut wire_same_len_bytes = wire_a.as_bytes().to_vec();
                wire_same_len_bytes[0] = b'a' + (wire_same_len_bytes[0] - b'a' + 1) % 26;
                let wire_same_len = String::from_utf8(wire_same_len_bytes).unwrap();
                for (left, right) in [
                    ("a", "b"),
                    (wire_a.as_str(), wire_a.as_str()),
                    (wire_a.as_str(), wire_longer.as_str()),
                    (wire_a.as_str(), wire_same_len.as_str()),
                    (wire_a.as_str(), wire_b.as_str()),
                ] {
                    let pair_res = expand(
                        &quote!(),
                        quote!(
                            #[derive(Default)]
                            #vis enum #name {
                                #[verin(wire = #left)]
                                First,
                                #[verin(wire = #right)]
                                Second,
                            }
                        ),
                    );
                    prop_assert_eq!(pair_res.is_ok(), left != right);
                    if let Ok(ts) = pair_res {
                        let rendered = ts.to_string();
                        let pair_trait = extract_impl_bodies(&rendered, &trait_hdr);
                        prop_assert_eq!(pair_trait.len(), 1);
                        prop_assert!(pair_trait[0].contains(&trait_wire_sig));
                        if left.len() == right.len() {
                            let first_diff = left
                                .bytes()
                                .zip(right.bytes())
                                .position(|(a, b)| a != b)
                                .unwrap();
                            for idx in 0..left.len() {
                                let needle = format!(
                                    "match __verin_sa [{idx}usize as :: verin :: __private :: vstd :: prelude :: int]"
                                );
                                prop_assert_eq!(rendered.contains(&needle), idx == first_diff);
                            }
                            prop_assert_eq!(rendered.matches("match __verin_sa [").count(), 1);
                        } else {
                            prop_assert!(!rendered.contains("match __verin_sa ["));
                        }
                    }
                }

                let prefix: String = prefix_chars.into_iter().collect();
                let suffix_tail: String = suffix_chars.into_iter().collect();
                // Swapping `a` and `b` keeps UTF-8 byte lengths equal; `x`/`y` breaks ties when `a == b`.
                let wire_left = format!("{prefix}{a}{b}x{suffix_tail}");
                let wire_right = format!("{prefix}{b}{a}y{suffix_tail}");
                let same_len_out = expand(
                    &quote!(),
                    quote!(
                        #vis enum #name {
                            #[verin(wire = #wire_left)]
                            First,
                            #[verin(wire = #wire_right)]
                            Second,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let same_trait = extract_impl_bodies(&same_len_out, &trait_hdr);
                prop_assert_eq!(same_trait.len(), 1);
                prop_assert!(same_trait[0].contains(&trait_wire_sig));
                let first_diff_byte = (0..wire_left.len())
                    .find(|&i| wire_left.as_bytes()[i] != wire_right.as_bytes()[i])
                    .unwrap();
                for idx in 0..wire_left.len() {
                    let needle = format!(
                        "match __verin_sa [{idx}usize as :: verin :: __private :: vstd :: prelude :: int]"
                    );
                    prop_assert_eq!(same_len_out.contains(&needle), idx == first_diff_byte);
                }
                prop_assert_eq!(same_len_out.matches("match __verin_sa [").count(), 1);
                prop_assert_eq!(same_len_out.matches("pub proof fn __verin_lemma_").count(), 3);
                prop_assert!(!same_len_out.contains("mod __verin_verus_"));

                // Variant literally named `spec_wire_bytes` keeps trait impl and omits inherent impl.
                let wire_coll_out = expand(
                    &quote!(),
                    quote!(
                        #vis enum #name {
                            #[r#verin(r#wire = #wire_a)]
                            spec_wire_bytes,
                            #[verin(wire = #wire_longer)]
                            Other,
                        }
                    ),
                )
                .unwrap()
                .to_string();
                let coll_trait = extract_impl_bodies(&wire_coll_out, &trait_hdr);
                prop_assert_eq!(coll_trait.len(), 1);
                prop_assert!(coll_trait[0].contains(&trait_wire_sig));
                let coll_inherent = extract_impl_bodies(&wire_coll_out, &inherent_hdr);
                prop_assert!(!coll_inherent.iter().any(|b| b.contains("spec fn spec_wire_bytes")));
                prop_assert!(!wire_coll_out.contains("r#verin"));

                let dep_enum = expand(
                    &quote!(),
                    quote!(#[deprecated] pub enum #name { A }),
                )
                .unwrap()
                .to_string();
                prop_assert!(dep_enum.contains("# [allow (deprecated)]"));
                let dep_var = expand(
                    &quote!(),
                    quote!(pub enum #name { A, #[deprecated] Old }),
                )
                .unwrap()
                .to_string();
                prop_assert!(dep_var.contains("# [allow (deprecated)]"));
            }

            #[test]
            fn rejects_every_malformed_closed_set_shape(suffix in 1u32..500u32) {
                let name = format_ident!("Bad{suffix}");
                for (attr, item) in [
                    (quote!(extra), quote!(pub enum #name { A })),
                    (quote!(123), quote!(pub enum #name { A })),
                    (quote!(no_proptest, no_proptest), quote!(pub enum #name { A })),
                    (quote!(spec_wire_bytes, spec_wire_bytes), quote!(pub enum #name { A })),
                    (quote!(no_proptest spec_wire_bytes), quote!(pub enum #name { A })),
                    (quote!(no_serde, no_serde), quote!(pub enum #name { A })),
                    (quote!(spec_wire_bytes), quote!(pub enum #name { spec_wire_bytes })),
                    (quote!(), quote!(fn #name() {})),
                    (quote!(), quote!(pub enum #name<T> { A })),
                    (quote!(), quote!(pub enum #name {})),
                    (quote!(), quote!(pub enum #name { A(u8) })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "x")] A, #[verin(wire = "x")] B })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "x")] A, Mid, #[verin(wire = "x")] B })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "Second")] First, Second })),
                    (quote!(), quote!(pub enum #name { First, #[verin(wire = "First")] Second })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "type")] A, r#type })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "x")] #[verin(wire = "y")] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "first", wire = "economy")] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "economy", wire = "first")] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "first", wire = "first")] A })),
                    (quote!(), quote!(pub enum #name { #[verin] A })),
                    (quote!(), quote!(pub enum #name { #[verin(other = "x")] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = 123)] A })),
                    (quote!(), quote!(pub enum #name { #[verin()] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire)] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = )] A })),
                    (quote!(), quote!(#[derive(Debug, Deserialize)] pub enum #name { A })),
                    (
                        quote!(),
                        quote!(pub enum #name { #[cfg(feature = "extra")] A }),
                    ),
                    (
                        quote!(),
                        quote!(#[cfg_attr(all(), derive(serde::Deserialize))] pub enum #name { A }),
                    ),
                    (quote!(), quote!(pub enum #name where u8: Copy { A })),
                    (quote!(), quote!(pub enum #name { #[cfg_attr(all(), cfg(test))] A })),
                    (quote!(), quote!(pub enum #name { #[cfg_attr(all(), verin(wire = "x"))] A })),
                    (quote!(), quote!(pub enum #name { #[verin(wire = "x"junk)] A })),
                    (quote!(), quote!(pub enum #name { as_str })),
                    (quote!(), quote!(pub enum #name { members })),
                    (quote!(), quote!(pub enum #name { parse })),
                    (quote!(), quote!(pub enum #name { refined_index })),
                    (quote!(), quote!(pub enum #name { verus_index })),
                    (quote!(), quote!(pub enum #name { verus_from_index })),
                    (quote!(), quote!(pub enum #name { verus_as_bytes })),
                    (quote!(), quote!(pub enum #name { verus_parse_bytes })),
                ] {
                    prop_assert!(expand(&attr, item).is_err());
                }
            }
        }
    }
}
