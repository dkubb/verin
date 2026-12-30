//! Shared syntactic container classification for macro-emitted `serde` and
//! `proptest` combinators.
//!
//! Callers pair these AST matches with type-checked `Deref` fallback carriers
//! (`MatchSeed` / `MatchField`) so shadowed aliases, unsized `Box<str>`, and
//! custom `Refined` rules degrade cleanly at compile time instead of failing.

use syn::{GenericArgument, Type};

const OPTION_PREFIXES: &[&[&str]] = &[&["core", "option"], &["std", "option"]];
const BOX_PREFIXES: &[&[&str]] = &[&["alloc", "boxed"], &["std", "boxed"]];
const COW_PREFIXES: &[&[&str]] = &[&["alloc", "borrow"], &["std", "borrow"]];
const VEC_PREFIXES: &[&[&str]] = &[&["alloc", "vec"], &["std", "vec"]];
const BTREE_SET_PREFIXES: &[&[&str]] = &[
    &["alloc", "collections"],
    &["std", "collections"],
    &["alloc", "collections", "btree_set"],
    &["std", "collections", "btree_set"],
];
const BTREE_MAP_PREFIXES: &[&[&str]] = &[
    &["alloc", "collections"],
    &["std", "collections"],
    &["alloc", "collections", "btree_map"],
    &["std", "collections", "btree_map"],
];
const TOTAL_MAP_PREFIXES: &[&[&str]] = &[&["verin"], &["verin_core"], &["verin", "prelude"]];
const RESULT_PREFIXES: &[&[&str]] = &[&["core", "result"], &["std", "result"]];
#[cfg(feature = "serde")]
const REFINED_PREFIXES: &[&[&str]] = &[&["verin"], &["verin_core"], &["verin", "prelude"]];

/// Maximum tuple arity supported by `verin::Value`.
pub(crate) const MAX_TUPLE_WIDTH: usize = 8;

/// Syntactic container shape recognized by `verin` macro emitters.
pub(crate) enum ContainerKind<'a> {
    Option(&'a Type),
    Box(&'a Type),
    BoxSlice(&'a Type),
    CowSlice(&'a Type),
    CowOther(&'a Type),
    Vec(&'a Type),
    Array(&'a Type),
    BTreeSet(&'a Type),
    BTreeMap(&'a Type, &'a Type),
    TotalMap(&'a Type),
    Result(&'a Type, &'a Type),
    #[cfg(feature = "serde")]
    RefinedVec(&'a Type),
    #[cfg(feature = "serde")]
    RefinedMap(&'a Type, &'a Type),
    Tuple(&'a syn::punctuated::Punctuated<Type, syn::Token![,]>),
}

fn path_args<'a>(
    ty: &'a Type,
    name: &str,
    prefixes: &[&[&str]],
) -> Option<&'a syn::punctuated::Punctuated<GenericArgument, syn::Token![,]>> {
    let Type::Path(syn::TypePath { qself: None, path, .. }) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    let last = path.segments.last().filter(|seg| crate::unraw_ident(&seg.ident) == name)?;
    let lead = path.segments.len() - 1;
    let prefix_ok = lead == 0
        || prefixes.iter().any(|pref| {
            pref.len() == lead
                && path.segments.iter().take(lead).zip(*pref).all(|(seg, expected)| {
                    seg.arguments.is_empty() && crate::unraw_ident(&seg.ident) == *expected
                })
        });
    if !prefix_ok {
        return None;
    }
    match &last.arguments {
        syn::PathArguments::AngleBracketed(args) => Some(&args.args),
        _ => None,
    }
}

fn one_type_arg<'a>(ty: &'a Type, name: &str, prefixes: &[&[&str]]) -> Option<&'a Type> {
    let args = path_args(ty, name, prefixes)?;
    let mut iter = args.iter();
    match (iter.next(), iter.next()) {
        (Some(GenericArgument::Type(inner)), None) => Some(inner),
        _ => None,
    }
}

fn two_type_args<'a>(
    ty: &'a Type,
    name: &str,
    prefixes: &[&[&str]],
) -> Option<(&'a Type, &'a Type)> {
    let args = path_args(ty, name, prefixes)?;
    let mut iter = args.iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(GenericArgument::Type(first)), Some(GenericArgument::Type(second)), None) => {
            Some((first, second))
        }
        _ => None,
    }
}

fn cow_inner_type(ty: &Type) -> Option<&Type> {
    let args = path_args(ty, "Cow", COW_PREFIXES)?;
    let mut iter = args.iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(GenericArgument::Lifetime(_)), Some(GenericArgument::Type(inner)), None) => {
            Some(inner)
        }
        _ => None,
    }
}

/// Classify `ty` into its outermost recognized container shape, or `None` for
/// leaves, opaque aliases, and unsupported shapes.
pub(crate) fn classify_container(ty: &Type) -> Option<ContainerKind<'_>> {
    let peeled = crate::peel_type_wrappers(ty);
    if let Type::Array(arr) = peeled {
        return Some(ContainerKind::Array(&arr.elem));
    }
    if let Type::Tuple(tup) = peeled {
        return (2..=MAX_TUPLE_WIDTH)
            .contains(&tup.elems.len())
            .then_some(ContainerKind::Tuple(&tup.elems));
    }
    if let Some(inner) = one_type_arg(peeled, "Option", OPTION_PREFIXES) {
        return Some(ContainerKind::Option(inner));
    }
    if let Some(inner) = one_type_arg(peeled, "Box", BOX_PREFIXES) {
        if let Type::Slice(slice) = crate::peel_type_wrappers(inner) {
            return Some(ContainerKind::BoxSlice(&slice.elem));
        }
        return Some(ContainerKind::Box(inner));
    }
    if let Some(inner) = cow_inner_type(peeled) {
        if let Type::Slice(slice) = crate::peel_type_wrappers(inner) {
            return Some(ContainerKind::CowSlice(&slice.elem));
        }
        return Some(ContainerKind::CowOther(inner));
    }
    if let Some(elem) = one_type_arg(peeled, "Vec", VEC_PREFIXES) {
        return Some(ContainerKind::Vec(elem));
    }
    if let Some(elem) = one_type_arg(peeled, "BTreeSet", BTREE_SET_PREFIXES) {
        return Some(ContainerKind::BTreeSet(elem));
    }
    if let Some((k, v)) = two_type_args(peeled, "BTreeMap", BTREE_MAP_PREFIXES) {
        return Some(ContainerKind::BTreeMap(k, v));
    }
    if let Some((_, v)) = two_type_args(peeled, "TotalMap", TOTAL_MAP_PREFIXES) {
        return Some(ContainerKind::TotalMap(v));
    }
    if let Some((ok, err)) = two_type_args(peeled, "Result", RESULT_PREFIXES) {
        return Some(ContainerKind::Result(ok, err));
    }
    #[cfg(feature = "serde")]
    if let Some((inner, _pred)) = two_type_args(peeled, "Refined", REFINED_PREFIXES) {
        if let Some(elem) = one_type_arg(inner, "Vec", VEC_PREFIXES) {
            return Some(ContainerKind::RefinedVec(elem));
        }
        if let Some((k, v)) = two_type_args(inner, "BTreeMap", BTREE_MAP_PREFIXES) {
            return Some(ContainerKind::RefinedMap(k, v));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::{ContainerKind, classify_container};

    #[test]
    fn classifies_all_containers_prefixes_and_rejects_non_containers() {
        assert!(matches!(
            classify_container(&parse_quote!(Option<u8>)),
            Some(ContainerKind::Option(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(core::option::Option<u8>)),
            Some(ContainerKind::Option(_))
        ));
        assert!(matches!(classify_container(&parse_quote!(Box<u8>)), Some(ContainerKind::Box(_))));
        assert!(matches!(
            classify_container(&parse_quote!(std::boxed::Box<[u8]>)),
            Some(ContainerKind::BoxSlice(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(alloc::borrow::Cow<'static, [u8]>)),
            Some(ContainerKind::CowSlice(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(std::borrow::Cow<'static, str>)),
            Some(ContainerKind::CowOther(_))
        ));
        assert!(matches!(classify_container(&parse_quote!(Vec<u8>)), Some(ContainerKind::Vec(_))));
        assert!(matches!(
            classify_container(&parse_quote!([u8; 3])),
            Some(ContainerKind::Array(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(std::collections::BTreeSet<u8>)),
            Some(ContainerKind::BTreeSet(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(alloc::collections::btree_map::BTreeMap<u8, u8>)),
            Some(ContainerKind::BTreeMap(_, _))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(verin::prelude::TotalMap<Slot, u8>)),
            Some(ContainerKind::TotalMap(_))
        ));
        assert!(matches!(
            classify_container(&parse_quote!(core::result::Result<u8, u8>)),
            Some(ContainerKind::Result(_, _))
        ));
        #[cfg(feature = "serde")]
        assert!(matches!(
            classify_container(&parse_quote!(verin::prelude::Refined<Vec<u8>, LenItems<0, 3>>)),
            Some(ContainerKind::RefinedVec(_))
        ));
        #[cfg(feature = "serde")]
        assert!(matches!(
            classify_container(&parse_quote!(
                verin_core::Refined<BTreeMap<u8, u8>, LenEntries<0, 3>>
            )),
            Some(ContainerKind::RefinedMap(_, _))
        ));
        assert!(matches!(
            classify_container(&parse_quote!((u8, u8))),
            Some(ContainerKind::Tuple(_))
        ));

        // Non-containers, unsupported arities, wrong prefixes, qself, non-angle args, and bad arg kinds.
        assert!(classify_container(&parse_quote!(u8)).is_none());
        assert!(classify_container(&parse_quote!(())).is_none());
        assert!(classify_container(&parse_quote!((u8,))).is_none());
        assert!(classify_container(&parse_quote!((u8, u8, u8, u8, u8, u8, u8, u8, u8))).is_none());
        assert!(classify_container(&parse_quote!(other::Option<u8>)).is_none());
        assert!(classify_container(&parse_quote!(core::option::<u8>::Option<u8>)).is_none());
        assert!(classify_container(&parse_quote!(<u8 as Trait>::Vec<u8>)).is_none());
        assert!(classify_container(&parse_quote!(Option)).is_none());
        assert!(classify_container(&parse_quote!(Option<'a>)).is_none());
        assert!(classify_container(&parse_quote!(Option<u8, u8>)).is_none());
        assert!(classify_container(&parse_quote!(Result<u8>)).is_none());
        assert!(classify_container(&parse_quote!(Cow<str>)).is_none());
        assert!(classify_container(&parse_quote!(verin::Refined<u8, Within<1, 3>>)).is_none());
    }
}
