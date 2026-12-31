//! Implementation of `#[derive(verin::Value)]`.

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{ToTokens as _, quote};
use syn::spanned::Spanned;
use syn::visit_mut::VisitMut;
use syn::{
    Data, DeriveInput, Fields, GenericArgument, GenericParam, PathArguments, Token, Type,
    parse_quote, punctuated::Punctuated,
};

/// Expand `#[derive(verin::Value)]` for a struct or enum.
///
/// # Errors
///
/// Returns a [`syn::Error`] if the input cannot be parsed as a [`DeriveInput`]
/// or targets a `union`.
pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let mut input: DeriveInput = syn::parse2(input)?;
    crate::ForwardedOperands.visit_derive_input_mut(&mut input);
    let name = &input.ident;

    let mut allow_dep = crate::parse_util::member_allow(&input.attrs);
    allow_dep.extend(crate::parse_util::type_allow(&input.attrs));
    let mut field_tys = Vec::new();
    let nullable_wire = match &input.data {
        Data::Struct(data) => {
            collect_field_tys(&data.fields, &mut field_tys, &mut allow_dep)?;
            match &data.fields {
                Fields::Unit => DeriveNullableWire::AlwaysNull,
                Fields::Unnamed(unnamed) if unnamed.unnamed.len() == 1 => {
                    DeriveNullableWire::PassThrough
                }
                Fields::Named(_) | Fields::Unnamed(_) => DeriveNullableWire::ClearNullable,
            }
        }
        Data::Enum(data) => {
            for variant in &data.variants {
                reject_misplaced_bounds(&variant.attrs)?;
                allow_dep.extend(crate::parse_util::type_allow(&variant.attrs));
                collect_field_tys(&variant.fields, &mut field_tys, &mut allow_dep)?;
            }
            DeriveNullableWire::ClearNullable
        }
        Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span(),
                "`#[derive(verin::Value)]` cannot be derived for unions",
            ));
        }
    };

    let mut generics = input.generics.clone();
    let mut seen = BTreeSet::new();
    let bounds = explicit_bounds(&input)?.unwrap_or_else(|| inferred_bounds(&input, &field_tys));
    for ty in bounds {
        if seen.insert(crate::canonical_type_key(&ty)) {
            generics.make_where_clause().predicates.push(parse_quote!(#ty: ::verin::Value));
        }
    }

    let boundary_flags = emit_boundary_flags(&field_tys, nullable_wire);

    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = generic_arguments(&generics);
    let mut reserved = BTreeSet::new();
    crate::collect_generics_idents(&generics, &mut reserved);
    crate::verus_emit::collect_token_idents(quote!(#name #(#field_tys)*), &mut reserved);
    let (alias, owner) = crate::emit_generic_self_alias(name, &generics, &reserved);
    let field_checks = if field_tys.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            #allow_dep
            impl #impl_generics ::verin::__private::CheckValueFields for #owner #ty_generics #where_clause {
                fn __verin_check_fields() {
                    #( let () = <#field_tys as ::verin::__private::AssertValue>::CHECK; )*
                }
            }
        }
    };

    let impls = quote! {
        #allow_dep
        impl #impl_generics ::verin::Value for #owner #ty_generics #where_clause {
            #boundary_flags
        }
        #allow_dep
        impl #impl_generics ::verin::__private::ValueSeal for #owner #ty_generics #where_clause {}
        #field_checks
    };
    Ok(if alias.is_empty() {
        impls
    } else {
        quote! {
            const _: () = {
                #allow_dep
                #alias
                #impls
            };
        }
    })
}

#[derive(Clone, Copy)]
enum DeriveNullableWire {
    AlwaysNull,
    PassThrough,
    ClearNullable,
}

/// Emit stratified boundary-flag constants (`D0`..`D7` and top-level
/// `__VERIN_BOUNDARY_FLAGS`) directly over every field type so boundary flags
/// propagate through up to 8 derived wrapper or mutually recursive layers
/// without creating const-evaluation cycles (`E0391`).
fn emit_boundary_flags(field_tys: &[&Type], nullable_wire: DeriveNullableWire) -> TokenStream {
    const STEP_PAIRS: [(&str, &str); 8] = [
        ("__VERIN_BOUNDARY_FLAGS_D1", "__VERIN_BOUNDARY_FLAGS_D0"),
        ("__VERIN_BOUNDARY_FLAGS_D2", "__VERIN_BOUNDARY_FLAGS_D1"),
        ("__VERIN_BOUNDARY_FLAGS_D3", "__VERIN_BOUNDARY_FLAGS_D2"),
        ("__VERIN_BOUNDARY_FLAGS_D4", "__VERIN_BOUNDARY_FLAGS_D3"),
        ("__VERIN_BOUNDARY_FLAGS_D5", "__VERIN_BOUNDARY_FLAGS_D4"),
        ("__VERIN_BOUNDARY_FLAGS_D6", "__VERIN_BOUNDARY_FLAGS_D5"),
        ("__VERIN_BOUNDARY_FLAGS_D7", "__VERIN_BOUNDARY_FLAGS_D6"),
        ("__VERIN_BOUNDARY_FLAGS", "__VERIN_BOUNDARY_FLAGS_D7"),
    ];
    if matches!(nullable_wire, DeriveNullableWire::AlwaysNull) {
        return quote! {
            const __VERIN_BOUNDARY_FLAGS: ::core::primitive::u8 =
                ::verin::__private::VALUE_FLAG_NULLABLE_WIRE;
        };
    }
    let mut unique_tys = Vec::new();
    let mut flag_seen = BTreeSet::new();
    for ty in field_tys {
        if flag_seen.insert(crate::canonical_type_key(ty)) {
            unique_tys.push(*ty);
        }
    }
    if unique_tys.is_empty() {
        return TokenStream::new();
    }
    let mask = if matches!(nullable_wire, DeriveNullableWire::PassThrough) {
        TokenStream::new()
    } else {
        quote!(&!::verin::__private::VALUE_FLAG_NULLABLE_WIRE)
    };
    let steps = STEP_PAIRS.iter().map(|(dst, src)| {
        let dst_ident = quote::format_ident!("{dst}");
        let src_ident = quote::format_ident!("{src}");
        let parts = unique_tys.iter().map(|ty| quote!(<#ty as ::verin::Value>::#src_ident));
        quote! {
            const #dst_ident: ::core::primitive::u8 = (#(#parts)|*) #mask;
        }
    });
    quote! {
        const __VERIN_BOUNDARY_FLAGS_D0: ::core::primitive::u8 = 0;
        #(#steps)*
    }
}

/// Format type arguments for the `impl` target, wrapping const parameters in
/// `{ N }` so a caller-scope type with the same name cannot shadow them.
fn generic_arguments(generics: &syn::Generics) -> Option<TokenStream> {
    let args = generics.params.iter().map(|param| match param {
        GenericParam::Lifetime(param) => param.lifetime.to_token_stream(),
        GenericParam::Type(param) => param.ident.to_token_stream(),
        GenericParam::Const(param) => {
            let ident = &param.ident;
            quote!({ #ident })
        }
    });
    let (lt, gt) = (&generics.lt_token, &generics.gt_token);
    (!generics.params.is_empty()).then(|| quote!(#lt #(#args),* #gt))
}

fn collect_field_tys<'a>(
    fields: &'a Fields,
    out: &mut Vec<&'a Type>,
    allow_dep: &mut TokenStream,
) -> syn::Result<()> {
    for field in fields {
        reject_misplaced_bounds(&field.attrs)?;
        allow_dep.extend(crate::parse_util::type_allow(&field.attrs));
        out.push(&field.ty);
    }
    Ok(())
}

fn is_bounds_attr(attr: &syn::Attribute) -> bool {
    crate::path_is_unraw_ident(attr.path(), "verin_value_bounds")
}

/// Reject `#[verin_value_bounds(...)]` on fields or enum variants where it has no effect.
fn reject_misplaced_bounds(attrs: &[syn::Attribute]) -> syn::Result<()> {
    attrs.iter().find(|attr| is_bounds_attr(attr)).map_or(Ok(()), |attr| {
        Err(syn::Error::new(
            attr.span(),
            "`#[verin_value_bounds(...)]` belongs on the struct or enum, not on a field or variant",
        ))
    })
}

/// Parse explicit `#[verin_value_bounds(...)]` type bounds on the item, if present.
fn explicit_bounds(input: &DeriveInput) -> syn::Result<Option<Vec<Type>>> {
    let mut types = None;
    for attr in &input.attrs {
        if is_bounds_attr(attr) {
            let listed = attr.parse_args_with(Punctuated::<Type, Token![,]>::parse_terminated)?;
            types.get_or_insert_with(Vec::new).extend(listed.into_iter().map(|mut ty| {
                crate::ForwardedOperands.visit_type_mut(&mut ty);
                ty
            }));
        }
    }
    Ok(types)
}

fn inferred_bounds(input: &DeriveInput, fields: &[&Type]) -> Vec<Type> {
    let params: BTreeSet<_> =
        input.generics.type_params().map(|p| crate::unraw_ident(&p.ident)).collect();
    let mut components = Vec::new();
    if !params.is_empty() {
        let name = crate::unraw_ident(&input.ident);
        let hidden = params.contains(&name);
        for ty in fields {
            collect_components(ty, &name, hidden, &mut components);
        }
    }
    components
        .into_iter()
        .filter(|ty| {
            let mut idents = BTreeSet::new();
            crate::verus_emit::collect_token_idents(quote!(#ty), &mut idents);
            // A macro invocation in a field type can expand to a type parameter.
            !idents.is_disjoint(&params) || crate::model::has_macro_call(quote!(#ty))
        })
        .cloned()
        .collect()
}

// Keep the largest intact sub-types off the recursive path. A wrapper can
// implement `Value` without requiring every type argument to implement `Value`,
// and a crate-rooted path may refer to a different type sharing the same name.
// When `hidden` is true, a type parameter shares `name`, so a bare `name` refers
// to the parameter rather than the recursive type itself.
fn collect_components<'a>(ty: &'a Type, name: &str, hidden: bool, out: &mut Vec<&'a Type>) -> bool {
    let start = out.len();
    let mut recursive = false;
    match crate::peel_type_wrappers(ty) {
        Type::Path(tp) => {
            let path = &tp.path;
            // Absolute `::core::marker::PhantomData` / `::std::marker::PhantomData`
            // stores neither `T` nor `Self`; keep the obligation on the marker
            // itself. Relative paths could name a user module whose wrapper stores `T`.
            if path.leading_colon.is_some() {
                let mut segments = path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident));
                if matches!(segments.next().as_deref(), Some("core" | "std"))
                    && segments.eq(["marker", "PhantomData"])
                {
                    out.push(ty);
                    return false;
                }
            }
            if tp.qself.is_none() && path.leading_colon.is_none() {
                let segments = &path.segments;
                let local =
                    segments.len() == 1 || (segments.len() == 2 && segments[0].ident == "self");
                if local
                    && segments.last().is_some_and(|s| {
                        let id = crate::unraw_ident(&s.ident);
                        id == "Self" || (id == name && !(hidden && segments.len() == 1))
                    })
                {
                    return true;
                }
            }
            if let Some(q) = &tp.qself {
                recursive |= collect_components(&q.ty, name, hidden, out);
            }
            for seg in &path.segments {
                if let PathArguments::AngleBracketed(args) = &seg.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(child) = arg {
                            recursive |= collect_components(child, name, hidden, out);
                        }
                    }
                }
            }
        }
        Type::Tuple(t) => {
            for elem in &t.elems {
                recursive |= collect_components(elem, name, hidden, out);
            }
        }
        Type::Array(a) => recursive = collect_components(&a.elem, name, hidden, out),
        Type::Slice(s) => recursive = collect_components(&s.elem, name, hidden, out),
        Type::Reference(r) => recursive = collect_components(&r.elem, name, hidden, out),
        _ => {}
    }
    if !recursive {
        out.truncate(start);
        out.push(ty);
    }
    recursive
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test_support {
    use quote::ToTokens as _;

    /// Extract the bounded type spellings from the generated `impl Value` where-clause.
    pub(super) fn bounded_types(
        expansion: proc_macro2::TokenStream,
    ) -> std::collections::BTreeSet<String> {
        let first = |input: syn::parse::ParseStream<'_>| {
            let value = input.parse::<syn::ItemImpl>();
            value.and_then(|value| input.parse::<proc_macro2::TokenStream>().map(|_| value))
        };
        let value = syn::parse::Parser::parse2(first, expansion).unwrap();
        let predicates = value.generics.where_clause.iter().flat_map(|clause| &clause.predicates);
        predicates
            .map(|bound| {
                bound.to_token_stream().to_string().split(" : ").next().unwrap().to_owned()
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod expand {
        use quote::quote;

        use super::super::expand;
        use crate::value::test_support::bounded_types;

        #[test]
        fn bounds_only_intact_components_beside_recursion() {
            let output = expand(quote! {
                struct Tree<F: Family, P>(
                    Vec<Tree<F, P>>,
                    Box<(self::Tree<F, P>, F::Key, PhantomData<P>, Tag<P>)>,
                    Result<Refined<u8, P>, Box<(Self, <F as Family>::Key)>>,
                    ::other::Wrapper<F>,
                    ::core::Wrapper<F>,
                    ::core::marker::PhantomData<(P, Self)>,
                    crate::Tree<F, P>,
                );
            })
            .unwrap();
            let expected = [
                quote!(F::Key),
                quote!(PhantomData<P>),
                quote!(Tag<P>),
                quote!(Refined<u8, P>),
                quote!(<F as Family>::Key),
                quote!(::other::Wrapper<F>),
                quote!(::core::Wrapper<F>),
                quote!(::core::marker::PhantomData<(P, Self)>),
                quote!(crate::Tree<F, P>),
            ];
            assert_eq!(bounded_types(output), expected.map(|ty| ty.to_string()).into());
        }

        #[test]
        fn bounds_a_macro_call_only_if_there_is_a_type_parameter() {
            let fields = quote!((hidden!(), u8, Vec<(m::hidden!(), Self)>););
            let generic = expand(quote!(struct Tree<T> #fields)).unwrap();
            let expected = [quote!(hidden!()), quote!(m::hidden!())];
            assert_eq!(bounded_types(generic), expected.map(|ty| ty.to_string()).into());
            let plain = expand(quote!(struct Tree<'a, const N: usize> #fields)).unwrap();
            assert!(bounded_types(plain).is_empty());
        }

        #[test]
        fn a_parameter_called_like_the_type_is_not_the_type() {
            let output = expand(quote! {
                struct Tree<Tree, U>(Tree, Vec<(U, self::Tree<Tree, U>)>);
            })
            .unwrap()
            .to_string();
            assert!(output.starts_with("const _ : () = { type __VerinDomainOwner <"));
            let target = "for __VerinDomainOwner < Tree , U > \
                          where Tree : :: verin :: Value , U : :: verin :: Value {";
            assert_eq!(output.matches(target).count(), 3);
        }

        #[test]
        fn explicit_bounds_replace_inference_and_keep_field_checks() {
            let output = expand(quote! {
                #[verin_value_bounds(T)]
                struct Tree<T, U>(T, Kids<T>, Tag<U>);
            })
            .unwrap();
            let check = quote!(<Kids<T> as ::verin::__private::AssertValue>::CHECK);
            assert!(output.to_string().contains(&check.to_string()));
            assert_eq!(bounded_types(output), ["T".to_owned()].into());
            let malformed = expand(quote!(
                #[verin_value_bounds(=)]
                struct Bad;
            ));
            assert!(malformed.is_err());
        }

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
                "impl < 'a , T , const N : usize > :: verin :: Value for S < 'a , T , { N } > where [T ; N] : :: verin :: Value {"
            ));
            assert!(named.contains(
                "const __VERIN_BOUNDARY_FLAGS : :: core :: primitive :: u8 = (< & 'a u8 as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < [T ; N] as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < Option < Box < Self > > as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7) & ! :: verin :: __private :: VALUE_FLAG_NULLABLE_WIRE ;"
            ));
            assert!(named.contains(
                "impl < 'a , T , const N : usize > :: verin :: __private :: ValueSeal for S < 'a , T , { N } > where [T ; N] : :: verin :: Value { }"
            ));
            assert!(named.contains(
                "impl < 'a , T , const N : usize > :: verin :: __private :: CheckValueFields for S < 'a , T , { N } > where [T ; N] : :: verin :: Value"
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
            assert!(proj.contains("where Vec < F :: Elem > : :: verin :: Value {"));
            assert!(proj.contains(
                "const __VERIN_BOUNDARY_FLAGS : :: core :: primitive :: u8 = (< Vec < F :: Elem > as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < Option < Box < FamilyBox < F > > > as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < Option < Box < Self > > as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7) & ! :: verin :: __private :: VALUE_FLAG_NULLABLE_WIRE ;"
            ));
            assert!(!proj.contains("F : :: verin :: Value"));
            assert!(!proj.contains("FamilyBox < F > > : :: verin :: Value"));

            let unstored = expand(quote!(
                struct EmptyGen<T>(u8);
            ))
            .unwrap()
            .to_string();
            assert!(unstored.contains(
                "impl < T > :: verin :: Value for EmptyGen < T > { const __VERIN_BOUNDARY_FLAGS_D0 : :: core :: primitive :: u8 = 0 ;"
            ));
            assert!(unstored.contains(
                "const __VERIN_BOUNDARY_FLAGS : :: core :: primitive :: u8 = (< u8 as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7) ; }"
            ));

            // Self-referencing field combined with type params, PhantomData, slices/refs/qself/fn,
            // and qualified path sharing the outer struct's name.
            let combo = expand(quote!(
                struct Item<'a, T, U>(
                    Option<Box<(T, T, Self)>>,
                    Option<
                        Box<(
                            PhantomData<U>,
                            ::core::marker::PhantomData<U>,
                            core::marker::PhantomData<U>,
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
            assert!(combo.contains("PhantomData < U > : :: verin :: Value"));
            assert!(combo.contains("inner :: Item < T > : :: verin :: Value"));
            assert!(!combo.contains("Option < Box < (T , T , Self) > > : :: verin :: Value"));
        }

        #[test]
        fn expands_deprecated_tuple_and_unit_structs() {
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
            assert!(tuple.contains(":: verin :: Value for Pair {"));
            assert!(tuple.contains(
                "< u8 as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < u16 as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7"
            ));
            assert!(tuple.contains("< u16 as :: verin :: __private :: AssertValue > :: CHECK"));

            let unit = expand(quote!(
                struct Unit;
            ))
            .unwrap()
            .to_string();
            assert!(unit.contains(
                ":: verin :: Value for Unit { const __VERIN_BOUNDARY_FLAGS : :: core :: primitive :: u8 = :: verin :: __private :: VALUE_FLAG_NULLABLE_WIRE ; }"
            ));
            assert!(!unit.contains("AssertValue"));

            let empty_braced = expand(quote!(
                struct EmptyBraced {}
            ))
            .unwrap()
            .to_string();
            assert!(empty_braced.contains(":: verin :: Value for EmptyBraced { }"));
            assert!(!empty_braced.contains("AssertValue"));

            let empty_tuple = expand(quote!(
                struct EmptyTuple();
            ))
            .unwrap()
            .to_string();
            assert!(empty_tuple.contains(":: verin :: Value for EmptyTuple { }"));
            assert!(!empty_tuple.contains("AssertValue"));
        }

        #[test]
        fn propagates_flags_from_recursive_reference_and_explicit_bounds() {
            let ref_rec = expand(quote!(
                struct RefNode<'a>(Option<&'a Self>);
            ))
            .unwrap()
            .to_string();
            assert!(ref_rec.contains(
                "const __VERIN_BOUNDARY_FLAGS : :: core :: primitive :: u8 = (< Option < & 'a Self > as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7) ;"
            ));

            let explicit = expand(quote!(
                #[verin_value_bounds(T)]
                struct Explicit<T>(T, [u8; 33]);
            ))
            .unwrap()
            .to_string();
            assert!(explicit.contains(
                "< T as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < [u8 ; 33] as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7"
            ));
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
            assert_eq!(out.matches("# [allow (deprecated)]").count(), 3);
            for gate in [r#"feature = "first""#, "second"] {
                let attr = format!("# [cfg_attr ({gate} , allow (deprecated))]");
                assert_eq!(out.matches(&attr).count(), 3);
            }
            assert_eq!(out.matches("# [allow (warnings)]").count(), 3);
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
                "impl < T > :: verin :: Value for E < T > where T : :: verin :: Value {"
            ));
            assert!(rendered.contains(
                "< u8 as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7 | < T as :: verin :: Value > :: __VERIN_BOUNDARY_FLAGS_D7"
            ));
            assert!(rendered.contains("< u8 as :: verin :: __private :: AssertValue > :: CHECK"));
            assert!(rendered.contains("< T as :: verin :: __private :: AssertValue > :: CHECK"));
        }

        #[test]
        fn rejects_listed_bounds_on_fields_or_variants() {
            for item in [
                quote!(
                    struct Token<T>(u8, #[verin_value_bounds(T)] PhantomData<T>);
                ),
                quote!(
                    enum Token<T> {
                        A,
                        #[r#verin_value_bounds(T)]
                        B(T),
                    }
                ),
                quote!(
                    enum Token<T> {
                        A {
                            #[verin_value_bounds()]
                            value: T,
                        },
                    }
                ),
            ] {
                let error = expand(item).unwrap_err().to_string();
                assert!(error.contains("belongs on the struct or enum"), "{error}");
            }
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
        use crate::value::test_support::bounded_types;

        #[test]
        fn checks_mutable_payload_at_every_variant_position() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1..=6usize, 0..=255usize), |(count, width)| {
                let variants: Vec<_> = (0..count).map(|i| format_ident!("V{i}")).collect();
                let payload = quote!(core::cell::Cell<[u8; #width]>);
                let check = quote!(<#payload as ::verin::__private::AssertValue>::CHECK);
                for position in 0..count {
                    let mut fields = vec![quote!(u8); count];
                    fields[position] = payload.clone();
                    let output = expand(quote!(enum E { #(#variants(#fields)),* })).unwrap();
                    prop_assert_eq!(output.to_string().matches(&check.to_string()).count(), 1);
                }
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn recursive_wrapping_preserves_stored_bounds() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let picks = proptest::collection::vec(0usize..7, 0..5);
            TestRunner::new(config)
                .run(&(1u16..1000, picks), |(suffix, picks)| {
                    let name = format_ident!("Tree{suffix}");
                    let wrapper = format_ident!("Wrapper{suffix}");
                    let all = [
                        quote!(F::Key),
                        quote!(<F as Family>::Key),
                        quote!(PhantomData<F>),
                        quote!(::core::marker::PhantomData<F>),
                        quote!(#wrapper<F>),
                        quote!(Refined<u8, F>),
                        quote!(crate::#name<F>),
                    ];
                    let stored: Vec<_> = picks.iter().map(|&pick| &all[pick]).collect();
                    let output = expand(quote! {
                        struct #name<F: Family>(
                            Result<Box<#name<F>>, (#(#stored,)* Self)>,
                            Vec<self::#name<F>>,
                            ::other::Wrapper<F>,
                            ::core::Wrapper<F>,
                            ::core::marker::PhantomData<(F, Self)>,
                        );
                    })
                    .unwrap();
                    let mut expected: std::collections::BTreeSet<_> =
                        stored.iter().map(ToString::to_string).collect();
                    expected.insert(quote!(::other::Wrapper<F>).to_string());
                    expected.insert(quote!(::core::Wrapper<F>).to_string());
                    expected.insert(quote!(::core::marker::PhantomData<(F, Self)>).to_string());
                    prop_assert_eq!(bounded_types(output), expected);
                    Ok(())
                })
                .unwrap();
        }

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

        #[test]
        fn listed_bounds_are_the_only_ones() {
            use proptest::test_runner::{Config, TestRunner};

            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let picks = || proptest::collection::vec(0usize..4, 0..4);
            TestRunner::new(config)
                .run(&(1u16..1000, picks(), picks()), |(suffix, first, second)| {
                    let name = format_ident!("Tree{suffix}");
                    let all = [quote!(T), quote!(U::Key), quote!(Vec<U>), quote!(Option<T>)];
                    let [first, second] =
                        [first, second].map(|p| p.iter().map(|&i| &all[i]).collect::<Vec<_>>());
                    let output = expand(quote! {
                        #[verin_value_bounds(#(#first),*)]
                        #[verin_value_bounds(#(#second,)*)]
                        struct #name<T, U: Family>(Kids<T>, Box<(U, Self)>);
                    })
                    .unwrap();
                    let expected = first.iter().chain(&second).map(ToString::to_string).collect();
                    prop_assert_eq!(bounded_types(output), expected);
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
                let expected_s = if field_count == 0 {
                    format!(":: verin :: Value for {s_name} {{ }}")
                } else {
                    format!(":: verin :: Value for {s_name} {{ const __VERIN_BOUNDARY_FLAGS_D0")
                };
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
                    "impl < 'a , T , const N : usize > :: verin :: Value for {g_name} < 'a , T , {{ N }} > where & 'a [T ; N] : :: verin :: Value {{ const __VERIN_BOUNDARY_FLAGS_D0"
                );
                let expected_check = format!(
                    "impl < 'a , T , const N : usize > :: verin :: __private :: CheckValueFields for {g_name} < 'a , T , {{ N }} > where & 'a [T ; N] : :: verin :: Value"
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
                    "# [allow (deprecated)] impl < T > :: verin :: Value for {u_gen_name} < T > {{ const __VERIN_BOUNDARY_FLAGS_D0"
                );
                prop_assert!(u_gen_out.contains(&expected_u_gen));

                let combo_name = format_ident!("Item{suffix}");
                let combo_out = expand(quote!(
                    struct #combo_name<'a, T, U>(
                        Option<Box<(T, T, Self)>>,
                        Option<Box<(PhantomData<U>, core::marker::PhantomData<U>, Ref<'a, U>, &'a [U], <T as Tr>::Out, fn(), Self)>>,
                        inner::#combo_name<T>,
                    );
                ))
                .unwrap()
                .to_string();
                let expected_qual = format!("inner :: {combo_name} < T > : :: verin :: Value");
                prop_assert!(combo_out.contains("T : :: verin :: Value"));
                prop_assert!(combo_out.contains("PhantomData < U > : :: verin :: Value"));
                prop_assert!(combo_out.contains(&expected_qual));

                let t_name = format_ident!("Tuple{suffix}");
                let t_out = expand(quote!(struct #t_name(u8, u16);)).unwrap().to_string();
                let expected_t = format!(":: verin :: Value for {t_name} {{ const __VERIN_BOUNDARY_FLAGS_D0");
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
                let expected_e = format!("impl :: verin :: Value for {e_name} {{ const __VERIN_BOUNDARY_FLAGS_D0");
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
