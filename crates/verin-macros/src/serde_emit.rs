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
                <::verin::Refined<#inner_ty, #pred_ty> as ::verin::__private::serde::Deserialize<'de>>::deserialize(
                    deserializer,
                )
                .map(Self)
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
        quote! { (#cap_expr).with_normalization_slack() }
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
                serializer.serialize_str(self.as_inner().as_str())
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
                Self::try_new(raw).map_err(::verin::__private::serde::de::Error::custom)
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
                serializer.serialize_str(self.as_inner().as_str())
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let raw = ::verin::__private::deserialize_capped_string(
                    deserializer,
                    ::verin::__private::CapPolicy::StrBytes(::verin::HTTP_URL_MAX_LEN),
                )?;
                <Self as ::core::str::FromStr>::from_str(&raw)
                    .map_err(::verin::__private::serde::de::Error::custom)
            }
        }
    }
}

#[cfg(not(feature = "url-serde"))]
pub fn emit_url_serde(_name: &Ident) -> TokenStream {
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
                serializer.serialize_str(<Self as ::verin::ClosedSet>::as_str(*self))
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            #[inline]
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let raw = ::verin::__private::deserialize_capped_string(
                    deserializer,
                    ::verin::__private::CapPolicy::StrBytes(#max_wire_bytes),
                )?;
                <Self as ::verin::ClosedSet>::parse(&raw)
                    .map_err(::verin::__private::serde::de::Error::custom)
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

    let struct_name_str = name.to_string();
    let field_count = fields.len();
    let field_names: Vec<String> = fields.iter().map(|f| f.ident.to_string()).collect();
    let ser_fields: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = ident.to_string();
            quote! {
                ::verin::__private::serde::ser::SerializeStruct::serialize_field(
                    &mut __state,
                    #key,
                    &self.#ident,
                )?;
            }
        })
        .collect();

    let opt_decls: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let ty = f.ty;
            quote! { let mut #ident: ::core::option::Option<#ty> = ::core::option::Option::None; }
        })
        .collect();

    let match_arms: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let ty = f.ty;
            let key = ident.to_string();
            let next_val = if let Some(pred_ty) = &f.pred_ty {
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value_seed(
                        &mut __map,
                        ::verin::__private::RefinedFieldSeed::<#ty, #pred_ty>::default(),
                    )?
                }
            } else {
                quote! {
                    ::verin::__private::serde::de::MapAccess::next_value::<#ty>(&mut __map)?
                }
            };
            quote! {
                #key => {
                    if #ident.is_some() {
                        return ::core::result::Result::Err(
                            ::verin::__private::serde::de::Error::duplicate_field(#key),
                        );
                    }
                    #ident = ::core::option::Option::Some(#next_val);
                }
            }
        })
        .collect();

    let unwrap_fields: Vec<TokenStream> = fields
        .iter()
        .map(|f| {
            let ident = f.ident;
            let key = ident.to_string();
            quote! {
                let #ident = #ident.ok_or_else(|| {
                    ::verin::__private::serde::de::Error::missing_field(#key)
                })?;
            }
        })
        .collect();

    let field_idents: Vec<&Ident> = fields.iter().map(|f| f.ident).collect();
    let max_field_key_bytes = field_names.iter().map(String::len).max().unwrap_or(1).max(64);
    let expecting_msg = format!("struct `{struct_name_str}`");

    quote! {
        impl ::verin::__private::serde::Serialize for #name {
            fn serialize<S: ::verin::__private::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                let mut __state = serializer.serialize_struct(#struct_name_str, #field_count)?;
                #(#ser_fields)*
                ::verin::__private::serde::ser::SerializeStruct::end(__state)
            }
        }

        impl<'de> ::verin::__private::serde::Deserialize<'de> for #name {
            fn deserialize<D: ::verin::__private::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                const __FIELDS: &[&str] = &[#(#field_names),*];

                struct __KeySeed;
                impl<'de> ::verin::__private::serde::de::DeserializeSeed<'de> for __KeySeed {
                    type Value = ::verin::__private::String;

                    fn deserialize<D2: ::verin::__private::serde::Deserializer<'de>>(
                        self,
                        deserializer: D2,
                    ) -> ::core::result::Result<Self::Value, D2::Error> {
                        ::verin::__private::deserialize_capped_string(
                            deserializer,
                            ::verin::__private::CapPolicy::StrBytes(#max_field_key_bytes),
                        )
                    }
                }

                struct __Visitor;
                impl<'de> ::verin::__private::serde::de::Visitor<'de> for __Visitor {
                    type Value = #name;

                    fn expecting(
                        &self,
                        f: &mut ::core::fmt::Formatter<'_>,
                    ) -> ::core::fmt::Result {
                        f.write_str(#expecting_msg)
                    }

                    fn visit_map<A: ::verin::__private::serde::de::MapAccess<'de>>(
                        self,
                        mut __map: A,
                    ) -> ::core::result::Result<Self::Value, A::Error> {
                        #(#opt_decls)*
                        while let ::core::option::Option::Some(__key) =
                            ::verin::__private::serde::de::MapAccess::next_key_seed(
                                &mut __map,
                                __KeySeed,
                            )?
                        {
                            match __key.as_str() {
                                #(#match_arms)*
                                __other => {
                                    return ::core::result::Result::Err(
                                        ::verin::__private::serde::de::Error::unknown_field(
                                            __other,
                                            __FIELDS,
                                        ),
                                    );
                                }
                            }
                        }
                        #(#unwrap_fields)*
                        #name::try_new(#(#field_idents),*)
                            .map_err(::verin::__private::serde::de::Error::custom)
                    }
                }

                deserializer.deserialize_struct(#struct_name_str, __FIELDS, __Visitor)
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
