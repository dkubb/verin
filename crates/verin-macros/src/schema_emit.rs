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
}
