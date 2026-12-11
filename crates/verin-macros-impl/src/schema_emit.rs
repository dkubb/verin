//! `schemars::JsonSchema` and constructive `proptest::arbitrary::Arbitrary`
//! emission for `verin-macros` expansions.

use proc_macro2::TokenStream;
#[cfg(any(feature = "schemars", feature = "proptest"))]
use quote::quote;
use syn::{Ident, Type};

/// Emit `impl schemars::JsonSchema` deriving JSON Schema directly from
/// `<Self as verin::DomainType>::schema()`.
#[cfg(feature = "schemars")]
pub fn emit_domain_json_schema(name: &Ident) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::schema_to_schemars(&<Self as ::verin::DomainType>::schema())
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_domain_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for an HTTP/HTTPS URL domain
/// (`"format": "uri"`, `minLength: 1`, `maxLength: 2048`).
#[cfg(feature = "schemars")]
pub fn emit_http_url_json_schema(name: &Ident) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::http_url_schemars()
            }
        }
    }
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
    let schema_name = name.to_string();
    let version = version.as_u8();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::uuid_version_schemars::<#version>()
            }
        }
    }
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
    elem_ty: &Type,
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
) -> TokenStream {
    let schema_name = name.to_string();
    let max_expr = if let Some(m) = max_items {
        quote! { ::core::option::Option::Some(#m) }
    } else {
        quote! { ::core::option::Option::None }
    };
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                generator: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::domain_seq_schemars(
                    #min_items,
                    #max_expr,
                    #unique_items,
                    generator.subschema_for::<#elem_ty>(),
                )
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_vec_json_schema(
    _name: &Ident,
    _elem_ty: &Type,
    _min_items: usize,
    _max_items: Option<usize>,
    _unique_items: bool,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `BTreeMap<K, V>` domain carrying its
/// `additionalProperties` value subschema alongside `minProperties` and `maxProperties`.
#[cfg(feature = "schemars")]
pub fn emit_map_json_schema(
    name: &Ident,
    val_ty: &Type,
    min_entries: usize,
    max_entries: usize,
) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                generator: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::model_map_schemars(
                    #min_entries,
                    #max_entries,
                    generator.subschema_for::<#val_ty>(),
                )
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_map_json_schema(
    _name: &Ident,
    _val_ty: &Type,
    _min_entries: usize,
    _max_entries: usize,
) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `#[verin::closed_set]` enum.
#[cfg(feature = "schemars")]
pub fn emit_closed_set_json_schema(name: &Ident) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::schema_to_schemars(&::verin::Schema::of_closed_set::<Self>())
            }
        }
    }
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
pub fn emit_model_json_schema(name: &Ident, fields: &[ModelSchemaField]) -> TokenStream {
    let schema_name = name.to_string();
    let uses_generator = fields.iter().any(|f| f.uses_generator);
    let gen_param = if uses_generator { quote!(generator) } else { quote!(_gen) };
    let entries: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let key = f.ident.to_string();
            let expr = &f.schema_expr;
            quote! { (#key, #expr) }
        })
        .collect();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::Cow<'static, str> {
                ::verin::__private::Cow::Borrowed(#schema_name)
            }

            fn json_schema(
                #gen_param: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::Schema {
                ::verin::__private::model_object_schemars(&[
                    #(#entries,)*
                ])
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_model_json_schema(_name: &Ident, _fields: &[ModelSchemaField]) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for integer domains.
#[cfg(feature = "proptest")]
pub fn emit_int_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::int_domain_strategy::<Self>()
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_int_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for string domains
/// (zero rejection loops, compatible with ingress `normalize(...)`).
#[cfg(feature = "proptest")]
pub fn emit_str_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::str_domain_strategy::<Self>()
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_str_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for string domains
/// with discrete allowed byte lengths (e.g. `bytes(40 | 64)`).
#[cfg(feature = "proptest")]
pub fn emit_str_arbitrary_with_lens(name: &Ident, a: usize, b: usize) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::str_domain_strategy_with_lens::<Self>(&[#a, #b])
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_str_arbitrary_with_lens(_name: &Ident, _a: usize, _b: usize) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for
/// `normal_relative_path` domains with zero rejections.
#[cfg(feature = "proptest")]
pub fn emit_normal_relative_path_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::normal_relative_path_strategy::<Self>()
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_normal_relative_path_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for closed-set enums.
#[cfg(feature = "proptest")]
pub fn emit_closed_set_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::closed_set_strategy::<Self>()
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_closed_set_arbitrary(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for duration domains.
#[cfg(feature = "proptest")]
pub fn emit_duration_arbitrary(name: &Ident, min_nanos: u128, max_nanos: u128) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::duration_domain_strategy::<Self>(#min_nanos, #max_nanos)
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_duration_arbitrary(_name: &Ident, _min_nanos: u128, _max_nanos: u128) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for finite float domains.
#[cfg(feature = "proptest")]
pub fn emit_float_finite_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::float_finite_strategy::<Self>()
            }
        }
    }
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
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::float_range_strategy::<Self>(#min_num, #min_den, #max_num, #max_den)
            }
        }
    }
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
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::decimal_domain_strategy::<Self>(
                    #min_mant,
                    #min_scale,
                    #max_mant,
                    #max_scale,
                    #max_allowed_scale,
                )
            }
        }
    }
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

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for HTTP/HTTPS URL domains.
#[cfg(feature = "proptest")]
pub fn emit_http_url_arbitrary(name: &Ident) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::http_url_strategy::<Self>()
            }
        }
    }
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
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::uuid_version_strategy::<Self, #version>()
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_uuid_arbitrary(
    _name: &Ident,
    _version: crate::domain_boundary::Rfc9562Version,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `Vec<T>` domains.
#[cfg(feature = "proptest")]
pub fn emit_vec_arbitrary(
    name: &Ident,
    elem_ty: &Type,
    min_len: usize,
    max_len: usize,
    distinct_ord: bool,
) -> TokenStream {
    let strat_call = if distinct_ord {
        quote! { ::verin::__private::vec_distinct_domain_strategy::<Self, #elem_ty>(#min_len, #max_len) }
    } else {
        quote! { ::verin::__private::vec_domain_strategy::<Self, #elem_ty>(#min_len, #max_len) }
    };
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                #strat_call
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_vec_arbitrary(
    _name: &Ident,
    _elem_ty: &Type,
    _min_len: usize,
    _max_len: usize,
    _distinct_ord: bool,
) -> TokenStream {
    TokenStream::new()
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `BTreeMap<K, V>` domains.
#[cfg(feature = "proptest")]
pub fn emit_map_arbitrary(
    name: &Ident,
    key_ty: &Type,
    val_ty: &Type,
    min_len: usize,
    max_len: usize,
) -> TokenStream {
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::map_domain_strategy::<Self, #key_ty, #val_ty>(#min_len, #max_len)
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_map_arbitrary(
    _name: &Ident,
    _key_ty: &Type,
    _val_ty: &Type,
    _min_len: usize,
    _max_len: usize,
) -> TokenStream {
    TokenStream::new()
}

/// Field strategy descriptor for `#[verin::model]` `Arbitrary` generation.
#[cfg_attr(not(feature = "proptest"), allow(dead_code))]
pub struct ModelArbField<'a> {
    pub ident: &'a Ident,
    pub strat_expr: TokenStream,
}

/// Emit constructive `impl proptest::arbitrary::Arbitrary` for `#[verin::model]`.
#[cfg(feature = "proptest")]
pub fn emit_model_arbitrary(name: &Ident, fields: &[ModelArbField<'_>]) -> TokenStream {
    let Some((first, rest)) = fields.split_first() else {
        return TokenStream::new();
    };
    let mut combined_strat = first.strat_expr.clone();
    let first_ident = first.ident;
    let mut combined_pat = quote! { #first_ident };
    for field in rest {
        let strat = &field.strat_expr;
        let ident = field.ident;
        combined_strat = quote! { (#combined_strat, #strat) };
        combined_pat = quote! { (#combined_pat, #ident) };
    }
    let idents: Vec<&Ident> = fields.iter().map(|f| f.ident).collect();
    quote! {
        impl ::verin::__private::proptest::arbitrary::Arbitrary for #name {
            type Parameters = ();
            type Strategy = ::verin::__private::proptest::strategy::BoxedStrategy<Self>;

            fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
                ::verin::__private::proptest::strategy::Strategy::boxed(
                    ::verin::__private::proptest::strategy::Strategy::prop_filter_map(
                        #combined_strat,
                        "admissible model",
                        |#combined_pat| Self::try_new(#(#idents),*).ok(),
                    ),
                )
            }
        }
    }
}

#[cfg(not(feature = "proptest"))]
pub fn emit_model_arbitrary(_name: &Ident, _fields: &[ModelArbField<'_>]) -> TokenStream {
    TokenStream::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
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
                assert!(rendered.contains("DomainType > :: schema"));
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
            let static_rendered = emit_model_json_schema(&name, &static_fields).to_string();
            let gen_rendered = emit_model_json_schema(&name, &gen_fields).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(static_rendered.contains("JsonSchema for Booking"));
                assert!(static_rendered.contains("_gen :"));
                assert!(static_rendered.contains("model_object_schemars"));
                assert!(gen_rendered.contains("generator :"));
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
                assert!(rendered.contains("Arbitrary for Percent"));
                assert!(rendered.contains("int_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_str_arbitrary {
        use quote::format_ident;

        use super::super::emit_str_arbitrary;

        #[test]
        fn emits_str_arbitrary_according_to_feature() {
            let name = format_ident!("FlightCode");
            let rendered = emit_str_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for FlightCode"));
                assert!(rendered.contains("str_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_str_arbitrary_with_lens {
        use quote::format_ident;

        use super::super::emit_str_arbitrary_with_lens;

        #[test]
        fn emits_str_arbitrary_with_lens_according_to_feature() {
            let name = format_ident!("CommitHash");
            let rendered = emit_str_arbitrary_with_lens(&name, 40, 64).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for CommitHash"));
                assert!(rendered.contains("str_domain_strategy_with_lens"));
                assert!(rendered.contains("40usize"));
                assert!(rendered.contains("64usize"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_normal_relative_path_arbitrary {
        use quote::format_ident;

        use super::super::emit_normal_relative_path_arbitrary;

        #[test]
        fn emits_path_arbitrary_according_to_feature() {
            let name = format_ident!("UploadPath");
            let rendered = emit_normal_relative_path_arbitrary(&name).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for UploadPath"));
                assert!(rendered.contains("normal_relative_path_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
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
        use quote::format_ident;

        use super::super::emit_vec_json_schema;

        #[test]
        fn emits_vec_json_schema_with_optional_max_and_elem_subschema() {
            let name = format_ident!("Ids");
            let elem_ty: syn::Type = syn::parse_quote!(u16);
            let bounded = emit_vec_json_schema(&name, &elem_ty, 1, Some(5), true).to_string();
            let unbounded = emit_vec_json_schema(&name, &elem_ty, 0, None, false).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(bounded.contains("domain_seq_schemars"));
                assert!(bounded.contains("Some (5usize)"));
                assert!(bounded.contains("subschema_for :: < u16 >"));
                assert!(unbounded.contains("Option :: None"));
            }
            #[cfg(not(feature = "schemars"))]
            {
                assert_eq!(bounded, "");
                assert_eq!(unbounded, "");
            }
        }
    }

    mod emit_map_json_schema {
        use quote::format_ident;

        use super::super::emit_map_json_schema;

        #[test]
        fn emits_map_json_schema_with_value_subschema() {
            let name = format_ident!("Headers");
            let val_ty: syn::Type = syn::parse_quote!(String);
            let rendered = emit_map_json_schema(&name, &val_ty, 1, 8).to_string();
            #[cfg(feature = "schemars")]
            {
                assert!(rendered.contains("model_map_schemars"));
                assert!(rendered.contains("subschema_for :: < String >"));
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

        use super::super::emit_vec_arbitrary;

        #[test]
        fn emits_plain_and_distinct_vec_arbitrary_according_to_feature() {
            let name = format_ident!("Items");
            let elem: syn::Type = syn::parse_quote!(u16);
            let plain = emit_vec_arbitrary(&name, &elem, 1, 4, false).to_string();
            let distinct = emit_vec_arbitrary(&name, &elem, 1, 4, true).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(plain.contains("vec_domain_strategy"));
                assert!(distinct.contains("vec_distinct_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(plain, "");
                assert_eq!(distinct, "");
            }
        }
    }

    mod emit_map_arbitrary {
        use quote::format_ident;

        use super::super::emit_map_arbitrary;

        #[test]
        fn emits_map_arbitrary_according_to_feature() {
            let name = format_ident!("Headers");
            let k: syn::Type = syn::parse_quote!(String);
            let v: syn::Type = syn::parse_quote!(u8);
            let rendered = emit_map_arbitrary(&name, &k, &v, 0, 8).to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(rendered.contains("Arbitrary for Headers"));
                assert!(rendered.contains("map_domain_strategy"));
            }
            #[cfg(not(feature = "proptest"))]
            assert_eq!(rendered, "");
        }
    }

    mod emit_model_arbitrary {
        use quote::{format_ident, quote};

        use super::super::{ModelArbField, emit_model_arbitrary};

        #[test]
        fn emits_model_arbitrary_for_empty_single_and_multi_fields() {
            let name = format_ident!("Window");
            assert_eq!(emit_model_arbitrary(&name, &[]).to_string(), "");

            let a = format_ident!("a");
            let b = format_ident!("b");
            let single = emit_model_arbitrary(
                &name,
                &[ModelArbField { ident: &a, strat_expr: quote!(strat_a()) }],
            )
            .to_string();
            let multi = emit_model_arbitrary(
                &name,
                &[
                    ModelArbField { ident: &a, strat_expr: quote!(strat_a()) },
                    ModelArbField { ident: &b, strat_expr: quote!(strat_b()) },
                ],
            )
            .to_string();
            #[cfg(feature = "proptest")]
            {
                assert!(single.contains("Arbitrary for Window"));
                assert!(multi.contains("try_new"));
            }
            #[cfg(not(feature = "proptest"))]
            {
                assert_eq!(single, "");
                assert_eq!(multi, "");
            }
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

    mod emit_str_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_str_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_str_strategy_for_any_ident(suffix in 1u32..1000u32) {
                let name = format_ident!("StrDom{suffix}");
                let rendered = emit_str_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("str_domain_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }

    mod emit_str_arbitrary_with_lens {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_str_arbitrary_with_lens;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_len_pair_strategy_for_any_lengths(
                suffix in 1u32..1000u32,
                a in 1usize..128usize,
                b in 1usize..128usize,
            ) {
                let name = format_ident!("HexDom{suffix}");
                let rendered = emit_str_arbitrary_with_lens(&name, a, b).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    let expected_a = format!("{a}usize");
                    let expected_b = format!("{b}usize");
                    prop_assert!(rendered.contains(&expected_a));
                    prop_assert!(rendered.contains(&expected_b));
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

    mod emit_normal_relative_path_arbitrary {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_normal_relative_path_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_path_strategy_for_any_ident(suffix in 1u32..1000u32) {
                let name = format_ident!("PathDom{suffix}");
                let rendered = emit_normal_relative_path_arbitrary(&name).to_string();
                #[cfg(feature = "proptest")]
                {
                    let expected_impl = format!("Arbitrary for {name}");
                    prop_assert!(rendered.contains(&expected_impl));
                    prop_assert!(rendered.contains("normal_relative_path_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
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
                let elem_ty: syn::Type = syn::parse_quote!(u16);
                let max = max_opt.map(|span| min + span);
                let rendered = emit_vec_json_schema(&name, &elem_ty, min, max, unique).to_string();
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(rendered.contains("domain_seq_schemars"));
                    prop_assert!(rendered.contains("subschema_for :: < u16 >"));
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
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
                let val_ty: syn::Type = syn::parse_quote!(String);
                let rendered = emit_map_json_schema(&name, &val_ty, min, min + span).to_string();
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(rendered.contains("model_map_schemars"));
                    prop_assert!(rendered.contains("subschema_for :: < String >"));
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
                idx in 0usize..Rfc9562Version::ALL.len(),
            ) {
                let v = Rfc9562Version::ALL[idx];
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

        use super::super::emit_vec_arbitrary;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_plain_and_distinct_vec_strategies(suffix in 1u32..500u32, min in 0usize..4usize) {
                let name = format_ident!("VecDom{suffix}");
                let elem: syn::Type = syn::parse_quote!(u8);
                let plain = emit_vec_arbitrary(&name, &elem, min, min + 4, false).to_string();
                let distinct = emit_vec_arbitrary(&name, &elem, min, min + 4, true).to_string();
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(plain.contains("vec_domain_strategy"));
                    prop_assert!(distinct.contains("vec_distinct_domain_strategy"));
                }
                #[cfg(not(feature = "proptest"))]
                {
                    prop_assert!(plain.is_empty());
                    prop_assert!(distinct.is_empty());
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
                let k: syn::Type = syn::parse_quote!(u8);
                let v: syn::Type = syn::parse_quote!(u16);
                let rendered = emit_map_arbitrary(&name, &k, &v, min, min + 4).to_string();
                #[cfg(feature = "proptest")]
                prop_assert!(rendered.contains("map_domain_strategy"));
                #[cfg(not(feature = "proptest"))]
                prop_assert!(rendered.is_empty());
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
            fn emits_model_strategy_for_empty_single_and_multi_fields(suffix in 1u32..500u32) {
                let name = format_ident!("Mod{suffix}");
                prop_assert!(emit_model_arbitrary(&name, &[]).is_empty());

                let a = format_ident!("a");
                let b = format_ident!("b");
                let single = emit_model_arbitrary(
                    &name,
                    &[ModelArbField { ident: &a, strat_expr: quote!(strat_a()) }],
                )
                .to_string();
                let multi = emit_model_arbitrary(
                    &name,
                    &[
                        ModelArbField { ident: &a, strat_expr: quote!(strat_a()) },
                        ModelArbField { ident: &b, strat_expr: quote!(strat_b()) },
                    ],
                )
                .to_string();
                #[cfg(feature = "proptest")]
                {
                    prop_assert!(single.contains("try_new"));
                    prop_assert!(multi.contains("try_new"));
                }
                #[cfg(not(feature = "proptest"))]
                {
                    prop_assert!(single.is_empty());
                    prop_assert!(multi.is_empty());
                }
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
                let rendered = emit_model_json_schema(&name, &[field]).to_string();
                #[cfg(feature = "schemars")]
                {
                    prop_assert!(rendered.contains("model_object_schemars"));
                    if uses_gen {
                        prop_assert!(rendered.contains("generator :"));
                    } else {
                        prop_assert!(rendered.contains("_gen :"));
                    }
                }
                #[cfg(not(feature = "schemars"))]
                prop_assert!(rendered.is_empty());
            }
        }
    }
}
