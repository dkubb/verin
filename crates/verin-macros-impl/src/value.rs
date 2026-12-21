//! Implementation of `#[derive(verin::Value)]`.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Fields, GenericArgument, GenericParam, Ident, PathArguments, Type,
    parse_quote,
};

/// Expand `#[derive(verin::Value)]` for a struct or enum.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the input cannot be parsed as a [`DeriveInput`]
/// or targets a `union`.
pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let name = &input.ident;

    let mut allow_dep = crate::parse_util::member_allow(&input.attrs);
    allow_dep.extend(crate::parse_util::type_allow(&input.attrs));
    let mut field_tys = Vec::new();
    match &input.data {
        Data::Struct(data) => {
            collect_field_tys(&data.fields, &mut field_tys, &mut allow_dep);
        }
        Data::Enum(data) => {
            for variant in &data.variants {
                allow_dep.extend(crate::parse_util::type_allow(&variant.attrs));
                collect_field_tys(&variant.fields, &mut field_tys, &mut allow_dep);
            }
        }
        Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span(),
                "`#[derive(verin::Value)]` cannot be derived for unions",
            ));
        }
    }

    let mut generics = input.generics.clone();
    let type_param_names: BTreeSet<String> = generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(tp) => Some(crate::unraw_ident(&tp.ident)),
            _ => None,
        })
        .collect();
    if !type_param_names.is_empty() {
        let self_name = crate::unraw_ident(name);
        let mut seen_preds = BTreeSet::new();
        let mut required_tys: Vec<Type> = Vec::new();
        for &field_ty in &field_tys {
            let mut non_self_tps = Vec::new();
            let mentions_self =
                analyze_field_ty(field_ty, &self_name, &type_param_names, &mut non_self_tps);
            if mentions_self {
                for tp in non_self_tps {
                    let tp_ty: Type = parse_quote!(#tp);
                    if seen_preds.insert(crate::canonical_type_key(&tp_ty)) {
                        required_tys.push(tp_ty);
                    }
                }
            } else {
                let mut idents = BTreeSet::new();
                crate::verus_emit::collect_token_idents(quote!(#field_ty), &mut idents);
                if idents.iter().any(|id| type_param_names.contains(id))
                    && seen_preds.insert(crate::canonical_type_key(field_ty))
                {
                    required_tys.push(field_ty.clone());
                }
            }
        }
        if !required_tys.is_empty() {
            let where_clause = generics.make_where_clause();
            for field_ty in &required_tys {
                where_clause.predicates.push(parse_quote!(#field_ty: ::verin::Value));
            }
        }
    }

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let field_checks = if field_tys.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            #allow_dep
            impl #impl_generics ::verin::__private::CheckValueFields for #name #ty_generics #where_clause {
                fn __verin_check_fields() {
                    #( let () = <#field_tys as ::verin::__private::AssertValue>::CHECK; )*
                }
            }
        }
    };

    Ok(quote! {
        #allow_dep
        impl #impl_generics ::verin::Value for #name #ty_generics #where_clause {}
        #field_checks
    })
}

fn collect_field_tys<'a>(fields: &'a Fields, out: &mut Vec<&'a Type>, allow_dep: &mut TokenStream) {
    for field in fields {
        allow_dep.extend(crate::parse_util::type_allow(&field.attrs));
        out.push(&field.ty);
    }
}

fn analyze_field_ty(
    ty: &Type,
    self_name: &str,
    type_param_names: &BTreeSet<String>,
    out_tps: &mut Vec<Ident>,
) -> bool {
    match crate::peel_type_wrappers(ty) {
        Type::Path(tp) => {
            if tp.qself.is_none() && tp.path.leading_colon.is_none() && tp.path.segments.len() == 1
            {
                let seg = &tp.path.segments[0];
                let seg_name = crate::unraw_ident(&seg.ident);
                if seg_name == "Self" || seg_name == self_name {
                    return true;
                }
                if seg.arguments.is_empty() && type_param_names.contains(&seg_name) {
                    out_tps.push(seg.ident.clone());
                    return false;
                }
            }
            if tp.path.segments.iter().any(|s| crate::unraw_ident(&s.ident) == "PhantomData") {
                return false;
            }
            let mut mentions_self = tp
                .qself
                .as_ref()
                .is_some_and(|q| analyze_field_ty(&q.ty, self_name, type_param_names, out_tps));
            for seg in &tp.path.segments {
                if let PathArguments::AngleBracketed(args) = &seg.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(arg_ty) = arg
                            && analyze_field_ty(arg_ty, self_name, type_param_names, out_tps)
                        {
                            mentions_self = true;
                        }
                    }
                }
            }
            mentions_self
        }
        Type::Tuple(t) => {
            let mut mentions_self = false;
            for elem in &t.elems {
                if analyze_field_ty(elem, self_name, type_param_names, out_tps) {
                    mentions_self = true;
                }
            }
            mentions_self
        }
        Type::Array(a) => analyze_field_ty(&a.elem, self_name, type_param_names, out_tps),
        Type::Slice(s) => analyze_field_ty(&s.elem, self_name, type_param_names, out_tps),
        Type::Reference(r) => analyze_field_ty(&r.elem, self_name, type_param_names, out_tps),
        _ => false,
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
                struct S<'a, T, const N: usize> {
                    a: &'a u8,
                    b: [T; N],
                    next: Option<Box<Self>>,
                }
            ))
            .unwrap()
            .to_string();
            assert!(named.contains(
                "impl < 'a , T , const N : usize > :: verin :: Value for S < 'a , T , N > where [T ; N] : :: verin :: Value { }"
            ));
            assert!(named.contains(
                "impl < 'a , T , const N : usize > :: verin :: __private :: CheckValueFields for S < 'a , T , N > where [T ; N] : :: verin :: Value"
            ));
            assert!(named.contains("< & 'a u8 as :: verin :: __private :: AssertValue > :: CHECK"));
            assert!(named.contains("< [T ; N] as :: verin :: __private :: AssertValue > :: CHECK"));
            assert!(named.contains(
                "< Option < Box < Self > > as :: verin :: __private :: AssertValue > :: CHECK"
            ));
            assert!(!named.contains("allow (deprecated)"));

            // Projected associated type, duplicate generic field, recursive named generic,
            // unstored generic param, and deprecated struct/field/variant isolation.
            let proj = expand(quote!(
                struct FamilyBox<F: Family>(
                    Vec<F::Elem>,
                    Vec<F::Elem>,
                    Option<Box<FamilyBox<F>>>,
                    Option<Box<Self>>,
                );
            ))
            .unwrap()
            .to_string();
            assert!(proj.contains("where Vec < F :: Elem > : :: verin :: Value { }"));
            assert!(!proj.contains("F : :: verin :: Value"));
            assert!(!proj.contains("FamilyBox < F > > : :: verin :: Value"));

            let unstored = expand(quote!(
                struct EmptyGen<T>(u8);
            ))
            .unwrap()
            .to_string();
            assert!(unstored.contains("impl < T > :: verin :: Value for EmptyGen < T > { }"));

            // Self-referencing field combined with type params, PhantomData, slices/refs/qself/fn,
            // and qualified path sharing the outer struct's name.
            let combo = expand(quote!(
                struct Item<'a, T, U>(
                    Option<Box<(T, T, Self)>>,
                    Option<
                        Box<(
                            PhantomData<U>,
                            ::core::marker::PhantomData<U>,
                            Ref<'a, U>,
                            &'a [U],
                            <T as Tr>::Out,
                            fn(),
                            Self,
                        )>,
                    >,
                    inner::Item<T>,
                );
            ))
            .unwrap()
            .to_string();
            assert!(combo.contains("T : :: verin :: Value"));
            assert!(combo.contains("U : :: verin :: Value"));
            assert!(combo.contains("inner :: Item < T > : :: verin :: Value"));
            assert!(!combo.contains("Option < Box < (T , T , Self) > > : :: verin :: Value"));

            let dep_struct = expand(quote!(
                #[deprecated]
                struct OldStruct(u8);
            ))
            .unwrap()
            .to_string();
            assert!(
                dep_struct.contains("# [allow (deprecated)] impl :: verin :: Value for OldStruct")
            );

            let dep_field = expand(quote!(
                struct OldField {
                    #[deprecated]
                    x: u8,
                }
            ))
            .unwrap()
            .to_string();
            assert!(!dep_field.contains("allow (deprecated)"));

            let tuple = expand(quote!(
                struct Pair(u8, u16);
            ))
            .unwrap()
            .to_string();
            assert!(tuple.contains(":: verin :: Value for Pair { }"));
            assert!(tuple.contains("< u16 as :: verin :: __private :: AssertValue > :: CHECK"));

            let unit = expand(quote!(
                struct Unit;
            ))
            .unwrap()
            .to_string();
            assert!(unit.contains(":: verin :: Value for Unit { }"));
            assert!(!unit.contains("AssertValue"));
        }

        #[test]
        fn preserves_caller_lints_on_field_types_and_bounds() {
            let out = expand(quote! {
                #[allow(warnings, deprecated, dead_code)]
                enum E<T> {
                    #[cfg_attr(feature = "first", expect(deprecated))]
                    A(#[cfg_attr(second, allow(deprecated))] Old<T>),
                    B(#[allow(dead_code, warnings)] u8),
                }
            })
            .unwrap()
            .to_string();
            assert_eq!(out.matches("# [allow (deprecated)]").count(), 2);
            for gate in [r#"feature = "first""#, "second"] {
                let attr = format!("# [cfg_attr ({gate} , allow (deprecated))]");
                assert_eq!(out.matches(&attr).count(), 2);
            }
            assert_eq!(out.matches("# [allow (warnings)]").count(), 2);
            assert!(!out.contains("dead_code"));
            assert!(!out.contains("expect"));
        }

        #[test]
        fn expands_enum_with_unit_tuple_and_struct_variants() {
            let rendered = expand(quote!(
                enum E<T> {
                    #[deprecated]
                    A,
                    B(u8),
                    C {
                        x: T,
                    },
                }
            ))
            .unwrap()
            .to_string();
            assert!(!rendered.contains("allow (deprecated)"));
            assert!(rendered.contains(
                "impl < T > :: verin :: Value for E < T > where T : :: verin :: Value { }"
            ));
            assert!(rendered.contains("< u8 as :: verin :: __private :: AssertValue > :: CHECK"));
            assert!(rendered.contains("< T as :: verin :: __private :: AssertValue > :: CHECK"));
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

        #[test]
        fn prefers_explicit_lints() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0_u16..1000), |suffix| {
                let lint = format_ident!("lint_{suffix}");
                for (lints, expected) in [
                    (quote!(warnings, #lint, deprecated), "deprecated"),
                    (quote!(deprecated, warnings), "deprecated"),
                    (quote!(warnings), "warnings"),
                    (quote!(#lint), ""),
                ] {
                    let out = expand(quote!(
                        struct Row(#[allow(#lints)] Old);
                    ))
                    .unwrap()
                    .to_string();
                    prop_assert_eq!(out.contains("allow (deprecated)"), expected == "deprecated");
                    prop_assert_eq!(out.contains("allow (warnings)"), expected == "warnings");
                }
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
            fn derives_value_for_structs_and_enums_and_rejects_unions(
                suffix in 1u32..1000u32,
                field_count in 0usize..=3usize,
            ) {
                let s_name = format_ident!("Struct{suffix}");
                let field_names: Vec<_> = (0..field_count).map(|i| format_ident!("f{i}")).collect();
                let s_out = expand(quote!(struct #s_name { #(#field_names: u8),* })).unwrap().to_string();
                let expected_s = format!(":: verin :: Value for {s_name} {{ }}");
                prop_assert!(s_out.contains(&expected_s));
                prop_assert_eq!(
                    s_out.matches("< u8 as :: verin :: __private :: AssertValue > :: CHECK").count(),
                    field_count
                );

                let g_name = format_ident!("Gen{suffix}");
                let g_out = expand(quote!(
                    struct #g_name<'a, T, const N: usize>(
                        &'a [T; N],
                        &'a [T; N],
                        Option<Box<Self>>,
                        Option<Box<#g_name<'a, T, N>>>,
                    );
                ))
                .unwrap()
                .to_string();
                let expected_g = format!(
                    "impl < 'a , T , const N : usize > :: verin :: Value for {g_name} < 'a , T , N > where & 'a [T ; N] : :: verin :: Value {{ }}"
                );
                let expected_check = format!(
                    "impl < 'a , T , const N : usize > :: verin :: __private :: CheckValueFields for {g_name} < 'a , T , N > where & 'a [T ; N] : :: verin :: Value"
                );
                prop_assert!(g_out.contains(&expected_g));
                prop_assert!(g_out.contains(&expected_check));
                prop_assert!(g_out.contains(
                    "< Option < Box < Self > > as :: verin :: __private :: AssertValue > :: CHECK"
                ));

                let u_gen_name = format_ident!("Unstored{suffix}");
                let u_gen_out = expand(quote!(
                    #[deprecated]
                    struct #u_gen_name<T>(#[deprecated] u8);
                ))
                .unwrap()
                .to_string();
                let expected_u_gen = format!(
                    "# [allow (deprecated)] impl < T > :: verin :: Value for {u_gen_name} < T > {{ }}"
                );
                prop_assert!(u_gen_out.contains(&expected_u_gen));

                let combo_name = format_ident!("Item{suffix}");
                let combo_out = expand(quote!(
                    struct #combo_name<'a, T, U>(
                        Option<Box<(T, T, Self)>>,
                        Option<Box<(PhantomData<U>, core::marker::PhantomData<U>, &'a [U], <T as Tr>::Out, fn(), Self)>>,
                        inner::#combo_name<T>,
                    );
                ))
                .unwrap()
                .to_string();
                let expected_qual = format!("inner :: {combo_name} < T > : :: verin :: Value");
                prop_assert!(combo_out.contains("T : :: verin :: Value"));
                prop_assert!(combo_out.contains("U : :: verin :: Value"));
                prop_assert!(combo_out.contains(&expected_qual));

                let t_name = format_ident!("Tuple{suffix}");
                let t_out = expand(quote!(struct #t_name(u8, u16);)).unwrap().to_string();
                let expected_t = format!(":: verin :: Value for {t_name} {{ }}");
                prop_assert!(t_out.contains(&expected_t));
                prop_assert_eq!(
                    t_out.matches("< u8 as :: verin :: __private :: AssertValue > :: CHECK").count(),
                    1
                );
                prop_assert_eq!(
                    t_out.matches("< u16 as :: verin :: __private :: AssertValue > :: CHECK").count(),
                    1
                );

                let e_name = format_ident!("Enum{suffix}");
                let e_out = expand(quote!(
                    enum #e_name {
                        #[deprecated]
                        Unit,
                        Tuple(u8),
                        Struct { #(#field_names: u16),* },
                    }
                ))
                .unwrap()
                .to_string();
                let expected_e = format!("impl :: verin :: Value for {e_name} {{ }}");
                prop_assert!(!e_out.contains("allow (deprecated)"));
                prop_assert!(e_out.contains(&expected_e));
                prop_assert_eq!(
                    e_out.matches("< u8 as :: verin :: __private :: AssertValue > :: CHECK").count(),
                    1
                );
                prop_assert_eq!(
                    e_out.matches("< u16 as :: verin :: __private :: AssertValue > :: CHECK").count(),
                    field_count
                );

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
