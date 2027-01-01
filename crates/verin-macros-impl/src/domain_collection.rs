//! Collection (`Vec<T>` and `BTreeMap<K, V>`) clause parsing and codegen for `#[verin::domain]`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Attribute, ExprPath, GenericArgument, Ident, PathArguments, Type, Visibility};

use crate::bounds::{UsizeBound, UsizeRange};
use crate::schema_emit::{
    VecDistinctMode, emit_map_arbitrary, emit_map_json_schema, emit_vec_arbitrary,
    emit_vec_json_schema,
};
use crate::serde_emit::{
    RefinedReader, emit_delegated_wire_injective, emit_distinct_wire_guard,
    emit_refined_serde_with_generics, emit_wire_key_preserving,
};
use crate::verus_emit::{
    VecVerusKind, emit_map_verus, emit_vec_verus, error_clone, is_verus_builtin_type,
    is_verus_int_key_type, is_verus_scalar_type,
};

/// Return the error enum directly, or an alias when a type parameter shadows it.
fn error_reference(
    generics: &syn::Generics,
    name: &Ident,
    reserved: &std::collections::BTreeSet<String>,
) -> (TokenStream, Ident) {
    if crate::has_type_param(generics, name) {
        let alias = crate::fresh_hygienic_ident("__VerinDomainError", reserved);
        (quote!(type #alias = #name;), alias)
    } else {
        (TokenStream::new(), name.clone())
    }
}

/// Bindings used by `Display` arms of collection error enums.
fn display_bindings() -> [Ident; 3] {
    ["__verin_f", "__verin_actual", "__verin_index"].map(crate::hygienic_ident)
}

/// Emit `Error` and `Display` impls for an error enum outside any caller-type
/// scope so local masks cannot shadow caller macros.
fn error_impls(err_name: &Ident, arms: &[TokenStream]) -> TokenStream {
    let [fmt_var, actual_var, index_var] = display_bindings();
    let masks = crate::emit_local_masks(&[&fmt_var, &actual_var, &index_var]);
    quote! {
        const _: () = {
            #masks

            impl ::core::error::Error for #err_name {}

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        #(#arms)*
                    }
                }
            }
        };
    }
}

/// Collection-domain specification parsed from `#[verin::domain(...)]`.
pub struct CollectionDomainArgs {
    pub kind: CollectionKind,
}

pub enum CollectionKind {
    VecLen { len: UsizeRange, distinct: Option<VecDistinct> },
    VecDistinctOnly(VecDistinct),
    Map { len_entries: UsizeRange },
}

pub enum VecDistinct {
    Ord,
    By { key_fn: ExprPath, wire_key_preserving: bool },
}

pub(crate) fn extract_vec_elem_type_opt(ty: &Type) -> Option<&Type> {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) =
        tp.path.segments.last().filter(|seg| crate::unraw_ident(&seg.ident) == "Vec")?.arguments
    else {
        return None;
    };
    let mut iter = args.args.iter();
    match (iter.next(), iter.next()) {
        (Some(GenericArgument::Type(elem)), None) => Some(crate::peel_type_wrappers(elem)),
        _ => None,
    }
}

pub(crate) fn extract_map_kv_types_opt(ty: &Type) -> Option<(&Type, &Type)> {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = tp
        .path
        .segments
        .last()
        .filter(|seg| crate::unraw_ident(&seg.ident) == "BTreeMap")?
        .arguments
    else {
        return None;
    };
    let mut iter = args.args.iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(GenericArgument::Type(k)), Some(GenericArgument::Type(v)), None) => {
            Some((crate::peel_type_wrappers(k), crate::peel_type_wrappers(v)))
        }
        _ => None,
    }
}

fn emit_generic_json_map_key_assert(
    is_generic: bool,
    emit: &crate::EmitControls,
    inner_ty: &Type,
) -> TokenStream {
    if !is_generic {
        return TokenStream::new();
    }
    let stmt = quote! {
        let () = ::verin::__private::AssertJsonMapKeyCarrier::<#inner_ty>::OK;
    };
    match &emit.serde {
        crate::EmitControl::Default => stmt,
        crate::EmitControl::Cfg(meta) => quote! {
            #[cfg(#meta)]
            {
                #stmt
            }
        },
        crate::EmitControl::Never | crate::EmitControl::Manual => TokenStream::new(),
    }
}

fn emit_cardinality_guard(item_ty: &TokenStream, min: &UsizeBound, name: &Ident) -> TokenStream {
    let min_const = min.const_usize_arg(name);
    let min_rt = min.runtime_usize_expr(name);
    quote! {
        const _: () = {
            let () = <() as ::verin::__private::DistinctMinWithinCardinality<
                #item_ty,
                #min_const,
                { ::verin::__private::cardinality_limit(<#item_ty as ::verin::Value>::__VERIN_MAX_CARDINALITY) },
                { ::verin::__private::distinct_min_within_cardinality(<#item_ty as ::verin::Value>::__VERIN_MAX_CARDINALITY, #min_rt) },
            >>::CHECK;
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn check_collection_limits(name: &syn::Ident) {
    use crate::bounds::UsizeBound::Const;

    let owner = Const(Box::new(syn::parse_quote!(Limits::<Self>::N)));
    let fixed = Const(Box::new(syn::parse_quote!(Limits::<u8>::N)));
    let hidden = Const(Box::new(syn::parse_quote!(Limits::<{ type #name = Other; Self::N }>::N)));
    let imported =
        Const(Box::new(syn::parse_quote!(Limits::<{ use crate::Other as #name; Self::N }>::N)));
    let nested = Const(Box::new(syn::parse_quote!(
        Limits::<
            {
                struct Local;
                impl Local {
                    const N: usize = Self::M;
                }
                Local::N
            },
        >::N
    )));
    let generic = "generic collection lengths cannot depend on Self";
    let shadow = "hides the type of this name";
    for (min, max, generic_error, plain_error) in [
        (owner.clone(), fixed.clone(), generic, ""),
        (fixed.clone(), owner, generic, ""),
        (hidden.clone(), fixed.clone(), shadow, shadow),
        (imported, fixed.clone(), shadow, shadow),
        (fixed.clone(), hidden, shadow, shadow),
        (UsizeBound::Lit(0), Const(Box::new(syn::parse_quote!(Limits::<pick!(Self)>::N))), "", ""),
        (nested, fixed.clone(), "", ""),
        (fixed.clone(), fixed, "", ""),
    ] {
        let len = UsizeRange::try_new(min, max).unwrap();
        for kind in [
            CollectionKind::Map { len_entries: len.clone() },
            CollectionKind::VecLen { len, distinct: None },
        ] {
            let args = CollectionDomainArgs { kind };
            for (params, diagnostic) in [
                (syn::parse_quote!(<T = u8>), generic_error),
                (syn::Generics::default(), plain_error),
            ] {
                let output = expand_collection_domain(
                    &syn::Visibility::Inherited,
                    name,
                    &params,
                    &[],
                    &syn::parse_quote!(Storage),
                    &args,
                );
                let output = output.to_string();
                assert_eq!(output.contains("compile_error"), !diagnostic.is_empty());
                assert!(output.contains(diagnostic));
            }
        }
    }
}

#[cfg(test)]
pub fn expand_collection_domain(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    attrs: &[Attribute],
    inner_ty: &Type,
    args: &CollectionDomainArgs,
) -> TokenStream {
    expand_collection_domain_with_emit(
        vis,
        name,
        generics,
        attrs,
        inner_ty,
        args,
        &crate::EmitControls::default(),
    )
}

#[allow(clippy::too_many_lines)]
pub fn expand_collection_domain_with_emit(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    attrs: &[Attribute],
    inner_ty: &Type,
    args: &CollectionDomainArgs,
    emit: &crate::EmitControls,
) -> TokenStream {
    if let CollectionKind::Map { len_entries: len } | CollectionKind::VecLen { len, .. } =
        &args.kind
    {
        for bound in [len.min(), len.max()] {
            let self_path = match bound.check_owner(name) {
                Ok(path) => path,
                Err(error) => return error.to_compile_error(),
            };
            // A bare owner in a const argument could silently select its defaults.
            if !generics.params.is_empty()
                && let Some(path) = self_path
            {
                return syn::Error::new_spanned(
                    path,
                    "generic collection lengths cannot depend on Self",
                )
                .to_compile_error();
            }
        }
    }
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::collect_generics_idents(generics, &mut reserved);
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    if let CollectionKind::Map { len_entries } = &args.kind {
        len_entries.min().collect_idents(&mut reserved);
        len_entries.max().collect_idents(&mut reserved);
    }
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    let (error_def, err_alias) = error_reference(generics, &err_name, &reserved);
    let owner = crate::owner_binding(name, Span::mixed_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let is_generic = !generics.params.is_empty();
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();

    match &args.kind {
        CollectionKind::Map { len_entries } => {
            if let Err(err) = crate::domain::reject_non_map_carrier(inner_ty, inner_ty.span()) {
                return err.to_compile_error();
            }
            let (min, max) = (len_entries.min(), len_entries.max());
            let min_const = min.const_usize_arg(name);
            let max_const = max.const_usize_arg(name);
            let min_rt = min.runtime_usize_expr(name);
            let max_rt = max.runtime_usize_expr(name);
            let pred_ty = quote! { ::verin::LenEntries<#min_const, #max_const> };
            let kv = extract_map_kv_types_opt(inner_ty);
            let canonical_map: Type = syn::parse_quote!(
                ::verin::__private::BTreeMap<
                    <#inner_ty as ::verin::__private::MapCarrier>::Key,
                    <#inner_ty as ::verin::__private::MapCarrier>::Value,
                >
            );
            let raw_ty: Type = if is_generic {
                canonical_map.clone()
            } else {
                syn::parse_quote!(<#name as ::verin::DomainType>::Raw)
            };
            let key_ty: Type = if is_generic {
                syn::parse_quote!(<#inner_ty as ::verin::__private::MapCarrier>::Key)
            } else {
                syn::parse_quote!(<#raw_ty as ::verin::__private::MapCarrier>::Key)
            };
            let val_ty: Type = if is_generic {
                syn::parse_quote!(<#inner_ty as ::verin::__private::MapCarrier>::Value)
            } else {
                syn::parse_quote!(<#raw_ty as ::verin::__private::MapCarrier>::Value)
            };
            let struct_extra = if is_generic {
                vec![
                    quote! { #key_ty: ::verin::Value },
                    quote! { #key_ty: ::core::cmp::Ord },
                    quote! { #val_ty: ::verin::Value },
                    quote! { #canonical_map: ::verin::Value },
                ]
            } else {
                Vec::new()
            };
            let struct_where = crate::extend_where_clause(base_where, &struct_extra);
            let wire_impls = emit.apply_wire_injective(emit_delegated_wire_injective(
                name,
                generics,
                &struct_extra,
            ));
            let refined_serde = emit_refined_serde_with_generics(
                name,
                generics,
                inner_ty,
                RefinedReader::Map(&pred_ty),
                &struct_extra,
                None,
            );
            let map_serde = emit.apply_serde(refined_serde);
            let manual_serde =
                if is_generic { TokenStream::new() } else { emit.apply_manual_serde_check(name) };
            let serde_impls = quote! { #wire_impls #map_serde #manual_serde };
            let schema_impls = emit.apply_schemars(emit_map_json_schema(
                name,
                generics,
                &struct_extra,
                &raw_ty,
                &min_rt,
                &max_rt,
            ));
            let manual_schemars = if is_generic {
                TokenStream::new()
            } else {
                emit.apply_manual_schemars_check(name)
            };
            let schema_impls = quote! { #schema_impls #manual_schemars };
            let arb_impl = match emit.proptest {
                crate::ProptestControl::Default => emit_map_arbitrary(
                    name,
                    generics,
                    &struct_extra,
                    &key_ty,
                    &val_ty,
                    &min_rt,
                    &max_rt,
                ),
                crate::ProptestControl::Never => TokenStream::new(),
                crate::ProptestControl::Manual if is_generic => TokenStream::new(),
                crate::ProptestControl::Manual => emit.proptest.apply_manual_check(name),
            };
            let allow_dep = crate::domain_allow(attrs);
            let generic_key_assert =
                emit_generic_json_map_key_assert(is_generic, emit, &canonical_map);
            let lt = &generics.lt_token;
            let params = &generics.params;
            let gt = &generics.gt_token;
            let plain_struct_and_impl = quote! {
                #allow_dep
                #(#attrs)*
                #[repr(transparent)]
                #vis struct #name #lt #params #gt (::verin::Refined<#canonical_map, #pred_ty>) #struct_where;

                #allow_dep
                const _: () = {
                    #self_alias_def
                    #error_def

                    #[allow(clippy::same_name_method)]
                    impl #impl_generics #self_ref #ty_generics #struct_where {
                        /// Number of entries currently in the map.
                        #[inline]
                        #[must_use]
                        #vis fn len(&self) -> ::core::primitive::usize {
                            ::verin::__private::BTreeMap::len(::verin::Refined::as_inner(&self.0))
                        }

                        /// Returns `true` when the map contains no entries.
                        #[inline]
                        #[must_use]
                        #vis fn is_empty(&self) -> ::core::primitive::bool {
                            ::verin::__private::BTreeMap::is_empty(::verin::Refined::as_inner(&self.0))
                        }

                        /// Zero-cost shared borrow of the underlying map.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> &#raw_ty {
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying map.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> #raw_ty {
                            ::verin::Refined::into_inner(self.0)
                        }
                    }

                    const _: () = {
                        #owner_mask

                        #[allow(clippy::same_name_method)]
                        impl #impl_generics #self_ref #ty_generics #struct_where {
                            /// Validate `raw` against the map invariant and construct `Self`.
                            ///
                            /// # Errors
                            ///
                            /// Returns an error variant when `raw` violates the entry count bound.
                            #[inline]
                            #vis fn try_new(#owner: #raw_ty) -> ::core::result::Result<Self, #err_alias> {
                                #generic_key_assert
                                match ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#owner) {
                                    ::core::result::Result::Ok(#owner) => ::core::result::Result::Ok(Self(#owner)),
                                    ::core::result::Result::Err(::verin::LenError { actual: #owner }) => {
                                        ::core::result::Result::Err(#err_alias::Len { actual: #owner })
                                    }
                                }
                            }
                        }
                    };
                };
            };
            let verus_key_ty: Type =
                syn::parse_quote!(<#inner_ty as ::verin::__private::MapCarrier>::Key);
            let verus_val_ty: Type =
                syn::parse_quote!(<#inner_ty as ::verin::__private::MapCarrier>::Value);
            let map_verus_eligible = kv.is_some_and(|(k, v)| {
                is_verus_int_key_type(k) && (is_generic || is_verus_builtin_type(v))
            });
            let (struct_and_impl, verus_block) = if map_verus_eligible {
                let verus_tokens = emit_map_verus(
                    vis,
                    name,
                    generics,
                    attrs,
                    inner_ty,
                    &verus_key_ty,
                    &verus_val_ty,
                    min,
                    max,
                    &err_name,
                );
                (quote! { ::verin::__verin_if_not_verus! { #plain_struct_and_impl } }, verus_tokens)
            } else {
                let opaque = crate::verus_emit::emit_opaque_ex_type_spec(
                    name,
                    Some(generics),
                    Some(&struct_where),
                    &allow_dep,
                );
                (plain_struct_and_impl, opaque)
            };
            let (derive_clone, err_clone) = error_clone(&err_name, map_verus_eligible);
            let [fmt_var, actual_var, _] = display_bindings();
            let error_impls = error_impls(
                &err_name,
                &[quote! {
                    Self::Len { actual: #actual_var } => {
                        ::core::write!(#fmt_var, "collection length {} is out of allowed range", #actual_var)
                    }
                }],
            );
            let serde_impls = crate::wrap_with_attrs(&allow_dep, serde_impls);
            let schema_impls = crate::wrap_with_attrs(&allow_dep, schema_impls);
            let arb_impl = crate::wrap_with_attrs(&allow_dep, arb_impl);
            let cardinality_guard = if is_generic || min.lit_value() == Some(0) {
                TokenStream::new()
            } else {
                let key_ty_check = quote!(
                    <<#name as ::verin::DomainType>::Raw as ::verin::__private::MapCarrier>::Key
                );
                crate::wrap_with_attrs(&allow_dep, emit_cardinality_guard(&key_ty_check, min, name))
            };
            let field_check = if is_generic {
                TokenStream::new()
            } else {
                let raw_ty = quote!(<#name as ::verin::DomainType>::Raw);
                let check = emit.emit_field_check(false, false, &raw_ty);
                crate::wrap_with_attrs(&allow_dep, quote! { const _: () = { #check }; })
            };
            let value_impl_body = if is_generic {
                emit.value_flags_body_for_generic_inner(&canonical_map)
            } else {
                emit.value_flags_body(false, None)
            };
            let value_non_json_map_key =
                emit.value_non_json_map_key_body(crate::ValueNonJsonMapKey::Forbidden);
            quote! {
                #allow_dep
                const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min_const, #max_const>>();
                #cardinality_guard
                #field_check

                /// Domain validation error returned when constructing this map.
                #[::core::derive(::core::fmt::Debug, #derive_clone ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
                #[allow(clippy::exhaustive_enums)]
                #vis enum #err_name {
                    /// Map entry count fell outside the allowed range.
                    Len {
                        /// Observed entry count.
                        actual: ::core::primitive::usize,
                    },
                }
                #err_clone

                #struct_and_impl
                #verus_block

                #error_impls

                #allow_dep
                const _: () = {
                    #self_alias_def
                    #error_def

                    impl #impl_generics ::verin::__private::ValueSeal for #self_ref #ty_generics #struct_where {}

                    impl #impl_generics ::verin::Value for #self_ref #ty_generics #struct_where {
                        #value_impl_body
                        #value_non_json_map_key
                    }

                    impl #impl_generics ::core::convert::AsRef<#canonical_map> for #self_ref #ty_generics #struct_where {
                        #[inline]
                        fn as_ref(&self) -> &#canonical_map {
                            ::verin::Refined::as_inner(&self.0)
                        }
                    }

                    impl #impl_generics ::core::borrow::Borrow<#canonical_map> for #self_ref #ty_generics #struct_where {
                        #[inline]
                        fn borrow(&self) -> &#canonical_map {
                            ::verin::Refined::as_inner(&self.0)
                        }
                    }

                    const _: () = {
                        #owner_mask

                        impl #impl_generics ::verin::DomainType for #self_ref #ty_generics #struct_where {
                            type Raw = #canonical_map;
                            type Predicate = #pred_ty;
                            type Error = #err_alias;

                            #[inline]
                            fn try_new(#owner: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                                Self::try_new(#owner)
                            }

                            #[inline]
                            fn as_inner(&self) -> &Self::Raw {
                                Self::as_inner(self)
                            }

                            #[inline]
                            fn into_inner(self) -> Self::Raw {
                                Self::into_inner(self)
                            }

                            #[inline]
                            fn as_refined(&self) -> &::verin::Refined<Self::Raw, Self::Predicate> {
                                &self.0
                            }

                            #[inline]
                            fn into_refined(self) -> ::verin::Refined<Self::Raw, Self::Predicate> {
                                self.0
                            }

                            #[inline]
                            fn from_refined(
                                #owner: ::verin::Refined<Self::Raw, Self::Predicate>,
                            ) -> Self {
                                #generic_key_assert
                                Self(#owner)
                            }

                            #[inline]
                            fn schema() -> ::verin::Schema {
                                <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
                            }
                        }

                        impl #impl_generics ::core::convert::TryFrom<#canonical_map> for #self_ref #ty_generics #struct_where {
                            type Error = #err_alias;

                            #[inline]
                            fn try_from(#owner: #canonical_map) -> ::core::result::Result<Self, Self::Error> {
                                Self::try_new(#owner)
                            }
                        }
                    };
                };

                #serde_impls
                #schema_impls
                #arb_impl
            }
        }
        CollectionKind::VecLen { len, distinct } => expand_vec_domain(
            vis,
            name,
            generics,
            attrs,
            inner_ty,
            &err_name,
            VecSpec::Len(len.min(), len.max(), distinct.as_ref()),
            emit,
        ),
        CollectionKind::VecDistinctOnly(distinct) => expand_vec_domain(
            vis,
            name,
            generics,
            attrs,
            inner_ty,
            &err_name,
            VecSpec::DistinctOnly(distinct),
            emit,
        ),
    }
}

#[derive(Clone, Copy)]
enum VecSpec<'a> {
    Len(&'a UsizeBound, &'a UsizeBound, Option<&'a VecDistinct>),
    DistinctOnly(&'a VecDistinct),
}

#[allow(clippy::too_many_arguments)]
fn build_distinct_tokens(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    struct_extra: &[TokenStream],
    elem_ty: &Type,
    reserved: &std::collections::BTreeSet<String>,
    distinct: &VecDistinct,
    emit: &crate::EmitControls,
    allow_dep: &TokenStream,
    fmt_var: &Ident,
    index_var: &Ident,
    helper_items: &mut Vec<TokenStream>,
    err_variants: &mut Vec<TokenStream>,
    display_arms: &mut Vec<TokenStream>,
) -> TokenStream {
    err_variants.push(quote! {
        /// A duplicate entry was detected.
        Duplicate {
            /// Zero-based index of the duplicate item.
            index: ::core::primitive::usize,
        },
    });
    display_arms.push(quote! {
        Self::Duplicate { index: #index_var } => {
            ::core::write!(#fmt_var, "duplicate entry at index {}", #index_var)
        }
    });
    match distinct {
        VecDistinct::Ord => quote! { ::verin::Distinct },
        VecDistinct::By { key_fn, wire_key_preserving } => {
            let checker_ident = crate::fresh_hygienic_ident(
                &format!("__VerinDistinct{}", crate::unraw_ident(name)),
                reserved,
            );
            let owner = crate::owner_binding(name, Span::mixed_site());
            let owner_mask = crate::emit_local_masks(&[&owner]);
            let (self_alias_def, self_ref) =
                crate::emit_generic_self_alias(name, generics, reserved);
            let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
            let where_clause = crate::extend_where_clause(base_where, struct_extra);
            let wire_key_impl = if *wire_key_preserving {
                emit.apply_serde(emit_wire_key_preserving(&checker_ident))
            } else {
                TokenStream::new()
            };
            helper_items.push(quote! {
                #[doc(hidden)]
                // Keep helper type and trait names out of caller bounds, including macro expansions.
                #vis mod #checker_ident {
                    pub struct Checker<Owner>(::core::marker::PhantomData<fn() -> Owner>);

                    pub trait Key<Elem> {
                        fn check(items: &[Elem]) -> ::core::result::Result<(), ::verin::DuplicateError>;
                        fn check_last(items: &[Elem]) -> ::core::result::Result<(), ::verin::DuplicateError>;
                    }

                    impl<Owner: Key<Elem>, Elem> ::verin::DistinctChecker<Elem> for Checker<Owner> {
                        #[inline]
                        fn check_distinct(items: &[Elem]) -> ::core::result::Result<(), ::verin::DuplicateError> {
                            Owner::check(items)
                        }

                        #[inline]
                        fn check_distinct_last(items: &[Elem]) -> ::core::result::Result<(), ::verin::DuplicateError> {
                            Owner::check_last(items)
                        }
                    }
                }

                #allow_dep
                const _: () = {
                    #self_alias_def
                    #owner_mask

                    // Self in caller bounds and key_fn denotes the instantiated domain.
                    impl #impl_generics #checker_ident::Key<#elem_ty> for #self_ref #ty_generics #where_clause {
                        #[inline]
                        fn check(
                            #owner: &[#elem_ty],
                        ) -> ::core::result::Result<(), ::verin::DuplicateError> {
                            ::verin::check_distinct_by(#owner, #key_fn)
                        }

                        #[inline]
                        fn check_last(
                            #owner: &[#elem_ty],
                        ) -> ::core::result::Result<(), ::verin::DuplicateError> {
                            ::verin::check_distinct_last_by(#owner, #key_fn)
                        }
                    }
                };

                #wire_key_impl
            });
            quote! { ::verin::DistinctBy<#checker_ident::Checker<Self>> }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn expand_vec_domain(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    attrs: &[Attribute],
    inner_ty: &Type,
    err_name: &Ident,
    spec: VecSpec<'_>,
    emit: &crate::EmitControls,
) -> TokenStream {
    if let Err(err) = crate::domain::reject_non_vec_carrier(inner_ty, inner_ty.span()) {
        return err.to_compile_error();
    }
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::collect_generics_idents(generics, &mut reserved);
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    match spec {
        VecSpec::Len(min, max, d) => {
            min.collect_idents(&mut reserved);
            max.collect_idents(&mut reserved);
            if let Some(VecDistinct::By { key_fn, .. }) = d {
                crate::verus_emit::collect_token_idents(quote!(#key_fn), &mut reserved);
            }
        }
        VecSpec::DistinctOnly(VecDistinct::By { key_fn, .. }) => {
            crate::verus_emit::collect_token_idents(quote!(#key_fn), &mut reserved);
        }
        VecSpec::DistinctOnly(VecDistinct::Ord) => {}
    }
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    let (error_def, err_alias) = error_reference(generics, err_name, &reserved);
    let owner = crate::owner_binding(name, Span::mixed_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let [fmt_var, actual_var, index_var] = display_bindings();
    let verus_elem_ty = extract_vec_elem_type_opt(inner_ty);
    let is_generic = !generics.params.is_empty();
    let canonical_vec: Type = syn::parse_quote!(
        ::verin::__private::Vec<<#inner_ty as ::verin::__private::SeqCarrier>::Elem>
    );
    let raw_ty: Type = if is_generic {
        canonical_vec.clone()
    } else {
        syn::parse_quote!(<#name as ::verin::DomainType>::Raw)
    };
    let elem_ty_owned: Type = if is_generic {
        syn::parse_quote!(<#inner_ty as ::verin::__private::SeqCarrier>::Elem)
    } else {
        syn::parse_quote!(<#raw_ty as ::verin::__private::SeqCarrier>::Elem)
    };
    let elem_ty: &Type = &elem_ty_owned;
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();

    let raw_distinct = match spec {
        VecSpec::Len(_, _, d) => d,
        VecSpec::DistinctOnly(d) => Some(d),
    };

    // A vector of length at most 1 can never contain duplicate elements, so
    // `distinct` / `distinct_by` is vacuously satisfied and omitting the
    // unreachable `Duplicate` check + error variant avoids dead match arms.
    // Declared codec gating (`wire_key_preserving`), `WireInjective`, and
    // `distinct_by` projection type-checking remain derived from `raw_distinct`.
    let (spec, collapsed_distinct) = match spec {
        VecSpec::Len(min, max, Some(_)) if max.lit_value().is_some_and(|m| m <= 1) => {
            (VecSpec::Len(min, max, None), true)
        }
        other => (other, false),
    };

    let needs_ord = matches!(
        spec,
        VecSpec::Len(_, _, Some(VecDistinct::Ord)) | VecSpec::DistinctOnly(VecDistinct::Ord)
    );
    let mut struct_extra = if is_generic {
        vec![quote! { #elem_ty: ::verin::Value }, quote! { #canonical_vec: ::verin::Value }]
    } else {
        Vec::new()
    };
    if is_generic && needs_ord {
        struct_extra.push(quote! { #elem_ty: ::core::cmp::Ord });
    }
    let struct_where = crate::extend_where_clause(base_where, &struct_extra);
    let mut gates = Vec::new();
    let mut helper_items = Vec::new();
    let mut err_variants = Vec::new();
    let mut display_arms = Vec::new();

    let allow_dep = crate::domain_allow(attrs);
    if collapsed_distinct && let Some(VecDistinct::By { key_fn, .. }) = raw_distinct {
        helper_items.push(quote! {
            #allow_dep
            const _: () = {
                #self_alias_def

                impl #impl_generics ::verin::__private::CheckValueFields
                    for #self_ref #ty_generics #struct_where
                {
                    fn __verin_check_fields() {
                        let _ = ::verin::check_distinct_by::<#elem_ty, _, _>(&[], #key_fn);
                    }
                }
            };
        });
    }

    let (pred_ty, map_err_expr, is_non_empty) = match spec {
        VecSpec::Len(min, max, distinct) => {
            let min_const = min.const_usize_arg(name);
            let max_const = max.const_usize_arg(name);
            let non_empty = min.lit_value().is_some_and(|m| m >= 1);
            gates.push(quote! {
                const _: () = ::verin::__private::force_gate::<::verin::__private::LenGate<#min_const, #max_const>>();
            });
            err_variants.push(quote! {
                /// Collection length fell outside the allowed range.
                Len {
                    /// Observed item count.
                    actual: ::core::primitive::usize,
                },
            });
            display_arms.push(quote! {
                Self::Len { actual: #actual_var } => {
                    ::core::write!(#fmt_var, "collection length {} is out of allowed range", #actual_var)
                }
            });
            let lp = quote! { ::verin::LenItems<#min_const, #max_const> };
            match distinct {
                Some(d) => {
                    if !is_generic && matches!(d, VecDistinct::Ord) && min.lit_value() != Some(0) {
                        let elem_ty_check = quote!(
                            <<#name as ::verin::DomainType>::Raw as ::verin::__private::SeqCarrier>::Elem
                        );
                        gates.push(emit_cardinality_guard(&elem_ty_check, min, name));
                    }
                    let dp = build_distinct_tokens(
                        vis,
                        name,
                        generics,
                        &struct_extra,
                        elem_ty,
                        &reserved,
                        d,
                        emit,
                        &allow_dep,
                        &fmt_var,
                        &index_var,
                        &mut helper_items,
                        &mut err_variants,
                        &mut display_arms,
                    );
                    (
                        quote! { ::verin::And<#lp, #dp> },
                        quote! {
                            match #owner {
                                ::verin::Either::Left(::verin::LenError { actual: #owner }) => {
                                    #err_alias::Len { actual: #owner }
                                }
                                ::verin::Either::Right(::verin::DuplicateError { index: #owner }) => {
                                    #err_alias::Duplicate { index: #owner }
                                }
                            }
                        },
                        non_empty,
                    )
                }
                None => (
                    lp,
                    quote! {
                        match #owner {
                            ::verin::LenError { actual: #owner } => {
                                #err_alias::Len { actual: #owner }
                            }
                        }
                    },
                    non_empty,
                ),
            }
        }
        VecSpec::DistinctOnly(d) => {
            let dp = build_distinct_tokens(
                vis,
                name,
                generics,
                &struct_extra,
                elem_ty,
                &reserved,
                d,
                emit,
                &allow_dep,
                &fmt_var,
                &index_var,
                &mut helper_items,
                &mut err_variants,
                &mut display_arms,
            );
            (
                dp,
                quote! {
                    match #owner {
                        ::verin::DuplicateError { index: #owner } => {
                            #err_alias::Duplicate { index: #owner }
                        }
                    }
                },
                false,
            )
        }
    };

    let non_empty_methods = if is_non_empty {
        quote! {
            /// Panic-free borrow of the first item (`len >= 1` is guaranteed).
            #[inline]
            #[must_use]
            #vis fn first(&self) -> &#elem_ty {
                ::verin::Refined::first(&self.0)
            }

            /// Panic-free borrow of the last item (`len >= 1` is guaranteed).
            #[inline]
            #[must_use]
            #vis fn last(&self) -> &#elem_ty {
                ::verin::Refined::last(&self.0)
            }
        }
    } else {
        quote! {}
    };

    let emit_serde =
        !matches!(raw_distinct, Some(VecDistinct::By { wire_key_preserving: false, .. }));
    let require_elem_wire_injective =
        (is_generic && collapsed_distinct && matches!(raw_distinct, Some(VecDistinct::Ord)))
            .then_some(elem_ty);
    let distinct_wire_guard = if !is_generic && matches!(raw_distinct, Some(VecDistinct::Ord)) {
        emit.apply_wire_injective(emit_distinct_wire_guard(name, &reserved))
    } else {
        TokenStream::new()
    };
    let manual_serde =
        if is_generic { TokenStream::new() } else { emit.apply_manual_serde_check(name) };
    let serde_impls = if emit_serde {
        let wire_impls =
            emit.apply_wire_injective(emit_delegated_wire_injective(name, generics, &struct_extra));
        let refined_serde = emit_refined_serde_with_generics(
            name,
            generics,
            inner_ty,
            RefinedReader::Sequence(&pred_ty),
            &struct_extra,
            require_elem_wire_injective,
        );
        let vec_serde = emit.apply_serde(refined_serde);
        quote! { #distinct_wire_guard #wire_impls #vec_serde #manual_serde }
    } else {
        manual_serde
    };
    let (schema_min, schema_max, schema_distinct) = match spec {
        VecSpec::Len(min, max, distinct) => (
            min.runtime_usize_expr(name),
            Some(max.runtime_usize_expr(name)),
            matches!(distinct, Some(VecDistinct::Ord)),
        ),
        VecSpec::DistinctOnly(distinct) => {
            (quote!(0usize), None, matches!(distinct, VecDistinct::Ord))
        }
    };
    let schema_unique = schema_distinct && !matches!(emit.serde, crate::EmitControl::Manual);
    let schema_impls = emit.apply_schemars(emit_vec_json_schema(
        name,
        generics,
        &struct_extra,
        elem_ty,
        &schema_min,
        schema_max.as_ref(),
        schema_unique,
    ));
    let manual_schemars =
        if is_generic { TokenStream::new() } else { emit.apply_manual_schemars_check(name) };
    let schema_impls = quote! { #schema_impls #manual_schemars };
    let arb_impl = match emit.proptest {
        crate::ProptestControl::Default => {
            let (arb_min, arb_max, distinct_mode) = match spec {
                VecSpec::Len(min, max, distinct) => (
                    min.runtime_usize_expr(name),
                    max.runtime_usize_expr(name),
                    match distinct {
                        Some(VecDistinct::Ord) => VecDistinctMode::DistinctOrd,
                        Some(VecDistinct::By { key_fn, .. }) => VecDistinctMode::DistinctBy(key_fn),
                        None => VecDistinctMode::Unrestricted,
                    },
                ),
                VecSpec::DistinctOnly(d) => (
                    quote!(0usize),
                    quote!(16usize),
                    match d {
                        VecDistinct::Ord => VecDistinctMode::DistinctOrd,
                        VecDistinct::By { key_fn, .. } => VecDistinctMode::DistinctBy(key_fn),
                    },
                ),
            };
            emit_vec_arbitrary(
                name,
                generics,
                &struct_extra,
                elem_ty,
                &arb_min,
                &arb_max,
                distinct_mode,
            )
        }
        crate::ProptestControl::Never => TokenStream::new(),
        crate::ProptestControl::Manual if is_generic => TokenStream::new(),
        crate::ProptestControl::Manual => emit.proptest.apply_manual_check(name),
    };

    let verus_kind = verus_elem_ty.and_then(|v_elem| match spec {
        VecSpec::Len(min, max, None) if is_generic || is_verus_builtin_type(v_elem) => {
            Some(VecVerusKind::Len(min, max))
        }
        VecSpec::Len(min, max, Some(VecDistinct::Ord))
            if !is_generic && is_verus_scalar_type(v_elem) =>
        {
            Some(VecVerusKind::LenDistinct(min, max))
        }
        VecSpec::DistinctOnly(VecDistinct::Ord) if !is_generic && is_verus_scalar_type(v_elem) => {
            Some(VecVerusKind::Distinct)
        }
        VecSpec::Len(..) | VecSpec::DistinctOnly(_) => None,
    });

    let effective_emit = if emit_serde || matches!(emit.serde, crate::EmitControl::Manual) {
        emit.clone()
    } else {
        let mut adjusted = emit.clone();
        adjusted.serde = crate::EmitControl::Never;
        adjusted
    };
    let vec_generic_key_assert =
        emit_generic_json_map_key_assert(is_generic, &effective_emit, &canonical_vec);
    let lt = &generics.lt_token;
    let params = &generics.params;
    let gt = &generics.gt_token;
    let field_pred = match spec {
        VecSpec::Len(_, _, Some(VecDistinct::By { .. }))
        | VecSpec::DistinctOnly(VecDistinct::By { .. }) => {
            quote!(<Self as ::verin::DomainType>::Predicate)
        }
        _ => pred_ty.clone(),
    };
    let plain_struct_and_impl = quote! {
        #allow_dep
        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name #lt #params #gt (::verin::Refined<#canonical_vec, #field_pred>) #struct_where;

        #allow_dep
        const _: () = {
            #self_alias_def
            #error_def

            #[allow(clippy::same_name_method)]
            impl #impl_generics #self_ref #ty_generics #struct_where {
                /// Zero-cost shared borrow of the underlying vector.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying vector.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }

                #non_empty_methods
            }

            const _: () = {
                #owner_mask

                #[allow(clippy::same_name_method)]
                impl #impl_generics #self_ref #ty_generics #struct_where {
                    /// Validate `raw` against the collection invariant and construct `Self`.
                    ///
                    /// # Errors
                    ///
                    /// Returns an error variant when `raw` violates any collection constraint.
                    #[inline]
                    #vis fn try_new(#owner: #raw_ty) -> ::core::result::Result<Self, #err_alias> {
                        #vec_generic_key_assert
                        match ::verin::Refined::try_new(#owner) {
                            ::core::result::Result::Ok(#owner) => ::core::result::Result::Ok(Self(#owner)),
                            ::core::result::Result::Err(#owner) => ::core::result::Result::Err(#map_err_expr),
                        }
                    }

                    /// Push `item` while preserving all collection invariants atomically.
                    ///
                    /// # Errors
                    ///
                    /// Returns an error variant and leaves `self` unchanged if pushing
                    /// `item` would violate any collection constraint.
                    #[inline]
                    #vis fn try_push(&mut self, #owner: #elem_ty) -> ::core::result::Result<(), #err_alias> {
                        match ::verin::Refined::try_push(&mut self.0, #owner) {
                            ::core::result::Result::Ok(()) => ::core::result::Result::Ok(()),
                            ::core::result::Result::Err(#owner) => ::core::result::Result::Err(#map_err_expr),
                        }
                    }
                }
            };
        };
    };

    let (derive_clone, err_clone) = error_clone(err_name, verus_kind.is_some());
    let error_impls = error_impls(err_name, &display_arms);
    let err_enum_decl = quote! {
        /// Domain validation error returned when constructing or mutating this collection.
        #[::core::derive(::core::fmt::Debug, #derive_clone ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #(#err_variants)*
        }
        #err_clone
    };

    let verus_elem_proj: Type =
        syn::parse_quote!(<#inner_ty as ::verin::__private::SeqCarrier>::Elem);
    let (struct_and_impl, verus_block) = if let Some(vk) = verus_kind {
        let verus_tokens = emit_vec_verus(
            vis,
            name,
            generics,
            attrs,
            inner_ty,
            &verus_elem_proj,
            &pred_ty,
            err_name,
            vk,
        );
        (quote! { ::verin::__verin_if_not_verus! { #plain_struct_and_impl } }, verus_tokens)
    } else {
        let opaque = crate::verus_emit::emit_opaque_ex_type_spec(
            name,
            Some(generics),
            Some(&struct_where),
            &allow_dep,
        );
        (plain_struct_and_impl, opaque)
    };

    let vec_field_check = if is_generic {
        TokenStream::new()
    } else {
        let raw_ty = quote!(<#name as ::verin::DomainType>::Raw);
        let check = effective_emit.emit_field_check(false, false, &raw_ty);
        crate::wrap_with_attrs(&allow_dep, quote! { const _: () = { #check }; })
    };
    let vec_value_impl_body = if is_generic {
        effective_emit.value_flags_body_for_generic_inner(&canonical_vec)
    } else {
        effective_emit.value_flags_body(false, None)
    };
    let vec_non_json_map_key =
        effective_emit.value_non_json_map_key_body(crate::ValueNonJsonMapKey::Forbidden);
    let (value_impl, domain_where) = match (
        is_generic && matches!(raw_distinct, Some(VecDistinct::Ord)),
        &emit.serde,
    ) {
        (false, _) | (true, crate::EmitControl::Never | crate::EmitControl::Manual) => (
            quote! {
                impl #impl_generics ::verin::__private::ValueSeal for #self_ref #ty_generics #struct_where {}
                impl #impl_generics ::verin::Value for #self_ref #ty_generics #struct_where {
                    #vec_value_impl_body
                    #vec_non_json_map_key
                }
            },
            struct_where.clone(),
        ),
        (true, crate::EmitControl::Default) => {
            let mut wire_extra = struct_extra.clone();
            wire_extra.push(quote! { #elem_ty: ::verin::WireInjective });
            let wire_where = crate::extend_where_clause(base_where, &wire_extra);
            (
                quote! {
                    impl #impl_generics ::verin::__private::ValueSeal for #self_ref #ty_generics #wire_where {}
                    impl #impl_generics ::verin::Value for #self_ref #ty_generics #wire_where {
                        #vec_value_impl_body
                        #vec_non_json_map_key
                    }
                },
                wire_where,
            )
        }
        (true, crate::EmitControl::Cfg(meta)) => {
            let mut wire_extra = struct_extra.clone();
            wire_extra.push(quote! { #elem_ty: ::verin::WireInjective });
            let wire_where = crate::extend_where_clause(base_where, &wire_extra);
            let mut domain_extra = struct_extra.clone();
            domain_extra.push(quote! { Self: ::verin::Value });
            let domain_where = crate::extend_where_clause(base_where, &domain_extra);
            (
                quote! {
                    #[cfg(#meta)]
                    impl #impl_generics ::verin::__private::ValueSeal for #self_ref #ty_generics #wire_where {}
                    #[cfg(#meta)]
                    impl #impl_generics ::verin::Value for #self_ref #ty_generics #wire_where {
                        #vec_value_impl_body
                        #vec_non_json_map_key
                    }
                    #[cfg(not(#meta))]
                    impl #impl_generics ::verin::__private::ValueSeal for #self_ref #ty_generics #struct_where {}
                    #[cfg(not(#meta))]
                    impl #impl_generics ::verin::Value for #self_ref #ty_generics #struct_where {
                        #vec_value_impl_body
                    }
                },
                domain_where,
            )
        }
    };
    let try_from_body = if is_generic {
        quote! { Self::try_new(#owner) }
    } else {
        quote! { <Self as ::verin::DomainType>::try_new(#owner) }
    };
    let vec_gates = crate::wrap_with_attrs(&allow_dep, quote! { #(#gates)* #vec_field_check });
    let serde_impls = crate::wrap_with_attrs(&allow_dep, serde_impls);
    let schema_impls = crate::wrap_with_attrs(&allow_dep, schema_impls);
    let arb_impl = crate::wrap_with_attrs(&allow_dep, arb_impl);
    let trait_impls = quote! {
        #allow_dep
        const _: () = {
            #self_alias_def
            #error_def

            #value_impl

            impl #impl_generics ::core::convert::AsRef<[#elem_ty]> for #self_ref #ty_generics #struct_where {
                #[inline]
                fn as_ref(&self) -> &[#elem_ty] {
                    ::verin::__private::Vec::as_slice(::verin::Refined::as_inner(&self.0))
                }
            }

            impl #impl_generics ::core::convert::AsRef<#canonical_vec> for #self_ref #ty_generics #struct_where {
                #[inline]
                fn as_ref(&self) -> &#canonical_vec {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            impl #impl_generics ::core::borrow::Borrow<#canonical_vec> for #self_ref #ty_generics #struct_where {
                #[inline]
                fn borrow(&self) -> &#canonical_vec {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            const _: () = {
                #owner_mask

                impl #impl_generics ::verin::DomainType for #self_ref #ty_generics #domain_where {
                    type Raw = #canonical_vec;
                    type Predicate = #pred_ty;
                    type Error = #err_alias;

                    #[inline]
                    fn try_new(#owner: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                        #vec_generic_key_assert
                        match ::verin::Refined::try_new(#owner) {
                            ::core::result::Result::Ok(#owner) => ::core::result::Result::Ok(Self(#owner)),
                            ::core::result::Result::Err(#owner) => ::core::result::Result::Err(#map_err_expr),
                        }
                    }

                    #[inline]
                    fn as_inner(&self) -> &Self::Raw {
                        Self::as_inner(self)
                    }

                    #[inline]
                    fn into_inner(self) -> Self::Raw {
                        Self::into_inner(self)
                    }

                    #[inline]
                    fn as_refined(&self) -> &::verin::Refined<Self::Raw, Self::Predicate> {
                        &self.0
                    }

                    #[inline]
                    fn into_refined(self) -> ::verin::Refined<Self::Raw, Self::Predicate> {
                        self.0
                    }

                    #[inline]
                    fn from_refined(
                        #owner: ::verin::Refined<Self::Raw, Self::Predicate>,
                    ) -> Self {
                        #vec_generic_key_assert
                        Self(#owner)
                    }

                    #[inline]
                    fn schema() -> ::verin::Schema {
                        <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
                    }
                }

                impl #impl_generics ::core::convert::TryFrom<#canonical_vec> for #self_ref #ty_generics #struct_where {
                    type Error = #err_alias;

                    #[inline]
                    fn try_from(#owner: #canonical_vec) -> ::core::result::Result<Self, Self::Error> {
                        #try_from_body
                    }
                }
            };
        };
    };
    quote! {
        #vec_gates
        #err_enum_decl
        #struct_and_impl
        #verus_block

        #error_impls

        const _: () = {
            #(#helper_items)*
            #trait_impls
            #serde_impls
        };

        #schema_impls
        #arb_impl
    }
}

#[cfg(test)]
fn check_vec_projection(output: &str) {
    let elem = quote!(<Vec<Item> as ::verin::__private::SeqCarrier>::Elem);
    assert!(output.contains(&quote!(Seq<#elem>).to_string()));
    assert!(output.contains(&format!("__verin_item : {elem}) -> (")));
}

#[cfg(test)]
fn check_map_projection(output: &str) {
    let carrier = quote!(<BTreeMap<u32, Item> as ::verin::__private::MapCarrier>);
    let view = quote!(type V = ::verin::__private::vstd::map::Map<#carrier::Key, #carrier::Value>;);
    assert!(output.contains(&view.to_string()));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand_collection_domain {
        #[test]
        fn rejects_generic_self_in_either_endpoint() {
            super::super::check_collection_limits(&quote::format_ident!("Rows"));
        }
    }

    mod extract_vec_elem_type_opt {
        use quote::quote;

        use super::super::extract_vec_elem_type_opt;

        #[test]
        fn extracts_vec_element_and_rejects_non_vec_shapes() {
            for (ok_ts, expected) in [
                (quote!(Vec<u16>), "u16"),
                (quote!(std::vec::Vec<String>), "String"),
                (quote!(alloc::vec::Vec<u16>), "u16"),
            ] {
                let ty: syn::Type = syn::parse2(ok_ts).unwrap();
                let elem = extract_vec_elem_type_opt(&ty).unwrap();
                assert_eq!(quote!(#elem).to_string(), expected);
            }
            for bad in [
                quote!((u8,)),
                quote!(String),
                quote!(Option<u8>),
                quote!(a::b::Foo<u8>),
                quote!(<T as Tr>::Vec<u8>),
                quote!(Vec<u8>::Assoc),
                quote!(alloc::vec::Vec<u8>::Assoc),
                quote!(Vec),
                quote!(Vec<u8, u8>),
                quote!(Vec<'a>),
            ] {
                let ty: syn::Type = syn::parse2(bad).unwrap();
                assert!(extract_vec_elem_type_opt(&ty).is_none());
            }
        }
    }

    mod extract_map_kv_types_opt {
        use quote::quote;

        use super::super::extract_map_kv_types_opt;

        #[test]
        fn extracts_btree_map_kv_and_rejects_non_map_shapes() {
            for (ok_ts, expected_k, expected_v) in [
                (quote!(BTreeMap<u8, String>), "u8", "String"),
                (quote!(alloc::collections::BTreeMap<u8, String>), "u8", "String"),
            ] {
                let ty: syn::Type = syn::parse2(ok_ts).unwrap();
                let (k, v) = extract_map_kv_types_opt(&ty).unwrap();
                assert_eq!(quote!(#k).to_string(), expected_k);
                assert_eq!(quote!(#v).to_string(), expected_v);
            }
            for bad in [
                quote!((u8,)),
                quote!(String),
                quote!(HashMap<u8, String>),
                quote!(a::b::Foo<u8, String>),
                quote!(<T as Tr>::BTreeMap<u8, String>),
                quote!(BTreeMap < u8, String > ::Assoc),
                quote!(alloc::collections::BTreeMap < u8, String > ::Assoc),
                quote!(BTreeMap),
                quote!(BTreeMap<u8>),
                quote!(BTreeMap<u8, String, u16>),
                quote!(BTreeMap<'a, u8>),
                quote!(BTreeMap<u8, 'a>),
            ] {
                let ty: syn::Type = syn::parse2(bad).unwrap();
                assert!(extract_map_kv_types_opt(&ty).is_none());
            }
        }
    }

    mod expand_collection_domain_with_emit {
        use quote::format_ident;

        use super::super::{
            CollectionDomainArgs, CollectionKind, VecDistinct, expand_collection_domain,
        };

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_map_and_all_vec_collection_combinations() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Items");
            let attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone)])];
            let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
            let str_vec_ty: syn::Type = syn::parse_quote!(Vec<String>);
            let qual_vec_ty: syn::Type = syn::parse_quote!(alloc::vec::Vec<Item>);
            let scalar_map_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, u64>);
            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<String, String>);
            let map_bad_val_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, Item>);
            let alias_map_ty: syn::Type = syn::parse_quote!(MyMapAlias);
            let key_fn: syn::ExprPath = syn::parse_quote!(Item::id);

            let r = |lo: usize, hi: usize| {
                crate::bounds::UsizeRange::try_new(
                    crate::bounds::UsizeBound::Lit(lo),
                    crate::bounds::UsizeBound::Lit(hi),
                )
                .unwrap()
            };
            let no_gen = syn::Generics::default();

            let scalar_map_out = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &scalar_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 8) } },
            )
            .to_string();
            assert!(scalar_map_out.contains(":: verin :: __private :: verus !"));
            assert!(scalar_map_out.contains("DistinctMinWithinCardinality"));
            assert!(scalar_map_out.contains("verus_try_new"));
            assert!(!scalar_map_out.contains("mod __verin_verus_"));

            let generic_map_out = expand_collection_domain(
                &vis,
                &name,
                &syn::parse_quote!(<K, V>),
                &attrs,
                &syn::parse_quote!(BTreeMap<K, V>),
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 8) } },
            )
            .to_string();
            assert!(!generic_map_out.contains("DistinctMinWithinCardinality"));

            let map_bad_val_out = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_bad_val_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 8) } },
            )
            .to_string();
            assert!(!map_bad_val_out.contains("type_invariant"));
            assert!(map_bad_val_out.contains("__VerinExOpaque"));

            let map_out = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 8) } },
            )
            .to_string();
            assert!(map_out.contains("LenEntries < 0usize , 8usize >"));
            assert!(!map_out.contains("DistinctMinWithinCardinality"));
            assert!(!map_out.contains("type_invariant"));
            assert!(map_out.contains("__VerinExOpaque"));

            let no_prop_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(no_proptest), "#[m]")
                    .unwrap();
            let map_no_prop = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 8) } },
                &no_prop_emit,
            )
            .to_string();
            assert!(!map_no_prop.contains("Arbitrary"));

            let map_alias = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &alias_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 8) } },
            )
            .to_string();
            assert!(map_alias.contains("LenEntries"));

            let single_by = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen {
                        len: r(0, 1),
                        distinct: Some(VecDistinct::By {
                            key_fn: syn::parse_quote!(Self::key),
                            wire_key_preserving: false,
                        }),
                    },
                },
            )
            .to_string();
            assert!(single_by.contains("check_distinct_by"));
            assert!(!single_by.contains("Serialize for Items"));
            #[cfg(feature = "schemars")]
            assert!(map_alias.contains("model_map_schemars"));
            #[cfg(feature = "proptest")]
            {
                assert!(map_alias.contains("MapCarrier"));
                assert!(map_alias.contains("Arbitrary"));
            }

            let len_empty_ok = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(0, 10), distinct: None },
                },
                &no_prop_emit,
            )
            .to_string();
            assert!(len_empty_ok.contains("LenItems < 0usize , 10usize >"));
            assert!(!len_empty_ok.contains("pub fn first"));
            assert!(!len_empty_ok.contains("Arbitrary"));

            let len_distinct_ord = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 5), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(len_distinct_ord.contains("Distinct"));
            assert!(len_distinct_ord.contains("DistinctMinWithinCardinality"));
            assert!(len_distinct_ord.contains("pub fn first"));
            assert!(len_distinct_ord.contains("pub fn last"));
            assert!(len_distinct_ord.contains("__verin_assert_wire_elem"));

            let len_zero_distinct = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(0, 5), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(!len_zero_distinct.contains("DistinctMinWithinCardinality"));

            let generic_distinct = expand_collection_domain(
                &vis,
                &name,
                &syn::parse_quote!(<T>),
                &attrs,
                &syn::parse_quote!(Vec<T>),
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 5), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(!generic_distinct.contains("DistinctMinWithinCardinality"));

            let no_serde_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(no_serde), "#[m]").unwrap();
            let no_serde_distinct = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 5), distinct: Some(VecDistinct::Ord) },
                },
                &no_serde_emit,
            )
            .to_string();
            assert!(!no_serde_distinct.contains("__verin_assert_wire_elem"));
            assert!(!no_serde_distinct.contains("WireInjective"));

            for cap in [0_usize, 1_usize] {
                let trivial_distinct = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs,
                    &vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen {
                            len: r(0, cap),
                            distinct: Some(VecDistinct::Ord),
                        },
                    },
                )
                .to_string();
                assert!(!trivial_distinct.contains("Duplicate"));
                assert!(!trivial_distinct.contains("Distinct"));
            }

            let len_distinct_by = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &qual_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen {
                        len: r(1, 64),
                        distinct: Some(VecDistinct::By {
                            key_fn: key_fn.clone(),
                            wire_key_preserving: false,
                        }),
                    },
                },
            )
            .to_string();
            assert!(len_distinct_by.contains("DistinctBy"));
            assert!(!len_distinct_by.contains("DistinctMinWithinCardinality"));
            assert!(len_distinct_by.contains("check_distinct_by"));
            assert!(len_distinct_by.contains("VALUE_FLAG_NO_SERDE"));
            assert!(!len_distinct_by.contains("WireKeyPreserving"));
            assert!(!len_distinct_by.contains("Serialize for"));

            let len_distinct_by_wire = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &qual_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen {
                        len: r(1, 64),
                        distinct: Some(VecDistinct::By {
                            key_fn: key_fn.clone(),
                            wire_key_preserving: true,
                        }),
                    },
                },
            )
            .to_string();
            assert!(len_distinct_by_wire.contains("DistinctBy"));
            #[cfg(feature = "serde")]
            {
                assert!(len_distinct_by_wire.contains("WireKeyPreserving"));
                assert!(len_distinct_by_wire.contains("Serialize for"));
            }

            let distinct_only_ord = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs { kind: CollectionKind::VecDistinctOnly(VecDistinct::Ord) },
            )
            .to_string();
            assert!(distinct_only_ord.contains(":: verin :: Distinct"));
            assert!(!distinct_only_ord.contains("pub fn first"));

            let distinct_only_by = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &qual_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecDistinctOnly(VecDistinct::By {
                        key_fn: key_fn.clone(),
                        wire_key_preserving: false,
                    }),
                },
            )
            .to_string();
            assert!(distinct_only_by.contains("DistinctBy"));
            assert!(!distinct_only_by.contains("WireKeyPreserving"));

            let vec_non_builtin = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &qual_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                },
            )
            .to_string();
            assert!(!vec_non_builtin.contains("type_invariant"));
            assert!(vec_non_builtin.contains("__VerinExOpaque"));

            let str_vec_len_distinct = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &str_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(!str_vec_len_distinct.contains("type_invariant"));
            assert!(str_vec_len_distinct.contains("__VerinExOpaque"));

            let str_vec_distinct_only = expand_collection_domain(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &str_vec_ty,
                &CollectionDomainArgs { kind: CollectionKind::VecDistinctOnly(VecDistinct::Ord) },
            )
            .to_string();
            assert!(!str_vec_distinct_only.contains("type_invariant"));
            assert!(str_vec_distinct_only.contains("__VerinExOpaque"));

            // Generic Vec<Item>, Vec<T> + distinct/distinct_by, and BTreeMap<K, V> / BTreeMap<u32, V>.
            let gen_item: syn::Generics = syn::parse_quote!(<Item>);
            let mut gen_item_where: syn::Generics = syn::parse_quote!(<Item>);
            gen_item_where.where_clause = Some(syn::parse_quote!(where Item: Copy));
            let mut gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
            gen_kv.where_clause = Some(syn::parse_quote!(where K: Ord));
            let gen_vec_ty: syn::Type = syn::parse_quote!(Vec<Item>);
            let gen_int_map_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, Item>);
            let gen_kv_map_ty: syn::Type = syn::parse_quote!(BTreeMap<K, V>);

            let gen_vec_out = expand_collection_domain(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(0, 256), distinct: None },
                },
            )
            .to_string();
            assert!(gen_vec_out.contains("struct Items < Item >"));
            assert!(gen_vec_out.contains(":: verin :: __private :: verus !"));
            assert!(!gen_vec_out.contains("mod __verin_verus_"));
            assert!(gen_vec_out.contains("reject_recursive_types (Item)"));
            super::super::check_vec_projection(&gen_vec_out);

            let gen_vec_ord = expand_collection_domain(
                &vis,
                &name,
                &gen_item_where,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 8), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(gen_vec_ord.contains("Item : Copy"));
            assert!(gen_vec_ord.contains("SeqCarrier > :: Elem : :: core :: cmp :: Ord"));
            assert!(gen_vec_ord.contains("SeqCarrier > :: Elem : :: verin :: WireInjective"));
            assert!(gen_vec_ord.contains("Self :: try_new"));
            assert!(!gen_vec_ord.contains("type_invariant"));
            assert!(gen_vec_ord.contains("__VerinExOpaque"));

            let gen_vec_ord_collapsed = expand_collection_domain(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(0, 1), distinct: Some(VecDistinct::Ord) },
                },
            )
            .to_string();
            assert!(
                gen_vec_ord_collapsed.contains("SeqCarrier > :: Elem : :: verin :: WireInjective")
            );

            let gen_vec_ord_no_serde = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 8), distinct: Some(VecDistinct::Ord) },
                },
                &no_serde_emit,
            )
            .to_string();
            assert!(
                !gen_vec_ord_no_serde.contains("SeqCarrier > :: Elem : :: verin :: WireInjective")
            );

            let cfg_serde_emit = crate::EmitControls::parse_attr_options(
                &quote::quote!(serde_cfg(feature = "wire")),
                "#[m]",
            )
            .unwrap();
            let gen_vec_ord_cfg_serde = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 8), distinct: Some(VecDistinct::Ord) },
                },
                &cfg_serde_emit,
            )
            .to_string();
            assert!(gen_vec_ord_cfg_serde.contains("# [cfg (feature = \"wire\")]"));
            assert!(gen_vec_ord_cfg_serde.contains("# [cfg (not (feature = \"wire\"))]"));
            assert!(
                gen_vec_ord_cfg_serde.contains("SeqCarrier > :: Elem : :: verin :: WireInjective")
            );
            assert!(gen_vec_ord_cfg_serde.contains("Self : :: verin :: Value"));

            let gen_vec_distinct_only_ord = expand_collection_domain(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs { kind: CollectionKind::VecDistinctOnly(VecDistinct::Ord) },
            )
            .to_string();
            assert!(
                gen_vec_distinct_only_ord.contains("SeqCarrier > :: Elem : :: core :: cmp :: Ord")
            );
            assert!(!gen_vec_distinct_only_ord.contains("type_invariant"));
            assert!(gen_vec_distinct_only_ord.contains("__VerinExOpaque"));

            let gen_vec_distinct_by = expand_collection_domain(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecDistinctOnly(VecDistinct::By {
                        key_fn,
                        wire_key_preserving: true,
                    }),
                },
            )
            .to_string();
            assert!(gen_vec_distinct_by.contains("DistinctBy"));

            let manual_prop_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(manual_proptest), "#[m]")
                    .unwrap();
            let concrete_manual_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                },
                &manual_prop_emit,
            )
            .to_string();
            assert!(concrete_manual_vec.contains("__verin_if_proptest"));
            assert!(concrete_manual_vec.contains("Arbitrary"));
            let generic_manual_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                },
                &manual_prop_emit,
            )
            .to_string();
            assert!(!generic_manual_vec.contains("Arbitrary"));
            let concrete_manual_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_prop_emit,
            )
            .to_string();
            assert!(concrete_manual_map.contains("__verin_if_proptest"));
            let generic_manual_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_kv,
                &attrs,
                &gen_kv_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_prop_emit,
            )
            .to_string();
            assert!(!generic_manual_map.contains("Arbitrary"));

            let manual_serde_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(manual_serde), "#[m]")
                    .unwrap();
            let concrete_manual_serde_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen {
                        len: r(1, 4),
                        distinct: Some(VecDistinct::By {
                            key_fn: syn::parse_quote!(key_fn),
                            wire_key_preserving: false,
                        }),
                    },
                },
                &manual_serde_emit,
            )
            .to_string();
            assert!(concrete_manual_serde_vec.contains("__verin_if_serde"));
            assert!(concrete_manual_serde_vec.contains("Serialize"));
            assert!(!concrete_manual_serde_vec.contains("VALUE_FLAG_NO_SERDE"));
            let generic_manual_serde_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: Some(VecDistinct::Ord) },
                },
                &manual_serde_emit,
            )
            .to_string();
            assert!(!generic_manual_serde_vec.contains("WireInjective"));
            assert!(!generic_manual_serde_vec.contains("__verin_if_serde"));
            let concrete_manual_serde_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_serde_emit,
            )
            .to_string();
            assert!(concrete_manual_serde_map.contains("__verin_if_serde"));
            let generic_manual_serde_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_kv,
                &attrs,
                &gen_kv_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_serde_emit,
            )
            .to_string();
            assert!(!generic_manual_serde_map.contains("__verin_if_serde"));
            assert!(!generic_manual_serde_map.contains("AssertJsonMapKeyCarrier"));

            let cfg_serde_emit = crate::EmitControls::parse_attr_options(
                &quote::quote!(serde_cfg(feature = "w")),
                "#[m]",
            )
            .unwrap();
            let partial_gen: syn::Generics = syn::parse_quote!(<V>);
            let partial_map_ty: syn::Type = syn::parse_quote!(BTreeMap<Option<u8>, V>);
            let partial_default = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &partial_gen,
                &attrs,
                &partial_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &crate::EmitControls::default(),
            )
            .to_string();
            assert!(!partial_default.contains(":: JsonMapKeyCarrier"));
            assert!(partial_default.contains("AssertJsonMapKeyCarrier"));
            let partial_cfg = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &partial_gen,
                &attrs,
                &partial_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &cfg_serde_emit,
            )
            .to_string();
            assert!(partial_cfg.contains("# [cfg (feature = \"w\")]"));
            assert!(partial_cfg.contains("AssertJsonMapKeyCarrier"));
            let partial_manual = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &partial_gen,
                &attrs,
                &partial_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_serde_emit,
            )
            .to_string();
            assert!(!partial_manual.contains("AssertJsonMapKeyCarrier"));

            let manual_schema_emit =
                crate::EmitControls::parse_attr_options(&quote::quote!(manual_schemars), "#[m]")
                    .unwrap();
            let concrete_manual_schema_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                },
                &manual_schema_emit,
            )
            .to_string();
            assert!(concrete_manual_schema_vec.contains("__verin_if_schemars"));
            assert!(concrete_manual_schema_vec.contains("JsonSchema"));
            let generic_manual_schema_vec = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_vec_ty,
                &CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                },
                &manual_schema_emit,
            )
            .to_string();
            assert!(!generic_manual_schema_vec.contains("__verin_if_schemars"));
            let concrete_manual_schema_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &attrs,
                &map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_schema_emit,
            )
            .to_string();
            assert!(concrete_manual_schema_map.contains("__verin_if_schemars"));
            let generic_manual_schema_map = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &gen_kv,
                &attrs,
                &gen_kv_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(1, 4) } },
                &manual_schema_emit,
            )
            .to_string();
            assert!(!generic_manual_schema_map.contains("__verin_if_schemars"));

            let gen_int_map_out = expand_collection_domain(
                &vis,
                &name,
                &gen_item,
                &attrs,
                &gen_int_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 16) } },
            )
            .to_string();
            assert!(gen_int_map_out.contains(":: verin :: __private :: verus !"));
            assert!(!gen_int_map_out.contains("mod __verin_verus_"));
            assert!(gen_int_map_out.contains("reject_recursive_types (Item)"));
            super::super::check_map_projection(&gen_int_map_out);

            let gen_kv_map_out = expand_collection_domain(
                &vis,
                &name,
                &gen_kv,
                &attrs,
                &gen_kv_map_ty,
                &CollectionDomainArgs { kind: CollectionKind::Map { len_entries: r(0, 8) } },
            )
            .to_string();
            assert!(gen_kv_map_out.contains("struct Items < K , V >"));
            assert!(!gen_kv_map_out.contains("type_invariant"));
            assert!(gen_kv_map_out.contains("__VerinExOpaque"));
        }

        #[cfg(feature = "schemars")]
        #[test]
        fn manual_serde_distinct_vec_omits_unique_items_in_schema() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("ManualBytes");
            let no_gen = syn::Generics::default();
            let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
            let args = CollectionDomainArgs {
                kind: CollectionKind::VecLen {
                    len: crate::bounds::UsizeRange::try_new(
                        crate::bounds::UsizeBound::Lit(2),
                        crate::bounds::UsizeBound::Lit(2),
                    )
                    .unwrap(),
                    distinct: Some(VecDistinct::Ord),
                },
            };
            let manual_emit = crate::EmitControls {
                serde: crate::EmitControl::Manual,
                ..crate::EmitControls::default()
            };
            let manual_out = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &[],
                &vec_ty,
                &args,
                &manual_emit,
            )
            .to_string();
            assert!(manual_out.contains("false , :: verin :: __private :: schemars"));

            let default_out = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &no_gen,
                &[],
                &vec_ty,
                &args,
                &crate::EmitControls::default(),
            )
            .to_string();
            assert!(default_out.contains("domain_seq_schemars_with_unique"));
            assert!(default_out.contains("__VERIN_JSON_UNIQUE"));
        }

        #[test]
        fn routes_aliased_vec_domains_through_seq_carrier_associated_type() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("AliasedVec");
            let no_gen = syn::Generics::default();
            let args = CollectionDomainArgs {
                kind: CollectionKind::VecLen {
                    len: crate::bounds::UsizeRange::try_new(
                        crate::bounds::UsizeBound::Lit(1),
                        crate::bounds::UsizeBound::Lit(4),
                    )
                    .unwrap(),
                    distinct: None,
                },
            };
            let alias_ty: syn::Type = syn::parse_quote!(Octets);
            let rendered =
                expand_collection_domain(&vis, &name, &no_gen, &[], &alias_ty, &args).to_string();
            assert!(rendered.contains("SeqCarrier > :: Elem"));
            assert!(!rendered.contains("__verin_if_not_verus"));

            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<String, u8>);
            let bad_vec =
                expand_collection_domain(&vis, &name, &no_gen, &[], &map_ty, &args).to_string();
            assert!(bad_vec.contains("compile_error !"));

            let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
            let map_args = CollectionDomainArgs {
                kind: CollectionKind::Map {
                    len_entries: crate::bounds::UsizeRange::try_new(
                        crate::bounds::UsizeBound::Lit(1),
                        crate::bounds::UsizeBound::Lit(4),
                    )
                    .unwrap(),
                },
            };
            let bad_map =
                expand_collection_domain(&vis, &name, &no_gen, &[], &vec_ty, &map_args).to_string();
            assert!(bad_map.contains("compile_error !"));
        }

        #[test]
        fn pairs_value_seal_bounds_and_cfg_gates_with_value_on_generic_distinct_vecs() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("GenDistinct");
            let generics: syn::Generics = syn::parse_quote!(<T>);
            let vec_ty: syn::Type = syn::parse_quote!(Vec<T>);
            let args = CollectionDomainArgs {
                kind: CollectionKind::VecLen {
                    len: crate::bounds::UsizeRange::try_new(
                        crate::bounds::UsizeBound::Lit(0),
                        crate::bounds::UsizeBound::Lit(4),
                    )
                    .unwrap(),
                    distinct: Some(VecDistinct::Ord),
                },
            };

            let default_out = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &generics,
                &[],
                &vec_ty,
                &args,
                &crate::EmitControls::default(),
            )
            .to_string();
            let base_where = "where < Vec < T > as :: verin :: __private :: SeqCarrier > :: Elem : :: verin :: Value , :: verin :: __private :: Vec < < Vec < T > as :: verin :: __private :: SeqCarrier > :: Elem > : :: verin :: Value , < Vec < T > as :: verin :: __private :: SeqCarrier > :: Elem : :: core :: cmp :: Ord";
            let wire_bound = "< Vec < T > as :: verin :: __private :: SeqCarrier > :: Elem : :: verin :: WireInjective";
            assert!(
                default_out.contains(&format!(
                    "impl < T > :: verin :: __private :: ValueSeal for GenDistinct < T > {base_where} , {wire_bound} {{ }}"
                )),
                "unexpected default_out: {default_out}"
            );

            let cfg_emit = crate::EmitControls {
                serde: crate::EmitControl::Cfg(syn::parse_quote!(feature = "wire")),
                ..crate::EmitControls::default()
            };
            let cfg_out = super::super::expand_collection_domain_with_emit(
                &vis,
                &name,
                &generics,
                &[],
                &vec_ty,
                &args,
                &cfg_emit,
            )
            .to_string();
            assert!(
                cfg_out.contains(&format!(
                    "# [cfg (feature = \"wire\")] impl < T > :: verin :: __private :: ValueSeal for GenDistinct < T > {base_where} , {wire_bound} {{ }}"
                )),
                "unexpected cfg_out (wire): {cfg_out}"
            );
            assert!(
                cfg_out.contains(&format!(
                    "# [cfg (not (feature = \"wire\"))] impl < T > :: verin :: __private :: ValueSeal for GenDistinct < T > {base_where} {{ }}"
                )),
                "unexpected cfg_out (not wire): {cfg_out}"
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod expand_collection_domain {
        use proptest::test_runner::{Config, TestRunner};

        #[test]
        fn checks_lengths_for_any_owner_name() {
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&(0u16..1000), |suffix| {
                    super::super::check_collection_limits(&quote::format_ident!("Rows{suffix}"));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod extract_vec_elem_type_opt {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::extract_vec_elem_type_opt;

        #[test]
        fn matches_vec_and_rejects_other_types() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1u32..500u32, 1usize..=4), |(suffix, depth)| {
                let elem = format_ident!("Item{suffix}");
                let expected = elem.to_string();
                let mut nested = quote!(#elem);
                for _ in 0..depth {
                    nested = quote!(Option<#nested>);
                }
                let wrapped = syn::parse_quote!(Vec<#nested>);
                let inner = extract_vec_elem_type_opt(&wrapped).unwrap();
                prop_assert_eq!(quote!(#inner).to_string(), nested.to_string());
                for ok_ts in [
                    quote!(Vec<#elem>),
                    quote!(std::vec::Vec<#elem>),
                    quote!(alloc::vec::Vec<#elem>),
                ] {
                    let ok: syn::Type = syn::parse2(ok_ts).unwrap();
                    let got = extract_vec_elem_type_opt(&ok).unwrap();
                    prop_assert_eq!(quote!(#got).to_string(), expected.as_str());
                }
                for bad in [
                    quote!((#elem,)),
                    quote!(#elem),
                    quote!(Option<#elem>),
                    quote!(a::b::Foo<#elem>),
                    quote!(<T as Tr>::Vec<#elem>),
                    quote!(Vec<#elem>::Assoc),
                    quote!(alloc::vec::Vec<#elem>::Assoc),
                    quote!(Vec<#elem, #elem>),
                ] {
                    let ty: syn::Type = syn::parse2(bad).unwrap();
                    prop_assert!(extract_vec_elem_type_opt(&ty).is_none());
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod extract_map_kv_types_opt {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::extract_map_kv_types_opt;

        #[test]
        fn matches_btree_map_and_rejects_other_types() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1u32..500u32, 1usize..=4), |(suffix, depth)| {
                let k = format_ident!("Key{suffix}");
                let v = format_ident!("Val{suffix}");
                let expected_k = k.to_string();
                let expected_v = v.to_string();
                let mut nested = quote!(#v);
                for _ in 0..depth {
                    nested = quote!(Vec<#nested>);
                }
                let wrapped = syn::parse_quote!(BTreeMap<#k, #nested>);
                let (key, value) = extract_map_kv_types_opt(&wrapped).unwrap();
                prop_assert_eq!(quote!(#key).to_string(), expected_k.as_str());
                prop_assert_eq!(quote!(#value).to_string(), nested.to_string());
                for ok_ts in
                    [quote!(BTreeMap<#k, #v>), quote!(alloc::collections::BTreeMap<#k, #v>)]
                {
                    let ok: syn::Type = syn::parse2(ok_ts).unwrap();
                    let (got_k, got_v) = extract_map_kv_types_opt(&ok).unwrap();
                    prop_assert_eq!(quote!(#got_k).to_string(), expected_k.as_str());
                    prop_assert_eq!(quote!(#got_v).to_string(), expected_v.as_str());
                }
                for bad in [
                    quote!((#k,)),
                    quote!(#k),
                    quote!(HashMap<#k, #v>),
                    quote!(a::b::Foo<#k, #v>),
                    quote!(<T as Tr>::BTreeMap<#k, #v>),
                    quote!(BTreeMap<#k, #v>::Assoc),
                    quote!(alloc::collections::BTreeMap<#k, #v>::Assoc),
                    quote!(BTreeMap<#k>),
                    quote!(BTreeMap<#k, #v, #v>),
                    quote!(BTreeMap<'a, #v>),
                    quote!(BTreeMap<#k, 'a>),
                ] {
                    let ty: syn::Type = syn::parse2(bad).unwrap();
                    prop_assert!(extract_map_kv_types_opt(&ty).is_none());
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod expand_collection_domain_with_emit {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::{
            CollectionDomainArgs, CollectionKind, VecDistinct, expand_collection_domain,
        };

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn expands_all_collection_kinds_and_rejects_bad_vec_types(
                suffix in 1u32..500u32,
                min in 0usize..=4usize,
                extra in 0usize..=16usize,
            ) {
                let max = min + extra;
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Coll{suffix}");
                let vec_ty: syn::Type = syn::parse_quote!(Vec<u8>);
                let qual_ty: syn::Type = syn::parse_quote!(alloc::vec::Vec<Item>);
                let map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, u8>);
                let alias_ty: syn::Type = syn::parse_quote!(CustomMap);
                let key_fn: syn::ExprPath = syn::parse_quote!(Item::id);

                let r = |lo: usize, hi: usize| {
                crate::bounds::UsizeRange::try_new(
                    crate::bounds::UsizeBound::Lit(lo),
                    crate::bounds::UsizeBound::Lit(hi),
                )
                .unwrap()
            };
                let no_gen = syn::Generics::default();
                let range = r(min, max);
                let m = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &map_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::Map { len_entries: range.clone() },
                    },
                )
                .to_string();
                prop_assert!(m.contains("LenEntries"));

                let no_prop_emit =
                    crate::EmitControls::parse_attr_options(&quote::quote!(no_proptest), "#[m]")
                        .unwrap();
                let m_no_prop = super::super::expand_collection_domain_with_emit(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &map_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::Map { len_entries: range.clone() },
                    },
                    &no_prop_emit,
                )
                .to_string();
                prop_assert!(!m_no_prop.contains("Arbitrary"));

                let m_alias = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &alias_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::Map { len_entries: range.clone() },
                    },
                )
                .to_string();
                prop_assert!(m_alias.contains("LenEntries"));
                #[cfg(feature = "schemars")]
                prop_assert!(m_alias.contains("model_map_schemars"));
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(m_alias.contains("MapCarrier"));
                    prop_assert!(m_alias.contains("Arbitrary"));
                }

                let v_plain = super::super::expand_collection_domain_with_emit(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen { len: range.clone(), distinct: None },
                    },
                    &no_prop_emit,
                )
                .to_string();
                prop_assert_eq!(v_plain.contains("pub fn first"), min >= 1);
                prop_assert!(!v_plain.contains("Arbitrary"));

                let v_ord = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen {
                            len: r(min.max(1), max.max(1)),
                            distinct: Some(VecDistinct::Ord),
                        },
                    },
                )
                .to_string();
                prop_assert!(v_ord.contains("pub fn first"));

                let v_by = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &qual_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen {
                            len: r(0, max),
                            distinct: Some(VecDistinct::By {
                                key_fn: key_fn.clone(),
                                wire_key_preserving: false,
                            }),
                        },
                    },
                )
                .to_string();
                prop_assert!(!v_by.contains("pub fn first"));
                if max <= 1 {
                    prop_assert!(!v_by.contains("DistinctBy"));
                    prop_assert!(!v_by.contains("Duplicate"));
                } else {
                    prop_assert!(v_by.contains("DistinctBy"));
                    prop_assert!(!v_by.contains("WireKeyPreserving"));
                }

                let v_by_wire = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &qual_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen {
                            len: r(0, max),
                            distinct: Some(VecDistinct::By {
                                key_fn: key_fn.clone(),
                                wire_key_preserving: true,
                            }),
                        },
                    },
                )
                .to_string();
                if max <= 1 {
                    prop_assert!(!v_by_wire.contains("DistinctBy"));
                    prop_assert!(!v_by_wire.contains("Duplicate"));
                } else {
                    prop_assert!(v_by_wire.contains("DistinctBy"));
                    #[cfg(feature = "serde")]
                    {
                        prop_assert!(v_by_wire.contains("WireKeyPreserving"));
                        prop_assert!(v_by_wire.contains("Serialize for"));
                    }
                }

                let d_ord = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecDistinctOnly(VecDistinct::Ord),
                    },
                )
                .to_string();
                prop_assert!(d_ord.contains("Distinct"));

                let d_by = expand_collection_domain(
                    &vis,
                    &name,
                    &no_gen,
                    &[],
                    &qual_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecDistinctOnly(VecDistinct::By {
                            key_fn: key_fn.clone(),
                            wire_key_preserving: false,
                        }),
                    },
                )
                .to_string();
                prop_assert!(d_by.contains("DistinctBy"));

                let str_map_ty: syn::Type = syn::parse_quote!(BTreeMap<String, u8>);
                let bad_val_map_ty: syn::Type = syn::parse_quote!(BTreeMap<u8, Item>);
                let str_vec_ty: syn::Type = syn::parse_quote!(Vec<String>);
                for (ty, kind) in [
                    (str_map_ty, CollectionKind::Map { len_entries: range.clone() }),
                    (bad_val_map_ty, CollectionKind::Map { len_entries: range.clone() }),
                    (qual_ty, CollectionKind::VecLen { len: range.clone(), distinct: None }),
                    (
                        str_vec_ty.clone(),
                        CollectionKind::VecLen {
                            len: r(min, max.max(2)),
                            distinct: Some(VecDistinct::Ord),
                        },
                    ),
                    (str_vec_ty, CollectionKind::VecDistinctOnly(VecDistinct::Ord)),
                ] {
                    let out = expand_collection_domain(
                        &vis,
                        &name,
                        &no_gen,
                        &[],
                        &ty,
                        &CollectionDomainArgs { kind },
                    )
                    .to_string();
                    prop_assert!(!out.contains("__verin_if_not_verus"));
                }

                let alias_args = CollectionDomainArgs {
                    kind: CollectionKind::VecLen { len: r(1, 4), distinct: None },
                };
                let alias_ty: syn::Type = syn::parse_quote!(Octets);
                let alias_out =
                    expand_collection_domain(&vis, &name, &no_gen, &[], &alias_ty, &alias_args)
                        .to_string();
                prop_assert!(alias_out.contains("SeqCarrier > :: Elem"));
                prop_assert!(!alias_out.contains("__verin_if_not_verus"));

                let mut gen_item: syn::Generics = syn::parse_quote!(<Item>);
                gen_item.where_clause = Some(syn::parse_quote!(where Item: Copy));
                let gen_vec_ty: syn::Type = syn::parse_quote!(Vec<Item>);
                let gen_vec = expand_collection_domain(
                    &vis,
                    &name,
                    &gen_item,
                    &[],
                    &gen_vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen { len: range.clone(), distinct: None },
                    },
                )
                .to_string();
                prop_assert!(gen_vec.contains("reject_recursive_types (Item)"));
                super::super::check_vec_projection(&gen_vec);

                let gen_vec_ord = expand_collection_domain(
                    &vis,
                    &name,
                    &gen_item,
                    &[],
                    &gen_vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecLen {
                            len: r(min, max.max(2)),
                            distinct: Some(VecDistinct::Ord),
                        },
                    },
                )
                .to_string();
                prop_assert!(gen_vec_ord.contains("SeqCarrier > :: Elem : :: core :: cmp :: Ord"));

                let gen_vec_by = expand_collection_domain(
                    &vis,
                    &name,
                    &gen_item,
                    &[],
                    &gen_vec_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::VecDistinctOnly(VecDistinct::By {
                            key_fn,
                            wire_key_preserving: true,
                        }),
                    },
                )
                .to_string();
                prop_assert!(gen_vec_by.contains("DistinctBy"));

                let gen_int_map_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, Item>);
                let gen_int_map = expand_collection_domain(
                    &vis,
                    &name,
                    &gen_item,
                    &[],
                    &gen_int_map_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::Map { len_entries: range.clone() },
                    },
                )
                .to_string();
                prop_assert!(gen_int_map.contains("reject_recursive_types (Item)"));
                super::super::check_map_projection(&gen_int_map);

                let mut gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
                gen_kv.where_clause = Some(syn::parse_quote!(where K: Ord));
                let gen_kv_map_ty: syn::Type = syn::parse_quote!(BTreeMap<K, V>);
                let gen_kv_map = expand_collection_domain(
                    &vis,
                    &name,
                    &gen_kv,
                    &[],
                    &gen_kv_map_ty,
                    &CollectionDomainArgs {
                        kind: CollectionKind::Map { len_entries: range.clone() },
                    },
                )
                .to_string();
                prop_assert!(gen_kv_map.contains("LenEntries"));
                prop_assert!(gen_kv_map.contains("MapCarrier > :: Key : :: core :: cmp :: Ord"));
                prop_assert!(!gen_kv_map.contains("__verin_if_not_verus"));
            }
        }
    }
}
