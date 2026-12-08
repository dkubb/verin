//! Implementation of `#[verin::closed_set]` for unit-variant enums.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Fields, ItemEnum, Lit, Meta, Token};

use crate::schema_emit::{emit_closed_set_arbitrary, emit_closed_set_json_schema};
use crate::serde_emit::emit_closed_set_serde;
use crate::verus_emit::child_mod_vis;

#[allow(clippy::too_many_lines)]
pub fn expand(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !attr.is_empty() {
        return Err(syn::Error::new(
            attr.span(),
            "`#[verin::closed_set]` does not accept attribute arguments",
        ));
    }

    let mut item_enum: ItemEnum = syn::parse2(item)?;
    if !item_enum.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_enum.generics.span(),
            "`#[verin::closed_set]` does not support generic enums",
        ));
    }
    if item_enum.variants.is_empty() {
        return Err(syn::Error::new(
            item_enum.ident.span(),
            "`#[verin::closed_set]` requires at least one unit variant",
        ));
    }

    let mut entries = Vec::with_capacity(item_enum.variants.len());
    let mut seen_wires = BTreeSet::new();

    for variant in &mut item_enum.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.fields.span(),
                "`#[verin::closed_set]` only supports unit variants",
            ));
        }

        let mut wire: Option<String> = None;
        let mut retained_attrs = Vec::with_capacity(variant.attrs.len());
        for attr in variant.attrs.drain(..) {
            if attr.path().is_ident("verin") {
                let parsed = parse_wire_attr(&attr)?;
                if wire.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "duplicate `#[verin(wire = ...)]` attribute on variant",
                    ));
                }
                wire = Some(parsed);
            } else {
                retained_attrs.push(attr);
            }
        }
        variant.attrs = retained_attrs;

        let wire_str = wire.unwrap_or_else(|| variant.ident.to_string());
        if !seen_wires.insert(wire_str.clone()) {
            return Err(syn::Error::new(
                variant.ident.span(),
                format!("duplicate `#[verin::closed_set]` wire value {wire_str:?}"),
            ));
        }
        entries.push((variant.ident.clone(), wire_str));
    }

    item_enum.attrs.push(syn::parse_quote!(#[allow(clippy::exhaustive_enums)]));
    let vis = &item_enum.vis;
    let name = &item_enum.ident;
    let count = entries.len();
    let idents: Vec<_> = entries.iter().map(|(id, _)| id).collect();
    let wires: Vec<_> = entries.iter().map(|(_, w)| w).collect();
    let indices: Vec<usize> = (0..count).collect();
    let max_wire_bytes = wires.iter().map(|w| w.len()).max().unwrap_or(0);
    let serde_impls = emit_closed_set_serde(name, max_wire_bytes);
    let schema_impls = emit_closed_set_json_schema(name);
    let arb_impls = emit_closed_set_arbitrary(name);
    let verus_mod = quote::format_ident!("__verin_verus_closed_{name}");
    let mvis = child_mod_vis(vis);
    let view_spec_vis =
        if matches!(vis, syn::Visibility::Public(_)) { quote!(open) } else { quote!(closed) };

    Ok(quote! {
        ::verin::__verin_if_not_verus! {
            #item_enum
        }

        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #item_enum
            }

            #[allow(non_snake_case, unused_imports, unreachable_pub)]
            mod #verus_mod {
                use super::*;
                use ::verin::__private::vstd::prelude::*;

                ::verin::__private::verus! {
                    impl View for #name {
                        type V = int;

                        #view_spec_vis spec fn view(&self) -> int {
                            match self {
                                #(Self::#idents => #indices as int,)*
                            }
                        }
                    }

                    impl #name {
                        /// Verified zero-based variant index in `0..COUNT`.
                        #[inline]
                        #[must_use]
                        #mvis fn verus_index(&self) -> (out: usize)
                            ensures
                                (out as int) == self@,
                                0 <= (out as int) && (out as int) < (#count as int),
                        {
                            match self {
                                #(Self::#idents => #indices,)*
                            }
                        }
                    }
                }
            }
        }

        impl ::verin::Value for #name {}

        #[allow(clippy::same_name_method)]
        impl #name {
            /// Canonical wire string for this variant.
            #[inline]
            #[must_use]
            #vis const fn as_str(self) -> &'static str {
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
            #vis fn parse(raw: &str) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                match raw {
                    #(#wires => ::core::result::Result::Ok(Self::#idents),)*
                    _ => ::core::result::Result::Err(::verin::ClosedSetError::new(raw)),
                }
            }
        }

        impl ::verin::ClosedSet for #name {
            const COUNT: usize = #count;

            #[inline]
            fn index(self) -> usize {
                match self {
                    #(Self::#idents => #indices,)*
                }
            }

            #[inline]
            fn as_str(self) -> &'static str {
                Self::as_str(self)
            }

            #[inline]
            fn members() -> &'static [Self] {
                Self::members()
            }

            #[inline]
            fn parse(raw: &str) -> ::core::result::Result<Self, ::verin::ClosedSetError<Self>> {
                Self::parse(raw)
            }
        }

        impl ::core::convert::AsRef<str> for #name {
            #[inline]
            fn as_ref(&self) -> &str {
                (*self).as_str()
            }
        }

        impl ::core::fmt::Display for #name {
            #[inline]
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str((*self).as_str())
            }
        }

        impl ::core::convert::TryFrom<&str> for #name {
            type Error = ::verin::ClosedSetError<Self>;

            #[inline]
            fn try_from(raw: &str) -> ::core::result::Result<Self, Self::Error> {
                Self::parse(raw)
            }
        }

        impl ::core::str::FromStr for #name {
            type Err = ::verin::ClosedSetError<Self>;

            #[inline]
            fn from_str(raw: &str) -> ::core::result::Result<Self, Self::Err> {
                Self::parse(raw)
            }
        }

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
        if meta.path.is_ident("wire") {
            let _: Token![=] = meta.input.parse()?;
            let expr: Expr = meta.input.parse()?;
            if let Expr::Lit(ExprLit { lit: Lit::Str(lit), .. }) = expr {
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
