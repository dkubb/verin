//! `serde::Serialize` and DoS-capped `serde::Deserialize` emission for
//! `verin-macros` expansions.

use proc_macro2::TokenStream;
#[cfg(feature = "serde")]
use quote::quote;
use syn::{Ident, Type};

/// Mark a generated Verin type as owning its inner field path when nested
/// beneath maps with custom keys.
#[cfg(feature = "serde")]
fn emit_map_value_path(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::MapValuePath for #name {
            type Mode = ::verin::__private::Labeled;
            type Key = ::verin::__private::Plain;
        }
    }
}

/// Emit `impl verin::WireInjective` and `impl verin::NonNullWire` for a domain
/// or closed set whose canonical `serde` wire representation is non-null and
/// injective with respect to equality.
#[cfg(feature = "serde")]
pub(crate) fn emit_wire_injective(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::WireInjective for #name {}
        impl ::verin::NonNullWire for #name {}
    }
}

#[cfg(not(feature = "serde"))]
pub(crate) fn emit_wire_injective(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

#[cfg(feature = "serde")]
fn clean_impl_generics(generics: &syn::Generics) -> syn::Generics {
    let mut clean = generics.clone();
    for tp in clean.type_params_mut() {
        tp.default = None;
    }
    clean
}

/// Emit `WireInjective` and `NonNullWire` delegating conditionally to
/// `<Self as ::verin::DomainType>::Raw` so wrapping `Vec<u8>` preserves
/// `WireInjective` while wrapping `Vec<Option<()>>` fails closed.
///
/// Non-generic wrappers keep the marker parameter because a trivially false
/// bound without any type parameter is a compile error, and no caller type
/// appears in scope there. Generic wrappers repeat caller types in `where`
/// bounds (which may hide names behind macros), so they declare no generated
/// parameter and bind `<Self as DomainType>::Raw` directly.
#[cfg(feature = "serde")]
pub(crate) fn emit_delegated_wire_injective(
    name: &Ident,
    generics: &syn::Generics,
    struct_extra_where: &[TokenStream],
) -> TokenStream {
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    if generics.params.is_empty() {
        let marker_ty = crate::fresh_hygienic_ident("__VerinWireMarker", &reserved);
        return quote! {
            impl<#marker_ty> ::verin::WireInjective<#marker_ty> for #name
            where
                <Self as ::verin::DomainType>::Raw: ::verin::WireInjective<#marker_ty>,
            {}
            impl<#marker_ty> ::verin::NonNullWire<#marker_ty> for #name
            where
                <Self as ::verin::DomainType>::Raw: ::verin::NonNullWire<#marker_ty>,
            {}
        };
    }
    crate::collect_generics_idents(generics, &mut reserved);
    crate::verus_emit::collect_token_idents(quote!(#(#struct_extra_where)*), &mut reserved);
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut wire_extra = struct_extra_where.to_vec();
    wire_extra.push(quote! { <Self as ::verin::DomainType>::Raw: ::verin::WireInjective });
    let wire_where = crate::extend_where_clause(base_where, &wire_extra);
    let mut non_null_extra = struct_extra_where.to_vec();
    non_null_extra.push(quote! { <Self as ::verin::DomainType>::Raw: ::verin::NonNullWire });
    let non_null_where = crate::extend_where_clause(base_where, &non_null_extra);
    quote! {
        const _: () = {
            #self_alias_def

            impl #impl_generics ::verin::WireInjective for #self_ref #ty_generics
            #wire_where
            {}
            impl #impl_generics ::verin::NonNullWire for #self_ref #ty_generics
            #non_null_where
            {}
        };
    }
}

#[cfg(not(feature = "serde"))]
pub(crate) fn emit_delegated_wire_injective(
    _name: &Ident,
    _generics: &syn::Generics,
    _struct_extra_where: &[TokenStream],
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl verin::WireKeyPreserving<Elem> for Checker` when a
/// `distinct_by(..., wire_key_preserving)` domain explicitly opts into `serde`.
#[cfg(feature = "serde")]
pub(crate) fn emit_wire_key_preserving(
    checker: &Ident,
    generics: &syn::Generics,
    elem_ty: &Type,
    struct_extra_where: &[TokenStream],
) -> TokenStream {
    let (impl_generics, _, base_where) = generics.split_for_impl();
    let where_clause = crate::extend_where_clause(base_where, struct_extra_where);
    quote! {
        impl #impl_generics ::verin::WireKeyPreserving<#elem_ty> for #checker #where_clause {}
    }
}

#[cfg(not(feature = "serde"))]
pub(crate) fn emit_wire_key_preserving(
    _checker: &Ident,
    _generics: &syn::Generics,
    _elem_ty: &Type,
    _struct_extra_where: &[TokenStream],
) -> TokenStream {
    TokenStream::new()
}

/// Reader selection derived from the parsed declaration rather than sniffing
/// predicate token text (which may contain arbitrary caller identifiers).
#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "serde"), allow(dead_code))]
pub(crate) enum RefinedReader<'a> {
    Rule(&'a TokenStream),
    Sequence(&'a TokenStream),
    Map(&'a TokenStream),
}

#[cfg(feature = "serde")]
impl<'a> RefinedReader<'a> {
    const fn predicate(self) -> &'a TokenStream {
        match self {
            Self::Rule(pred) | Self::Sequence(pred) | Self::Map(pred) => pred,
        }
    }
}

#[cfg(feature = "serde")]
fn emit_copy_dispatch_seed(
    seed_ident: &Ident,
    val_ty: &Ident,
    de_ty: &Ident,
    deserializer: &Ident,
    dispatch_var: &Ident,
) -> TokenStream {
    quote! {
        #[derive(::core::clone::Clone, ::core::marker::Copy)]
        struct #seed_ident<'a>(::verin::__private::FieldLabel<'a>);
        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de> for #seed_ident<'_> {
            type Value = #val_ty;

            #[inline]
            fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                self,
                #deserializer: #de_ty,
            ) -> ::core::result::Result<Self::Value, #de_ty::Error> {
                let #dispatch_var = ::verin::__private::SpecDispatch::<'de, #val_ty>::new();
                ::verin::__private::serde::de::DeserializeSeed::deserialize(
                    #dispatch_var[()](self.0),
                    #deserializer,
                )
            }
        }
    }
}

/// Maximum tuple arity supported by `verin::Value`.
#[cfg(feature = "serde")]
const MAX_TUPLE_WIDTH: usize = 8;

/// Returns the tuple arity when `ty` (after peeling outer parentheses/groups)
/// is a tuple supported by `verin::Value` (widths `2..=8`), or `0` otherwise.
#[cfg(feature = "serde")]
fn tuple_width(ty: &TokenStream) -> usize {
    syn::parse2::<Type>(ty.clone()).map_or(0, |ty| match crate::peel_type_wrappers(&ty) {
        Type::Tuple(tuple) if (2..=MAX_TUPLE_WIDTH).contains(&tuple.elems.len()) => {
            tuple.elems.len()
        }
        _ => 0,
    })
}

/// Emit transparent `Serialize` + `Deserialize` delegating to `self.0`
/// (`Refined<<Self as DomainType>::Raw, <Self as DomainType>::Predicate>`)
/// when the `serde` feature is enabled.
#[cfg(feature = "serde")]
pub fn emit_refined_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    emit_refined_serde_with_generics(
        name,
        &syn::Generics::default(),
        inner_ty,
        RefinedReader::Rule(pred_ty),
        &[],
        None,
    )
}

/// Emit transparent `Serialize` + `Deserialize` for a (possibly generic)
/// `Refined<Inner, Pred>` newtype wrapper when the `serde` feature is enabled.
#[cfg(feature = "serde")]
#[allow(clippy::too_many_lines)]
pub(crate) fn emit_refined_serde_with_generics(
    name: &Ident,
    generics: &syn::Generics,
    inner_ty: &Type,
    reader: RefinedReader<'_>,
    struct_extra_where: &[TokenStream],
    require_elem_wire_injective: Option<&Type>,
) -> TokenStream {
    let pred_ty = reader.predicate();
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::collect_generics_idents(generics, &mut reserved);
    crate::verus_emit::collect_token_idents(
        quote!(#inner_ty #pred_ty #(#struct_extra_where)*),
        &mut reserved,
    );
    let ser_ty = crate::fresh_hygienic_ident("__VerinSer", &reserved);
    let de_ty = crate::fresh_hygienic_ident("__VerinDe", &reserved);
    let item_de_ty = crate::fresh_hygienic_ident("__VerinItemDe", &reserved);
    let serializer = crate::fresh_hygienic_ident("__verin_serializer", &reserved);
    let deserializer = crate::fresh_hygienic_ident("__verin_deserializer", &reserved);
    let label_var = crate::fresh_hygienic_ident("__verin_label", &reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let dispatch_var = crate::fresh_hygienic_ident("__verin_dispatch", &reserved);
    let masks = crate::emit_local_masks(&[
        &serializer,
        &deserializer,
        &label_var,
        &raw_var,
        &err_var,
        &dispatch_var,
    ]);
    if generics.params.is_empty() {
        let map_path = emit_map_value_path(name);
        let wire_elem_guard = require_elem_wire_injective.map(|elem_ty| {
            let assert_fn = crate::fresh_hygienic_ident("__verin_assert_wire_elem", &reserved);
            let assert_t = crate::fresh_hygienic_ident("__VerinWireElem", &reserved);
            quote! {
                const fn #assert_fn<#assert_t: ::verin::WireInjective + ?::core::marker::Sized>() {}
                const _: () = #assert_fn::<#elem_ty>();
            }
        });
        let de_body = match reader {
            RefinedReader::Sequence(_) => {
                let elem_alias = crate::fresh_hygienic_ident("__VerinSerdeElem", &reserved);
                let elem_seed = crate::fresh_hygienic_ident("__VerinElemSeed", &reserved);
                let seed_def = emit_copy_dispatch_seed(
                    &elem_seed,
                    &elem_alias,
                    &item_de_ty,
                    &deserializer,
                    &dispatch_var,
                );
                quote! {
                    type #elem_alias = <<#name as ::verin::DomainType>::Raw as ::verin::__private::SeqCarrier>::Elem;
                    #seed_def
                    let #raw_var = ::verin::__private::deserialize_vec_with_policy_and_seed(
                        #deserializer,
                        <<Self as ::verin::DomainType>::Predicate as ::verin::DeserializeRule<
                            'de,
                            <Self as ::verin::DomainType>::Raw,
                        >>::CAP_POLICY,
                        #label_var,
                        #elem_seed(#label_var),
                    )?;
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(
                            ::verin::Refined::<
                                <Self as ::verin::DomainType>::Raw,
                                <Self as ::verin::DomainType>::Predicate,
                            >::try_new(#raw_var),
                            Self,
                        ),
                        |#err_var| {
                            ::verin::__private::FieldLabel::format_err(
                                #label_var,
                                ::core::format_args!("{:?}", #err_var),
                            )
                        },
                    )
                }
            }
            RefinedReader::Map(_) => {
                let k_alias = crate::fresh_hygienic_ident("__VerinSerdeKey", &reserved);
                let v_alias = crate::fresh_hygienic_ident("__VerinSerdeVal", &reserved);
                let k_seed = crate::fresh_hygienic_ident("__VerinKeySeed", &reserved);
                let v_seed = crate::fresh_hygienic_ident("__VerinValSeed", &reserved);
                let k_seed_def = emit_copy_dispatch_seed(
                    &k_seed,
                    &k_alias,
                    &item_de_ty,
                    &deserializer,
                    &dispatch_var,
                );
                let v_seed_def = emit_copy_dispatch_seed(
                    &v_seed,
                    &v_alias,
                    &item_de_ty,
                    &deserializer,
                    &dispatch_var,
                );
                quote! {
                    type #k_alias = <<#name as ::verin::DomainType>::Raw as ::verin::__private::MapCarrier>::Key;
                    type #v_alias = <<#name as ::verin::DomainType>::Raw as ::verin::__private::MapCarrier>::Value;
                    #k_seed_def
                    #v_seed_def
                    let #raw_var = ::verin::__private::deserialize_map_with_policy_and_seeds(
                        #deserializer,
                        <<Self as ::verin::DomainType>::Predicate as ::verin::DeserializeRule<
                            'de,
                            <Self as ::verin::DomainType>::Raw,
                        >>::CAP_POLICY,
                        #label_var,
                        #k_seed(#label_var),
                        #v_seed(#label_var),
                    )?;
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(
                            ::verin::Refined::<
                                <Self as ::verin::DomainType>::Raw,
                                <Self as ::verin::DomainType>::Predicate,
                            >::try_new(#raw_var),
                            Self,
                        ),
                        |#err_var| {
                            ::verin::__private::FieldLabel::format_err(
                                #label_var,
                                ::core::format_args!("{:?}", #err_var),
                            )
                        },
                    )
                }
            }
            RefinedReader::Rule(_) => {
                quote! {
                    ::core::result::Result::map(
                        <::verin::Refined<
                            <Self as ::verin::DomainType>::Raw,
                            <Self as ::verin::DomainType>::Predicate
                        > as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                            #deserializer,
                            #label_var,
                        ),
                        Self,
                    )
                }
            }
        };
        return quote! {
            const _: () = {
                #wire_elem_guard

                const _: () = {
                    #masks

                    impl ::verin::__private::serde::Serialize for #name {
                        #[inline]
                        fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                            &self,
                            #serializer: #ser_ty,
                        ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                            ::verin::__private::serde::Serialize::serialize(&self.0, #serializer)
                        }
                    }

                    #map_path

                    impl<'de> ::verin::__private::DeserializeLabeled<'de> for #name {
                        #[inline]
                        fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                            #deserializer: #de_ty,
                            #label_var: ::verin::__private::FieldLabel<'_>,
                        ) -> ::core::result::Result<Self, #de_ty::Error> {
                            #de_body
                        }
                    }

                    impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
                        #[inline]
                        fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                            #deserializer: #de_ty,
                        ) -> ::core::result::Result<Self, #de_ty::Error> {
                            <Self as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                                #deserializer,
                                ::verin::__private::FieldLabel::None,
                            )
                        }
                    }
                };
            };
        };
    }
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    let pred_alias = crate::fresh_hygienic_ident("__VerinSerdePred", &reserved);
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut used_lifetimes = std::collections::BTreeSet::new();
    crate::collect_lifetime_idents(
        quote!(#generics #base_where #inner_ty #pred_ty #(#struct_extra_where)*),
        &mut used_lifetimes,
    );
    let de_lt = crate::fresh_lifetime("de", &used_lifetimes);
    let mut de_generics = clean_impl_generics(generics);
    let mut de_params: syn::punctuated::Punctuated<syn::GenericParam, syn::Token![,]> =
        syn::punctuated::Punctuated::new();
    de_params.push(syn::parse_quote!(#de_lt));
    for param in de_generics.params {
        de_params.push(param);
    }
    de_generics.params = de_params;
    let (de_impl_generics, _, _) = de_generics.split_for_impl();
    let path_where = crate::extend_where_clause(base_where, struct_extra_where);
    let mut ser_extra = struct_extra_where.to_vec();
    if let Some(elem_ty) = require_elem_wire_injective {
        ser_extra.push(quote! { #elem_ty: ::verin::WireInjective });
    }
    ser_extra.push(
        quote! { ::verin::Refined<#inner_ty, #pred_alias>: ::verin::__private::serde::Serialize },
    );
    let ser_where = crate::extend_where_clause(base_where, &ser_extra);
    let mut de_extra = struct_extra_where.to_vec();
    if let Some(elem_ty) = require_elem_wire_injective {
        de_extra.push(quote! { #elem_ty: ::verin::WireInjective });
    }
    de_extra.push(
        quote! { ::verin::Refined<#inner_ty, #pred_alias>: ::verin::__private::DeserializeLabeled<#de_lt> },
    );
    let de_where = crate::extend_where_clause(base_where, &de_extra);
    quote! {
        const _: () = {
            #self_alias_def
            type #pred_alias = #pred_ty;

            const _: () = {
                #masks

                impl #impl_generics ::verin::__private::serde::Serialize for #self_ref #ty_generics
                #ser_where
                {
                    #[inline]
                    fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                        &self,
                        #serializer: #ser_ty,
                    ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                        ::verin::__private::serde::Serialize::serialize(&self.0, #serializer)
                    }
                }

                impl #impl_generics ::verin::__private::MapValuePath for #self_ref #ty_generics
                #path_where
                {
                    type Mode = ::verin::__private::Labeled;
                    type Key = ::verin::__private::Plain;
                }

                impl #de_impl_generics ::verin::__private::DeserializeLabeled<#de_lt> for #self_ref #ty_generics
                #de_where
                {
                    #[inline]
                    fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<#de_lt>>(
                        #deserializer: #de_ty,
                        #label_var: ::verin::__private::FieldLabel<'_>,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        ::core::result::Result::map(
                            <::verin::Refined<#inner_ty, #pred_alias> as ::verin::__private::DeserializeLabeled<#de_lt>>::deserialize_labeled(
                                #deserializer,
                                #label_var,
                            ),
                            Self,
                        )
                    }
                }

                impl #de_impl_generics ::verin::__private::serde::Deserialize<#de_lt> for #self_ref #ty_generics
                #de_where
                {
                    #[inline]
                    fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<#de_lt>>(
                        #deserializer: #de_ty,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        <Self as ::verin::__private::DeserializeLabeled<#de_lt>>::deserialize_labeled(
                            #deserializer,
                            ::verin::__private::FieldLabel::None,
                        )
                    }
                }
            };
        };
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_refined_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

#[cfg(not(feature = "serde"))]
pub(crate) fn emit_refined_serde_with_generics(
    _name: &Ident,
    _generics: &syn::Generics,
    _inner_ty: &Type,
    _reader: RefinedReader<'_>,
    _struct_extra_where: &[TokenStream],
    _require_elem_wire_injective: Option<&Type>,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + pre-allocation-capped `Deserialize` for a string domain.
#[cfg(feature = "serde")]
pub fn emit_string_serde(
    name: &Ident,
    cap_expr: &TokenStream,
    has_normalizers: bool,
) -> TokenStream {
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(cap_expr.clone(), &mut reserved);
    let cap_const = crate::fresh_hygienic_ident("__VERIN_STR_CAP", &reserved);
    let ser_ty = crate::fresh_hygienic_ident("__VerinSer", &reserved);
    let de_ty = crate::fresh_hygienic_ident("__VerinDe", &reserved);
    let serializer = crate::fresh_hygienic_ident("__verin_serializer", &reserved);
    let deserializer = crate::fresh_hygienic_ident("__verin_deserializer", &reserved);
    let raw = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let label_var = crate::fresh_hygienic_ident("__verin_label", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let map_path = emit_map_value_path(name);
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    let effective_cap = if has_normalizers {
        quote! { ::verin::__private::StrCap::with_normalization_slack(#cap_expr) }
    } else {
        cap_expr.clone()
    };
    let wire_impls = emit_wire_injective(name);
    quote! {
        #wire_impls

        const _: () = {
            const #cap_const: ::verin::__private::StrCap = #effective_cap;

            const _: () = {
                #masks

                impl ::verin::__private::serde::Serialize for #name {
                    #[inline]
                    fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                        &self,
                        #serializer: #ser_ty,
                    ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                        ::verin::__private::serde::Serializer::serialize_str(
                            #serializer,
                            ::verin::__private::String::as_str(Self::as_inner(self)),
                        )
                    }
                }

                #map_path

                impl<'de> ::verin::__private::DeserializeLabeled<'de> for #name {
                    #[inline]
                    fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                        #deserializer: #de_ty,
                        #label_var: ::verin::__private::FieldLabel<'_>,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        let #raw = ::verin::__private::deserialize_capped_string_with_label(
                            #deserializer,
                            #cap_const,
                            #label_var,
                        )?;
                        ::core::result::Result::map_err(
                            Self::try_new(#raw),
                            |#err_var| ::verin::__private::FieldLabel::format_err(#label_var, #err_var),
                        )
                    }
                }

                impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
                    #[inline]
                    fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                        #deserializer: #de_ty,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        <Self as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                            #deserializer,
                            ::verin::__private::FieldLabel::None,
                        )
                    }
                }
            };
        };
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_string_serde(
    _name: &Ident,
    _cap_expr: &TokenStream,
    _has_normalizers: bool,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + `Deserialize` for a `Decimal` domain when `decimal-serde`
/// is enabled.
///
/// Intentionally does **not** emit `WireInjective`: downstream
/// `rust_decimal/serde-float` feature unification can switch `Decimal::serialize`
/// from lossless string output to lossy `f64`.
#[cfg(feature = "decimal-serde")]
pub fn emit_decimal_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    emit_refined_serde(name, inner_ty, pred_ty)
}

#[cfg(not(feature = "decimal-serde"))]
pub fn emit_decimal_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + 2,048-byte-capped `Deserialize` for an `http_url` domain
/// when `url-serde` is enabled.
#[cfg(feature = "url-serde")]
pub fn emit_url_serde(name: &Ident) -> TokenStream {
    let ser_ty = crate::hygienic_ident("__VerinSer");
    let de_ty = crate::hygienic_ident("__VerinDe");
    let serializer = crate::hygienic_ident("__verin_serializer");
    let deserializer = crate::hygienic_ident("__verin_deserializer");
    let raw = crate::hygienic_ident("__verin_raw");
    let label_var = crate::hygienic_ident("__verin_label");
    let err_var = crate::hygienic_ident("__verin_err");
    let map_path = emit_map_value_path(name);
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    let wire_impls = emit_wire_injective(name);
    quote! {
        #wire_impls

        const _: () = {
            #masks

            impl ::verin::__private::serde::Serialize for #name {
                #[inline]
                fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                    &self,
                    #serializer: #ser_ty,
                ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                    ::verin::__private::serde::Serializer::serialize_str(
                        #serializer,
                        ::verin::__private::Url::as_str(Self::as_inner(self)),
                    )
                }
            }

            #map_path

            impl<'de> ::verin::__private::DeserializeLabeled<'de> for #name {
                #[inline]
                fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                    #deserializer: #de_ty,
                    #label_var: ::verin::__private::FieldLabel<'_>,
                ) -> ::core::result::Result<Self, #de_ty::Error> {
                    let #raw = ::verin::__private::deserialize_capped_string_with_label(
                        #deserializer,
                        ::verin::__private::StrCap::Bytes(::verin::HTTP_URL_MAX_LEN),
                        #label_var,
                    )?;
                    ::core::result::Result::map_err(
                        <Self as ::core::str::FromStr>::from_str(&#raw),
                        |#err_var| ::verin::__private::FieldLabel::format_err(#label_var, #err_var),
                    )
                }
            }

            impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
                #[inline]
                fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                    #deserializer: #de_ty,
                ) -> ::core::result::Result<Self, #de_ty::Error> {
                    <Self as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                        #deserializer,
                        ::verin::__private::FieldLabel::None,
                    )
                }
            }
        };
    }
}

#[cfg(not(feature = "url-serde"))]
pub fn emit_url_serde(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit transparent `Serialize` + `Deserialize` for a versioned UUID domain
/// delegating to `Refined<Inner, UuidVersion<V>>` when `uuid-serde` is enabled
/// (36-byte capped hyphenated string on human-readable formats, 16 raw bytes on
/// binary formats).
#[cfg(feature = "uuid-serde")]
pub fn emit_uuid_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    let wire_impls = emit_wire_injective(name);
    let serde_impls = emit_refined_serde(name, inner_ty, pred_ty);
    quote! { #wire_impls #serde_impls }
}

#[cfg(not(feature = "uuid-serde"))]
pub fn emit_uuid_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + wire-length-capped `Deserialize` for `#[verin::closed_set]`.
#[cfg(feature = "serde")]
pub fn emit_closed_set_serde(name: &Ident, max_wire_bytes: usize) -> TokenStream {
    let ser_ty = crate::hygienic_ident("__VerinSer");
    let de_ty = crate::hygienic_ident("__VerinDe");
    let serializer = crate::hygienic_ident("__verin_serializer");
    let deserializer = crate::hygienic_ident("__verin_deserializer");
    let raw = crate::hygienic_ident("__verin_raw");
    let label_var = crate::hygienic_ident("__verin_label");
    let err_var = crate::hygienic_ident("__verin_err");
    let map_path = emit_map_value_path(name);
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    let wire_impls = emit_wire_injective(name);
    quote! {
        #wire_impls

        const _: () = {
            #masks

            impl ::verin::__private::serde::Serialize for #name {
                #[inline]
                fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                    &self,
                    #serializer: #ser_ty,
                ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                    ::verin::__private::serde::Serializer::serialize_str(
                        #serializer,
                        <Self as ::verin::ClosedSet>::as_str(*self),
                    )
                }
            }

            #map_path

            impl<'de> ::verin::__private::DeserializeLabeled<'de> for #name {
                #[inline]
                fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                    #deserializer: #de_ty,
                    #label_var: ::verin::__private::FieldLabel<'_>,
                ) -> ::core::result::Result<Self, #de_ty::Error> {
                    let #raw = ::verin::__private::deserialize_capped_string_with_label(
                        #deserializer,
                        ::verin::__private::StrCap::Bytes(#max_wire_bytes),
                        #label_var,
                    )?;
                    ::core::result::Result::map_err(
                        <Self as ::verin::ClosedSet>::parse(&#raw),
                        |#err_var| ::verin::__private::FieldLabel::format_err(#label_var, #err_var),
                    )
                }
            }

            impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
                #[inline]
                fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                    #deserializer: #de_ty,
                ) -> ::core::result::Result<Self, #de_ty::Error> {
                    <Self as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                        #deserializer,
                        ::verin::__private::FieldLabel::None,
                    )
                }
            }
        };
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_closed_set_serde(_name: &Ident, _max_wire_bytes: usize) -> TokenStream {
    TokenStream::new()
}

/// Field metadata needed by `emit_model_serde`.
#[cfg_attr(not(feature = "serde"), allow(dead_code))]
pub struct ModelSerdeField<'a> {
    pub ident: &'a Ident,
    pub ty: TokenStream,
    pub reader: Option<RefinedReader<'a>>,
}

/// Emit strict flat-struct `Serialize` + DoS-capped `Deserialize` for
/// `#[verin::model]` (rejecting unknown, duplicate, and missing fields).
#[cfg(feature = "serde")]
#[allow(clippy::too_many_lines)]
pub fn emit_model_serde(
    name: &Ident,
    fields: &[ModelSerdeField<'_>],
    has_date_fields: bool,
    is_infallible: bool,
    field_allow: &TokenStream,
) -> TokenStream {
    #[cfg(not(feature = "chrono-serde"))]
    if has_date_fields {
        return TokenStream::new();
    }
    #[cfg(feature = "chrono-serde")]
    let _ = has_date_fields;

    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    for f in fields {
        reserved.insert(crate::unraw_ident(f.ident));
        crate::verus_emit::collect_token_idents(f.ty.clone(), &mut reserved);
        if let Some(reader) = f.reader {
            crate::verus_emit::collect_token_idents(reader.predicate().clone(), &mut reserved);
        }
    }

    let ser_ty = crate::fresh_hygienic_ident("__VerinSer", &reserved);
    let de_ty = crate::fresh_hygienic_ident("__VerinDe", &reserved);
    let key_de_ty = crate::fresh_hygienic_ident("__VerinKeyDe", &reserved);
    let acc_ty = crate::fresh_hygienic_ident("__VerinAccess", &reserved);
    let key_seed = crate::fresh_hygienic_ident("__VerinKeySeed", &reserved);
    let visitor = crate::fresh_hygienic_ident("__VerinVisitor", &reserved);
    let fields_const = crate::fresh_hygienic_ident("__VERIN_FIELDS", &reserved);
    let serializer = crate::fresh_hygienic_ident("__verin_serializer", &reserved);
    let deserializer = crate::fresh_hygienic_ident("__verin_deserializer", &reserved);
    let state = crate::fresh_hygienic_ident("__verin_state", &reserved);
    let map = crate::fresh_hygienic_ident("__verin_map", &reserved);
    let seq = crate::fresh_hygienic_ident("__verin_seq", &reserved);
    let key_var = crate::fresh_hygienic_ident("__verin_key", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let other_var = crate::fresh_hygienic_ident("__verin_other", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let hr_var = crate::fresh_hygienic_ident("__verin_human_readable", &reserved);
    let label_var = crate::fresh_hygienic_ident("__verin_label", &reserved);
    let dispatch_var = crate::fresh_hygienic_ident("__verin_dispatch", &reserved);

    let struct_name_str = crate::unraw_ident(name);
    let field_count = fields.len();
    let field_names: Vec<String> = fields.iter().map(|f| crate::unraw_ident(f.ident)).collect();
    let local_idents: Vec<Ident> = (0..fields.len())
        .map(|idx| crate::fresh_hygienic_ident(&format!("__verin_field_{idx}"), &reserved))
        .collect();
    let ty_aliases: Vec<Ident> = (0..fields.len())
        .map(|idx| crate::fresh_hygienic_ident(&format!("__VerinFieldTy{idx}"), &reserved))
        .collect();
    let pred_aliases: Vec<Option<Ident>> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            f.reader
                .map(|_| crate::fresh_hygienic_ident(&format!("__VerinFieldPred{idx}"), &reserved))
        })
        .collect();
    let seed_idents: Vec<Option<Ident>> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            (!matches!(f.reader, Some(RefinedReader::Rule(_))))
                .then(|| crate::fresh_hygienic_ident(&format!("__VerinFieldSeed{idx}"), &reserved))
        })
        .collect();
    let mut outer_type_defs = Vec::with_capacity(fields.len() * 2);
    for (idx, f) in fields.iter().enumerate() {
        let ty_alias = &ty_aliases[idx];
        let ty = &f.ty;
        outer_type_defs.push(quote! { type #ty_alias = #ty; });
        if let (Some(pred_alias), Some(reader)) = (&pred_aliases[idx], f.reader) {
            let pred_ty = reader.predicate();
            outer_type_defs.push(quote! { type #pred_alias = #pred_ty; });
        }
    }
    let item_de_ty = crate::fresh_hygienic_ident("__VerinItemDe", &reserved);
    let field_seed_defs: Vec<TokenStream> = fields
        .iter()
        .enumerate()
        .filter_map(|(idx, f)| {
            let seed_ident = seed_idents[idx].as_ref()?;
            let ty = &ty_aliases[idx];
            match (&pred_aliases[idx], f.reader) {
                (Some(pred), Some(RefinedReader::Sequence(_))) => {
                    let elem_alias =
                        crate::fresh_hygienic_ident(&format!("__VerinFieldElem{idx}"), &reserved);
                    let elem_seed =
                        crate::fresh_hygienic_ident(&format!("__VerinElemSeed{idx}"), &reserved);
                    let elem_seed_def = emit_copy_dispatch_seed(
                        &elem_seed,
                        &elem_alias,
                        &item_de_ty,
                        &deserializer,
                        &dispatch_var,
                    );
                    Some(quote! {
                        struct #seed_ident<'a>(::verin::__private::FieldLabel<'a>);
                        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de>
                            for #seed_ident<'_>
                        {
                            type Value = #ty;

                            #[inline]
                            fn deserialize<#key_de_ty: ::verin::__private::serde::Deserializer<'de>>(
                                self,
                                #deserializer: #key_de_ty,
                            ) -> ::core::result::Result<Self::Value, #key_de_ty::Error> {
                                type #elem_alias = <#ty as ::verin::__private::SeqCarrier>::Elem;
                                #elem_seed_def
                                let #val_var = ::verin::__private::deserialize_vec_with_policy_and_seed(
                                    #deserializer,
                                    <#pred as ::verin::DeserializeRule<'de, #ty>>::CAP_POLICY,
                                    self.0,
                                    #elem_seed(self.0),
                                )?;
                                ::core::result::Result::map_err(
                                    ::core::result::Result::map(
                                        ::verin::Refined::<#ty, #pred>::try_new(#val_var),
                                        ::verin::Refined::into_inner,
                                    ),
                                    |#err_var| {
                                        ::verin::__private::FieldLabel::format_err(
                                            self.0,
                                            ::core::format_args!("{:?}", #err_var),
                                        )
                                    },
                                )
                            }
                        }
                    })
                }
                (Some(pred), Some(RefinedReader::Map(_))) => {
                    let k_alias =
                        crate::fresh_hygienic_ident(&format!("__VerinFieldKey{idx}"), &reserved);
                    let v_alias =
                        crate::fresh_hygienic_ident(&format!("__VerinFieldVal{idx}"), &reserved);
                    let k_seed =
                        crate::fresh_hygienic_ident(&format!("__VerinKeySeed{idx}"), &reserved);
                    let v_seed =
                        crate::fresh_hygienic_ident(&format!("__VerinValSeed{idx}"), &reserved);
                    let k_seed_def = emit_copy_dispatch_seed(
                        &k_seed,
                        &k_alias,
                        &item_de_ty,
                        &deserializer,
                        &dispatch_var,
                    );
                    let v_seed_def = emit_copy_dispatch_seed(
                        &v_seed,
                        &v_alias,
                        &item_de_ty,
                        &deserializer,
                        &dispatch_var,
                    );
                    Some(quote! {
                        struct #seed_ident<'a>(::verin::__private::FieldLabel<'a>);
                        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de>
                            for #seed_ident<'_>
                        {
                            type Value = #ty;

                            #[inline]
                            fn deserialize<#key_de_ty: ::verin::__private::serde::Deserializer<'de>>(
                                self,
                                #deserializer: #key_de_ty,
                            ) -> ::core::result::Result<Self::Value, #key_de_ty::Error> {
                                type #k_alias = <#ty as ::verin::__private::MapCarrier>::Key;
                                type #v_alias = <#ty as ::verin::__private::MapCarrier>::Value;
                                #k_seed_def
                                #v_seed_def
                                let #val_var = ::verin::__private::deserialize_map_with_policy_and_seeds(
                                    #deserializer,
                                    <#pred as ::verin::DeserializeRule<'de, #ty>>::CAP_POLICY,
                                    self.0,
                                    #k_seed(self.0),
                                    #v_seed(self.0),
                                )?;
                                ::core::result::Result::map_err(
                                    ::core::result::Result::map(
                                        ::verin::Refined::<#ty, #pred>::try_new(#val_var),
                                        ::verin::Refined::into_inner,
                                    ),
                                    |#err_var| {
                                        ::verin::__private::FieldLabel::format_err(
                                            self.0,
                                            ::core::format_args!("{:?}", #err_var),
                                        )
                                    },
                                )
                            }
                        }
                    })
                }
                _ => {
                    // Dispatch each element of a written tuple individually so one plain
                    // sibling cannot drop field labels for constrained elements, while
                    // resolving element types through the field alias to stay macro-hygienic.
                    let width = tuple_width(&f.ty);
                    let body = if width == 0 {
                        quote! {
                            let #dispatch_var = ::verin::__private::SpecDispatch::<'de, #ty>::new();
                            ::verin::__private::serde::de::DeserializeSeed::deserialize(
                                #dispatch_var[()](self.0),
                                #deserializer,
                            )
                        }
                    } else {
                        let fresh = |prefix: &str, pos: usize| {
                            crate::fresh_hygienic_ident(&format!("{prefix}{idx}_{pos}"), &reserved)
                        };
                        let elems: Vec<Ident> =
                            (0..width).map(|pos| fresh("__VerinFieldElem", pos)).collect();
                        let seeds: Vec<Ident> =
                            (0..width).map(|pos| fresh("__VerinElemSeed", pos)).collect();
                        let slots = (0..width).map(proc_macro2::Literal::usize_unsuffixed);
                        let seed_defs = seeds.iter().zip(&elems).map(|(seed, elem)| {
                            emit_copy_dispatch_seed(
                                seed,
                                elem,
                                &item_de_ty,
                                &deserializer,
                                &dispatch_var,
                            )
                        });
                        quote! {
                            #(type #elems = <#ty as ::verin::__private::TupleElem<#slots>>::Elem;)*
                            #(#seed_defs)*
                            ::verin::__private::serde::de::DeserializeSeed::deserialize(
                                ::verin::__private::TupleSeeds((#(#seeds(self.0),)*)),
                                #deserializer,
                            )
                        }
                    };
                    Some(quote! {
                        struct #seed_ident<'a>(::verin::__private::FieldLabel<'a>);
                        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de> for #seed_ident<'_> {
                            type Value = #ty;

                            #[inline]
                            fn deserialize<#key_de_ty: ::verin::__private::serde::Deserializer<'de>>(
                                self,
                                #deserializer: #key_de_ty,
                            ) -> ::core::result::Result<Self::Value, #key_de_ty::Error> {
                                #body
                            }
                        }
                    })
                }
            }
        })
        .collect();
    let ser_map_fields: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = crate::unraw_ident(ident);
            quote! {
                ::verin::__private::serde::ser::SerializeMap::serialize_entry(
                    &mut #state,
                    #key,
                    &self.#ident,
                )?;
            }
        })
        .collect();
    let ser_fields: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = crate::unraw_ident(ident);
            quote! {
                ::verin::__private::serde::ser::SerializeStruct::serialize_field(
                    &mut #state,
                    #key,
                    &self.#ident,
                )?;
            }
        })
        .collect();

    let opt_decls: Vec<TokenStream> = ty_aliases
        .iter()
        .zip(&local_idents)
        .map(|(ty, local)| {
            quote! { let mut #local: ::core::option::Option<#ty> = ::core::option::Option::None; }
        })
        .collect();

    let match_arms: Vec<TokenStream> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let ty = &ty_aliases[idx];
            let local = &local_idents[idx];
            let key = crate::unraw_ident(f.ident);
            let next_val = if let Some(seed_ident) = &seed_idents[idx] {
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value_seed(
                        &mut #map,
                        #seed_ident(::verin::__private::FieldLabel::child(&self.label, #key)),
                    )?
                }
            } else {
                let pred_ty = pred_aliases[idx].as_ref();
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value_seed(
                        &mut #map,
                        ::verin::__private::LabeledRefinedFieldSeed::<#ty, #pred_ty>::with_field_label(
                            ::verin::__private::FieldLabel::child(&self.label, #key),
                        ),
                    )?
                }
            };
            quote! {
                #key => {
                    if ::core::option::Option::is_some(&#local) {
                        return ::core::result::Result::Err(
                            ::verin::__private::serde::de::Error::duplicate_field(#key),
                        );
                    }
                    #local = ::core::option::Option::Some(#next_val);
                }
            }
        })
        .collect();

    let unwrap_fields: Vec<TokenStream> = fields
        .iter()
        .zip(&local_idents)
        .map(|(f, local)| {
            let key = crate::unraw_ident(f.ident);
            quote! {
                let #local = ::core::option::Option::ok_or_else(#local, || {
                    ::verin::__private::serde::de::Error::missing_field(#key)
                })?;
            }
        })
        .collect();

    let seq_reads: Vec<TokenStream> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let ty = &ty_aliases[idx];
            let local = &local_idents[idx];
            let key = crate::unraw_ident(f.ident);
            let next_elem = if let Some(seed_ident) = &seed_idents[idx] {
                quote! {
                    ::verin::__private::serde::de::SeqAccess::next_element_seed(
                        &mut #seq,
                        #seed_ident(::verin::__private::FieldLabel::child(&self.label, #key)),
                    )?
                }
            } else {
                let pred_ty = pred_aliases[idx].as_ref();
                quote! {
                    ::verin::__private::serde::de::SeqAccess::next_element_seed(
                        &mut #seq,
                        ::verin::__private::LabeledRefinedFieldSeed::<#ty, #pred_ty>::with_field_label(
                            ::verin::__private::FieldLabel::child(&self.label, #key),
                        ),
                    )?
                }
            };
            quote! {
                let #local = match #next_elem {
                    ::core::option::Option::Some(#val_var) => #val_var,
                    ::core::option::Option::None => {
                        return ::core::result::Result::Err(
                            ::verin::__private::serde::de::Error::invalid_length(#idx, &self),
                        );
                    }
                };
            }
        })
        .collect();

    let max_field_key_bytes = field_names.iter().map(String::len).fold(64, usize::max);
    let expecting_msg = format!("struct `{struct_name_str}`");
    let build_model = if is_infallible {
        quote! { ::core::result::Result::Ok(#name::new(#(#local_idents),*)) }
    } else {
        quote! {
            ::core::result::Result::map_err(
                #name::try_new(#(#local_idents),*),
                |#err_var| ::verin::__private::FieldLabel::format_err(self.label, #err_var),
            )
        }
    };
    let mut mask_refs: Vec<&Ident> = vec![
        &serializer,
        &deserializer,
        &state,
        &map,
        &seq,
        &key_var,
        &val_var,
        &err_var,
        &other_var,
        &fmt_var,
        &hr_var,
        &label_var,
        &dispatch_var,
    ];
    mask_refs.extend(local_idents.iter());
    let map_path = emit_map_value_path(name);
    let masks = crate::emit_local_masks(&mask_refs);

    quote! {
        const _: () = {
            #(#outer_type_defs)*

            const _: () = {
                #masks

                impl ::verin::__private::serde::Serialize for #name {
                    #field_allow
                    fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                        &self,
                        #serializer: #ser_ty,
                    ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                        if ::verin::__private::serde::Serializer::is_human_readable(&#serializer) {
                            let mut #state = ::verin::__private::serde::Serializer::serialize_map(
                                #serializer,
                                ::core::option::Option::Some(#field_count),
                            )?;
                            #(#ser_map_fields)*
                            ::verin::__private::serde::ser::SerializeMap::end(#state)
                        } else {
                            let mut #state = ::verin::__private::serde::Serializer::serialize_struct(
                                #serializer,
                                #struct_name_str,
                                #field_count,
                            )?;
                            #(#ser_fields)*
                            ::verin::__private::serde::ser::SerializeStruct::end(#state)
                        }
                    }
                }

                #map_path

                impl<'de> ::verin::__private::DeserializeLabeled<'de> for #name {
                    fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                        #deserializer: #de_ty,
                        #label_var: ::verin::__private::FieldLabel<'_>,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        const #fields_const: &[&::core::primitive::str] = &[#(#field_names),*];

                        struct #key_seed<'a>(::verin::__private::FieldLabel<'a>);
                        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de>
                            for #key_seed<'_>
                        {
                            type Value = ::verin::__private::String;

                            fn deserialize<#key_de_ty: ::verin::__private::serde::Deserializer<'de>>(
                                self,
                                #deserializer: #key_de_ty,
                            ) -> ::core::result::Result<Self::Value, #key_de_ty::Error> {
                                ::verin::__private::deserialize_capped_string_with_label(
                                    #deserializer,
                                    ::verin::__private::StrCap::Bytes(#max_field_key_bytes),
                                    self.0,
                                )
                            }
                        }

                        #(#field_seed_defs)*

                        struct #visitor<'a> {
                            human_readable: ::core::primitive::bool,
                            label: ::verin::__private::FieldLabel<'a>,
                        }
                        impl<'de> ::verin::__private::serde::de::Visitor<'de> for #visitor<'_> {
                            type Value = #name;

                            fn expecting(
                                &self,
                                #fmt_var: &mut ::core::fmt::Formatter<'_>,
                            ) -> ::core::fmt::Result {
                                ::core::fmt::Formatter::write_str(#fmt_var, #expecting_msg)
                            }

                            fn visit_seq<#acc_ty: ::verin::__private::serde::de::SeqAccess<'de>>(
                                self,
                                mut #seq: #acc_ty,
                            ) -> ::core::result::Result<Self::Value, #acc_ty::Error> {
                                if self.human_readable {
                                    return ::core::result::Result::Err(
                                        ::verin::__private::serde::de::Error::invalid_type(
                                            ::verin::__private::serde::de::Unexpected::Seq,
                                            &self,
                                        ),
                                    );
                                }
                                #(#seq_reads)*
                                if ::core::option::Option::is_some(
                                    &::verin::__private::serde::de::SeqAccess::next_element::<
                                        ::verin::__private::serde::de::IgnoredAny,
                                    >(&mut #seq)?,
                                ) {
                                    return ::core::result::Result::Err(
                                        ::verin::__private::serde::de::Error::invalid_length(
                                            #field_count + 1,
                                            &self,
                                        ),
                                    );
                                }
                                #build_model
                            }

                            fn visit_map<#acc_ty: ::verin::__private::serde::de::MapAccess<'de>>(
                                self,
                                mut #map: #acc_ty,
                            ) -> ::core::result::Result<Self::Value, #acc_ty::Error> {
                                #(#opt_decls)*
                                while let ::core::option::Option::Some(#key_var) =
                                    ::verin::__private::serde::de::MapAccess::next_key_seed(
                                        &mut #map,
                                        #key_seed(self.label),
                                    )?
                                {
                                    match ::verin::__private::String::as_str(&#key_var) {
                                        #(#match_arms)*
                                        #other_var => {
                                            return ::core::result::Result::Err(
                                                ::verin::__private::serde::de::Error::unknown_field(
                                                    #other_var,
                                                    #fields_const,
                                                ),
                                            );
                                        }
                                    }
                                }
                                #(#unwrap_fields)*
                                #build_model
                            }
                        }

                        let #hr_var =
                            ::verin::__private::serde::Deserializer::is_human_readable(&#deserializer);
                        ::verin::__private::serde::Deserializer::deserialize_struct(
                            #deserializer,
                            #struct_name_str,
                            #fields_const,
                            #visitor { human_readable: #hr_var, label: #label_var },
                        )
                    }
                }

                impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
                    #[inline]
                    fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                        #deserializer: #de_ty,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        <Self as ::verin::__private::DeserializeLabeled<'de>>::deserialize_labeled(
                            #deserializer,
                            ::verin::__private::FieldLabel::None,
                        )
                    }
                }
            };
        };
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_model_serde(
    _name: &Ident,
    _fields: &[ModelSerdeField<'_>],
    _has_date_fields: bool,
    _is_infallible: bool,
    _field_allow: &TokenStream,
) -> TokenStream {
    TokenStream::new()
}

#[cfg(all(test, feature = "serde"))]
mod test_support {
    use proc_macro2::{TokenStream, TokenTree};
    use quote::{format_ident, quote};

    use super::{
        ModelSerdeField, RefinedReader, emit_model_serde, emit_refined_serde_with_generics,
    };

    pub fn method_calls(tokens: TokenStream) -> Vec<String> {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let is_call = |at: usize| {
            at.checked_sub(1).is_some_and(|dot| trees[dot].to_string() == ".")
                && trees.get(at + 1).is_some_and(|next| next.to_string().starts_with(['(', ':']))
        };
        trees
            .iter()
            .enumerate()
            .flat_map(|(at, tree)| match tree {
                TokenTree::Group(group) => method_calls(group.stream()),
                TokenTree::Ident(name) if is_call(at) => vec![name.to_string()],
                _ => Vec::new(),
            })
            .collect()
    }

    pub fn readers() -> Vec<TokenStream> {
        let rules = [
            quote!(::verin::AtMost<10>),
            quote!(::verin::LenItems<1, 4>),
            quote!(::verin::LenEntries<1, 4>),
        ];
        let rule = RefinedReader::Rule(&rules[0]);
        let sequence = RefinedReader::Sequence(&rules[1]);
        let map = RefinedReader::Map(&rules[2]);
        let name = format_ident!("Picks");
        let idents = ["rule", "items", "entries", "plain", "tuple"].map(|id| format_ident!("{id}"));
        let kinds = [
            (quote!(u8), Some(rule)),
            (quote!(Vec<u8>), Some(sequence)),
            (quote!(Map<u8, u8>), Some(map)),
            (quote!(u8), None),
            (quote!((u8, u8, u8)), None),
        ];
        let fields: Vec<_> = idents
            .iter()
            .zip(kinds)
            .map(|(ident, (ty, reader))| ModelSerdeField { ident, ty, reader })
            .collect();
        let models = [false, true]
            .map(|infallible| emit_model_serde(&name, &fields, false, infallible, &quote!()));
        let concrete = syn::Generics::default();
        let generic: syn::Generics = syn::parse_quote!(<T>);
        let domains = [
            (&concrete, syn::parse_quote!(u8), rule),
            (&concrete, syn::parse_quote!(Vec<u8>), sequence),
            (&concrete, syn::parse_quote!(Map<u8, u8>), map),
            (&generic, syn::parse_quote!(T), rule),
            (&generic, syn::parse_quote!(Vec<T>), sequence),
            (&generic, syn::parse_quote!(Map<T, T>), map),
        ]
        .map(|(generics, ty, reader)| {
            emit_refined_serde_with_generics(&name, generics, &ty, reader, &[], None)
        });
        models.into_iter().chain(domains).collect()
    }

    /// Compact representation (no whitespace) of one per-element seed reader:
    /// `SEED` dispatches `ELEM` through `SpecDispatch` and forwards `self.0`.
    const SEED_READER: &str = "structSEED<'a>(::verin::__private::FieldLabel<'a>);\
        impl<'de>::verin::__private::serde::de::DeserializeSeed<'de>forSEED<'_>{\
        typeValue=ELEM;#[inline]\
        fndeserialize<__VerinItemDe:::verin::__private::serde::Deserializer<'de>>\
        (self,__verin_deserializer:__VerinItemDe,)\
        ->::core::result::Result<Self::Value,__VerinItemDe::Error>{\
        let__verin_dispatch=::verin::__private::SpecDispatch::<'de,ELEM>::new();\
        ::verin::__private::serde::de::DeserializeSeed::deserialize(\
        __verin_dispatch[()](self.0),__verin_deserializer,)";

    /// Expands a model with `before` plain fields followed by a tuple field of
    /// `width` elements, returning `(observed, expected)` snapshots for the
    /// element type aliases, per-element seed structs, and `TupleSeeds` tuple.
    pub fn tuple_readers(before: usize, width: usize) -> (Vec<String>, Vec<String>) {
        let idents: Vec<_> = (0..=before).map(|idx| format_ident!("f{idx}")).collect();
        let written = (0..width).map(|pos| format_ident!("T{pos}"));
        let tuple = quote!((#(#written,)*));
        let fields: Vec<_> = idents
            .iter()
            .enumerate()
            .map(|(idx, ident)| {
                let ty = if idx == before { tuple.clone() } else { quote!(u8) };
                ModelSerdeField { ident, ty, reader: None }
            })
            .collect();
        let out: String =
            emit_model_serde(&format_ident!("Picks"), &fields, false, false, &quote!())
                .to_string()
                .split_whitespace()
                .collect();
        let found = [
            ("type__VerinFieldElem", ";"),
            ("struct__VerinElemSeed", "}}"),
            ("TupleSeeds(", ",))"),
        ]
        .iter()
        .flat_map(|&(start, end)| {
            out.split(start)
                .skip(1)
                .map(move |rest| format!("{start}{}", rest.split(end).next().unwrap_or_default()))
        })
        .collect();
        let supported = if (2..=8).contains(&width) { width } else { 0 };
        let elem = |pos: usize| format!("__VerinFieldElem{before}_{pos}");
        let seed = |pos: usize| format!("__VerinElemSeed{before}_{pos}");
        let source = format!("<__VerinFieldTy{before}as::verin::__private::TupleElem");
        let mut expected: Vec<String> =
            (0..supported).map(|pos| format!("type{}={source}<{pos}>>::Elem", elem(pos))).collect();
        expected.extend(
            (0..supported)
                .map(|pos| SEED_READER.replace("SEED", &seed(pos)).replace("ELEM", &elem(pos))),
        );
        let order: Vec<String> =
            (0..supported).map(|pos| format!("{}(self.0)", seed(pos))).collect();
        expected.extend((supported > 0).then(|| format!("TupleSeeds(({}", order.join(","))));
        (found, expected)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod emit_wire_injective {
        use quote::format_ident;

        use super::super::emit_wire_injective;

        #[test]
        fn emits_wire_injective_and_non_null_impls_according_to_feature() {
            let name = format_ident!("OrderId");
            let rendered = emit_wire_injective(&name).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("WireInjective for OrderId"));
                assert!(rendered.contains("NonNullWire for OrderId"));
            }
            #[cfg(not(feature = "serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_delegated_wire_injective {
        use quote::format_ident;

        use super::super::emit_delegated_wire_injective;

        #[test]
        fn emits_delegated_wire_injective_and_non_null_impls_according_to_feature() {
            let name = format_ident!("Bytes");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let rendered = emit_delegated_wire_injective(&name, &no_gen, &[]).to_string();
            let colliding = format_ident!("__VerinWireMarker");
            let colliding_rendered =
                emit_delegated_wire_injective(&colliding, &no_gen, &[]).to_string();
            let generic = emit_delegated_wire_injective(&name, &gen_t, &[]).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("WireInjective < __VerinWireMarker > for Bytes where < Self as :: verin :: DomainType > :: Raw : :: verin :: WireInjective < __VerinWireMarker >"));
                assert!(rendered.contains("NonNullWire < __VerinWireMarker > for Bytes where < Self as :: verin :: DomainType > :: Raw : :: verin :: NonNullWire < __VerinWireMarker >"));
                assert!(colliding_rendered.contains("impl < __VerinWireMarker_ > :: verin :: WireInjective < __VerinWireMarker_ > for __VerinWireMarker"));
                assert!(generic.contains("type __VerinSelf < __VerinP0 > = Bytes < __VerinP0 > ;"));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(colliding_rendered, "");
                assert_eq!(generic, "");
            }
        }

        #[test]
        fn generic_impl_declares_only_caller_parameters() {
            let name = format_ident!("Table");
            let mut generics: syn::Generics = syn::parse_quote!(<K: Ord, V = u8>);
            generics.where_clause = Some(syn::parse_quote!(where K: Tagged<hidden!()>));
            let value = quote::quote!(hidden!(): ::verin::Value);
            let rendered = emit_delegated_wire_injective(&name, &generics, &[value]).to_string();
            #[cfg(feature = "serde")]
            for marker in ["WireInjective", "NonNullWire"] {
                let expected = format!(
                    "impl < K : Ord , V > :: verin :: {marker} for __VerinSelf < K , V > \
                     where K : Tagged < hidden ! () > , hidden ! () : :: verin :: Value , \
                     < Self as :: verin :: DomainType > :: Raw : :: verin :: {marker} {{ }}"
                );
                assert!(rendered.contains(&expected), "{rendered}");
            }
            #[cfg(not(feature = "serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_wire_key_preserving {
        use quote::format_ident;

        use super::super::emit_wire_key_preserving;

        #[test]
        fn emits_wire_key_preserving_impl_according_to_feature() {
            let checker = format_ident!("__VerinDistinctItems");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let elem_ty: syn::Type = syn::parse_quote!(LineItem);
            let gen_elem: syn::Type = syn::parse_quote!(T);
            let rendered = emit_wire_key_preserving(&checker, &no_gen, &elem_ty, &[]).to_string();
            let generic = emit_wire_key_preserving(&checker, &gen_t, &gen_elem, &[]).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(
                    rendered.contains("WireKeyPreserving < LineItem > for __VerinDistinctItems")
                );
                assert!(generic.contains(
                    "impl < T > :: verin :: WireKeyPreserving < T > for __VerinDistinctItems"
                ));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(generic, "");
            }
        }
    }

    mod emit_refined_serde {
        use quote::{format_ident, quote};

        use super::super::{RefinedReader, emit_refined_serde, emit_refined_serde_with_generics};

        #[test]
        fn emits_refined_serde_according_to_feature() {
            let name = format_ident!("Percent");
            let ty: syn::Type = syn::parse_quote!(u8);
            let pred = quote!(::verin::AtMost<100>);
            let rendered = emit_refined_serde(&name, &ty, &pred).to_string();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let gen_ty: syn::Type = syn::parse_quote!(Vec<T>);
            let gen_pred = quote!(::verin::LenItems<0, 8>);
            let elem_u8: syn::Type = syn::parse_quote!(u8);
            let gen_elem: syn::Type = syn::parse_quote!(T);
            let generic = emit_refined_serde_with_generics(
                &name,
                &gen_t,
                &gen_ty,
                RefinedReader::Sequence(&gen_pred),
                &[],
                Some(&gen_elem),
            )
            .to_string();
            let concrete_wire = emit_refined_serde_with_generics(
                &name,
                &syn::Generics::default(),
                &ty,
                RefinedReader::Rule(&pred),
                &[],
                Some(&elem_u8),
            )
            .to_string();
            let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
            let vec_out = emit_refined_serde_with_generics(
                &name,
                &syn::Generics::default(),
                &vec_ty,
                RefinedReader::Sequence(&gen_pred),
                &[],
                None,
            )
            .to_string();
            let distinct_pred = quote!(::verin::Distinct);
            let distinct_out = emit_refined_serde_with_generics(
                &name,
                &syn::Generics::default(),
                &vec_ty,
                RefinedReader::Sequence(&distinct_pred),
                &[],
                None,
            )
            .to_string();
            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, u8>);
            let map_pred = quote!(::verin::LenEntries<1, 4>);
            let map_out = emit_refined_serde_with_generics(
                &name,
                &syn::Generics::default(),
                &map_ty,
                RefinedReader::Map(&map_pred),
                &[],
                None,
            )
            .to_string();
            let _ = (&vec_out, &distinct_out, &map_out);
            #[cfg(feature = "serde")]
            {
                assert!(vec_out.contains("deserialize_vec_with_policy_and_seed"));
                assert!(distinct_out.contains("deserialize_vec_with_policy_and_seed"));
                assert!(map_out.contains("deserialize_map_with_policy_and_seeds"));
            }
            let mut hrtb_gen: syn::Generics = syn::parse_quote!(<T>);
            hrtb_gen.where_clause = Some(syn::parse_quote!(where T: for<'de> Trait<'de>));
            let hrtb = emit_refined_serde_with_generics(
                &name,
                &hrtb_gen,
                &gen_ty,
                RefinedReader::Sequence(&gen_pred),
                &[],
                Some(&gen_elem),
            )
            .to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("Serialize for Percent"));
                assert!(rendered.contains("Deserialize < 'de > for Percent"));
                assert!(
                    generic.contains("type __VerinSelf < __VerinP0 > = Percent < __VerinP0 > ;")
                );
                assert!(generic.contains("Serialize for __VerinSelf < T >"));
                assert!(generic.contains("Deserialize < 'de > for __VerinSelf < T >"));
                assert!(generic.contains("MapValuePath for __VerinSelf < T >"));
                // `Serialize`, `DeserializeLabeled`, and `Deserialize` all require `WireInjective` (L13).
                assert_eq!(generic.matches("T : :: verin :: WireInjective").count(), 3);
                assert!(concrete_wire.contains("WireInjective"));
                // Higher-ranked `for<'de>` in `where` allocates fresh `'de_` (L74).
                assert!(hrtb.contains("Deserialize < 'de_ > for __VerinSelf < T >"));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(generic, "");
                assert_eq!(concrete_wire, "");
                assert_eq!(hrtb, "");
            }
        }

        #[test]
        fn ignores_colliding_bound_names_when_selecting_reader() {
            let name = format_ident!("DistinctUsers");
            let u8_ty: syn::Type = syn::parse_quote!(u8);
            let scalar_pred = quote!(::verin::AtMost<{ LenEntriesLimit::MAX }>);
            let scalar_out = emit_refined_serde(&name, &u8_ty, &scalar_pred).to_string();
            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, u8>);
            let map_pred = quote!(::verin::LenEntries<1, { Self::MAX }>);
            let map_out = emit_refined_serde_with_generics(
                &name,
                &syn::Generics::default(),
                &map_ty,
                RefinedReader::Map(&map_pred),
                &[],
                None,
            )
            .to_string();
            let _ = (&scalar_out, &map_out);
            #[cfg(feature = "serde")]
            {
                assert!(!scalar_out.contains("deserialize_vec_with_policy_and_seed"));
                assert!(!scalar_out.contains("deserialize_map_with_policy_and_seeds"));
                assert!(map_out.contains("deserialize_map_with_policy_and_seeds"));
                assert!(!map_out.contains("deserialize_vec_with_policy_and_seed"));
            }
        }
    }

    mod emit_string_serde {
        use quote::{format_ident, quote};

        use super::super::emit_string_serde;

        #[test]
        fn emits_string_serde_with_and_without_normalizers() {
            let name = format_ident!("FlightCode");
            let cap = quote!(::verin::__private::StrCap::Bytes(16));
            let without_norm = emit_string_serde(&name, &cap, false).to_string();
            let with_norm = emit_string_serde(&name, &cap, true).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(without_norm.contains("Serialize for FlightCode"));
                assert!(!without_norm.contains("with_normalization_slack"));
                assert!(with_norm.contains("with_normalization_slack"));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(without_norm, "");
                assert_eq!(with_norm, "");
            }
        }
    }

    mod emit_decimal_serde {
        use quote::{format_ident, quote};

        use super::super::emit_decimal_serde;

        #[test]
        fn emits_decimal_serde_according_to_feature() {
            let name = format_ident!("Price");
            let ty: syn::Type = syn::parse_quote!(Decimal);
            let pred = quote!(::verin::DecimalMaxScale<2>);
            let rendered = emit_decimal_serde(&name, &ty, &pred).to_string();
            #[cfg(feature = "decimal-serde")]
            {
                assert!(rendered.contains("Serialize for Price"));
                assert!(rendered.contains("Deserialize < 'de > for Price"));
                assert!(!rendered.contains("WireInjective"));
            }
            #[cfg(not(feature = "decimal-serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_url_serde {
        use quote::format_ident;

        use super::super::emit_url_serde;

        #[test]
        fn emits_url_serde_according_to_feature() {
            let name = format_ident!("WebhookUrl");
            let rendered = emit_url_serde(&name).to_string();
            #[cfg(feature = "url-serde")]
            {
                assert!(rendered.contains("Serialize for WebhookUrl"));
                assert!(rendered.contains("HTTP_URL_MAX_LEN"));
            }
            #[cfg(not(feature = "url-serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_uuid_serde {
        use quote::{format_ident, quote};

        use super::super::emit_uuid_serde;

        #[test]
        fn emits_uuid_serde_according_to_feature() {
            let name = format_ident!("OrderId");
            let ty: syn::Type = syn::parse_quote!(uuid::Uuid);
            let pred = quote!(::verin::UuidVersion<7u8>);
            let rendered = emit_uuid_serde(&name, &ty, &pred).to_string();
            #[cfg(feature = "uuid-serde")]
            {
                assert!(rendered.contains("Serialize for OrderId"));
                assert!(rendered.contains("Refined < < Self as :: verin :: DomainType > :: Raw , < Self as :: verin :: DomainType > :: Predicate >"));
            }
            #[cfg(not(feature = "uuid-serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_closed_set_serde {
        use quote::format_ident;

        use super::super::emit_closed_set_serde;

        #[test]
        fn emits_closed_set_serde_according_to_feature() {
            let name = format_ident!("CabinClass");
            let rendered = emit_closed_set_serde(&name, 12).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("Serialize for CabinClass"));
                assert!(rendered.contains("12usize"));
            }
            #[cfg(not(feature = "serde"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_model_serde {
        use quote::{format_ident, quote};

        use super::super::{ModelSerdeField, RefinedReader, emit_model_serde};

        #[cfg(feature = "serde")]
        #[test]
        fn readers_call_nothing_that_callers_trait_could_answer() {
            use super::super::test_support::{method_calls, readers};

            let control = quote!(a.0; a.b; a.c(d.e()); a.f::<u8>(1.5); a.r#read(); g("a.read()"););

            let generated: Vec<_> = readers().into_iter().map(method_calls).collect();

            assert_eq!(method_calls(control), ["c", "e", "f", "r#read"]);
            assert_eq!(generated, vec![Vec::<String>::new(); 8]);
        }

        #[cfg(feature = "serde")]
        #[test]
        fn reads_every_slot_of_every_tuple_width_with_its_own_reader() {
            use super::super::test_support::tuple_readers;

            let cases = (0..=1).flat_map(|before| (1..=9).map(move |width| (before, width)));

            let wrong: Vec<_> = cases
                .filter(|&(before, width)| {
                    let (found, expected) = tuple_readers(before, width);
                    found != expected
                })
                .collect();

            assert_eq!(wrong, []);
        }

        #[test]
        fn emits_model_serde_for_predicated_plain_empty_and_date_models() {
            let name = format_ident!("Booking");
            let f1 = format_ident!("start");
            let f2 = format_ident!("end");
            let f3 = format_ident!("items");
            let f4 = format_ident!("routes");
            let ty = quote!(u8);
            let scalar = quote!(::verin::AtMost<10>);
            let items = quote!(::verin::LenItems<1, 4>);
            let entries = quote!(::verin::LenEntries<1, 4>);
            let fields = [
                ModelSerdeField {
                    ident: &f1,
                    ty: ty.clone(),
                    reader: Some(RefinedReader::Rule(&scalar)),
                },
                ModelSerdeField { ident: &f2, ty, reader: None },
                ModelSerdeField {
                    ident: &f3,
                    ty: quote!(Vec<u8>),
                    reader: Some(RefinedReader::Sequence(&items)),
                },
                ModelSerdeField {
                    ident: &f4,
                    ty: quote!(BTreeMap<u8, u8>),
                    reader: Some(RefinedReader::Map(&entries)),
                },
            ];
            let plain_out = emit_model_serde(&name, &fields, false, false, &quote!()).to_string();
            let infallible_out =
                emit_model_serde(&name, &fields, false, true, &quote!()).to_string();
            let date_out = emit_model_serde(&name, &fields, true, false, &quote!()).to_string();
            let empty_out = emit_model_serde(&name, &[], false, false, &quote!()).to_string();

            #[cfg(feature = "serde")]
            {
                assert!(plain_out.contains("Serialize for Booking"));
                assert!(plain_out.contains("DeserializeLabeled < 'de > for Booking"));
                assert!(plain_out.contains("Booking :: try_new"));
                assert!(plain_out.contains("next_value_seed"));
                assert!(plain_out.contains("SpecDispatch"));
                assert!(plain_out.contains("DeserializeSeed :: deserialize"));
                assert!(plain_out.contains("deserialize_vec_with_policy_and_seed"));
                assert!(plain_out.contains("deserialize_map_with_policy_and_seeds"));
                assert!(plain_out.contains("deserialize_capped_string_with_label"));
                assert!(infallible_out.contains("Booking :: new"));
                assert!(!infallible_out.contains("Booking :: try_new"));
                assert!(empty_out.contains("Serialize for Booking"));
                #[cfg(feature = "chrono-serde")]
                assert!(date_out.contains("Serialize for Booking"));
                #[cfg(not(feature = "chrono-serde"))]
                assert_eq!(date_out, "");
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(plain_out, "");
                assert_eq!(infallible_out, "");
                assert_eq!(date_out, "");
                assert_eq!(empty_out, "");
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod emit_wire_injective {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_wire_injective;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_wire_injective_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("Wire{suffix}");
                let rendered = emit_wire_injective(&name).to_string();
                #[cfg(feature = "serde")]
                {
                    let expected_wi = format!("WireInjective for {name}");
                    let expected_nn = format!("NonNullWire for {name}");
                    prop_assert!(rendered.contains(&expected_wi));
                    prop_assert!(rendered.contains(&expected_nn));
                }
                #[cfg(not(feature = "serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_delegated_wire_injective {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_delegated_wire_injective;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_delegated_wire_injective_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("Wrap{suffix}");
                let no_gen = syn::Generics::default();
                let gen_t: syn::Generics = syn::parse_quote!(<T>);
                let rendered = emit_delegated_wire_injective(&name, &no_gen, &[]).to_string();
                let colliding = format_ident!("__VerinWireMarker");
                let colliding_rendered =
                    emit_delegated_wire_injective(&colliding, &no_gen, &[]).to_string();
                let generic = emit_delegated_wire_injective(&name, &gen_t, &[]).to_string();
                #[cfg(feature = "serde")]
                {
                    let expected_wi = format!("WireInjective < __VerinWireMarker > for {name} where < Self as :: verin :: DomainType > :: Raw : :: verin :: WireInjective < __VerinWireMarker >");
                    let expected_nn = format!("NonNullWire < __VerinWireMarker > for {name} where < Self as :: verin :: DomainType > :: Raw : :: verin :: NonNullWire < __VerinWireMarker >");
                    let expected_gen = format!("type __VerinSelf < __VerinP0 > = {name} < __VerinP0 > ;");
                    prop_assert!(rendered.contains(&expected_wi));
                    prop_assert!(rendered.contains(&expected_nn));
                    prop_assert!(colliding_rendered.contains("__VerinWireMarker_"));
                    prop_assert!(generic.contains(&expected_gen));
                    prop_assert!(generic.contains("for __VerinSelf < T >"));
                }
                #[cfg(not(feature = "serde"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(colliding_rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }

        #[test]
        fn names_no_generated_parameter_beside_any_caller_type() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let shape = (0_usize..=4, 0_usize..=3, proptest::bool::ANY);

            TestRunner::new(config)
                .run(&shape, |(arity, bounds, bounded)| {
                    let name = format_ident!("Table");
                    let params: Vec<syn::Ident> =
                        (0..arity).map(|idx| format_ident!("Caller{idx}")).collect();
                    let clause: Vec<_> = params
                        .iter()
                        .take(usize::from(bounded))
                        .map(|param| quote::quote!(#param: Tagged<hidden!()>))
                        .collect();
                    let extra: Vec<_> = (0..bounds.min(arity))
                        .map(|idx| {
                            let caller = format_ident!("hidden_{idx}");
                            quote::quote!(#caller!(): ::verin::Value)
                        })
                        .collect();
                    let mut generics: syn::Generics = syn::parse_quote!(<#(#params),*>);
                    generics.where_clause = Some(syn::parse_quote!(where #(#clause),*));
                    let rendered =
                        emit_delegated_wire_injective(&name, &generics, &extra).to_string();

                    #[cfg(feature = "serde")]
                    {
                        for marker in [format_ident!("WireInjective"), format_ident!("NonNullWire")]
                        {
                            let raw = quote::quote!(<Self as ::verin::DomainType>::Raw);
                            let expected = if arity == 0 {
                                quote::quote! {
                                    impl<__VerinWireMarker> ::verin::#marker<__VerinWireMarker> for Table
                                    where
                                        #raw: ::verin::#marker<__VerinWireMarker>,
                                    {}
                                }
                            } else {
                                quote::quote! {
                                    impl<#(#params),*> ::verin::#marker for __VerinSelf<#(#params),*>
                                    where
                                        #(#clause,)*
                                        #(#extra,)*
                                        #raw: ::verin::#marker
                                    {}
                                }
                            };
                            prop_assert!(rendered.contains(&expected.to_string()));
                        }
                        prop_assert_eq!(rendered.matches("impl <").count(), 2);
                    }
                    #[cfg(not(feature = "serde"))]
                    prop_assert!(rendered.is_empty());
                    Ok(())
                })
                .unwrap();
        }
    }

    mod emit_wire_key_preserving {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_wire_key_preserving;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_wire_key_preserving_for_any_checker_and_elem(suffix in 1u32..1000u32) {
                let checker = format_ident!("__VerinDistinct{suffix}");
                let no_gen = syn::Generics::default();
                let gen_t: syn::Generics = syn::parse_quote!(<T>);
                let elem_id = format_ident!("Elem{suffix}");
                let elem_ty: syn::Type = syn::parse_quote!(#elem_id);
                let gen_elem: syn::Type = syn::parse_quote!(T);
                let rendered =
                    emit_wire_key_preserving(&checker, &no_gen, &elem_ty, &[]).to_string();
                let generic =
                    emit_wire_key_preserving(&checker, &gen_t, &gen_elem, &[]).to_string();
                #[cfg(feature = "serde")]
                {
                    let expected = format!("WireKeyPreserving < {elem_id} > for {checker}");
                    let expected_gen = format!("impl < T > :: verin :: WireKeyPreserving < T > for {checker}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(generic.contains(&expected_gen));
                }
                #[cfg(not(feature = "serde"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }
    }

    mod emit_refined_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{RefinedReader, emit_refined_serde, emit_refined_serde_with_generics};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_serde_for_any_type_name(
                suffix in 1u32..1000u32,
                decoy_idx in 0usize..3usize,
            ) {
                let name = format_ident!("Ref{suffix}");
                let decoy_prefix = ["LenItems", "LenEntries", "Distinct"][decoy_idx];
                let decoy = format_ident!("{decoy_prefix}Bound{suffix}");
                let ty: syn::Type = syn::parse_quote!(u16);
                let pred = quote!(::verin::AtMost<{ #decoy::MAX }>);
                let rendered = emit_refined_serde(&name, &ty, &pred).to_string();
                let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
                let vec_pred = quote!(::verin::LenItems<0, { #decoy::MAX }>);
                let vec_out = emit_refined_serde_with_generics(
                    &name,
                    &syn::Generics::default(),
                    &vec_ty,
                    RefinedReader::Sequence(&vec_pred),
                    &[],
                    None,
                )
                .to_string();
                let map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, u8>);
                let map_pred = quote!(::verin::LenEntries<1, { #decoy::MAX }>);
                let map_out = emit_refined_serde_with_generics(
                    &name,
                    &syn::Generics::default(),
                    &map_ty,
                    RefinedReader::Map(&map_pred),
                    &[],
                    None,
                )
                .to_string();
                let _ = (&vec_out, &map_out);
                #[cfg(feature = "serde")]
                {
                    for (out, want_seq, want_map) in [
                        (&rendered, false, false),
                        (&vec_out, true, false),
                        (&map_out, false, true),
                    ] {
                        prop_assert_eq!(out.contains("deserialize_vec_with_policy_and_seed"), want_seq);
                        prop_assert_eq!(out.contains("deserialize_map_with_policy_and_seeds"), want_map);
                    }
                }
                let gen_t: syn::Generics = syn::parse_quote!(<T>);
                let gen_ty: syn::Type = syn::parse_quote!(Vec<T>);
                let gen_pred = quote!(::verin::LenItems<0, 8>);
                let generic = emit_refined_serde_with_generics(
                    &name,
                    &gen_t,
                    &gen_ty,
                    RefinedReader::Sequence(&gen_pred),
                    &[],
                    None,
                )
                .to_string();
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    let expected_gen = format!("type __VerinSelf < __VerinP0 > = {name} < __VerinP0 > ;");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(generic.contains(&expected_gen));
                    prop_assert!(generic.contains("Serialize for __VerinSelf < T >"));
                }
                #[cfg(not(feature = "serde"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }
    }

    mod emit_string_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_string_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn slack_matches_has_normalizers_flag(
                suffix in 1u32..1000u32,
                has_norm in any::<bool>(),
            ) {
                let name = format_ident!("Str{suffix}");
                let cap = quote!(::verin::__private::StrCap::Uncapped);
                let rendered = emit_string_serde(&name, &cap, has_norm).to_string();
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert_eq!(rendered.contains("with_normalization_slack"), has_norm);
                }
                #[cfg(not(feature = "serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_decimal_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_decimal_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_decimal_serde_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("Dec{suffix}");
                let ty: syn::Type = syn::parse_quote!(Decimal);
                let pred = quote!(::verin::DecimalMaxScale<4>);
                let rendered = emit_decimal_serde(&name, &ty, &pred).to_string();
                #[cfg(feature = "decimal-serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(!rendered.contains("WireInjective"));
                }
                #[cfg(not(feature = "decimal-serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_url_serde {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_url_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_url_serde_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("UrlDom{suffix}");
                let rendered = emit_url_serde(&name).to_string();
                #[cfg(feature = "url-serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                }
                #[cfg(not(feature = "url-serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_uuid_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_uuid_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_uuid_serde_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("UuidDom{suffix}");
                let ty: syn::Type = syn::parse_quote!(uuid::Uuid);
                let pred = quote!(::verin::UuidVersion<4u8>);
                let rendered = emit_uuid_serde(&name, &ty, &pred).to_string();
                #[cfg(feature = "uuid-serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(rendered.contains("Refined < < Self as :: verin :: DomainType > :: Raw , < Self as :: verin :: DomainType > :: Predicate >"));
                }
                #[cfg(not(feature = "uuid-serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_closed_set_serde {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_closed_set_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_closed_set_serde_for_any_max_bytes(
                suffix in 1u32..1000u32,
                max_bytes in 0usize..256usize,
            ) {
                let name = format_ident!("Closed{suffix}");
                let rendered = emit_closed_set_serde(&name, max_bytes).to_string();
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    let expected_bytes = format!("{max_bytes}usize");
                    prop_assert!(rendered.contains(&expected_bytes));
                }
                #[cfg(not(feature = "serde"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_model_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{ModelSerdeField, RefinedReader, emit_model_serde};

        /// `verin::Value` supports tuple widths 2..=8: each slot receives its
        /// own element seed reader, while unsupported widths emit none.
        #[cfg(feature = "serde")]
        #[test]
        fn reads_each_element_of_any_supported_tuple_with_its_own_reader() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };

            TestRunner::new(config)
                .run(&(0_usize..4, 1_usize..=9), |(before, width)| {
                    let (found, expected) =
                        super::super::test_support::tuple_readers(before, width);

                    prop_assert_eq!(found, expected);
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
            fn emits_model_serde_for_any_field_shape(
                suffix in 1u32..500u32,
                has_dates in any::<bool>(),
            ) {
                let name = format_ident!("Model{suffix}");
                let f_pred = format_ident!("pred_{suffix}");
                let f_plain = format_ident!("plain_{suffix}");
                let f_vec = format_ident!("vec_{suffix}");
                let f_map = format_ident!("map_{suffix}");
                let ty = quote!(u8);
                let scalar = quote!(::verin::AtMost<10>);
                let items = quote!(::verin::LenItems<1, 4>);
                let entries = quote!(::verin::LenEntries<1, 4>);
                let fields = [
                    ModelSerdeField {
                        ident: &f_pred,
                        ty: ty.clone(),
                        reader: Some(RefinedReader::Rule(&scalar)),
                    },
                    ModelSerdeField { ident: &f_plain, ty, reader: None },
                    ModelSerdeField {
                        ident: &f_vec,
                        ty: quote!(Vec<u8>),
                        reader: Some(RefinedReader::Sequence(&items)),
                    },
                    ModelSerdeField {
                        ident: &f_map,
                        ty: quote!(BTreeMap<u8, u8>),
                        reader: Some(RefinedReader::Map(&entries)),
                    },
                ];
                let rendered =
                    emit_model_serde(&name, &fields, has_dates, false, &quote!()).to_string();
                let infallible_rendered =
                    emit_model_serde(&name, &fields, has_dates, true, &quote!()).to_string();
                let empty_rendered =
                    emit_model_serde(&name, &[], has_dates, false, &quote!()).to_string();
                #[cfg(feature = "serde")]
                {
                    #[cfg(not(feature = "chrono-serde"))]
                    if has_dates {
                        prop_assert!(rendered.is_empty());
                        prop_assert!(infallible_rendered.is_empty());
                        prop_assert!(empty_rendered.is_empty());
                    } else {
                        let expected = format!("Serialize for {name}");
                        prop_assert!(rendered.contains(&expected));
                        prop_assert!(infallible_rendered.contains(&expected));
                        let expected_new = format!("{name} :: new");
                        prop_assert!(infallible_rendered.contains(&expected_new));
                        let expected_empty = format!("Serialize for {name}");
                        prop_assert!(empty_rendered.contains(&expected_empty));
                    }
                    #[cfg(feature = "chrono-serde")]
                    {
                        let expected = format!("Serialize for {name}");
                        prop_assert!(rendered.contains(&expected));
                        prop_assert!(rendered.contains("DeserializeLabeled"));
                        prop_assert!(rendered.contains("next_value_seed"));
                        prop_assert!(rendered.contains("SpecDispatch"));
                        prop_assert!(rendered.contains("deserialize_vec_with_policy_and_seed"));
                        prop_assert!(rendered.contains("deserialize_map_with_policy_and_seeds"));
                        prop_assert!(rendered.contains("deserialize_capped_string_with_label"));
                        let expected_new = format!("{name} :: new");
                        prop_assert!(infallible_rendered.contains(&expected_new));
                        let expected_empty = format!("Serialize for {name}");
                        prop_assert!(empty_rendered.contains(&expected_empty));
                    }
                }
                #[cfg(not(feature = "serde"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(infallible_rendered.is_empty());
                    prop_assert!(empty_rendered.is_empty());
                }
            }
        }
    }
}
