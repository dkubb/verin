//! `schemars::JsonSchema` and constructive `proptest::arbitrary::Arbitrary`
//! emission for `verin-macros` expansions.

use proc_macro2::TokenStream;
#[cfg(any(feature = "schemars", feature = "proptest"))]
use quote::quote;
use syn::Ident;

/// Emit `impl schemars::JsonSchema` deriving JSON Schema directly from
/// `<Self as verin::DomainType>::schema()`.
#[cfg(feature = "schemars")]
pub fn emit_domain_json_schema(name: &Ident) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::String {
                ::verin::__private::String::from(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::schema::Schema {
                ::verin::__private::schema_to_schemars(&<Self as ::verin::DomainType>::schema())
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_domain_json_schema(_name: &Ident) -> TokenStream {
    TokenStream::new()
}

/// Emit `impl schemars::JsonSchema` for a `#[verin::closed_set]` enum.
#[cfg(feature = "schemars")]
pub fn emit_closed_set_json_schema(name: &Ident) -> TokenStream {
    let schema_name = name.to_string();
    quote! {
        impl ::verin::__private::schemars::JsonSchema for #name {
            fn schema_name() -> ::verin::__private::String {
                ::verin::__private::String::from(#schema_name)
            }

            fn json_schema(
                _gen: &mut ::verin::__private::SchemarsGenerator,
            ) -> ::verin::__private::schemars::schema::Schema {
                ::verin::__private::schema_to_schemars(&::verin::Schema::of_closed_set::<Self>())
            }
        }
    }
}

#[cfg(not(feature = "schemars"))]
pub fn emit_closed_set_json_schema(_name: &Ident) -> TokenStream {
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
