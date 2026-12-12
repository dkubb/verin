//! `serde::Serialize` and DoS-capped `serde::Deserialize` emission for
//! `verin-macros` expansions.

use proc_macro2::TokenStream;
#[cfg(feature = "serde")]
use quote::quote;
use syn::{Ident, Type};

/// Emit transparent `Serialize` + `Deserialize` delegating to `self.0`
/// (`Refined<Inner, Pred>`) when the `serde` feature is enabled.
#[cfg(feature = "serde")]
pub fn emit_refined_serde(name: &Ident, inner_ty: &Type, pred_ty: &TokenStream) -> TokenStream {
    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            #[inline]
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                ::verin::__private::serde::Serialize::serialize(&self.0, serializer)
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                ::core::result::Result::map(
                    <::verin::Refined<#inner_ty, #pred_ty> as ::verin::__private::serde::Deserialize<'de>>::deserialize(
                        deserializer,
                    ),
                    Self,
                )
            }
        }
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_refined_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + pre-allocation-capped `Deserialize` for a string domain.
#[cfg(feature = "serde")]
pub fn emit_string_serde(
    name: &Ident,
    cap_expr: &TokenStream,
    has_normalizers: bool,
) -> TokenStream {
    let effective_cap = if has_normalizers {
        quote! { ::verin::__private::StrCap::with_normalization_slack(#cap_expr) }
    } else {
        cap_expr.clone()
    };
    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            #[inline]
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                ::verin::__private::serde::Serializer::serialize_str(
                    serializer,
                    ::verin::__private::String::as_str(Self::as_inner(self)),
                )
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let raw = ::verin::__private::deserialize_capped_string(
                    deserializer,
                    #effective_cap,
                )?;
                ::core::result::Result::map_err(
                    Self::try_new(raw),
                    ::verin::__private::serde::de::Error::custom,
                )
            }
        }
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
    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            #[inline]
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                ::verin::__private::serde::Serializer::serialize_str(
                    serializer,
                    ::verin::__private::Url::as_str(Self::as_inner(self)),
                )
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let raw = ::verin::__private::deserialize_capped_string(
                    deserializer,
                    ::verin::__private::StrCap::Bytes(::verin::HTTP_URL_MAX_LEN),
                )?;
                ::core::result::Result::map_err(
                    <Self as ::core::str::FromStr>::from_str(&raw),
                    ::verin::__private::serde::de::Error::custom,
                )
            }
        }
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
    emit_refined_serde(name, inner_ty, pred_ty)
}

#[cfg(not(feature = "uuid-serde"))]
pub fn emit_uuid_serde(_name: &Ident, _inner_ty: &Type, _pred_ty: &TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Emit `Serialize` + wire-length-capped `Deserialize` for `#[verin::closed_set]`.
#[cfg(feature = "serde")]
pub fn emit_closed_set_serde(name: &Ident, max_wire_bytes: usize) -> TokenStream {
    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            #[inline]
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                ::verin::__private::serde::Serializer::serialize_str(
                    serializer,
                    <Self as ::verin::ClosedSet>::as_str(*self),
                )
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let raw = ::verin::__private::deserialize_capped_string(
                    deserializer,
                    ::verin::__private::StrCap::Bytes(#max_wire_bytes),
                )?;
                ::core::result::Result::map_err(
                    <Self as ::verin::ClosedSet>::parse(&raw),
                    ::verin::__private::serde::de::Error::custom,
                )
            }
        }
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
    pub ty: &'a Type,
    pub pred_ty: Option<TokenStream>,
}

/// Emit strict flat-struct `Serialize` + DoS-capped `Deserialize` for
/// `#[verin::model]` (rejecting unknown, duplicate, and missing fields).
#[cfg(feature = "serde")]
#[allow(clippy::too_many_lines)]
pub fn emit_model_serde(
    name: &Ident,
    fields: &[ModelSerdeField<'_>],
    has_date_fields: bool,
) -> TokenStream {
    #[cfg(not(feature = "chrono-serde"))]
    if has_date_fields {
        return TokenStream::new();
    }
    #[cfg(feature = "chrono-serde")]
    let _ = has_date_fields;

    let struct_name_str = crate::unraw_ident(name);
    let field_count = fields.len();
    let field_names: Vec<String> = fields.iter().map(|f| crate::unraw_ident(f.ident)).collect();
    let local_idents: Vec<Ident> =
        (0..fields.len()).map(|idx| quote::format_ident!("__verin_field_{idx}")).collect();
    let ser_map_fields: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = crate::unraw_ident(ident);
            quote! {
                ::verin::__private::serde::ser::SerializeMap::serialize_entry(
                    &mut __verin_state,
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
                    &mut __verin_state,
                    #key,
                    &self.#ident,
                )?;
            }
        })
        .collect();

    let opt_decls: Vec<TokenStream> = fields
        .iter()
        .zip(&local_idents)
        .map(|(f, local)| {
            let ty = f.ty;
            quote! { let mut #local: ::core::option::Option<#ty> = ::core::option::Option::None; }
        })
        .collect();

    let match_arms: Vec<TokenStream> = fields
        .iter()
        .zip(&local_idents)
        .map(|(f, local)| {
            let ty = f.ty;
            let key = crate::unraw_ident(f.ident);
            let next_val = if let Some(pred_ty) = &f.pred_ty {
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value_seed(
                        &mut __verin_map,
                        <::verin::__private::RefinedFieldSeed<#ty, #pred_ty> as ::core::default::Default>::default(),
                    )?
                }
            } else {
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value::<#ty>(&mut __verin_map)?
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
        .zip(&local_idents)
        .enumerate()
        .map(|(idx, (f, local))| {
            let ty = f.ty;
            let next_elem = if let Some(pred_ty) = &f.pred_ty {
                quote! {
                    ::verin::__private::serde::de::SeqAccess::next_element_seed(
                        &mut __verin_seq,
                        <::verin::__private::RefinedFieldSeed<#ty, #pred_ty> as ::core::default::Default>::default(),
                    )?
                }
            } else {
                quote! {
                    ::verin::__private::serde::de::SeqAccess::next_element::<#ty>(&mut __verin_seq)?
                }
            };
            quote! {
                let #local = match #next_elem {
                    ::core::option::Option::Some(__verin_val) => __verin_val,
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

    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                if ::verin::__private::serde::Serializer::is_human_readable(&serializer) {
                    let mut __verin_state = ::verin::__private::serde::Serializer::serialize_map(
                        serializer,
                        ::core::option::Option::Some(#field_count),
                    )?;
                    #(#ser_map_fields)*
                    ::verin::__private::serde::ser::SerializeMap::end(__verin_state)
                } else {
                    let mut __verin_state = ::verin::__private::serde::Serializer::serialize_struct(
                        serializer,
                        #struct_name_str,
                        #field_count,
                    )?;
                    #(#ser_fields)*
                    ::verin::__private::serde::ser::SerializeStruct::end(__verin_state)
                }
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                const __VERIN_FIELDS: &[&str] = &[#(#field_names),*];

                struct __VerinKeySeed;
                impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de> for __VerinKeySeed {
                    type Value = ::verin::__private::String;

                    fn deserialize<D2: ::verin::__private::serde::Deserializer<'de>>(
                        self,
                        deserializer: D2,
                    ) -> ::core::result::Result<Self::Value, D2::Error> {
                        ::verin::__private::deserialize_capped_string(
                            deserializer,
                            ::verin::__private::StrCap::Bytes(#max_field_key_bytes),
                        )
                    }
                }

                struct __VerinVisitor {
                    human_readable: bool,
                }
                impl<'de> ::verin::__private::serde::de::Visitor<'de> for __VerinVisitor {
                    type Value = #name;

                    fn expecting(
                        &self,
                        f: &mut ::core::fmt::Formatter<'_>,
                    ) -> ::core::fmt::Result {
                        ::core::fmt::Formatter::write_str(f, #expecting_msg)
                    }

                    fn visit_seq<A: ::verin::__private::serde::de::SeqAccess<'de>>(
                        self,
                        mut __verin_seq: A,
                    ) -> ::core::result::Result<Self::Value, A::Error> {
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
                            >(&mut __verin_seq)?,
                        ) {
                            return ::core::result::Result::Err(
                                ::verin::__private::serde::de::Error::invalid_length(
                                    #field_count + 1,
                                    &self,
                                ),
                            );
                        }
                        ::core::result::Result::map_err(
                            #name::try_new(#(#local_idents),*),
                            ::verin::__private::serde::de::Error::custom,
                        )
                    }

                    fn visit_map<A: ::verin::__private::serde::de::MapAccess<'de>>(
                        self,
                        mut __verin_map: A,
                    ) -> ::core::result::Result<Self::Value, A::Error> {
                        #(#opt_decls)*
                        while let ::core::option::Option::Some(__verin_key) =
                            ::verin::__private::serde::de::MapAccess::next_key_seed(
                                &mut __verin_map,
                                __VerinKeySeed,
                            )?
                        {
                            match ::verin::__private::String::as_str(&__verin_key) {
                                #(#match_arms)*
                                __verin_other => {
                                    return ::core::result::Result::Err(
                                        ::verin::__private::serde::de::Error::unknown_field(
                                            __verin_other,
                                            __VERIN_FIELDS,
                                        ),
                                    );
                                }
                            }
                        }
                        #(#unwrap_fields)*
                        ::core::result::Result::map_err(
                            #name::try_new(#(#local_idents),*),
                            ::verin::__private::serde::de::Error::custom,
                        )
                    }
                }

                let __verin_human_readable =
                    ::verin::__private::serde::Deserializer::is_human_readable(&deserializer);
                ::verin::__private::serde::Deserializer::deserialize_struct(
                    deserializer,
                    #struct_name_str,
                    __VERIN_FIELDS,
                    __VerinVisitor { human_readable: __verin_human_readable },
                )
            }
        }
    }
}

#[cfg(not(feature = "serde"))]
pub fn emit_model_serde(
    _name: &Ident,
    _fields: &[ModelSerdeField<'_>],
    _has_date_fields: bool,
) -> TokenStream {
    TokenStream::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod emit_refined_serde {
        use quote::{format_ident, quote};

        use super::super::emit_refined_serde;

        #[test]
        fn emits_refined_serde_according_to_feature() {
            let name = format_ident!("Percent");
            let ty: syn::Type = syn::parse_quote!(u8);
            let pred = quote!(::verin::AtMost<100>);
            let rendered = emit_refined_serde(&name, &ty, &pred).to_string();
            #[cfg(feature = "serde")]
            {
                assert!(rendered.contains("Serialize for Percent"));
                assert!(rendered.contains("Deserialize < 'de > for Percent"));
            }
            #[cfg(not(feature = "serde"))]
            assert_eq!(rendered, "");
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
                assert!(
                    rendered.contains("Refined < uuid :: Uuid , :: verin :: UuidVersion < 7u8 > >")
                );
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

        use super::super::{ModelSerdeField, emit_model_serde};

        #[test]
        fn emits_model_serde_for_predicated_plain_empty_and_date_models() {
            let name = format_ident!("Booking");
            let f1 = format_ident!("start");
            let f2 = format_ident!("end");
            let ty: syn::Type = syn::parse_quote!(u8);
            let fields = [
                ModelSerdeField { ident: &f1, ty: &ty, pred_ty: Some(quote!(::verin::AtMost<10>)) },
                ModelSerdeField { ident: &f2, ty: &ty, pred_ty: None },
            ];
            let plain_out = emit_model_serde(&name, &fields, false).to_string();
            let date_out = emit_model_serde(&name, &fields, true).to_string();
            let empty_out = emit_model_serde(&name, &[], false).to_string();

            #[cfg(feature = "serde")]
            {
                assert!(plain_out.contains("Serialize for Booking"));
                assert!(plain_out.contains("next_value_seed"));
                assert!(plain_out.contains("next_value ::"));
                assert!(empty_out.contains("Serialize for Booking"));
                #[cfg(feature = "chrono-serde")]
                assert!(date_out.contains("Serialize for Booking"));
                #[cfg(not(feature = "chrono-serde"))]
                assert_eq!(date_out, "");
            }
            #[cfg(not(feature = "serde"))]
            {
                assert_eq!(plain_out, "");
                assert_eq!(date_out, "");
                assert_eq!(empty_out, "");
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod emit_refined_serde {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_refined_serde;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_serde_for_any_type_name(suffix in 1u32..1000u32) {
                let name = format_ident!("Ref{suffix}");
                let ty: syn::Type = syn::parse_quote!(u16);
                let pred = quote!(::verin::AtLeast<1>);
                let rendered = emit_refined_serde(&name, &ty, &pred).to_string();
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
                    prop_assert!(rendered.contains("Refined < uuid :: Uuid"));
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

        use super::super::{ModelSerdeField, emit_model_serde};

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
                let ty: syn::Type = syn::parse_quote!(u8);
                let fields = [
                    ModelSerdeField {
                        ident: &f_pred,
                        ty: &ty,
                        pred_ty: Some(quote!(::verin::AtMost<10>)),
                    },
                    ModelSerdeField { ident: &f_plain, ty: &ty, pred_ty: None },
                ];
                let rendered = emit_model_serde(&name, &fields, has_dates).to_string();
                let empty_rendered = emit_model_serde(&name, &[], has_dates).to_string();
                #[cfg(feature = "serde")]
                {
                    #[cfg(not(feature = "chrono-serde"))]
                    if has_dates {
                        prop_assert!(rendered.is_empty());
                        prop_assert!(empty_rendered.is_empty());
                    } else {
                        let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                        let expected_empty = format!("Serialize for {name}");
                        prop_assert!(empty_rendered.contains(&expected_empty));
                    }
                    #[cfg(feature = "chrono-serde")]
                    {
                        let expected = format!("Serialize for {name}");
                    prop_assert!(rendered.contains(&expected));
                        prop_assert!(rendered.contains("next_value_seed"));
                        prop_assert!(rendered.contains("next_value ::"));
                        let expected_empty = format!("Serialize for {name}");
                        prop_assert!(empty_rendered.contains(&expected_empty));
                    }
                }
                #[cfg(not(feature = "serde"))]
                {
                    prop_assert!(rendered.is_empty());
                    prop_assert!(empty_rendered.is_empty());
                }
            }
        }
    }
}
