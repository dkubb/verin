//! `serde::Serialize` and DoS-capped `serde::Deserialize` emission for
//! `verin-macros` expansions.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Ident, Type};

/// Emit `impl verin::WireInjective` and `impl verin::NonNullWire` for a domain
/// or closed set whose canonical `serde` wire representation is non-null and
/// injective with respect to equality.
pub(crate) fn emit_wire_injective(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::WireInjective for #name {}
        impl ::verin::NonNullWire for #name {}
    }
}

/// Emit a compile-time `WireInjective` assertion for the element type of a
/// non-generic `distinct` vector domain so acceptance is identical with and
/// without the `serde` Cargo feature.
pub(crate) fn emit_distinct_wire_guard(
    name: &Ident,
    reserved: &std::collections::BTreeSet<String>,
) -> TokenStream {
    let assert_fn = crate::fresh_hygienic_ident("__verin_assert_wire_elem", reserved);
    let assert_t = crate::fresh_hygienic_ident("__VerinWireElem", reserved);
    quote! {
        const _: () = {
            const fn #assert_fn<#assert_t: ::verin::WireInjective + ?::core::marker::Sized>() {}
            #assert_fn::<<<#name as ::verin::DomainType>::Raw as ::verin::__private::SeqCarrier>::Elem>();
        };
    }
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
    // State the projection prerequisite so Rust does not require Value on each
    // component of a tuple already bounded as a whole.
    let mut wire_extra = struct_extra_where.to_vec();
    wire_extra.push(quote! { Self: ::verin::DomainType });
    wire_extra.push(quote! { <Self as ::verin::DomainType>::Raw: ::verin::WireInjective });
    let wire_where = crate::extend_where_clause(base_where, &wire_extra);
    let mut non_null_extra = struct_extra_where.to_vec();
    non_null_extra.push(quote! { Self: ::verin::DomainType });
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

/// Emit `impl verin::WireKeyPreserving<Elem> for #checker::Checker<Owner>` when a
/// `distinct_by(..., wire_key_preserving)` domain explicitly opts into `serde`.
#[cfg(feature = "serde")]
pub(crate) fn emit_wire_key_preserving(checker: &Ident) -> TokenStream {
    quote! {
        impl<Owner: #checker::Key<Elem>, Elem: ::verin::Value> ::verin::WireKeyPreserving<Elem> for #checker::Checker<Owner> {}
    }
}

#[cfg(not(feature = "serde"))]
pub(crate) fn emit_wire_key_preserving(_checker: &Ident) -> TokenStream {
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
fn alloc_seed_var(
    base: &str,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> Ident {
    let ident = crate::fresh_hygienic_ident(base, reserved);
    masks.entry(ident.to_string()).or_insert_with(|| ident.clone());
    ident
}

#[cfg(feature = "serde")]
fn seed_tuple_tag(len: usize) -> TokenStream {
    match len {
        2 => quote!(::verin::__private::SeedTagTup2),
        3 => quote!(::verin::__private::SeedTagTup3),
        4 => quote!(::verin::__private::SeedTagTup4),
        5 => quote!(::verin::__private::SeedTagTup5),
        6 => quote!(::verin::__private::SeedTagTup6),
        7 => quote!(::verin::__private::SeedTagTup7),
        _ => quote!(::verin::__private::SeedTagTup8),
    }
}

#[cfg(feature = "serde")]
enum SeedShape<'a> {
    Unary(TokenStream, &'a Type),
    Binary(TokenStream, &'a Type, &'a Type),
    CowSlice(&'a Type),
    Tuple(&'a syn::punctuated::Punctuated<Type, syn::Token![,]>),
}

#[cfg(feature = "serde")]
fn classify_seed_shape<'a>(kind: &'a crate::container_path::ContainerKind<'a>) -> SeedShape<'a> {
    use crate::container_path::ContainerKind;
    match *kind {
        ContainerKind::Option(inner) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagOpt), inner)
        }
        ContainerKind::Box(inner) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagBox), inner)
        }
        ContainerKind::BoxSlice(elem) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagBoxSlice), elem)
        }
        ContainerKind::CowOther(inner) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagCow), inner)
        }
        ContainerKind::CowSlice(elem) => SeedShape::CowSlice(elem),
        ContainerKind::Vec(elem) => SeedShape::Unary(quote!(::verin::__private::SeedTagVec), elem),
        ContainerKind::Array(elem) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagArr), elem)
        }
        ContainerKind::BTreeSet(elem) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagSet), elem)
        }
        ContainerKind::BTreeMap(k, v) => {
            SeedShape::Binary(quote!(::verin::__private::SeedTagMap), k, v)
        }
        ContainerKind::TotalMap(val) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagTotalMap), val)
        }
        ContainerKind::Result(ok, err) => {
            SeedShape::Binary(quote!(::verin::__private::SeedTagRes), ok, err)
        }
        ContainerKind::RefinedVec(elem) => {
            SeedShape::Unary(quote!(::verin::__private::SeedTagRefinedVec), elem)
        }
        ContainerKind::RefinedMap(k, v) => {
            SeedShape::Binary(quote!(::verin::__private::SeedTagRefinedMap), k, v)
        }
        ContainerKind::Tuple(elems) => SeedShape::Tuple(elems),
    }
}

#[cfg(feature = "serde")]
fn emit_composed_seed(
    ty: &Type,
    carrier: &TokenStream,
    depth: usize,
    reserved: &std::collections::BTreeSet<String>,
    masks: &mut std::collections::BTreeMap<String, Ident>,
) -> TokenStream {
    use crate::container_path::classify_container;

    let Some(kind) = classify_container(ty) else {
        return quote! {
            ::verin::__private::seed_leaf(
                &::verin::__private::seed_on(&(#carrier), ::verin::__private::SeedLeaf)[()],
            )
        };
    };
    match classify_seed_shape(&kind) {
        SeedShape::Unary(tag, inner) => {
            let d = alloc_seed_var(&format!("__verin_sd_{depth}"), reserved, masks);
            let body = emit_composed_seed(inner, &quote!(#d), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::seed_run(
                    &::verin::__private::seed_on(&(#carrier), #tag)[()],
                    |#d| #body,
                )
            }
        }
        SeedShape::Binary(tag, first, second) => {
            let dk = alloc_seed_var(&format!("__verin_sk_{depth}"), reserved, masks);
            let dv = alloc_seed_var(&format!("__verin_sv_{depth}"), reserved, masks);
            let bk = emit_composed_seed(first, &quote!(#dk), depth + 1, reserved, masks);
            let bv = emit_composed_seed(second, &quote!(#dv), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::seed_run2(
                    &::verin::__private::seed_on(&(#carrier), #tag)[()],
                    |#dk| #bk,
                    |#dv| #bv,
                )
            }
        }
        SeedShape::CowSlice(elem) => {
            let d = alloc_seed_var(&format!("__verin_sd_{depth}"), reserved, masks);
            let inner_d = alloc_seed_var(&format!("__verin_sv_{depth}"), reserved, masks);
            let body = emit_composed_seed(elem, &quote!(#inner_d), depth + 1, reserved, masks);
            quote! {
                ::verin::__private::seed_run(
                    &::verin::__private::seed_on(&(#carrier), ::verin::__private::SeedTagCow)[()],
                    |#d| {
                        ::verin::__private::seed_run(
                            &::verin::__private::seed_on(&#d, ::verin::__private::SeedTagVec)[()],
                            |#inner_d| #body,
                        )
                    },
                )
            }
        }
        SeedShape::Tuple(elems) => {
            let tag = seed_tuple_tag(elems.len());
            let vars: Vec<Ident> = (0..elems.len())
                .map(|i| alloc_seed_var(&format!("__verin_st_{depth}_{i}"), reserved, masks))
                .collect();
            let bodies: Vec<TokenStream> = elems
                .iter()
                .zip(&vars)
                .map(|(elem, var)| {
                    emit_composed_seed(elem, &quote!(#var), depth + 1, reserved, masks)
                })
                .collect();
            quote! {
                ::verin::__private::seed_run(
                    &::verin::__private::seed_on(&(#carrier), #tag)[()],
                    |(#(#vars,)*)| (#(#bodies,)*),
                )
            }
        }
    }
}

#[cfg(feature = "serde")]
struct SeedEmitCtx<'a> {
    inner_ty: Option<&'a Type>,
    reserved: &'a std::collections::BTreeSet<String>,
    masks: &'a mut std::collections::BTreeMap<String, Ident>,
}

#[cfg(feature = "serde")]
fn emit_copy_labeled_seed(
    seed_ident: &Ident,
    val_ty: &Ident,
    de_ty: &Ident,
    deserializer: &Ident,
    label_var: &Ident,
    dispatch_var: &Ident,
    ctx: &mut SeedEmitCtx<'_>,
) -> TokenStream {
    let body = if let Some(ty) =
        ctx.inner_ty.filter(|ty| crate::container_path::classify_container(ty).is_some())
    {
        let composed = emit_composed_seed(ty, &quote!(#dispatch_var), 0, ctx.reserved, ctx.masks);
        quote! {
            let #dispatch_var = ::verin::__private::ComposedSeedDispatch::<'de, #val_ty>::SELECT;
            ::verin::__private::LabeledSeed::deserialize_at(#composed, #deserializer, #label_var)
        }
    } else {
        quote! {
            let #dispatch_var = ::verin::__private::SpecDispatch::<'de, #val_ty>::new();
            ::verin::__private::serde::de::DeserializeSeed::deserialize(
                #dispatch_var[()](#label_var),
                #deserializer,
            )
        }
    };
    quote! {
        #[::core::derive(::core::clone::Clone, ::core::marker::Copy)]
        struct #seed_ident;
        impl<'de> ::verin::__private::LabeledSeed<'de> for #seed_ident {
            type Value = #val_ty;

            #[inline]
            fn deserialize_at<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                self,
                #deserializer: #de_ty,
                #label_var: ::verin::__private::FieldLabel<'_>,
            ) -> ::core::result::Result<Self::Value, #de_ty::Error> {
                #body
            }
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
    ctx: &mut SeedEmitCtx<'_>,
) -> TokenStream {
    let body = if let Some(ty) =
        ctx.inner_ty.filter(|ty| crate::container_path::classify_container(ty).is_some())
    {
        let composed = emit_composed_seed(ty, &quote!(#dispatch_var), 0, ctx.reserved, ctx.masks);
        quote! {
            let #dispatch_var = ::verin::__private::ComposedSeedDispatch::<'de, #val_ty>::SELECT;
            ::verin::__private::LabeledSeed::deserialize_at(#composed, #deserializer, self.0)
        }
    } else {
        quote! {
            let #dispatch_var = ::verin::__private::SpecDispatch::<'de, #val_ty>::new();
            ::verin::__private::serde::de::DeserializeSeed::deserialize(
                #dispatch_var[()](self.0),
                #deserializer,
            )
        }
    };
    quote! {
        #[::core::derive(::core::clone::Clone, ::core::marker::Copy)]
        struct #seed_ident<'a>(::verin::__private::FieldLabel<'a>);
        impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de> for #seed_ident<'_> {
            type Value = #val_ty;

            #[inline]
            fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<'de>>(
                self,
                #deserializer: #de_ty,
            ) -> ::core::result::Result<Self::Value, #de_ty::Error> {
                #body
            }
        }
    }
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
    let mut composed_masks = std::collections::BTreeMap::new();
    if generics.params.is_empty() {
        let de_body = match reader {
            RefinedReader::Sequence(_) => {
                let elem_alias = crate::fresh_hygienic_ident("__VerinSerdeElem", &reserved);
                let elem_seed = crate::fresh_hygienic_ident("__VerinElemSeed", &reserved);
                let elem_ty = match crate::container_path::classify_container(inner_ty) {
                    Some(crate::container_path::ContainerKind::Vec(elem)) => Some(elem),
                    _ => None,
                };
                let seed_def = emit_copy_labeled_seed(
                    &elem_seed,
                    &elem_alias,
                    &item_de_ty,
                    &deserializer,
                    &label_var,
                    &dispatch_var,
                    &mut SeedEmitCtx {
                        inner_ty: elem_ty,
                        reserved: &reserved,
                        masks: &mut composed_masks,
                    },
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
                        #elem_seed,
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
                            ::verin::__private::FieldLabel::format_err(#label_var, #err_var)
                        },
                    )
                }
            }
            RefinedReader::Map(_) => {
                let k_alias = crate::fresh_hygienic_ident("__VerinSerdeKey", &reserved);
                let v_alias = crate::fresh_hygienic_ident("__VerinSerdeVal", &reserved);
                let k_seed = crate::fresh_hygienic_ident("__VerinKeySeed", &reserved);
                let v_seed = crate::fresh_hygienic_ident("__VerinValSeed", &reserved);
                let kv = match crate::container_path::classify_container(inner_ty) {
                    Some(crate::container_path::ContainerKind::BTreeMap(k, v)) => Some((k, v)),
                    _ => None,
                };
                let k_seed_def = emit_copy_dispatch_seed(
                    &k_seed,
                    &k_alias,
                    &item_de_ty,
                    &deserializer,
                    &dispatch_var,
                    &mut SeedEmitCtx {
                        inner_ty: kv.map(|(k, _)| k),
                        reserved: &reserved,
                        masks: &mut composed_masks,
                    },
                );
                let v_seed_def = emit_copy_labeled_seed(
                    &v_seed,
                    &v_alias,
                    &item_de_ty,
                    &deserializer,
                    &label_var,
                    &dispatch_var,
                    &mut SeedEmitCtx {
                        inner_ty: kv.map(|(_, v)| v),
                        reserved: &reserved,
                        masks: &mut composed_masks,
                    },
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
                        #v_seed,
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
                            ::verin::__private::FieldLabel::format_err(#label_var, #err_var)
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
        let mut mask_idents: Vec<&Ident> =
            vec![&serializer, &deserializer, &label_var, &raw_var, &err_var, &dispatch_var];
        mask_idents.extend(composed_masks.values());
        let masks = crate::emit_local_masks(&mask_idents);
        return quote! {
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
    }
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    // Impl headers repeat caller bounds; bind both reader arguments under the
    // domain's own name with distinct macro hygiene spans.
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let label = crate::owner_binding(name, proc_macro2::Span::call_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut used_lifetimes = std::collections::BTreeSet::new();
    crate::parse_util::collect_lifetime_idents(
        quote!(#generics #base_where #inner_ty #pred_ty #(#struct_extra_where)*),
        &mut used_lifetimes,
    );
    // A macro inside a bound can introduce a lifetime not visible here.
    let de_lt = crate::parse_util::fresh_lifetime("__verin_de", &used_lifetimes);
    let mut de_generics = clean_impl_generics(generics);
    let mut de_params: syn::punctuated::Punctuated<syn::GenericParam, syn::Token![,]> =
        syn::punctuated::Punctuated::new();
    de_params.push(syn::parse_quote!(#de_lt));
    for param in de_generics.params {
        de_params.push(param);
    }
    de_generics.params = de_params;
    let (de_impl_generics, _, _) = de_generics.split_for_impl();
    let mut ser_extra = struct_extra_where.to_vec();
    if let Some(elem_ty) = require_elem_wire_injective {
        ser_extra.push(quote! { #elem_ty: ::verin::WireInjective });
    }
    ser_extra.push(
        quote! { ::verin::Refined<#inner_ty, #pred_ty>: ::verin::__private::serde::Serialize },
    );
    let ser_where = crate::extend_where_clause(base_where, &ser_extra);
    let mut de_extra = struct_extra_where.to_vec();
    if let Some(elem_ty) = require_elem_wire_injective {
        de_extra.push(quote! { #elem_ty: ::verin::WireInjective });
    }
    de_extra.push(
        quote! { ::verin::Refined<#inner_ty, #pred_ty>: ::verin::__private::DeserializeLabeled<#de_lt> },
    );
    let de_where = crate::extend_where_clause(base_where, &de_extra);
    quote! {
        const _: () = {
            #self_alias_def

            const _: () = {
                #owner_mask

                impl #impl_generics ::verin::__private::serde::Serialize for #self_ref #ty_generics
                #ser_where
                {
                    #[inline]
                    fn serialize<#ser_ty: ::verin::__private::serde::Serializer>(
                        &self,
                        #owner: #ser_ty,
                    ) -> ::core::result::Result<#ser_ty::Ok, #ser_ty::Error> {
                        ::verin::__private::check_refined_json_map_key(&self.0);
                        ::verin::__private::serde::Serialize::serialize(&self.0, #owner)
                    }
                }

                impl #de_impl_generics ::verin::__private::DeserializeLabeled<#de_lt> for #self_ref #ty_generics
                #de_where
                {
                    #[inline]
                    fn deserialize_labeled<#de_ty: ::verin::__private::serde::Deserializer<#de_lt>>(
                        #owner: #de_ty,
                        #label: ::verin::__private::FieldLabel<'_>,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        let #owner = <_ as ::verin::__private::DeserializeLabeled<#de_lt>>::deserialize_labeled(
                            #owner,
                            #label,
                        )?;
                        ::verin::__private::check_refined_json_map_key(&#owner);
                        ::core::result::Result::Ok(Self(#owner))
                    }
                }

                impl #de_impl_generics ::verin::__private::serde::Deserialize<#de_lt> for #self_ref #ty_generics
                #de_where
                {
                    #[inline]
                    fn deserialize<#de_ty: ::verin::__private::serde::Deserializer<#de_lt>>(
                        #owner: #de_ty,
                    ) -> ::core::result::Result<Self, #de_ty::Error> {
                        <Self as ::verin::__private::DeserializeLabeled<#de_lt>>::deserialize_labeled(
                            #owner,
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
    // The caller cannot declare another value item with the domain's name.
    let cap_const = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let ser_ty = crate::fresh_hygienic_ident("__VerinSer", &reserved);
    let de_ty = crate::fresh_hygienic_ident("__VerinDe", &reserved);
    let serializer = crate::fresh_hygienic_ident("__verin_serializer", &reserved);
    let deserializer = crate::fresh_hygienic_ident("__verin_deserializer", &reserved);
    let raw = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let label_var = crate::fresh_hygienic_ident("__verin_label", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    let effective_cap = if has_normalizers {
        quote! { ::verin::__private::StrCap::with_normalization_slack(#cap_expr) }
    } else {
        cap_expr.clone()
    };
    quote! {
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

/// Emit transparent `Serialize` + canonical-wire `Deserialize` for a
/// `chrono::NaiveDate` domain delegating to `Refined<Inner, Pred>` when
/// `serde` is enabled (target-gated on `chrono` + `serde`).
#[cfg(feature = "serde")]
pub fn emit_date_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    let serde_impls = emit_refined_serde(name, inner_ty, pred_ty);
    quote! { ::verin::__verin_if_chrono_serde! { #serde_impls } }
}

#[cfg(not(feature = "serde"))]
pub fn emit_date_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + `Deserialize` for a `Decimal` domain when `serde`
/// is enabled (target-gated on `decimal` + `serde`).
///
/// Intentionally does **not** emit `WireInjective`: downstream
/// `rust_decimal/serde-float` feature unification can switch `Decimal::serialize`
/// from lossless string output to lossy `f64`.
#[cfg(feature = "serde")]
pub fn emit_decimal_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    let serde_impls = emit_refined_serde(name, inner_ty, pred_ty);
    quote! { ::verin::__verin_if_decimal_serde! { #serde_impls } }
}

#[cfg(not(feature = "serde"))]
pub fn emit_decimal_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + 2,048-byte-capped `Deserialize` for an `http_url` domain
/// when `serde` is enabled (target-gated on `url` + `serde`).
#[cfg(feature = "serde")]
pub fn emit_url_serde(name: &Ident) -> TokenStream {
    let ser_ty = crate::hygienic_ident("__VerinSer");
    let de_ty = crate::hygienic_ident("__VerinDe");
    let serializer = crate::hygienic_ident("__verin_serializer");
    let deserializer = crate::hygienic_ident("__verin_deserializer");
    let raw = crate::hygienic_ident("__verin_raw");
    let label_var = crate::hygienic_ident("__verin_label");
    let err_var = crate::hygienic_ident("__verin_err");
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    quote! { ::verin::__verin_if_url_serde! {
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
    } }
}

#[cfg(not(feature = "serde"))]
pub fn emit_url_serde(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit transparent `Serialize` + `Deserialize` for a versioned UUID domain
/// delegating to `Refined<Inner, UuidVersion<V>>` when `serde` is enabled
/// (target-gated on `uuid` + `serde`; 36-byte capped hyphenated string on
/// human-readable formats, 16 raw bytes on binary formats).
#[cfg(feature = "serde")]
pub fn emit_uuid_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    let serde_impls = emit_refined_serde(name, inner_ty, pred_ty);
    quote! { ::verin::__verin_if_uuid_serde! { #serde_impls } }
}

#[cfg(not(feature = "serde"))]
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
    let masks = crate::emit_local_masks(&[&serializer, &deserializer, &raw, &label_var, &err_var]);
    quote! {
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
    let model_var = crate::fresh_hygienic_ident("__verin_model", &reserved);

    let struct_name_str = crate::unraw_ident(name);
    let field_count = fields.len();
    let field_names: Vec<String> = fields.iter().map(|f| crate::unraw_ident(f.ident)).collect();
    let local_idents: Vec<Ident> = (0..fields.len())
        .map(|idx| crate::fresh_hygienic_ident(&format!("__verin_field_{idx}"), &reserved))
        .collect();
    // Infer every field type through a getter closure instead of repeating the
    // written type so macro-expanded field types cannot resolve to generated names.
    // All helper calls use UFCS paths or indexing so imported traits cannot shadow them.
    let dispatch = quote! { ::verin::__private::SpecDispatch };
    let composed_dispatch = quote! { ::verin::__private::ComposedSeedDispatch };
    let mut composed_masks = std::collections::BTreeMap::new();
    let seeds: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = crate::unraw_ident(ident);
            let label = quote! { ::verin::__private::FieldLabel::child(&self.label, #key) };
            let field = quote! {
                #dispatch::<'de, _>::of_field(|#model_var: &#name| &#model_var.#ident)
            };
            match f.reader {
                Some(RefinedReader::Rule(pred)) => quote! {
                    ::verin::__private::LabeledRefinedFieldSeed::<_, #pred>::with_field_label(#label)
                },
                Some(RefinedReader::Sequence(pred)) => {
                    let elem_seed = syn::parse2::<Type>(f.ty.clone())
                        .ok()
                        .and_then(|ty| {
                            crate::domain_collection::extract_vec_elem_type_opt(&ty)
                                .filter(|elem| {
                                    crate::container_path::classify_container(elem).is_some()
                                })
                                .map(|elem| {
                                    emit_composed_seed(
                                        elem,
                                        &quote! { #composed_dispatch::from_spec(&#dispatch::elem(&#field)) },
                                        0,
                                        &reserved,
                                        &mut composed_masks,
                                    )
                                })
                        })
                        .unwrap_or_else(|| quote! { #dispatch::elem(&#field)[()](#label) });
                    quote! {
                        ::verin::__private::RefinedSeqSeed::<#pred, _>::new(
                            #label,
                            #elem_seed,
                        )
                    }
                }
                Some(RefinedReader::Map(pred)) => {
                    let parsed_map = syn::parse2::<Type>(f.ty.clone()).ok();
                    let kv = parsed_map
                        .as_ref()
                        .and_then(|ty| crate::domain_collection::extract_map_kv_types_opt(ty));
                    let k_seed = kv
                        .map(|(k, _)| k)
                        .filter(|k| crate::container_path::classify_container(k).is_some())
                        .map_or_else(
                            || quote! { #dispatch::key(&#field)[()](#label) },
                            |k| {
                                let k_disp = quote! {
                                    #composed_dispatch::from_spec(&#dispatch::key(&#field))
                                };
                                let composed = emit_composed_seed(
                                    k,
                                    &k_disp,
                                    0,
                                    &reserved,
                                    &mut composed_masks,
                                );
                                quote! { ::verin::__private::SeedAt(#composed, #label) }
                            },
                        );
                    let v_seed = kv
                        .map(|(_, v)| v)
                        .filter(|v| crate::container_path::classify_container(v).is_some())
                        .map_or_else(
                            || quote! { #dispatch::value(&#field)[()](#label) },
                            |v| {
                                emit_composed_seed(
                                    v,
                                    &quote! {
                                        #composed_dispatch::from_spec(&#dispatch::value(&#field))
                                    },
                                    0,
                                    &reserved,
                                    &mut composed_masks,
                                )
                            },
                        );
                    quote! {
                        ::verin::__private::RefinedMapSeed::<#pred, _, _>::new(
                            #label,
                            #k_seed,
                            #v_seed,
                        )
                    }
                }
                None => syn::parse2::<Type>(f.ty.clone())
                    .ok()
                    .and_then(|parsed| match crate::container_path::classify_container(&parsed) {
                        None => None,
                        // Dispatch each element of a written tuple individually so one plain
                        // sibling cannot drop field labels for constrained elements.
                        Some(crate::container_path::ContainerKind::Tuple(elems)) => {
                            let entries: Vec<TokenStream> = elems
                                .iter()
                                .enumerate()
                                .map(|(idx, elem)| {
                                    let slot = proc_macro2::Literal::usize_unsuffixed(idx);
                                    let slot_disp =
                                        quote! { #dispatch::tuple_elem::<#slot>(&#field) };
                                    let slot_label = quote! {
                                        ::verin::__private::FieldLabel::index(&#label, #slot)
                                    };
                                    if crate::container_path::classify_container(elem).is_some() {
                                        let slot_composed = quote! {
                                            #composed_dispatch::from_spec(&(#slot_disp))
                                        };
                                        let composed = emit_composed_seed(
                                            elem,
                                            &slot_composed,
                                            0,
                                            &reserved,
                                            &mut composed_masks,
                                        );
                                        quote! {
                                            ::verin::__private::SeedAt(#composed, #slot_label)
                                        }
                                    } else {
                                        quote! { #slot_disp[()](#slot_label,) }
                                    }
                                })
                                .collect();
                            Some(quote! { ::verin::__private::TupleSeeds((#(#entries,)*)) })
                        }
                        Some(_) => {
                            let cfield = quote! { #composed_dispatch::from_spec(&(#field)) };
                            let composed = emit_composed_seed(
                                &parsed,
                                &cfield,
                                0,
                                &reserved,
                                &mut composed_masks,
                            );
                            Some(quote! { ::verin::__private::SeedAt(#composed, #label) })
                        }
                    })
                    .unwrap_or_else(|| quote! { #field[()](#label) }),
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

    let opt_decls: Vec<TokenStream> = local_idents
        .iter()
        .map(|local| quote! { let mut #local = ::core::option::Option::None; })
        .collect();

    let match_arms: Vec<TokenStream> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let local = &local_idents[idx];
            let key = crate::unraw_ident(f.ident);
            let seed = &seeds[idx];
            quote! {
                #key => {
                    if ::core::option::Option::is_some(&#local) {
                        return ::core::result::Result::Err(
                            ::verin::__private::FieldLabel::duplicate_field(self.label, #key),
                        );
                    }
                    #local = ::core::option::Option::Some(
                        ::verin::__private::prefix_structural_err(
                            ::verin::__private::serde::de::MapAccess::next_value_seed(
                                &mut #map,
                                #seed,
                            ),
                            ::verin::__private::FieldLabel::child(&self.label, #key),
                        )?,
                    );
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
                    ::verin::__private::FieldLabel::missing_field(self.label, #key)
                })?;
            }
        })
        .collect();

    let seq_reads: Vec<TokenStream> = fields
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let local = &local_idents[idx];
            let key = crate::unraw_ident(f.ident);
            let seed = &seeds[idx];
            quote! {
                let #local = match ::verin::__private::prefix_structural_err(
                    ::verin::__private::serde::de::SeqAccess::next_element_seed(&mut #seq, #seed),
                    ::verin::__private::FieldLabel::child(&self.label, #key),
                )? {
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
    let too_many_msg =
        format!("too many values, expected {field_count} for struct `{struct_name_str}`");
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
        &model_var,
    ];
    mask_refs.extend(local_idents.iter());
    mask_refs.extend(composed_masks.values());
    let masks = crate::emit_local_masks(&mask_refs);

    let serde_impls = quote! {
        const _: () = {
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

                            #field_allow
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
                                        ::verin::__private::FieldLabel::format_err(
                                            self.label,
                                            #too_many_msg,
                                        ),
                                    );
                                }
                                #build_model
                            }

                            #field_allow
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
                                                ::verin::__private::FieldLabel::unknown_field(
                                                    self.label,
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
                        ::verin::__private::deserialize_labeled_struct(
                            #deserializer,
                            #label_var,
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
    };
    if has_date_fields {
        quote! { ::verin::__verin_if_chrono_serde! { #serde_impls } }
    } else {
        serde_impls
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

    /// Compact representation (no whitespace) of one per-element seed:
    /// projects tuple position `POS` from `FIELD` and passes its label along.
    const ELEM_SEED: &str = "::verin::__private::SpecDispatch::tuple_elem::<POS>(\
        &::verin::__private::SpecDispatch::<'de,_>::of_field(\
        |__verin_model:&Picks|&__verin_model.FIELD))[()](\
        ::verin::__private::FieldLabel::index(\
        &::verin::__private::FieldLabel::child(&self.label,\"FIELD\"),POS),),";

    /// Expands a model with `before` plain fields followed by a tuple field of
    /// `width` elements, returning `(observed, expected)` `TupleSeeds` entries
    /// (one for `visit_seq` and one for `visit_map` when `width` is supported).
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
        let found = out
            .split("TupleSeeds((")
            .skip(1)
            .map(|rest| format!("{},", rest.split(",))").next().unwrap_or_default()))
            .collect();
        let seeds: String = (0..width)
            .map(|pos| {
                ELEM_SEED.replace("FIELD", &format!("f{before}")).replace("POS", &pos.to_string())
            })
            .collect();
        let supported = (2..=8).contains(&width);
        (found, if supported { vec![seeds; 2] } else { Vec::new() })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod emit_wire_injective {
        use quote::format_ident;

        use super::super::emit_wire_injective;

        #[test]
        fn emits_wire_injective_and_non_null_impls_unconditionally() {
            let name = format_ident!("OrderId");
            let rendered = emit_wire_injective(&name).to_string();
            assert!(rendered.contains("WireInjective for OrderId"));
            assert!(rendered.contains("NonNullWire for OrderId"));
        }
    }

    mod emit_distinct_wire_guard {
        use std::collections::BTreeSet;

        use quote::format_ident;

        use super::super::emit_distinct_wire_guard;

        #[test]
        fn emits_unconditional_wire_injective_guard_for_distinct_elements() {
            let name = format_ident!("UniqueIds");
            let mut reserved = BTreeSet::new();
            reserved.insert(String::from("UniqueIds"));
            let rendered = emit_distinct_wire_guard(&name, &reserved).to_string();
            assert!(rendered.contains("WireInjective"));
            assert!(rendered.contains("SeqCarrier"));
        }
    }

    mod emit_delegated_wire_injective {
        use quote::format_ident;

        use super::super::emit_delegated_wire_injective;

        #[test]
        fn emits_delegated_wire_injective_and_non_null_impls_unconditionally() {
            let name = format_ident!("Bytes");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let rendered = emit_delegated_wire_injective(&name, &no_gen, &[]).to_string();
            let colliding = format_ident!("__VerinWireMarker");
            let colliding_rendered =
                emit_delegated_wire_injective(&colliding, &no_gen, &[]).to_string();
            let generic = emit_delegated_wire_injective(&name, &gen_t, &[]).to_string();
            assert!(rendered.contains("WireInjective < __VerinWireMarker > for Bytes where < Self as :: verin :: DomainType > :: Raw : :: verin :: WireInjective < __VerinWireMarker >"));
            assert!(rendered.contains("NonNullWire < __VerinWireMarker > for Bytes where < Self as :: verin :: DomainType > :: Raw : :: verin :: NonNullWire < __VerinWireMarker >"));
            assert!(colliding_rendered.contains("impl < __VerinWireMarker_ > :: verin :: WireInjective < __VerinWireMarker_ > for __VerinWireMarker"));
            assert!(generic.contains("WireInjective for Bytes < T >"));
        }

        #[test]
        fn generic_impl_declares_only_caller_parameters() {
            let name = format_ident!("Table");
            let mut generics: syn::Generics = syn::parse_quote!(<K: Ord, V = u8>);
            generics.where_clause = Some(syn::parse_quote!(where K: Tagged<hidden!()>));
            let value = quote::quote!(hidden!(): ::verin::Value);
            let rendered = emit_delegated_wire_injective(&name, &generics, &[value]).to_string();
            for marker in ["WireInjective", "NonNullWire"] {
                let expected = format!(
                    "impl < K : Ord , V > :: verin :: {marker} for Table < K , V > \
                     where K : Tagged < hidden ! () > , hidden ! () : :: verin :: Value , \
                     Self : :: verin :: DomainType , < Self as :: verin :: DomainType > :: Raw : :: verin :: {marker} {{ }}"
                );
                assert!(rendered.contains(&expected), "{rendered}");
            }
        }
    }

    mod emit_wire_key_preserving {
        use quote::format_ident;

        use super::super::emit_wire_key_preserving;

        #[test]
        fn emits_wire_key_preserving_impl_according_to_feature() {
            let checker = format_ident!("__VerinDistinctItems");
            let rendered = emit_wire_key_preserving(&checker).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("Owner : __VerinDistinctItems :: Key < Elem >"));
                assert!(rendered.contains(
                    "WireKeyPreserving < Elem > for __VerinDistinctItems :: Checker < Owner >"
                ));
            }
            #[cfg(not(feature = "serde"))]
            assert_eq!(rendered, "");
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
            hrtb_gen.where_clause =
                Some(syn::parse_quote!(where T: for<'__verin_de> Trait<'__verin_de>));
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
                assert!(generic.contains("Serialize for Percent < T >"));
                assert!(generic.contains("Deserialize < '__verin_de > for Percent < T >"));
                // `Serialize`, `DeserializeLabeled`, and `Deserialize` all require `WireInjective` (L13).
                assert_eq!(generic.matches("T : :: verin :: WireInjective").count(), 3);
                // A visible `for<'__verin_de>` in `where` allocates a fresh lifetime (L74).
                assert!(hrtb.contains("Deserialize < '__verin_de_ > for Percent < T >"));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(generic, "");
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

        #[cfg(feature = "serde")]
        #[test]
        fn emits_zero_method_composed_seeds_for_wrapped_btree_set_domains() {
            use super::super::test_support::method_calls;

            let vec_name = format_ident!("WrappedSetVecDom");
            let vec_ty: syn::Type = syn::parse_quote!(Vec<Option<BTreeSet<CustomId>>>);
            let vec_pred = quote!(::verin::LenItems<0, 3>);
            let vec_tokens = emit_refined_serde_with_generics(
                &vec_name,
                &syn::Generics::default(),
                &vec_ty,
                RefinedReader::Sequence(&vec_pred),
                &[],
                None,
            );
            let vec_rendered = vec_tokens.to_string();
            assert!(vec_rendered.contains("ComposedSeedDispatch"));
            assert!(vec_rendered.contains("SeedTagOpt"));
            assert!(vec_rendered.contains("SeedTagSet"));
            assert_eq!(method_calls(vec_tokens), Vec::<String>::new());

            let map_name = format_ident!("WrappedSetMapDom");
            let map_ty: syn::Type =
                syn::parse_quote!(BTreeMap<Option<BTreeSet<CustomId>>, Option<BTreeSet<CustomId>>>);
            let map_pred = quote!(::verin::LenEntries<0, 3>);
            let map_tokens = emit_refined_serde_with_generics(
                &map_name,
                &syn::Generics::default(),
                &map_ty,
                RefinedReader::Map(&map_pred),
                &[],
                None,
            );
            let map_rendered = map_tokens.to_string();
            assert!(map_rendered.contains("ComposedSeedDispatch"));
            assert!(map_rendered.contains("SeedTagOpt"));
            assert!(map_rendered.contains("SeedTagSet"));
            assert_eq!(method_calls(map_tokens), Vec::<String>::new());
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
            #[cfg(feature = "serde")]
            {
                assert!(rendered.starts_with(":: verin :: __verin_if_decimal_serde ! {"));
                assert!(rendered.contains("Serialize for Price"));
                assert!(rendered.contains("Deserialize < 'de > for Price"));
                assert!(!rendered.contains("WireInjective"));
            }
            #[cfg(not(feature = "serde"))]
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
            #[cfg(feature = "serde")]
            {
                assert!(rendered.starts_with(":: verin :: __verin_if_url_serde ! {"));
                assert!(rendered.contains("Serialize for WebhookUrl"));
                assert!(rendered.contains("HTTP_URL_MAX_LEN"));
            }
            #[cfg(not(feature = "serde"))]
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
            #[cfg(feature = "serde")]
            {
                assert!(rendered.starts_with(":: verin :: __verin_if_uuid_serde ! {"));
                assert!(rendered.contains("Serialize for OrderId"));
                assert!(rendered.contains("Refined < < Self as :: verin :: DomainType > :: Raw , < Self as :: verin :: DomainType > :: Predicate >"));
            }
            #[cfg(not(feature = "serde"))]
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
                assert!(plain_out.contains("SpecDispatch :: < 'de , _ > :: of_field"));
                assert!(plain_out.contains("RefinedSeqSeed"));
                assert!(plain_out.contains("RefinedMapSeed"));
                assert!(plain_out.contains("deserialize_capped_string_with_label"));
                assert!(infallible_out.contains("Booking :: new"));
                assert!(!infallible_out.contains("Booking :: try_new"));
                assert!(empty_out.contains("Serialize for Booking"));
                assert!(!plain_out.contains("__verin_if_chrono_serde"));
                assert!(date_out.starts_with(":: verin :: __verin_if_chrono_serde ! {"));
                assert!(date_out.contains("Serialize for Booking"));
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(plain_out, "");
                assert_eq!(infallible_out, "");
                assert_eq!(date_out, "");
                assert_eq!(empty_out, "");
            }
        }

        #[cfg(feature = "serde")]
        #[test]
        fn emits_match_seed_tags_for_all_container_kinds_and_tuple_widths() {
            use quote::quote;

            use super::super::emit_composed_seed;
            use super::super::test_support::method_calls;

            let carrier = quote!(field);
            let cases: &[(syn::Type, &str)] = &[
                (syn::parse_quote!(u8), "SeedLeaf"),
                (syn::parse_quote!(Option<u8>), "SeedTagOpt"),
                (syn::parse_quote!(Box<u8>), "SeedTagBox"),
                (syn::parse_quote!(Box<[u8]>), "SeedTagBoxSlice"),
                (syn::parse_quote!(Cow<'static, [u8]>), "SeedTagCow"),
                (syn::parse_quote!(Cow<'static, BTreeSet<u8>>), "SeedTagSet"),
                (syn::parse_quote!(Vec<u8>), "SeedTagVec"),
                (syn::parse_quote!([u8; 2]), "SeedTagArr"),
                (syn::parse_quote!(BTreeSet<u8>), "SeedTagSet"),
                (syn::parse_quote!(TotalMap<Slot, u8>), "SeedTagTotalMap"),
                (
                    syn::parse_quote!(verin::prelude::Refined<Vec<u8>, LenItems<0, 3>>),
                    "SeedTagRefinedVec",
                ),
                (syn::parse_quote!(BTreeMap<u8, u8>), "SeedTagMap"),
                (syn::parse_quote!(Result<u8, u8>), "SeedTagRes"),
                (
                    syn::parse_quote!(verin::prelude::Refined<BTreeMap<u8, u8>, LenEntries<0, 3>>),
                    "SeedTagRefinedMap",
                ),
                (syn::parse_quote!((u8, u8)), "SeedTagTup2"),
                (syn::parse_quote!((u8, u8, u8)), "SeedTagTup3"),
                (syn::parse_quote!((u8, u8, u8, u8)), "SeedTagTup4"),
                (syn::parse_quote!((u8, u8, u8, u8, u8)), "SeedTagTup5"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8)), "SeedTagTup6"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8, u8)), "SeedTagTup7"),
                (syn::parse_quote!((u8, u8, u8, u8, u8, u8, u8, u8)), "SeedTagTup8"),
            ];
            let reserved = std::collections::BTreeSet::new();
            for (ty, expected) in cases {
                let mut masks = std::collections::BTreeMap::new();
                let tokens = emit_composed_seed(ty, &carrier, 0, &reserved, &mut masks);
                assert_eq!(method_calls(tokens.clone()), Vec::<String>::new());
                let rendered = tokens.to_string();
                assert!(rendered.contains(expected), "{rendered}");
            }

            // Verify nested tuple model field traverses emit_composed_seed's tuple arm and masks
            // `__verin_st_0_0` / `__verin_st_0_1` with zero method calls.
            let name = format_ident!("NestedTupModel");
            let pair_ident = format_ident!("pair");
            let fields = [ModelSerdeField {
                ident: &pair_ident,
                ty: quote!(((Option<BTreeSet<u8>>, BTreeSet<u8>), u8)),
                reader: None,
            }];
            let tokens = emit_model_serde(&name, &fields, false, true, &quote!());
            assert_eq!(method_calls(tokens.clone()), Vec::<String>::new());
            let rendered = tokens.to_string();
            assert!(rendered.contains("fn __verin_st_0_0 ()"), "{rendered}");
            assert!(rendered.contains("fn __verin_st_0_1 ()"), "{rendered}");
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
                let expected_wi = format!("WireInjective for {name}");
                let expected_nn = format!("NonNullWire for {name}");
                prop_assert!(rendered.contains(&expected_wi));
                prop_assert!(rendered.contains(&expected_nn));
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
                let expected_wi = format!("WireInjective < __VerinWireMarker > for {name} where < Self as :: verin :: DomainType > :: Raw : :: verin :: WireInjective < __VerinWireMarker >");
                let expected_nn = format!("NonNullWire < __VerinWireMarker > for {name} where < Self as :: verin :: DomainType > :: Raw : :: verin :: NonNullWire < __VerinWireMarker >");
                let expected_gen = format!("WireInjective for {name} < T >");
                prop_assert!(rendered.contains(&expected_wi));
                prop_assert!(rendered.contains(&expected_nn));
                prop_assert!(colliding_rendered.contains("__VerinWireMarker_"));
                prop_assert!(generic.contains(&expected_gen));
                prop_assert!(!generic.contains("type "));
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

                    for marker in [format_ident!("WireInjective"), format_ident!("NonNullWire")] {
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
                                impl<#(#params),*> ::verin::#marker for Table<#(#params),*>
                                where
                                    #(#clause,)*
                                    #(#extra,)*
                                    Self: ::verin::DomainType,
                                    #raw: ::verin::#marker
                                {}
                            }
                        };
                        prop_assert!(rendered.contains(&expected.to_string()));
                    }
                    prop_assert_eq!(rendered.matches("impl <").count(), 2);
                    Ok(())
                })
                .unwrap();
        }
    }

    mod emit_wire_key_preserving {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_wire_key_preserving;

        #[test]
        fn emits_wire_key_preserving_for_any_checker() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(1u32..1000), |suffix| {
                    let checker = format_ident!("__VerinDistinct{suffix}");
                    let rendered = emit_wire_key_preserving(&checker).to_string();
                    #[cfg(feature = "serde")]
                    {
                        let bound = format!("Owner : {checker} :: Key < Elem >");
                        let expected = format!(
                            "WireKeyPreserving < Elem > for {checker} :: Checker < Owner >"
                        );
                        prop_assert!(rendered.contains(&bound));
                        prop_assert!(rendered.contains(&expected));
                    }
                    #[cfg(not(feature = "serde"))]
                    prop_assert!(rendered.is_empty());
                    Ok(())
                })
                .unwrap();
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
                word in prop::sample::select(vec!["Distinct", "LenEntries", "LenItems", "Other"]),
            ) {
                let name = format_ident!("Ref{word}{suffix}");
                let ty: syn::Type = syn::parse_quote!(u16);
                let pred = quote!(::verin::AtLeast<1>);
                let rendered = emit_refined_serde(&name, &ty, &pred).to_string();
                #[cfg(feature = "serde")]
                {
                    let owner = format_ident!("Bound{word}{suffix}");
                    let number = crate::domain::expand(
                        quote!(1..=#owner::MAX),
                        quote!(struct #name(u8);),
                    )
                    .unwrap();
                    let entries = crate::domain::expand(
                        quote!(len_entries(1..=#owner::MAX)),
                        quote!(struct #name(BTreeMap<u8, u8>);),
                    )
                    .unwrap();
                    let items = crate::domain::expand(
                        quote!(len(1..=#owner::MAX)),
                        quote!(struct #name(Vec<u8>);),
                    )
                    .unwrap();
                    for (expansion, sequence, map) in [
                        (number, false, false),
                        (entries, false, true),
                        (items, true, false),
                    ] {
                        let tokens = expansion.to_string();
                        prop_assert_eq!(
                            tokens.contains("deserialize_vec_with_policy_and_seed"),
                            sequence
                        );
                        prop_assert_eq!(
                            tokens.contains("deserialize_map_with_policy_and_seeds"),
                            map
                        );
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
                    let expected_gen = format!("Serialize for {name} < T >");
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
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(!rendered.contains("WireInjective"));
                }
                #[cfg(not(feature = "serde"))]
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
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                }
                #[cfg(not(feature = "serde"))]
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
                #[cfg(feature = "serde")]
                {
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(rendered.contains("Refined < < Self as :: verin :: DomainType > :: Raw , < Self as :: verin :: DomainType > :: Predicate >"));
                }
                #[cfg(not(feature = "serde"))]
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
                    let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                    prop_assert!(rendered.contains("DeserializeLabeled"));
                    prop_assert!(rendered.contains("next_value_seed"));
                    prop_assert!(rendered.contains("SpecDispatch"));
                    prop_assert!(rendered.contains("RefinedSeqSeed"));
                    prop_assert!(rendered.contains("RefinedMapSeed"));
                    prop_assert!(rendered.contains("deserialize_capped_string_with_label"));
                    let expected_new = format!("{name} :: new");
                    prop_assert!(infallible_rendered.contains(&expected_new));
                    let expected_empty = format!("Serialize for {name}");
                    prop_assert!(empty_rendered.contains(&expected_empty));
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
