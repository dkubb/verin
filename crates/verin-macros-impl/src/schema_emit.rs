//! `schemars::JsonSchema` and constructive `proptest::arbitrary::Arbitrary`
//! emission for `verin-macros` expansions.

use proc_macro2::TokenStream;
#[cfg(any(feature = "schemars", feature = "proptest"))]
use quote::quote;
use syn::{Ident, Type};

#[cfg(feature = "schemars")]
fn emit_json_schema_impl(
    name: &Ident,
    gen_param: Option<&Ident>,
    body: &TokenStream,
    inline: bool,
) -> TokenStream {
    emit_json_schema_impl_with_generics(
        name,
        &syn::Generics::default(),
        &[],
        gen_param,
        body,
        inline,
    )
}

#[cfg(feature = "schemars")]
fn emit_json_schema_impl_with_generics(
    name: &Ident,
    generics: &syn::Generics,
    extra_where: &[TokenStream],
    gen_param: Option<&Ident>,
    body: &TokenStream,
    inline: bool,
) -> TokenStream {
    let schema_name = crate::unraw_ident(name);
    let inline_method = if inline {
        quote! {
            fn inline_schema() -> ::core::primitive::bool {
                true
            }
        }
    } else {
        TokenStream::new()
    };
    let (shadow_fn, param_pat) = match gen_param {
        Some(p) => (crate::emit_local_masks(&[p]), quote! { #p }),
        None => (TokenStream::new(), quote! { _ }),
    };
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::collect_generics_idents(generics, &mut reserved);
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    let type_params: Vec<&Ident> = generics.type_params().map(|tp| &tp.ident).collect();
    let mut all_extra = extra_where.to_vec();
    for tp in &type_params {
        all_extra.push(quote! { #tp: 'static });
    }
    let where_clause = crate::extend_where_clause(base_where, &all_extra);
    let schema_name_body = if type_params.is_empty() {
        quote! { ::verin::__private::Cow::Borrowed(#schema_name) }
    } else {
        let fmt_placeholders = vec!["{}"; type_params.len()].join("_and_");
        let fmt_str = format!("{schema_name}_for_{fmt_placeholders}");
        quote! {
            ::verin::__private::Cow::Owned(::verin::__private::format!(
                #fmt_str,
                #(::verin::__private::sanitize_schema_type_name::<#type_params>()),*
            ))
        }
    };
    let inner_impl = quote! {
        #shadow_fn
        impl #impl_generics ::verin::__private::schemars::JsonSchema for #self_ref #ty_generics
        #where_clause
        {
            fn schema_name() -> ::verin::__private::Cow<'static, ::core::primitive::str> {
                #schema_name_body
            }

            fn schema_id() -> ::verin::__private::Cow<'static, ::core::primitive::str> {
                ::verin::__private::type_schema_id::<Self>()
            }

            #inline_method

            fn json_schema(
                #param_pat: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                #body
            }
        }
    };
    quote! {
        const _: () = {
            #self_alias_def
            #inner_impl
        };
    }
}

/// Emit `impl schemars::JsonSchema` deriving JSON Schema directly from
/// `<Self as verin::DomainType>::schema()`.
#[cfg(feature = "schemars")]
pub fn emit_domain_json_schema(name: &Ident) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(::verin::__private::schema_to_schemars(&<Self as ::verin::DomainType>::schema())),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_domain_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for an ASCII string domain with discrete
/// allowed byte lengths (`bytes(a | b)`), preserving exact-length alternatives
/// via `anyOf` instead of widening to a continuous `[a, b]` interval.
#[cfg(feature = "schemars")]
pub fn emit_str_discrete_json_schema(name: &Ident, allowed_lens: &[usize]) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(::verin::__private::str_discrete_lens_schemars(
            &<Self as ::verin::DomainType>::schema(),
            &[#(#allowed_lens),*],
        )),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_str_discrete_json_schema(_name: &Ident, _allowed_lens: &[usize]) -> TokenStream {
    TokenStream::new()
}

/// Emit contract-aware `impl schemars::JsonSchema` for a normalizing string
/// domain (`normalize(...)`), honoring `generator.contract()` so
/// `Contract::Serialize` emits the canonical post-normalization schema while
/// `Contract::Deserialize` emits a sound pre-normalization over-approximation.
#[cfg(feature = "schemars")]
pub fn emit_str_normalized_json_schema(
    name: &Ident,
    byte_ranges: &[TokenStream],
    char_ranges: &[TokenStream],
    discrete_bytes: &[usize],
    trim: Option<crate::domain_str::EffectiveTrim>,
    case: Option<crate::domain_str::EffectiveCase>,
) -> TokenStream {
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let trim_expr = match trim {
        Some(crate::domain_str::EffectiveTrim::Unicode) => {
            quote!(::core::option::Option::Some(::verin::__private::StrSchemaTrim::Unicode))
        }
        Some(crate::domain_str::EffectiveTrim::Ascii) => {
            quote!(::core::option::Option::Some(::verin::__private::StrSchemaTrim::Ascii))
        }
        None => quote!(::core::option::Option::None),
    };
    let case_expr = match case {
        Some(crate::domain_str::EffectiveCase::Lower) => {
            quote!(::core::option::Option::Some(::verin::__private::StrSchemaCase::Lower))
        }
        Some(crate::domain_str::EffectiveCase::Upper) => {
            quote!(::core::option::Option::Some(::verin::__private::StrSchemaCase::Upper))
        }
        None => quote!(::core::option::Option::None),
    };
    emit_json_schema_impl(
        name,
        Some(&owner),
        &quote!(::verin::__private::str_normalized_schemars(
            &<Self as ::verin::DomainType>::schema(),
            &[#(#byte_ranges),*],
            &[#(#char_ranges),*],
            &[#(#discrete_bytes),*],
            #trim_expr,
            #case_expr,
            #owner,
        )),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_str_normalized_json_schema(
    _name: &Ident,
    _byte_ranges: &[TokenStream],
    _char_ranges: &[TokenStream],
    _discrete_bytes: &[usize],
    _trim: Option<crate::domain_str::EffectiveTrim>,
    _case: Option<crate::domain_str::EffectiveCase>,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `core::time::Duration` domain
/// preserving the canonical `{"secs": u64, "nanos": 0..=999_999_999}` object shape.
#[cfg(feature = "schemars")]
pub fn emit_duration_json_schema(name: &Ident) -> TokenStream {
    emit_json_schema_impl(name, None, &quote!(::verin::__private::duration_domain_schemars()), true)
}

#[cfg(not(feature = "schemars"))]
pub fn emit_duration_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `rust_decimal::Decimal` domain
/// preserving conservative string-or-number JSON types.
#[cfg(feature = "schemars")]
pub fn emit_decimal_json_schema(name: &Ident) -> TokenStream {
    emit_json_schema_impl(name, None, &quote!(::verin::__private::decimal_domain_schemars()), true)
}

#[cfg(not(feature = "schemars"))]
pub fn emit_decimal_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` dispatching between integer and decimal
/// schemas through [`verin::__private::IntOrDecimalRange`].
#[cfg(feature = "schemars")]
pub fn emit_int_or_decimal_json_schema(name: &Ident, min: i128, max: i128) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(
            <<<Self as ::verin::DomainType>::Raw as ::verin::__private::IntOrDecimalRange<#min, #max>>::Kind
                as ::verin::__private::IntOrDecimalRangeKind<<Self as ::verin::DomainType>::Raw, #min, #max>
            >::json_schema(&<Self as ::verin::DomainType>::schema())
        ),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_int_or_decimal_json_schema(_name: &Ident, _min: i128, _max: i128) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` dispatching between binary float and
/// decimal schemas through [`verin::__private::FloatOrDecimalRange`].
#[cfg(feature = "schemars")]
#[allow(clippy::too_many_arguments)]
pub fn emit_float_or_decimal_json_schema(
    name: &Ident,
    min_m: i128,
    min_s: u32,
    max_m: i128,
    max_s: u32,
    min_n: i64,
    min_d: u64,
    max_n: i64,
    max_d: u64,
) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(
            <<<Self as ::verin::DomainType>::Raw as ::verin::__private::FloatOrDecimalRange<
                #min_m, #min_s, #max_m, #max_s, #min_n, #min_d, #max_n, #max_d
            >>::Kind
                as ::verin::__private::FloatOrDecimalRangeKind<
                    <Self as ::verin::DomainType>::Raw,
                    #min_m, #min_s, #max_m, #max_s, #min_n, #min_d, #max_n, #max_d
                >
            >::json_schema(&<Self as ::verin::DomainType>::schema())
        ),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
#[allow(clippy::too_many_arguments)]
pub fn emit_float_or_decimal_json_schema(
    _name: &Ident,
    _min_m: i128,
    _min_s: u32,
    _max_m: i128,
    _max_s: u32,
    _min_n: i64,
    _min_d: u64,
    _max_n: i64,
    _max_d: u64,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a binary float (`f32`/`f64`) domain,
/// using carrier-aware `float_domain_schemars` so `f32` bounds admit their own
/// `serde_json` (`ryu`) shortest-decimal wire representations.
#[cfg(feature = "schemars")]
pub fn emit_float_json_schema(name: &Ident, inner_ty: &Type) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(
            ::verin::__private::float_domain_schemars::<#inner_ty>(
                &<Self as ::verin::DomainType>::schema()
            )
        ),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_float_json_schema(_name: &Ident, _inner_ty: &Type) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `chrono::NaiveDate` domain using the
/// canonical singleton, 4-digit RFC 3339, or extended-year date schema.
#[cfg(feature = "schemars")]
pub fn emit_date_json_schema(name: &Ident, schema_expr: &TokenStream) -> TokenStream {
    emit_json_schema_impl(name, None, schema_expr, true)
}

#[cfg(not(feature = "schemars"))]
pub fn emit_date_json_schema(_name: &Ident, _schema_expr: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for an HTTP/HTTPS URL domain
/// (`minLength: 1`, `maxLength: 2048`, `pattern: "^https?://"`).
#[cfg(feature = "schemars")]
pub fn emit_http_url_json_schema(name: &Ident) -> TokenStream {
    emit_json_schema_impl(name, None, &quote!(::verin::__private::http_url_schemars()), true)
}

#[cfg(not(feature = "schemars"))]
pub fn emit_http_url_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for an RFC 9562 versioned UUID domain
/// (`"format": "uuid"`, 36-byte length, exact version + variant pattern).
#[cfg(feature = "schemars")]
pub fn emit_uuid_json_schema(
    name: &Ident,
    version: crate::domain_boundary::Rfc9562Version,
) -> TokenStream {
    let version = version.as_u8();
    emit_json_schema_impl(
        name,
        None,
        &quote!(::verin::__private::uuid_version_schemars::<#version>()),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_uuid_json_schema(
    _name: &Ident,
    _version: crate::domain_boundary::Rfc9562Version,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `Vec<T>` domain carrying its element
/// `items` subschema alongside `minItems`, optional `maxItems`, and `uniqueItems`.
#[cfg(feature = "schemars")]
pub fn emit_vec_json_schema(
    name: &Ident,
    generics: &syn::Generics,
    struct_extra_where: &[TokenStream],
    elem_ty: &Type,
    min_items: &TokenStream,
    max_items: Option<&TokenStream>,
    unique_items: bool,
) -> TokenStream {
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let max_items = max_items.map_or_else(
        || quote! { ::core::option::Option::None },
        |max| quote! { ::core::option::Option::Some(#max) },
    );
    let unique_expr = if unique_items {
        quote! { <#elem_ty as ::verin::Value>::__VERIN_JSON_UNIQUE }
    } else {
        quote! { false }
    };
    let mut extra_where = struct_extra_where.to_vec();
    if !generics.params.is_empty() {
        extra_where.push(quote! { #elem_ty: ::verin::__private::schemars::JsonSchema + 'static });
    }
    emit_json_schema_impl_with_generics(
        name,
        generics,
        &extra_where,
        Some(&owner),
        &quote! {
            ::verin::__private::model_schema_guarded::<Self>(#owner, |#owner| {
                ::verin::__private::domain_seq_schemars_with_unique(
                    #min_items,
                    #max_items,
                    #unique_expr,
                    ::verin::__private::schemars::SchemaGenerator::subschema_for::<#elem_ty>(#owner),
                )
            })
        },
        false,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_vec_json_schema(
    _name: &Ident,
    _generics: &syn::Generics,
    _struct_extra_where: &[TokenStream],
    _elem_ty: &Type,
    _min_items: &TokenStream,
    _max_items: Option<&TokenStream>,
    _unique_items: bool,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `BTreeMap<K, V>` domain by narrowing
/// the carrier's full map schema with `minProperties` and `maxProperties`.
#[cfg(feature = "schemars")]
pub fn emit_map_json_schema(
    name: &Ident,
    generics: &syn::Generics,
    struct_extra_where: &[TokenStream],
    map_ty: &Type,
    min_entries: &TokenStream,
    max_entries: &TokenStream,
) -> TokenStream {
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let mut extra_where = struct_extra_where.to_vec();
    if !generics.params.is_empty() {
        extra_where.push(quote! {
            <#map_ty as ::verin::__private::MapCarrier>::Key: ::verin::__private::schemars::JsonSchema + 'static
        });
        extra_where.push(quote! {
            <#map_ty as ::verin::__private::MapCarrier>::Value: ::verin::__private::schemars::JsonSchema + 'static
        });
    }
    emit_json_schema_impl_with_generics(
        name,
        generics,
        &extra_where,
        Some(&owner),
        &quote! {
            ::verin::__private::model_schema_guarded::<Self>(#owner, |#owner| {
                ::verin::__private::model_map_schemars_for::<
                    <#map_ty as ::verin::__private::MapCarrier>::Key,
                    <#map_ty as ::verin::__private::MapCarrier>::Value,
                >(#min_entries, #max_entries, #owner)
            })
        },
        false,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_map_json_schema(
    _name: &Ident,
    _generics: &syn::Generics,
    _struct_extra_where: &[TokenStream],
    _map_ty: &Type,
    _min_entries: &TokenStream,
    _max_entries: &TokenStream,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `#[verin::closed_set]` enum.
#[cfg(feature = "schemars")]
pub fn emit_closed_set_json_schema(name: &Ident) -> TokenStream {
    emit_json_schema_impl(
        name,
        None,
        &quote!(::verin::__private::schema_to_schemars(&::verin::Schema::of_closed_set::<Self>())),
        true,
    )
}

#[cfg(not(feature = "schemars"))]
pub fn emit_closed_set_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Field schema descriptor for `#[verin::model]` `JsonSchema` generation.
#[cfg_attr(not(feature = "schemars"), allow(dead_code))]
pub struct ModelSchemaField {
    pub ident: Ident,
    pub schema_expr: TokenStream,
    pub uses_generator: bool,
}

/// Emit `impl schemars::JsonSchema` for a `#[verin::model]` struct as a strict
/// closed JSON object (`additionalProperties: false`, every field required).
#[cfg(feature = "schemars")]
pub fn emit_model_json_schema(
    name: &Ident,
    gen_param: &Ident,
    fields: &[ModelSchemaField],
) -> TokenStream {
    let uses_generator = fields.iter().any(|f| f.uses_generator);
    let param = if uses_generator { Some(gen_param) } else { None };
    let entries: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let key = crate::unraw_ident(&f.ident);
            let expr = &f.schema_expr;
            quote! { (#key, #expr) }
        })
        .collect();
    let body = if uses_generator {
        quote! {
            ::verin::__private::model_schema_guarded::<Self>(#gen_param, |#gen_param| {
                ::verin::__private::model_object_schemars(&[
                    #(#entries,)*
                ])
            })
        }
    } else {
        quote! {
            ::verin::__private::model_object_schemars(&[
                #(#entries,)*
            ])
        }
    };
    emit_json_schema_impl(name, param, &body, false)
}

#[cfg(not(feature = "schemars"))]
pub fn emit_model_json_schema(
    _name: &Ident,
    _gen_param: &Ident,
    _fields: &[ModelSchemaField],
) -> TokenStream {
    TokenStream::new()
}

#[cfg(feature = "proptest")]
fn emit_arbitrary_impl(name: &Ident, body: &TokenStream) -> TokenStream {
    emit_arbitrary_impl_with_generics(name, &syn::Generics::default(), &[], body)
}

#[cfg(feature = "proptest")]
fn emit_arbitrary_impl_with_generics(
    name: &Ident,
    generics: &syn::Generics,
    extra_where: &[TokenStream],
    body: &TokenStream,
) -> TokenStream {
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let where_clause = crate::extend_where_clause(base_where, extra_where);
    if generics.params.is_empty() {
        return quote! { ::verin::__verin_if_proptest! {
            impl ::verin::__private::proptest::arbitrary::Arbitrary for #name
            #where_clause
            {
                type Parameters = ();
                type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

                fn arbitrary_with(
                    _: (),
                ) -> ::verin::__private::proptest::strategy::BoxedStrategy<Self> {
                    #body
                }
            }

            impl ::verin::__private::RecursiveField for #name
            #where_clause
            {
                fn recursive_strategy(
                ) -> ::verin::__private::proptest::strategy::BoxedStrategy<Self> {
                    ::verin::__private::lazy_any::<Self>()
                }
            }
        } };
    }
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::collect_generics_idents(generics, &mut reserved);
    let (self_alias_def, self_ref) = crate::emit_generic_self_alias(name, generics, &reserved);
    quote! { ::verin::__verin_if_proptest! {
        const _: () = {
            #self_alias_def

            impl #impl_generics ::verin::__private::proptest::arbitrary::Arbitrary for #self_ref #ty_generics
            #where_clause
            {
                type Parameters = ();
                type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

                fn arbitrary_with(
                    _: (),
                ) -> ::verin::__private::proptest::strategy::BoxedStrategy<Self> {
                    #body
                }
            }

            impl #impl_generics ::verin::__private::RecursiveField for #self_ref #ty_generics
            #where_clause
            {
                fn recursive_strategy(
                ) -> ::verin::__private::proptest::strategy::BoxedStrategy<Self> {
                    ::verin::__private::lazy_any::<Self>()
                }
            }
        };
    } }
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for integer domains.
#[cfg(feature = "proptest")]
pub fn emit_int_arbitrary(name: &Ident) -> TokenStream {
    emit_arbitrary_impl(name, &quote!(::verin::__private::int_domain_strategy::<Self>()))
}

#[cfg(not(feature = "proptest"))]
pub fn emit_int_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for string domains
/// using `<Self::Pred as PredicateSchema<String>>::__str_sample_hint()`,
/// covering paths, discrete byte lengths, non-ASCII literals, and trimming
/// with zero rejection overhead.
#[cfg(feature = "proptest")]
pub fn emit_str_arbitrary_from_pred(name: &Ident, trimmed: bool) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(::verin::__private::str_domain_strategy_from_pred::<Self>(#trimmed)),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_str_arbitrary_from_pred(_name: &Ident, _trimmed: bool) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for closed-set enums.
#[cfg(feature = "proptest")]
pub fn emit_closed_set_arbitrary(name: &Ident) -> TokenStream {
    emit_arbitrary_impl(name, &quote!(::verin::__private::closed_set_strategy::<Self>()))
}

#[cfg(not(feature = "proptest"))]
pub fn emit_closed_set_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for duration domains.
#[cfg(feature = "proptest")]
pub fn emit_duration_arbitrary(name: &Ident, min_nanos: u128, max_nanos: u128) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(::verin::__private::duration_domain_strategy::<Self>(#min_nanos, #max_nanos)),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_duration_arbitrary(_name: &Ident, _min_nanos: u128, _max_nanos: u128) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for finite float domains.
#[cfg(feature = "proptest")]
pub fn emit_float_finite_arbitrary(name: &Ident) -> TokenStream {
    emit_arbitrary_impl(name, &quote!(::verin::__private::float_finite_strategy::<Self>()))
}

#[cfg(not(feature = "proptest"))]
pub fn emit_float_finite_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for ranged float domains.
#[cfg(feature = "proptest")]
pub fn emit_float_range_arbitrary(
    name: &Ident,
    min_num: i64,
    min_den: u64,
    max_num: i64,
    max_den: u64,
) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(::verin::__private::float_range_strategy::<Self>(#min_num, #min_den, #max_num, #max_den)),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_float_range_arbitrary(
    _name: &Ident,
    _min_num: i64,
    _min_den: u64,
    _max_num: i64,
    _max_den: u64,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `chrono::NaiveDate`
/// domains using boundary-biased CE-day sampling with zero rejections.
#[cfg(feature = "proptest")]
pub fn emit_date_arbitrary(name: &Ident, min_days: i32, max_days: i32) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(::verin::__private::date_domain_strategy::<Self>(#min_days, #max_days)),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_date_arbitrary(_name: &Ident, _min_days: i32, _max_days: i32) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for decimal domains.
#[cfg(feature = "proptest")]
pub fn emit_decimal_arbitrary(
    name: &Ident,
    min_mant: i128,
    min_scale: u32,
    max_mant: i128,
    max_scale: u32,
    max_allowed_scale: u32,
) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote! {
            ::verin::__private::decimal_domain_strategy::<Self>(
                #min_mant,
                #min_scale,
                #max_mant,
                #max_scale,
                #max_allowed_scale,
            )
        },
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_decimal_arbitrary(
    _name: &Ident,
    _min_mant: i128,
    _min_scale: u32,
    _max_mant: i128,
    _max_scale: u32,
    _max_allowed_scale: u32,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` dispatching between
/// integer and decimal strategies through [`verin::__private::IntOrDecimalRange`].
#[cfg(feature = "proptest")]
pub fn emit_int_or_decimal_arbitrary(name: &Ident, min: i128, max: i128) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(
            <<<Self as ::verin::DomainType>::Raw as ::verin::__private::IntOrDecimalRange<#min, #max>>::Kind
                as ::verin::__private::IntOrDecimalRangeKind<<Self as ::verin::DomainType>::Raw, #min, #max>
            >::strategy::<Self>()
        ),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_int_or_decimal_arbitrary(_name: &Ident, _min: i128, _max: i128) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` dispatching between
/// binary float and decimal strategies through [`verin::__private::FloatOrDecimalRange`].
#[cfg(feature = "proptest")]
#[allow(clippy::too_many_arguments)]
pub fn emit_float_or_decimal_arbitrary(
    name: &Ident,
    min_m: i128,
    min_s: u32,
    max_m: i128,
    max_s: u32,
    min_n: i64,
    min_d: u64,
    max_n: i64,
    max_d: u64,
) -> TokenStream {
    emit_arbitrary_impl(
        name,
        &quote!(
            <<<Self as ::verin::DomainType>::Raw as ::verin::__private::FloatOrDecimalRange<
                #min_m, #min_s, #max_m, #max_s, #min_n, #min_d, #max_n, #max_d
            >>::Kind
                as ::verin::__private::FloatOrDecimalRangeKind<
                    <Self as ::verin::DomainType>::Raw,
                    #min_m, #min_s, #max_m, #max_s, #min_n, #min_d, #max_n, #max_d
                >
            >::strategy::<Self>()
        ),
    )
}

#[cfg(not(feature = "proptest"))]
#[allow(clippy::too_many_arguments)]
pub fn emit_float_or_decimal_arbitrary(
    _name: &Ident,
    _min_m: i128,
    _min_s: u32,
    _max_m: i128,
    _max_s: u32,
    _min_n: i64,
    _min_d: u64,
    _max_n: i64,
    _max_d: u64,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for HTTP/HTTPS URL domains.
#[cfg(feature = "proptest")]
pub fn emit_http_url_arbitrary(name: &Ident) -> TokenStream {
    emit_arbitrary_impl(name, &quote!(::verin::__private::http_url_strategy::<Self>()))
}

#[cfg(not(feature = "proptest"))]
pub fn emit_http_url_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for RFC 9562
/// versioned UUID domains.
#[cfg(feature = "proptest")]
pub fn emit_uuid_arbitrary(
    name: &Ident,
    version: crate::domain_boundary::Rfc9562Version,
) -> TokenStream {
    let version = version.as_u8();
    emit_arbitrary_impl(
        name,
        &quote!(::verin::__private::uuid_version_strategy::<Self, #version>()),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_uuid_arbitrary(
    _name: &Ident,
    _version: crate::domain_boundary::Rfc9562Version,
) -> TokenStream {
    TokenStream::new()
}

/// Distinctness mode for `Vec<T>` `Arbitrary` strategy generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VecDistinctMode<'a> {
    Unrestricted,
    DistinctOrd,
    DistinctBy(&'a syn::ExprPath),
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `Vec<T>` domains.
#[cfg(feature = "proptest")]
pub fn emit_vec_arbitrary(
    name: &Ident,
    generics: &syn::Generics,
    struct_extra_where: &[TokenStream],
    elem_ty: &Type,
    min_len: &TokenStream,
    max_len: &TokenStream,
    distinct: VecDistinctMode<'_>,
) -> TokenStream {
    let mut extra_where = struct_extra_where.to_vec();
    let strat_call = match distinct {
        VecDistinctMode::DistinctOrd => {
            if !generics.params.is_empty() {
                extra_where.push(quote! {
                    Self: ::verin::DomainType<Raw = ::verin::__private::Vec<#elem_ty>> + ::core::fmt::Debug + 'static
                });
                extra_where.push(quote! {
                    #elem_ty: ::verin::__private::proptest::arbitrary::Arbitrary + ::core::cmp::Ord + ::core::fmt::Debug + 'static
                });
            }
            quote! { ::verin::__private::vec_distinct_domain_strategy::<Self, #elem_ty>(#min_len, #max_len) }
        }
        VecDistinctMode::DistinctBy(key_fn) => {
            if !generics.params.is_empty() {
                extra_where.push(quote! {
                    Self: ::verin::DomainType<Raw = ::verin::__private::Vec<#elem_ty>> + ::core::fmt::Debug + 'static
                });
                extra_where.push(quote! {
                    #elem_ty: ::verin::__private::proptest::arbitrary::Arbitrary + ::core::fmt::Debug + 'static
                });
            }
            quote! { ::verin::__private::vec_distinct_by_domain_strategy::<Self, #elem_ty, _, _>(#min_len, #max_len, #key_fn) }
        }
        VecDistinctMode::Unrestricted => {
            if !generics.params.is_empty() {
                extra_where.push(quote! {
                    Self: ::verin::DomainType<Raw = ::verin::__private::Vec<#elem_ty>> + ::core::fmt::Debug + 'static
                });
                extra_where.push(quote! {
                    #elem_ty: ::verin::__private::proptest::arbitrary::Arbitrary + ::core::fmt::Debug + 'static
                });
            }
            quote! { ::verin::__private::vec_domain_strategy::<Self, #elem_ty>(#min_len, #max_len) }
        }
    };
    emit_arbitrary_impl_with_generics(name, generics, &extra_where, &strat_call)
}

#[cfg(not(feature = "proptest"))]
pub fn emit_vec_arbitrary(
    _name: &Ident,
    _generics: &syn::Generics,
    _struct_extra_where: &[TokenStream],
    _elem_ty: &Type,
    _min_len: &TokenStream,
    _max_len: &TokenStream,
    _distinct: VecDistinctMode<'_>,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `BTreeMap<K, V>` domains.
#[cfg(feature = "proptest")]
pub fn emit_map_arbitrary(
    name: &Ident,
    generics: &syn::Generics,
    struct_extra_where: &[TokenStream],
    key_ty: &Type,
    val_ty: &Type,
    min_len: &TokenStream,
    max_len: &TokenStream,
) -> TokenStream {
    let mut extra_where = struct_extra_where.to_vec();
    if !generics.params.is_empty() {
        extra_where.push(quote! {
            Self: ::verin::DomainType<Raw = ::verin::__private::BTreeMap<#key_ty, #val_ty>> + ::core::fmt::Debug + 'static
        });
        extra_where.push(quote! {
            #key_ty: ::verin::__private::proptest::arbitrary::Arbitrary + ::core::cmp::Ord + ::core::fmt::Debug + 'static
        });
        extra_where.push(quote! {
            #val_ty: ::verin::__private::proptest::arbitrary::Arbitrary + ::core::fmt::Debug + 'static
        });
    }
    emit_arbitrary_impl_with_generics(
        name,
        generics,
        &extra_where,
        &quote!(::verin::__private::map_domain_strategy::<Self, #key_ty, #val_ty>(#min_len, #max_len)),
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_map_arbitrary(
    _name: &Ident,
    _generics: &syn::Generics,
    _struct_extra_where: &[TokenStream],
    _key_ty: &Type,
    _val_ty: &Type,
    _min_len: &TokenStream,
    _max_len: &TokenStream,
) -> TokenStream {
    TokenStream::new()
}

/// Field strategy descriptor for `#[verin::model]` `Arbitrary` generation.
#[cfg_attr(not(feature = "proptest"), allow(dead_code))]
pub struct ModelArbField {
    pub strat_expr: TokenStream,
}

#[cfg(feature = "proptest")]
fn combine_balanced_pairs(
    first: &(TokenStream, Ident),
    rest: &[(TokenStream, Ident)],
) -> (TokenStream, TokenStream) {
    if rest.is_empty() {
        let (strat, arg) = first;
        return (strat.clone(), quote! { #arg });
    }
    let mid = rest.len() / 2;
    let (left_strat, left_pat) = combine_balanced_pairs(first, &rest[..mid]);
    let (right_strat, right_pat) = combine_balanced_pairs(&rest[mid], &rest[mid + 1..]);
    (quote! { (#left_strat, #right_strat) }, quote! { (#left_pat, #right_pat) })
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `#[verin::model]`.
#[cfg(feature = "proptest")]
pub fn emit_model_arbitrary(
    name: &Ident,
    first: &ModelArbField,
    rest: &[ModelArbField],
    is_infallible: bool,
) -> TokenStream {
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(first.strat_expr.clone(), &mut reserved);
    for field in rest {
        crate::verus_emit::collect_token_idents(field.strat_expr.clone(), &mut reserved);
    }
    let first_arg = crate::fresh_hygienic_ident("__verin_arg_0", &reserved);
    let first_pair = (first.strat_expr.clone(), first_arg.clone());
    let mut args = Vec::with_capacity(1 + rest.len());
    args.push(first_arg);
    let mut rest_pairs = Vec::with_capacity(rest.len());
    for (idx, field) in rest.iter().enumerate() {
        let arg = crate::fresh_hygienic_ident(&format!("__verin_arg_{}", idx + 1), &reserved);
        args.push(arg.clone());
        rest_pairs.push((field.strat_expr.clone(), arg));
    }
    let (combined_strat, combined_pat) = combine_balanced_pairs(&first_pair, &rest_pairs);
    let arg_refs: Vec<&Ident> = args.iter().collect();
    let arg_masks = crate::emit_local_masks(&arg_refs);
    let mapped_strat = if is_infallible {
        quote! {
            ::verin::__private::proptest::strategy::Strategy::prop_map(
                #combined_strat,
                {
                    #arg_masks
                    |#combined_pat| Self::new(#(#args),*)
                },
            )
        }
    } else {
        quote! {
            ::verin::__private::proptest::strategy::Strategy::prop_filter_map(
                #combined_strat,
                "admissible model",
                {
                    #arg_masks
                    |#combined_pat| ::core::result::Result::ok(Self::try_new(#(#args),*))
                },
            )
        }
    };
    emit_arbitrary_impl(
        name,
        &quote! {
            ::verin::__private::model_strategy(#mapped_strat)
        },
    )
}

#[cfg(not(feature = "proptest"))]
pub fn emit_model_arbitrary(
    _name: &Ident,
    _first: &ModelArbField,
    _rest: &[ModelArbField],
    _is_infallible: bool,
) -> TokenStream {
    TokenStream::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    #[cfg(feature = "proptest")]
    pub(super) fn inspect_pair_tree(tree: &str, leaf_close_parens: usize) -> (usize, Vec<&str>) {
        let mut cur_depth = 0_usize;
        let mut max_depth = 0_usize;
        let mut leaves = Vec::new();
        for mut piece in tree.split(" , ") {
            while let Some(rest) = piece.strip_prefix('(') {
                piece = rest;
                cur_depth += 1;
                max_depth = max_depth.max(cur_depth);
            }
            let closes = piece.matches(')').count() - leaf_close_parens;
            for _ in 0..closes {
                piece =
                    piece.strip_suffix(')').expect("balanced pair leaf must end with closing `)`");
                cur_depth -= 1;
            }
            leaves.push(piece);
        }
        assert_eq!(cur_depth, 0);
        (max_depth, leaves)
    }

    mod emit_domain_json_schema {
        use quote::format_ident;

        use super::super::emit_domain_json_schema;

        #[test]
        fn emits_json_schema_according_to_feature() {
            let name = format_ident!("DiscountRate");
            let rendered = emit_domain_json_schema(&name).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for DiscountRate"));
                assert!(rendered.contains("\"DiscountRate\""));
                assert!(rendered.contains("fn schema_id"));
                assert!(rendered.contains("type_schema_id :: < Self > ()"));
                assert!(rendered.contains("DomainType > :: schema"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_float_json_schema {
        use quote::format_ident;

        use super::super::emit_float_json_schema;

        #[test]
        fn emits_float_json_schema_according_to_feature() {
            let name = format_ident!("Ratio");
            let ty: syn::Type = syn::parse_quote!(f32);
            let rendered = emit_float_json_schema(&name, &ty).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for Ratio"));
                assert!(rendered.contains("float_domain_schemars :: < f32 >"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_closed_set_json_schema {
        use quote::format_ident;

        use super::super::emit_closed_set_json_schema;

        #[test]
        fn emits_closed_set_json_schema_according_to_feature() {
            let name = format_ident!("CabinClass");
            let rendered = emit_closed_set_json_schema(&name).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for CabinClass"));
                assert!(rendered.contains("\"CabinClass\""));
                assert!(rendered.contains("of_closed_set"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_model_json_schema {
        use quote::{format_ident, quote};

        use super::super::{ModelSchemaField, emit_model_json_schema};

        #[test]
        fn emits_model_json_schema_for_generator_and_static_fields() {
            let name = format_ident!("Booking");
            let static_fields = [ModelSchemaField {
                ident: format_ident!("depart"),
                schema_expr: quote!(::verin::__private::date_field_schemars()),
                uses_generator: false,
            }];
            let gen_fields = [ModelSchemaField {
                ident: format_ident!("tag"),
                schema_expr: quote!(generator.subschema_for::<Tag>()),
                uses_generator: true,
            }];
            let gen_param = format_ident!("__verin_generator");
            let static_rendered =
                emit_model_json_schema(&name, &gen_param, &static_fields).to_string();
            let gen_rendered = emit_model_json_schema(&name, &gen_param, &gen_fields).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(static_rendered.contains("JsonSchema for Booking"));
                assert!(
                    static_rendered
                        .contains("_ : & mut :: verin :: __private :: SchemarsGenerator")
                );
                assert!(static_rendered.contains("model_object_schemars"));
                assert!(gen_rendered.contains("__verin_generator :"));
                assert!(gen_rendered.contains("\"tag\""));
            }
            #[cfg(not(feature = "schemars"))]
            {
                assert_eq!(static_rendered, "");
                assert_eq!(gen_rendered, "");
            }
        }
    }

    mod emit_http_url_json_schema {
        use quote::format_ident;

        use super::super::emit_http_url_json_schema;

        #[test]
        fn emits_http_url_json_schema_according_to_feature() {
            let name = format_ident!("WebhookUrl");
            let rendered = emit_http_url_json_schema(&name).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for WebhookUrl"));
                assert!(rendered.contains("http_url_schemars"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_int_arbitrary {
        use quote::format_ident;

        use super::super::emit_int_arbitrary;

        #[test]
        fn emits_int_arbitrary_according_to_feature() {
            let name = format_ident!("Percent");
            let rendered = emit_int_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.starts_with(":: verin :: __verin_if_proptest ! {"));
                assert!(rendered.contains("Arbitrary for Percent"));
                assert!(rendered.contains("int_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_str_arbitrary_from_pred {
        use quote::format_ident;

        use super::super::emit_str_arbitrary_from_pred;

        #[test]
        fn emits_pred_hint_str_arbitrary_according_to_feature() {
            let name = format_ident!("TrimmedTitle");
            let rendered_trimmed = emit_str_arbitrary_from_pred(&name, true).to_string();
            let rendered_plain = emit_str_arbitrary_from_pred(&name, false).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered_trimmed.contains("Arbitrary for TrimmedTitle"));
                assert!(
                    rendered_trimmed.contains("str_domain_strategy_from_pred :: < Self > (true)")
                );
                assert!(
                    rendered_plain.contains("str_domain_strategy_from_pred :: < Self > (false)")
                );
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(rendered_trimmed, "");
                assert_eq!(rendered_plain, "");
            }
        }
    }

    mod emit_closed_set_arbitrary {
        use quote::format_ident;

        use super::super::emit_closed_set_arbitrary;

        #[test]
        fn emits_closed_set_arbitrary_according_to_feature() {
            let name = format_ident!("Status");
            let rendered = emit_closed_set_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Status"));
                assert!(rendered.contains("closed_set_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_duration_arbitrary {
        use quote::format_ident;

        use super::super::emit_duration_arbitrary;

        #[test]
        fn emits_duration_arbitrary_according_to_feature() {
            let name = format_ident!("Backoff");
            let rendered = emit_duration_arbitrary(&name, 100, 2000).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Backoff"));
                assert!(rendered.contains("duration_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_float_finite_arbitrary {
        use quote::format_ident;

        use super::super::emit_float_finite_arbitrary;

        #[test]
        fn emits_float_finite_arbitrary_according_to_feature() {
            let name = format_ident!("FiniteVal");
            let rendered = emit_float_finite_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for FiniteVal"));
                assert!(rendered.contains("float_finite_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_float_range_arbitrary {
        use quote::format_ident;

        use super::super::emit_float_range_arbitrary;

        #[test]
        fn emits_float_range_arbitrary_according_to_feature() {
            let name = format_ident!("Score");
            let rendered = emit_float_range_arbitrary(&name, 0, 1, 1, 1).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Score"));
                assert!(rendered.contains("float_range_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_decimal_arbitrary {
        use quote::format_ident;

        use super::super::emit_decimal_arbitrary;

        #[test]
        fn emits_decimal_arbitrary_according_to_feature() {
            let name = format_ident!("Price");
            let rendered = emit_decimal_arbitrary(&name, 1, 2, 1000, 2, 2).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Price"));
                assert!(rendered.contains("decimal_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_http_url_arbitrary {
        use quote::format_ident;

        use super::super::emit_http_url_arbitrary;

        #[test]
        fn emits_http_url_arbitrary_according_to_feature() {
            let name = format_ident!("Hook");
            let rendered = emit_http_url_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Hook"));
                assert!(rendered.contains("http_url_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_uuid_json_schema {
        use quote::format_ident;

        use super::super::emit_uuid_json_schema;
        use crate::domain_boundary::Rfc9562Version;

        #[test]
        fn emits_uuid_json_schema_according_to_feature() {
            let name = format_ident!("OrderId");
            let rendered = emit_uuid_json_schema(&name, Rfc9562Version::V7).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for OrderId"));
                assert!(rendered.contains("uuid_version_schemars :: < 7u8 > ()"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_vec_json_schema {
        use quote::{format_ident, quote};

        use super::super::emit_vec_json_schema;

        #[test]
        fn emits_vec_json_schema_with_optional_max_and_elem_subschema() {
            let name = format_ident!("Ids");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let elem_ty: syn::Type = syn::parse_quote!(u16);
            let gen_elem: syn::Type = syn::parse_quote!(T);
            let bounded = emit_vec_json_schema(
                &name,
                &no_gen,
                &[],
                &elem_ty,
                &quote!(1usize),
                Some(&quote!(5usize)),
                true,
            )
            .to_string();
            let unbounded =
                emit_vec_json_schema(&name, &no_gen, &[], &elem_ty, &quote!(0usize), None, false)
                    .to_string();
            let generic = emit_vec_json_schema(
                &name,
                &gen_t,
                &[],
                &gen_elem,
                &quote!(0usize),
                Some(&quote!(MAX_ITEMS)),
                false,
            )
            .to_string();
            let gen_k: syn::Generics = syn::parse_quote!(<K: ClosedSet>);
            let total_map_elem: syn::Type = syn::parse_quote!(TotalMap<K, u8>);
            let rows_name = format_ident!("Rows");
            let total_map_generic = emit_vec_json_schema(
                &rows_name,
                &gen_k,
                &[],
                &total_map_elem,
                &quote!(1usize),
                Some(&quote!(2usize)),
                false,
            )
            .to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(bounded.contains("model_schema_guarded"));
                assert!(bounded.contains("domain_seq_schemars_with_unique"));
                assert!(bounded.contains("__VERIN_JSON_UNIQUE"));
                assert!(bounded.contains("Some (5usize)"));
                assert!(bounded.contains("subschema_for :: < u16 >"));
                assert!(unbounded.contains("Option :: None"));
                assert!(!unbounded.contains("__VERIN_JSON_UNIQUE"));
                assert!(generic.contains("Ids_for_{}"));
                assert!(generic.contains("MAX_ITEMS"));
                assert!(generic.contains("T : :: verin :: __private :: schemars :: JsonSchema"));
                assert!(total_map_generic.contains("Rows_for_{}"));
                assert!(
                    total_map_generic
                        .contains(":: verin :: __private :: sanitize_schema_type_name :: < K > ()")
                );
                assert!(
                    total_map_generic
                        .contains("TotalMap < K , u8 > : :: verin :: __private :: schemars :: JsonSchema + 'static")
                );
                assert!(
                    !total_map_generic
                        .contains("K : :: verin :: __private :: schemars :: JsonSchema")
                );
            }
            #[cfg(not(feature = "schemars"))]
            {
                assert_eq!(bounded, "");
                assert_eq!(unbounded, "");
                assert_eq!(generic, "");
                assert_eq!(total_map_generic, "");
            }
        }
    }

    mod emit_map_json_schema {
        use quote::{format_ident, quote};

        use super::super::emit_map_json_schema;

        #[test]
        fn emits_map_json_schema_with_key_and_value_subschemas() {
            let name = format_ident!("Headers");
            let no_gen = syn::Generics::default();
            let gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
            let map_ty: syn::Type = syn::parse_quote!(BTreeMap<String, u16>);
            let gen_map: syn::Type = syn::parse_quote!(BTreeMap<K, V>);
            let rendered = emit_map_json_schema(
                &name,
                &no_gen,
                &[],
                &map_ty,
                &quote!(1usize),
                &quote!(8usize),
            )
            .to_string();
            let generic = emit_map_json_schema(
                &name,
                &gen_kv,
                &[],
                &gen_map,
                &quote!(0usize),
                &quote!(MAX_ENTRIES),
            )
            .to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("model_schema_guarded"));
                assert!(rendered.contains("model_map_schemars_for"));
                assert!(rendered.contains("(1usize , 8usize , Headers)"));
                assert!(rendered.contains("MapCarrier > :: Key"));
                assert!(rendered.contains("MapCarrier > :: Value"));
                assert!(generic.contains("Headers_for_{}_and_{}"));
                assert!(generic.contains("MAX_ENTRIES"));
            }
            #[cfg(not(feature = "schemars"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(generic, "");
            }
        }
    }

    mod emit_str_discrete_json_schema {
        use quote::format_ident;

        use super::super::emit_str_discrete_json_schema;

        #[test]
        fn emits_discrete_string_length_schema() {
            let name = format_ident!("GitOid");
            let rendered = emit_str_discrete_json_schema(&name, &[40, 64]).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for GitOid"));
                assert!(rendered.contains("str_discrete_lens_schemars"));
                assert!(rendered.contains("& [40usize , 64usize]"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_duration_json_schema {
        use quote::format_ident;

        use super::super::emit_duration_json_schema;

        #[test]
        fn emits_duration_domain_json_schema() {
            let name = format_ident!("Timeout");
            let rendered = emit_duration_json_schema(&name).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for Timeout"));
                assert!(rendered.contains("duration_domain_schemars ()"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_decimal_json_schema {
        use quote::format_ident;

        use super::super::emit_decimal_json_schema;

        #[test]
        fn emits_decimal_domain_json_schema() {
            let name = format_ident!("Price");
            let rendered = emit_decimal_json_schema(&name).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("JsonSchema for Price"));
                assert!(rendered.contains("decimal_domain_schemars ()"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_uuid_arbitrary {
        use quote::format_ident;

        use super::super::emit_uuid_arbitrary;
        use crate::domain_boundary::Rfc9562Version;

        #[test]
        fn emits_uuid_arbitrary_according_to_feature() {
            let name = format_ident!("OrderId");
            let rendered = emit_uuid_arbitrary(&name, Rfc9562Version::V7).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for OrderId"));
                assert!(rendered.contains("uuid_version_strategy :: < Self , 7u8 >"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_vec_arbitrary {
        use quote::format_ident;

        use super::super::{VecDistinctMode, emit_vec_arbitrary};

        #[test]
        fn emits_plain_and_distinct_vec_arbitrary_according_to_feature() {
            let name = format_ident!("Items");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<T>);
            let elem: syn::Type = syn::parse_quote!(u16);
            let gen_elem: syn::Type = syn::parse_quote!(T);
            let key_fn: syn::ExprPath = syn::parse_quote!(Item::id);
            let min_ts = quote::quote!(1usize);
            let max_ts = quote::quote!(4usize);
            let zero_ts = quote::quote!(0usize);
            let plain = emit_vec_arbitrary(
                &name,
                &no_gen,
                &[],
                &elem,
                &min_ts,
                &max_ts,
                VecDistinctMode::Unrestricted,
            )
            .to_string();
            let distinct = emit_vec_arbitrary(
                &name,
                &no_gen,
                &[],
                &elem,
                &min_ts,
                &max_ts,
                VecDistinctMode::DistinctOrd,
            )
            .to_string();
            let distinct_by = emit_vec_arbitrary(
                &name,
                &no_gen,
                &[],
                &elem,
                &min_ts,
                &max_ts,
                VecDistinctMode::DistinctBy(&key_fn),
            )
            .to_string();
            let gen_plain = emit_vec_arbitrary(
                &name,
                &gen_t,
                &[],
                &gen_elem,
                &zero_ts,
                &max_ts,
                VecDistinctMode::Unrestricted,
            )
            .to_string();
            let gen_ord = emit_vec_arbitrary(
                &name,
                &gen_t,
                &[],
                &gen_elem,
                &zero_ts,
                &max_ts,
                VecDistinctMode::DistinctOrd,
            )
            .to_string();
            let gen_by = emit_vec_arbitrary(
                &name,
                &gen_t,
                &[],
                &gen_elem,
                &zero_ts,
                &max_ts,
                VecDistinctMode::DistinctBy(&key_fn),
            )
            .to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(plain.contains("vec_domain_strategy"));
                assert!(distinct.contains("vec_distinct_domain_strategy"));
                assert!(distinct_by.contains("vec_distinct_by_domain_strategy"));
                assert!(distinct_by.contains("Item :: id"));
                assert!(gen_plain.contains("Arbitrary for Items < T >"));
                assert!(gen_ord.contains("Ord"));
                assert!(gen_by.contains("vec_distinct_by_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(plain, "");
                assert_eq!(distinct, "");
                assert_eq!(distinct_by, "");
                assert_eq!(gen_plain, "");
                assert_eq!(gen_ord, "");
                assert_eq!(gen_by, "");
            }
        }
    }

    mod emit_map_arbitrary {
        use quote::format_ident;

        use super::super::emit_map_arbitrary;

        #[test]
        fn emits_map_arbitrary_according_to_feature() {
            let name = format_ident!("Headers");
            let no_gen = syn::Generics::default();
            let gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
            let k: syn::Type = syn::parse_quote!(String);
            let v: syn::Type = syn::parse_quote!(u8);
            let gk: syn::Type = syn::parse_quote!(K);
            let gv: syn::Type = syn::parse_quote!(V);
            let rendered = emit_map_arbitrary(
                &name,
                &no_gen,
                &[],
                &k,
                &v,
                &quote::quote!(0usize),
                &quote::quote!(8usize),
            )
            .to_string();
            let generic = emit_map_arbitrary(
                &name,
                &gen_kv,
                &[],
                &gk,
                &gv,
                &quote::quote!(0usize),
                &quote::quote!(8usize),
            )
            .to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Headers"));
                assert!(rendered.contains("map_domain_strategy"));
                assert!(generic.contains("Arbitrary for Headers < K , V >"));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(rendered, "");
                assert_eq!(generic, "");
            }
        }
    }

    mod emit_model_arbitrary {
        use quote::{format_ident, quote};

        use super::super::{ModelArbField, emit_model_arbitrary};

        #[test]
        fn emits_model_arbitrary_for_single_and_multi_fields() {
            let name = format_ident!("Window");

            let field_a = ModelArbField { strat_expr: quote!(strat_a()) };
            let field_b = ModelArbField { strat_expr: quote!(strat_b()) };
            let single = emit_model_arbitrary(&name, &field_a, &[], false).to_string();
            let multi =
                emit_model_arbitrary(&name, &field_a, core::slice::from_ref(&field_b), false)
                    .to_string();
            let composite = emit_model_arbitrary(&name, &field_a, &[field_b], true).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(single.contains("Arbitrary for Window"));
                assert!(multi.contains("try_new"));
                assert!(composite.contains("prop_map"));
                assert!(composite.contains("Self :: new"));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(single, "");
                assert_eq!(multi, "");
                assert_eq!(composite, "");
            }
        }

        #[test]
        fn emits_balanced_strategy_and_pattern_pairs_for_wide_models() {
            let name = format_ident!("WideModel");
            let emit = |count: usize, is_infallible: bool| -> String {
                let fields: Vec<ModelArbField> = (0..count)
                    .map(|idx| {
                        let fn_ident = format_ident!("s{idx}");
                        ModelArbField { strat_expr: quote!(#fn_ident()) }
                    })
                    .collect();
                emit_model_arbitrary(&name, &fields[0], &fields[1..], is_infallible).to_string()
            };

            let three = emit(3, true);
            let four = emit(4, true);
            let five = emit(5, false);
            let wide = emit(64, true);

            #[cfg(feature = "proptest")]
            {
                assert!(three.contains("((s0 () , s1 ()) , s2 ())"));
                assert!(three.contains("| ((__verin_arg_0 , __verin_arg_1) , __verin_arg_2) |"));
                assert!(four.contains("((s0 () , s1 ()) , (s2 () , s3 ()))"));
                assert!(four.contains(
                    "| ((__verin_arg_0 , __verin_arg_1) , (__verin_arg_2 , __verin_arg_3)) |"
                ));
                assert!(five.contains("(((s0 () , s1 ()) , s2 ()) , (s3 () , s4 ()))"));
                assert!(five.contains(
                    "| (((__verin_arg_0 , __verin_arg_1) , __verin_arg_2) , (__verin_arg_3 , __verin_arg_4)) |"
                ));

                // Measure strategy and pattern nesting depth for 64 fields (log2(64) == 6).
                let strat_start = wide.find("prop_map (").unwrap() + "prop_map (".len();
                let strat_end = wide[strat_start..].find(" , {").unwrap() + strat_start;
                let (strat_depth, strat_leaves) =
                    super::inspect_pair_tree(&wide[strat_start..strat_end], 1);
                let expected_strats: Vec<String> = (0..64).map(|i| format!("s{i} ()")).collect();
                assert_eq!(strat_depth, 6);
                assert_eq!(strat_leaves, expected_strats);

                let pat_start = wide[strat_end..].find("| ").unwrap() + strat_end + "| ".len();
                let pat_end = wide[pat_start..].find(" |").unwrap() + pat_start;
                let (pat_depth, pat_leaves) =
                    super::inspect_pair_tree(&wide[pat_start..pat_end], 0);
                let expected_args: Vec<String> =
                    (0..64).map(|i| format!("__verin_arg_{i}")).collect();
                assert_eq!(pat_depth, 6);
                assert_eq!(pat_leaves, expected_args);

                let expected_ctor = format!("Self :: new ({})", expected_args.join(" , "));
                assert!(wide.contains(&expected_ctor));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(three, "");
                assert_eq!(four, "");
                assert_eq!(five, "");
                assert_eq!(wide, "");
            }
        }
    }

    mod emit_str_normalized_json_schema {
        use quote::{format_ident, quote};

        use super::super::emit_str_normalized_json_schema;
        use crate::domain_str::{EffectiveCase, EffectiveTrim};

        #[test]
        fn preserves_positional_order_of_byte_char_and_discrete_args() {
            let name = format_ident!("FlightCode");
            let rendered = emit_str_normalized_json_schema(
                &name,
                &[quote!((2usize, 5usize))],
                &[quote!((1usize, 4usize))],
                &[3, 5],
                Some(EffectiveTrim::Unicode),
                Some(EffectiveCase::Upper),
            )
            .to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("str_normalized_schemars"));
                assert!(
                    rendered.contains(
                        "& [(2usize , 5usize)] , & [(1usize , 4usize)] , & [3usize , 5usize]"
                    ),
                    "{rendered}"
                );
                assert!(rendered.contains("StrSchemaTrim :: Unicode"));
                assert!(rendered.contains("StrSchemaCase :: Upper"));
            }
            #[cfg(not(feature = "schemars"))]
            assert_eq!(rendered, "");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod emit_domain_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_domain_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_type_name_under_schemars_or_emits_empty(suffix in 1u32..1000u32) {
                let name = format_ident!("Dom{suffix}");
                let rendered = emit_domain_json_schema(&name).to_string();
                #[cfg(feature = "schemars")]
                {
                    let expected_impl = format!("JsonSchema for {name}");
                    let expected_name = format!("\"{name}\"");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains(&expected_name));
                    prop_assert!(rendered.contains("fn schema_id"));
                    prop_assert!(rendered.contains("type_schema_id :: < Self > ()"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_float_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_float_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_carrier_aware_float_schema_for_any_ident(
                suffix in 1u32..1000u32,
                is_f32 in any::<bool>(),
            ) {
                let name = format_ident!("FloatDom{suffix}");
                let ty: syn::Type =
                    if is_f32 { syn::parse_quote!(f32) } else { syn::parse_quote!(f64) };
                let rendered = emit_float_json_schema(&name, &ty).to_string();
                #[cfg(feature = "schemars")]
                {
                    let expected_impl = format!("JsonSchema for {name}");
                    let expected_ty = if is_f32 { "f32" } else { "f64" };
                    let expected_call = format!("float_domain_schemars :: < {expected_ty} >");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains(&expected_call));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_closed_set_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_closed_set_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_enum_name_under_schemars_or_emits_empty(suffix in 1u32..1000u32) {
                let name = format_ident!("Set{suffix}");
                let rendered = emit_closed_set_json_schema(&name).to_string();
                #[cfg(feature = "schemars")]
                {
                    let expected_impl = format!("JsonSchema for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("of_closed_set"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_int_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_int_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_int_strategy_for_any_ident(suffix in 1u32..1000u32) {
                let name = format_ident!("IntDom{suffix}");
                let rendered = emit_int_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("int_domain_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_str_arbitrary_from_pred {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_str_arbitrary_from_pred;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_pred_hint_str_strategy_for_any_ident(
                suffix in 1u32..1000u32,
                trimmed in any::<bool>(),
            ) {
                let name = format_ident!("TrimDom{suffix}");
                let rendered = emit_str_arbitrary_from_pred(&name, trimmed).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    let expected_call =
                        format!("str_domain_strategy_from_pred :: < Self > ({trimmed})");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains(&expected_call));
                }
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_http_url_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_http_url_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_uri_schema_for_any_name(suffix in 1u32..1000u32) {
                let name = format_ident!("UrlDom{suffix}");
                let rendered = emit_http_url_json_schema(&name).to_string();
                #[cfg(feature = "schemars")]
                {
                    let expected_impl = format!("JsonSchema for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("http_url_schemars"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_closed_set_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_closed_set_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_closed_set_strategy_for_any_ident(suffix in 1u32..1000u32) {
                let name = format_ident!("ClosedDom{suffix}");
                let rendered = emit_closed_set_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("closed_set_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_duration_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_duration_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_duration_strategy_for_any_bounds(suffix in 1u32..500u32, lo in 0u128..1000u128, span in 0u128..1000u128) {
                let name = format_ident!("Dur{suffix}");
                let rendered = emit_duration_arbitrary(&name, lo, lo + span).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("duration_domain_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_float_finite_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_float_finite_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_finite_strategy_for_any_ident(suffix in 1u32..500u32) {
                let name = format_ident!("Fin{suffix}");
                let rendered = emit_float_finite_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("float_finite_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_float_range_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_float_range_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_float_range_strategy_for_any_rationals(suffix in 1u32..500u32, lo in -100i64..100i64, hi in 100i64..200i64) {
                let name = format_ident!("Flt{suffix}");
                let rendered = emit_float_range_arbitrary(&name, lo, 1, hi, 1).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("float_range_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_decimal_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_decimal_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_decimal_strategy_for_any_bounds(suffix in 1u32..500u32, scale in 0u32..=10u32) {
                let name = format_ident!("Dec{suffix}");
                let rendered = emit_decimal_arbitrary(&name, 0, scale, 100, scale, scale).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("decimal_domain_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_http_url_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_http_url_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_http_url_strategy_for_any_ident(suffix in 1u32..500u32) {
                let name = format_ident!("Url{suffix}");
                let rendered = emit_http_url_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("http_url_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_uuid_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_uuid_json_schema;
        use crate::domain_boundary::Rfc9562Version;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_uuid_json_schema_for_any_ident_and_version(
                suffix in 1u32..500u32,
                idx in 0usize..Rfc9562Version::ALL.len(),
            ) {
                let v = Rfc9562Version::ALL[idx];
                let name = format_ident!("Uuid{suffix}");
                let rendered = emit_uuid_json_schema(&name, v).to_string();
                #[cfg(feature = "schemars")]
                prop_assert!(rendered.contains("uuid_version_schemars"));
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_vec_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_vec_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_vec_json_schema_for_any_bounds_and_uniqueness(
                suffix in 1u32..500u32,
                min in 0usize..=10,
                max_opt in proptest::option::of(0usize..=10),
                unique in any::<bool>(),
            ) {
                let name = format_ident!("Vec{suffix}");
                let no_gen = syn::Generics::default();
                let gen_t: syn::Generics = syn::parse_quote!(<T>);
                let elem_ty: syn::Type = syn::parse_quote!(u16);
                let gen_elem: syn::Type = syn::parse_quote!(T);
                let max = max_opt.map(|span| {
                    let hi = min + span;
                    quote::quote!(#hi)
                });
                let min_ts = quote::quote!(#min);
                let rendered = emit_vec_json_schema(
                    &name,
                    &no_gen,
                    &[],
                    &elem_ty,
                    &min_ts,
                    max.as_ref(),
                    unique,
                )
                .to_string();
                let generic = emit_vec_json_schema(
                    &name,
                    &gen_t,
                    &[],
                    &gen_elem,
                    &min_ts,
                    max.as_ref(),
                    unique,
                )
                .to_string();
                #[cfg(feature = "schemars")]
                {
                    let needle = "_for_{}";
                    prop_assert!(rendered.contains("model_schema_guarded"));
                    prop_assert!(rendered.contains("domain_seq_schemars_with_unique"));
                    prop_assert_eq!(rendered.contains("__VERIN_JSON_UNIQUE"), unique);
                    prop_assert!(rendered.contains("subschema_for :: < u16 >"));
                    prop_assert!(generic.contains(needle));
                    prop_assert_eq!(generic.contains("__VERIN_JSON_UNIQUE"), unique);
                }
                #[cfg(not(feature = "schemars"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }
    }

    mod emit_map_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_map_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_map_json_schema_for_any_bounds(
                suffix in 1u32..500u32,
                min in 0usize..=10,
                span in 0usize..=10,
            ) {
                let name = format_ident!("Map{suffix}");
                let no_gen = syn::Generics::default();
                let gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
                let map_ty: syn::Type = syn::parse_quote!(BTreeMap<String, u16>);
                let gen_map: syn::Type = syn::parse_quote!(BTreeMap<K, V>);
                let max = min + span;
                let min_ts = quote::quote!(#min);
                let max_ts = quote::quote!(#max);
                let rendered =
                    emit_map_json_schema(&name, &no_gen, &[], &map_ty, &min_ts, &max_ts)
                        .to_string();
                let generic =
                    emit_map_json_schema(&name, &gen_kv, &[], &gen_map, &min_ts, &max_ts)
                        .to_string();
                #[cfg(feature = "schemars")]
                {
                    let limits = format!("({min}usize , {max}usize , {name})");
                    let needle = "_for_{}_and_{}";
                    prop_assert!(rendered.contains("model_schema_guarded"));
                    prop_assert!(rendered.contains("model_map_schemars_for"));
                    prop_assert!(rendered.contains(&limits));
                    prop_assert!(rendered.contains("MapCarrier > :: Key"));
                    prop_assert!(rendered.contains("MapCarrier > :: Value"));
                    prop_assert!(generic.contains(needle));
                }
                #[cfg(not(feature = "schemars"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }
    }

    mod emit_str_discrete_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_str_discrete_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_discrete_string_schema_for_any_lengths(
                suffix in 1u32..500u32,
                a in 1usize..=64,
                delta in 1usize..=64,
            ) {
                let name = format_ident!("DiscStr{suffix}");
                let b = a + delta;
                let rendered = emit_str_discrete_json_schema(&name, &[a, b]).to_string();
                #[cfg(feature = "schemars")]
                {
                    let impl_frag = format!("JsonSchema for {name}");
                    let lens_frag = format!("& [{a}usize , {b}usize]");
                    prop_assert!(rendered.contains(&impl_frag));
                    prop_assert!(rendered.contains("str_discrete_lens_schemars"));
                    prop_assert!(rendered.contains(&lens_frag));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_duration_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_duration_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_duration_schema_for_any_ident(suffix in 1u32..500u32) {
                let name = format_ident!("Dur{suffix}");
                let rendered = emit_duration_json_schema(&name).to_string();
                #[cfg(feature = "schemars")]
                {
                    let impl_frag = format!("JsonSchema for {name}");
                    prop_assert!(rendered.contains(&impl_frag));
                    prop_assert!(rendered.contains("duration_domain_schemars ()"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_decimal_json_schema {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_decimal_json_schema;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_decimal_schema_for_any_ident(suffix in 1u32..500u32) {
                let name = format_ident!("Dec{suffix}");
                let rendered = emit_decimal_json_schema(&name).to_string();
                #[cfg(feature = "schemars")]
                {
                    let impl_frag = format!("JsonSchema for {name}");
                    prop_assert!(rendered.contains(&impl_frag));
                    prop_assert!(rendered.contains("decimal_domain_schemars ()"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_uuid_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_uuid_arbitrary;
        use crate::domain_boundary::Rfc9562Version;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_uuid_strategy_for_any_ident_and_version(
                suffix in 1u32..500u32,
                v in any::<Rfc9562Version>(),
            ) {
                let name = format_ident!("Uuid{suffix}");
                let rendered = emit_uuid_arbitrary(&name, v).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("uuid_version_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_vec_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::{VecDistinctMode, emit_vec_arbitrary};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_plain_and_distinct_vec_strategies(suffix in 1u32..500u32, min in 0usize..4usize) {
                let name = format_ident!("VecDom{suffix}");
                let no_gen = syn::Generics::default();
                let gen_t: syn::Generics = syn::parse_quote!(<T>);
                let elem: syn::Type = syn::parse_quote!(u8);
                let gen_elem: syn::Type = syn::parse_quote!(T);
                let key_fn: syn::ExprPath = syn::parse_quote!(Item::id);
                let min_ts = quote::quote!(#min);
                let max = min + 4;
                let max_ts = quote::quote!(#max);
                let plain = emit_vec_arbitrary(
                    &name,
                    &no_gen,
                    &[],
                    &elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::Unrestricted,
                )
                .to_string();
                let distinct = emit_vec_arbitrary(
                    &name,
                    &no_gen,
                    &[],
                    &elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::DistinctOrd,
                )
                .to_string();
                let distinct_by = emit_vec_arbitrary(
                    &name,
                    &no_gen,
                    &[],
                    &elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::DistinctBy(&key_fn),
                )
                .to_string();
                let gen_plain = emit_vec_arbitrary(
                    &name,
                    &gen_t,
                    &[],
                    &gen_elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::Unrestricted,
                )
                .to_string();
                let gen_ord = emit_vec_arbitrary(
                    &name,
                    &gen_t,
                    &[],
                    &gen_elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::DistinctOrd,
                )
                .to_string();
                let gen_by = emit_vec_arbitrary(
                    &name,
                    &gen_t,
                    &[],
                    &gen_elem,
                    &min_ts,
                    &max_ts,
                    VecDistinctMode::DistinctBy(&key_fn),
                )
                .to_string();
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(plain.contains("vec_domain_strategy"));
                    prop_assert!(distinct.contains("vec_distinct_domain_strategy"));
                    prop_assert!(distinct_by.contains("vec_distinct_by_domain_strategy"));
                    prop_assert!(gen_plain.contains("vec_domain_strategy"));
                    prop_assert!(gen_ord.contains("Ord"));
                    prop_assert!(gen_by.contains("vec_distinct_by_domain_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                {
                    prop_assert!(plain.is_empty());
                    prop_assert!(distinct.is_empty());
                    prop_assert!(distinct_by.is_empty());
                    prop_assert!(gen_plain.is_empty());
                    prop_assert!(gen_ord.is_empty());
                    prop_assert!(gen_by.is_empty());
                }
            }
        }
    }

    mod emit_map_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_map_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_map_strategy_for_any_bounds(suffix in 1u32..500u32, min in 0usize..4usize) {
                let name = format_ident!("MapDom{suffix}");
                let no_gen = syn::Generics::default();
                let gen_kv: syn::Generics = syn::parse_quote!(<K, V>);
                let k: syn::Type = syn::parse_quote!(u8);
                let v: syn::Type = syn::parse_quote!(u16);
                let gk: syn::Type = syn::parse_quote!(K);
                let gv: syn::Type = syn::parse_quote!(V);
                let min_ts = quote::quote!(#min);
                let max = min + 4;
                let max_ts = quote::quote!(#max);
                let rendered =
                    emit_map_arbitrary(&name, &no_gen, &[], &k, &v, &min_ts, &max_ts).to_string();
                let generic =
                    emit_map_arbitrary(&name, &gen_kv, &[], &gk, &gv, &min_ts, &max_ts).to_string();
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(rendered.contains("map_domain_strategy"));
                    prop_assert!(generic.contains("map_domain_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(generic.is_empty());
                }
            }
        }
    }

    mod emit_model_arbitrary {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{ModelArbField, emit_model_arbitrary};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_model_strategy_for_single_and_multi_fields(suffix in 1u32..500u32) {
                let name = format_ident!("Mod{suffix}");

                let field_a = ModelArbField { strat_expr: quote!(strat_a()) };
                let field_b = ModelArbField { strat_expr: quote!(strat_b()) };
                let single = emit_model_arbitrary(&name, &field_a, &[], false).to_string();
                let multi =
                    emit_model_arbitrary(&name, &field_a, core::slice::from_ref(&field_b), false)
                        .to_string();
                let composite = emit_model_arbitrary(&name, &field_a, &[field_b], true).to_string();
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(single.contains("try_new"));
                    prop_assert!(multi.contains("try_new"));
                    prop_assert!(composite.contains("prop_map"));
                    prop_assert!(composite.contains("Self :: new"));
                }
                #[cfg(not(feature = "proptest"))]
                {
                    prop_assert!(single.is_empty());
                    prop_assert!(multi.is_empty());
                    prop_assert!(composite.is_empty());
                }
            }

            #[test]
            fn emits_balanced_pairs_preserving_order_and_depth(
                small in 2usize..=64usize,
                wide in 65usize..=130usize,
            ) {
                let name = format_ident!("WideMod");
                for count in [1_usize, small, wide] {
                    let fields: Vec<ModelArbField> = (0..count)
                        .map(|idx| {
                            let fn_ident = format_ident!("s{idx}");
                            ModelArbField { strat_expr: quote!(#fn_ident()) }
                        })
                        .collect();
                    let expected_depth = (count - 1).bit_width() as usize;
                    let expected_strats: Vec<String> =
                        (0..count).map(|i| format!("s{i} ()")).collect();
                    let expected_args: Vec<String> =
                        (0..count).map(|i| format!("__verin_arg_{i}")).collect();
                    for is_infallible in [false, true] {
                        let rendered =
                            emit_model_arbitrary(&name, &fields[0], &fields[1..], is_infallible)
                                .to_string();
                        #[cfg(feature = "proptest")]
                        {
                            let (strat_open, strat_close, ctor_prefix) = if is_infallible {
                                ("prop_map (", " , {", "Self :: new (")
                            } else {
                                (
                                    "prop_filter_map (",
                                    " , \"admissible model\"",
                                    "Self :: try_new (",
                                )
                            };
                            let strat_start =
                                rendered.find(strat_open).unwrap() + strat_open.len();
                            let strat_end =
                                rendered[strat_start..].find(strat_close).unwrap() + strat_start;
                            let (strat_depth, strat_leaves) = super::super::tests::inspect_pair_tree(
                                &rendered[strat_start..strat_end],
                                1,
                            );
                            prop_assert_eq!(strat_depth, expected_depth);
                            prop_assert_eq!(&strat_leaves, &expected_strats);

                            let pat_start =
                                rendered[strat_end..].find("| ").unwrap() + strat_end + "| ".len();
                            let pat_end = rendered[pat_start..].find(" |").unwrap() + pat_start;
                            let (pat_depth, pat_leaves) = super::super::tests::inspect_pair_tree(
                                &rendered[pat_start..pat_end],
                                0,
                            );
                            prop_assert_eq!(pat_depth, expected_depth);
                            prop_assert_eq!(&pat_leaves, &expected_args);

                            let args_start = rendered[pat_end..].find(ctor_prefix).unwrap()
                                + pat_end
                                + ctor_prefix.len();
                            let args_end = rendered[args_start..].find(')').unwrap() + args_start;
                            let ctor_args: Vec<&str> =
                                rendered[args_start..args_end].split(" , ").collect();
                            prop_assert_eq!(&ctor_args, &expected_args);
                        }
                        #[cfg(not(feature = "proptest"))]
                        {
                            let _ = (expected_depth, &expected_strats, &expected_args);
                            prop_assert!(rendered.is_empty());
                        }
                    }
                }
            }
        }
    }

    mod emit_str_normalized_json_schema {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_str_normalized_json_schema;
        use crate::domain_str::{EffectiveCase, EffectiveTrim};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_contract_aware_schema_for_all_normalizer_modes(
                suffix in 1u32..500u32,
                trim_mode in 0u8..3u8,
                case_mode in 0u8..3u8,
            ) {
                let name = format_ident!("NormStr{suffix}");
                let trim = match trim_mode {
                    0 => None,
                    1 => Some(EffectiveTrim::Unicode),
                    _ => Some(EffectiveTrim::Ascii),
                };
                let case = match case_mode {
                    0 => None,
                    1 => Some(EffectiveCase::Lower),
                    _ => Some(EffectiveCase::Upper),
                };
                let rendered = emit_str_normalized_json_schema(
                    &name,
                    &[quote!((2usize, 5usize))],
                    &[quote!((1usize, 4usize))],
                    &[2, 4],
                    trim,
                    case,
                )
                .to_string();
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(rendered.contains("str_normalized_schemars"));
                    prop_assert!(rendered.contains(
                        "& [(2usize , 5usize)] , & [(1usize , 4usize)] , & [2usize , 4usize]"
                    ));
                    match trim {
                        Some(EffectiveTrim::Unicode) => {
                            prop_assert!(rendered.contains("StrSchemaTrim :: Unicode"));
                        }
                        Some(EffectiveTrim::Ascii) => {
                            prop_assert!(rendered.contains("StrSchemaTrim :: Ascii"));
                        }
                        None => prop_assert!(rendered.contains("Option :: None")),
                    }
                    match case {
                        Some(EffectiveCase::Lower) => {
                            prop_assert!(rendered.contains("StrSchemaCase :: Lower"));
                        }
                        Some(EffectiveCase::Upper) => {
                            prop_assert!(rendered.contains("StrSchemaCase :: Upper"));
                        }
                        None => prop_assert!(rendered.contains("Option :: None")),
                    }
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_model_json_schema {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{ModelSchemaField, emit_model_json_schema};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_model_json_schema_for_both_generator_modes(
                suffix in 1u32..500u32,
                uses_gen in any::<bool>(),
            ) {
                let name = format_ident!("Model{suffix}");
                let field = ModelSchemaField {
                    ident: format_ident!("f"),
                    schema_expr: if uses_gen {
                        quote!(generator.subschema_for::<u8>())
                    } else {
                        quote!(::verin::__private::date_field_schemars())
                    },
                    uses_generator: uses_gen,
                };
                let gen_param = format_ident!("__verin_generator");
                let rendered = emit_model_json_schema(&name, &gen_param, &[field]).to_string();
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(rendered.contains("model_object_schemars"));
                    if uses_gen {
                        prop_assert!(rendered.contains("__verin_generator :"));
                    } else {
                        prop_assert!(rendered.contains("_ : & mut :: verin :: __private :: SchemarsGenerator"));
                    }
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }
}
