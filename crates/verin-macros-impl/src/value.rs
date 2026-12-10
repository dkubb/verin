//! Implementation of `#[derive(verin::Value)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, WherePredicate, parse_quote};

/// Expand `#[derive(verin::Value)]` for a struct or enum.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the input cannot be parsed as a [`DeriveInput`]
/// or targets a `union`.
pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let name = &input.ident;

    let mut generics = input.generics.clone();
    let where_clause = generics.make_where_clause();

    match &input.data {
        Data::Struct(data) => {
            add_field_bounds(&data.fields, &mut where_clause.predicates);
        }
        Data::Enum(data) => {
            for variant in &data.variants {
                add_field_bounds(&variant.fields, &mut where_clause.predicates);
            }
        }
        Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span(),
                "`#[derive(verin::Value)]` cannot be derived for unions",
            ));
        }
    }

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    Ok(quote! {
        impl #impl_generics ::verin::Value for #name #ty_generics #where_clause {}
    })
}

fn add_field_bounds(
    fields: &Fields,
    predicates: &mut syn::punctuated::Punctuated<WherePredicate, syn::Token![,]>,
) {
    for field in fields {
        let ty = &field.ty;
        predicates.push(parse_quote!(#ty: ::verin::Value));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use quote::quote;

        use super::super::expand;

        #[test]
        fn expands_named_tuple_and_unit_structs() {
            let named = expand(quote!(
                struct S<T> {
                    a: u8,
                    b: T,
                }
            ))
            .unwrap()
            .to_string();
            assert!(named.contains("impl < T > :: verin :: Value for S < T >"));
            assert!(named.contains("u8 : :: verin :: Value"));
            assert!(named.contains("T : :: verin :: Value"));

            let tuple = expand(quote!(
                struct Pair(u8, u16);
            ))
            .unwrap()
            .to_string();
            assert!(tuple.contains(":: verin :: Value for Pair"));
            assert!(tuple.contains("u16 : :: verin :: Value"));

            let unit = expand(quote!(
                struct Unit;
            ))
            .unwrap()
            .to_string();
            assert!(unit.contains(":: verin :: Value for Unit"));
        }

        #[test]
        fn expands_enum_with_unit_tuple_and_struct_variants() {
            let rendered = expand(quote!(
                enum E<T> {
                    A,
                    B(u8),
                    C { x: T },
                }
            ))
            .unwrap()
            .to_string();
            assert!(rendered.contains("impl < T > :: verin :: Value for E < T >"));
            assert!(rendered.contains("u8 : :: verin :: Value"));
            assert!(rendered.contains("T : :: verin :: Value"));
        }

        #[test]
        fn rejects_unions_and_non_type_items() {
            assert!(expand(quote!(union U { a: u8, b: i8 })).is_err());
            assert!(
                expand(quote!(
                    fn not_a_type() {}
                ))
                .is_err()
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod expand {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::expand;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn derives_value_for_structs_and_enums_and_rejects_unions(
                suffix in 1u32..1000u32,
                field_count in 0usize..=3usize,
            ) {
                let s_name = format_ident!("Struct{suffix}");
                let field_names: Vec<_> = (0..field_count).map(|i| format_ident!("f{i}")).collect();
                let s_out = expand(quote!(struct #s_name { #(#field_names: u8),* })).unwrap().to_string();
                let expected_s = format!(":: verin :: Value for {s_name}");
                prop_assert!(s_out.contains(&expected_s));
                prop_assert_eq!(s_out.matches("u8 : :: verin :: Value").count(), field_count);

                let t_name = format_ident!("Tuple{suffix}");
                let t_out = expand(quote!(struct #t_name(u8, u16);)).unwrap().to_string();
                let expected_t = format!(":: verin :: Value for {t_name}");
                prop_assert!(t_out.contains(&expected_t));
                prop_assert_eq!(t_out.matches("u8 : :: verin :: Value").count(), 1);
                prop_assert_eq!(t_out.matches("u16 : :: verin :: Value").count(), 1);

                let e_name = format_ident!("Enum{suffix}");
                let e_out = expand(quote!(
                    enum #e_name {
                        Unit,
                        Tuple(u8),
                        Struct { #(#field_names: u16),* },
                    }
                ))
                .unwrap()
                .to_string();
                let expected_e = format!(":: verin :: Value for {e_name}");
                prop_assert!(e_out.contains(&expected_e));
                prop_assert_eq!(e_out.matches("u8 : :: verin :: Value").count(), 1);
                prop_assert_eq!(e_out.matches("u16 : :: verin :: Value").count(), field_count);

                let u_name = format_ident!("Union{suffix}");
                let union_err = expand(quote!(union #u_name { a: u8, b: i8 })).is_err();
                prop_assert!(union_err);

                let fn_name = format_ident!("not_a_type_{suffix}");
                let fn_err = expand(quote!(fn #fn_name() {})).is_err();
                prop_assert!(fn_err);
            }
        }
    }
}
