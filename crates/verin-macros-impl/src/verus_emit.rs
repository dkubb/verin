//! Verus `#[verifier::type_invariant]` and `View` emission for `#[verin::domain]`.
//!
//! Emits `#[allow(unexpected_cfgs)] #[cfg(verus_keep_ghost)]` blocks that wrap
//! the domain struct and its verified methods in `::verin::__private::verus!`.
//! Under ordinary `cargo` (`#[cfg(not(verus_keep_ghost))]`), none of these
//! items are compiled or resolved, keeping plain builds completely free of `vstd`.

use proc_macro2::{Punct, Spacing, TokenStream, TokenTree};
use quote::{format_ident, quote, quote_spanned};
use syn::{Attribute, Ident, Type, Visibility};

use crate::bounds::UsizeBound;
use crate::domain::NumericConstraint;

/// Visibility prefix for an open specification function at caller scope:
/// non-private items emit `#vis open`, while private items emit empty tokens
/// because Verus private `spec fn` items are already transparent within their
/// defining module and reject `open` without a visibility qualifier.
pub(crate) fn open_spec_vis(vis: &Visibility) -> TokenStream {
    match vis {
        Visibility::Public(_) => quote! { pub open },
        Visibility::Inherited => quote! {},
        Visibility::Restricted(r) if crate::path_is_unraw_ident(&r.path, "self") => quote! {},
        Visibility::Restricted(r) => {
            let path = &r.path;
            if r.in_token.is_some() {
                quote! { #[allow(unreachable_pub)] pub open(in #path) }
            } else {
                quote! { #[allow(unreachable_pub)] pub open(#path) }
            }
        }
    }
}

/// Specification openness prefix for trait-impl `spec fn` items (which cannot
/// carry a Rust `pub` qualifier): `pub` emits `open`, restricted visibilities
/// emit `open(crate)` / `open(super)` / `open(in ...)`, and private or
/// `pub(self)` items emit `closed` (still transparent inside their defining
/// module).
pub(crate) fn trait_open_spec_vis(vis: &Visibility) -> TokenStream {
    match vis {
        Visibility::Public(_) => quote! { open },
        Visibility::Inherited => quote! { closed },
        Visibility::Restricted(r) if crate::path_is_unraw_ident(&r.path, "self") => {
            quote! { closed }
        }
        Visibility::Restricted(r) => {
            let path = &r.path;
            if r.in_token.is_some() {
                quote! { open(in #path) }
            } else {
                quote! { open(#path) }
            }
        }
    }
}

/// Anonymous trait imports bringing Verus specification operators (`@`, `<`,
/// `<=`, `+`, `-`, `*`, `/`, `%`, `[]`, etc.) into an anonymous `const _: ()`
/// proof block without binding any type, trait, or value names in scope.
pub(crate) fn verus_anon_trait_imports() -> TokenStream {
    quote! {
        use ::verin::__private::vstd::prelude::{
            ArrayAdditionalSpecFns as _, SliceAdditionalSpecFns as _, SpecAdd as _,
            SpecBitAnd as _, SpecBitOr as _, SpecBitXor as _, SpecEuclideanMod as _,
            SpecEuclideanOrRealDiv as _, SpecMul as _, SpecNeg as _, SpecOrd as _, SpecShl as _,
            SpecShr as _, SpecSub as _, View as _,
        };
    }
}

/// Extract the final primitive identifier from `T`, `core::primitive::T`,
/// `std::primitive::T`, `::core::primitive::T`, or `::std::primitive::T`
/// after peeling transparent and parenthesized wrappers.
pub(crate) fn extract_primitive_ident(ty: &Type) -> Option<&Ident> {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let seg = match tp.path.segments.len() {
        1 => &tp.path.segments[0],
        3 if matches!(crate::unraw_ident(&tp.path.segments[0].ident).as_str(), "core" | "std")
            && crate::unraw_ident(&tp.path.segments[1].ident) == "primitive"
            && tp.path.segments[0].arguments.is_empty()
            && tp.path.segments[1].arguments.is_empty() =>
        {
            &tp.path.segments[2]
        }
        _ => return None,
    };
    seg.arguments.is_empty().then_some(&seg.ident)
}

/// Extract the underlying primitive integer name (`"u8"`..`"usize"`, `"i8"`..`"isize"`,
/// excluding `"u128"`) from a `NonZero*` alias (`NonZeroU8`, `core::num::NonZeroI32`,
/// `std::num::NonZeroUsize`, etc.) or generic `NonZero<T>` (`core::num::NonZero<u8>`,
/// etc.) after peeling transparent and parenthesized wrappers.
pub(crate) fn extract_nonzero_primitive(ty: &Type) -> Option<&'static str> {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let seg = match tp.path.segments.len() {
        1 => &tp.path.segments[0],
        3 if matches!(crate::unraw_ident(&tp.path.segments[0].ident).as_str(), "core" | "std")
            && crate::unraw_ident(&tp.path.segments[1].ident) == "num"
            && tp.path.segments[0].arguments.is_empty()
            && tp.path.segments[1].arguments.is_empty() =>
        {
            &tp.path.segments[2]
        }
        _ => return None,
    };
    let seg_name = crate::unraw_ident(&seg.ident);
    if seg_name == "NonZero" {
        let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
            return None;
        };
        if args.args.len() != 1 {
            return None;
        }
        let syn::GenericArgument::Type(inner) = &args.args[0] else {
            return None;
        };
        return match extract_primitive_ident(inner).map(crate::unraw_ident).as_deref() {
            Some("u8") => Some("u8"),
            Some("u16") => Some("u16"),
            Some("u32") => Some("u32"),
            Some("u64") => Some("u64"),
            Some("usize") => Some("usize"),
            Some("i8") => Some("i8"),
            Some("i16") => Some("i16"),
            Some("i32") => Some("i32"),
            Some("i64") => Some("i64"),
            Some("i128") => Some("i128"),
            Some("isize") => Some("isize"),
            _ => None,
        };
    }
    if !seg.arguments.is_empty() {
        return None;
    }
    match seg_name.as_str() {
        "NonZeroU8" => Some("u8"),
        "NonZeroU16" => Some("u16"),
        "NonZeroU32" => Some("u32"),
        "NonZeroU64" => Some("u64"),
        "NonZeroUsize" => Some("usize"),
        "NonZeroI8" => Some("i8"),
        "NonZeroI16" => Some("i16"),
        "NonZeroI32" => Some("i32"),
        "NonZeroI64" => Some("i64"),
        "NonZeroI128" => Some("i128"),
        "NonZeroIsize" => Some("isize"),
        _ => None,
    }
}

/// Returns `true` when `ty` is one of the 12 primitive integer types for which
/// `vstd::laws_cmp::group_laws_cmp` and `vstd::std_specs::btree::group_btree_axioms`
/// provide built-in `key_obeys_cmp_spec`.
#[must_use]
pub fn is_verus_int_key_type(ty: &Type) -> bool {
    extract_primitive_ident(ty).is_some_and(|id| {
        matches!(
            crate::unraw_ident(id).as_str(),
            "i8" | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
        )
    })
}

/// Returns `true` when `ty` is one of the primitive scalar types (`bool`, `char`,
/// and the 12 integer primitives) for which `vstd::laws_eq::group_laws_eq`
/// provides built-in `obeys_concrete_eq` and `obeys_clone_eq`.
#[must_use]
pub fn is_verus_scalar_type(ty: &Type) -> bool {
    if is_verus_int_key_type(ty) {
        return true;
    }
    extract_primitive_ident(ty)
        .is_some_and(|id| matches!(crate::unraw_ident(id).as_str(), "bool" | "char"))
}

/// Returns `true` when `ty` is `String`, `alloc::string::String`,
/// `std::string::String`, `::alloc::string::String`, or `::std::string::String`
/// with no generic arguments or qualified self.
pub(crate) fn is_std_string_type(ty: &Type) -> bool {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return false;
    };
    if tp.qself.is_some() {
        return false;
    }
    let seg = match tp.path.segments.len() {
        1 => &tp.path.segments[0],
        3 if matches!(crate::unraw_ident(&tp.path.segments[0].ident).as_str(), "alloc" | "std")
            && crate::unraw_ident(&tp.path.segments[1].ident) == "string"
            && tp.path.segments[0].arguments.is_empty()
            && tp.path.segments[1].arguments.is_empty() =>
        {
            &tp.path.segments[2]
        }
        _ => return false,
    };
    crate::unraw_ident(&seg.ident) == "String" && seg.arguments.is_empty()
}

/// Returns `true` when `ty` is a Verus-known built-in type (`vstd` supplies
/// `View`, `Clone`, and collection specs without user-provided `external_type_specification`):
/// primitive scalars, `String`, `Vec<E>` (recursive), and `BTreeMap<K, V>` with integer key `K`.
#[must_use]
pub fn is_verus_builtin_type(ty: &Type) -> bool {
    if is_verus_scalar_type(ty) {
        return true;
    }
    if let Some(elem) = crate::domain_collection::extract_vec_elem_type_opt(ty) {
        return is_verus_builtin_type(elem);
    }
    if let Some((k, v)) = crate::domain_collection::extract_map_kv_types_opt(ty) {
        return is_verus_int_key_type(k) && is_verus_builtin_type(v);
    }
    is_std_string_type(ty)
}

/// Build Verus's 3-character `==>` implication token with `Spacing::Joint`
/// (plain `quote! { ==> }` splits into `==` (Alone) + `>`).
pub(crate) fn verus_implies() -> TokenStream {
    [
        TokenTree::Punct(Punct::new('=', Spacing::Joint)),
        TokenTree::Punct(Punct::new('=', Spacing::Joint)),
        TokenTree::Punct(Punct::new('>', Spacing::Alone)),
    ]
    .into_iter()
    .collect()
}

/// Build Verus's 3-character `=~=` extensional equality token with `Spacing::Joint`.
pub(crate) fn verus_ext_eq() -> TokenStream {
    [
        TokenTree::Punct(Punct::new('=', Spacing::Joint)),
        TokenTree::Punct(Punct::new('~', Spacing::Joint)),
        TokenTree::Punct(Punct::new('=', Spacing::Alone)),
    ]
    .into_iter()
    .collect()
}

/// Signedness of a primitive integer carrier for Verus `AtMost` specs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntSignedness {
    Signed,
    Unsigned,
}

fn bounds_expr(
    owner: &Ident,
    constraint: &NumericConstraint,
    signedness: IntSignedness,
    expr: &TokenStream,
) -> TokenStream {
    match constraint {
        NumericConstraint::Within { min, max } => {
            let min_e = min.verus_int_expr(owner);
            let max_e = max.verus_int_expr(owner);
            quote! {
                #min_e <= (#expr as ::verin::__private::vstd::prelude::int)
                    && (#expr as ::verin::__private::vstd::prelude::int) <= #max_e
            }
        }
        NumericConstraint::AtLeast(min) => {
            let min_e = min.verus_int_expr(owner);
            quote! {
                #min_e <= (#expr as ::verin::__private::vstd::prelude::int)
            }
        }
        NumericConstraint::AtMost(max) => {
            let max_e = max.verus_int_expr(owner);
            match signedness {
                IntSignedness::Unsigned => quote! {
                    0 <= (#expr as ::verin::__private::vstd::prelude::int)
                        && (#expr as ::verin::__private::vstd::prelude::int) <= #max_e
                },
                IntSignedness::Signed => quote! {
                    (#expr as ::verin::__private::vstd::prelude::int) <= #max_e
                },
            }
        }
        NumericConstraint::IndexBelow(n) => {
            let n_e = n.verus_usize_expr(owner);
            quote! {
                0 <= (#expr as ::verin::__private::vstd::prelude::int)
                    && (#expr as ::verin::__private::vstd::prelude::int)
                        < (#n_e as ::verin::__private::vstd::prelude::int)
            }
        }
    }
}

fn const_value_gate_stmt(
    owner: &Ident,
    ctor: &TokenStream,
    constraint: &NumericConstraint,
    const_param: &Ident,
    ident: &Ident,
) -> TokenStream {
    let (min, max) = match constraint {
        NumericConstraint::Within { min, max } => {
            (min.verus_const_i128_arg(owner), max.verus_const_i128_arg(owner))
        }
        NumericConstraint::AtLeast(lo) => {
            let i128_max = i128::MAX;
            (lo.verus_const_i128_arg(owner), quote!(#i128_max))
        }
        NumericConstraint::AtMost(hi) => {
            let i128_min = i128::MIN;
            (quote!(#i128_min), hi.verus_const_i128_arg(owner))
        }
        NumericConstraint::IndexBelow(n) => {
            let zero = 0_i128;
            let hi = match n {
                UsizeBound::Lit(v) => {
                    let m = i128::from(*v - 1);
                    quote!(#m)
                }
                UsizeBound::Const(_) => {
                    let resolved = n.verus_usize_expr(owner);
                    quote!({ (#resolved as ::core::primitive::i128) - 1 })
                }
            };
            (quote!(#zero), hi)
        }
    };
    quote! {
        ::verin::__private::force_gate::<::verin::__private::const_value_gate::#ident<
            { #const_param }, #min, #max
        >>();
        ::verin::__private::force_gate::<::verin::__private::const_value_gate::#ident<
            { #const_param }, { #ctor::MIN }, { #ctor::MAX }, { #ctor::ALLOWS_ZERO }
        >>();
    }
}

pub(crate) fn widen_target_fn_name(target: &Type) -> Option<Ident> {
    if let Type::Path(tp) = crate::peel_type_wrappers(target) {
        tp.path.segments.last().map(|seg| {
            format_ident!("widen_to_{}", pascal_to_snake(&crate::unraw_ident(&seg.ident)))
        })
    } else {
        None
    }
}

/// Plan unambiguous `widen_to_<snake>` helper names across a multi-target
/// `widens_to(...)` list, returning `None` for any slot whose derived name
/// collides with another target so `From` and generic `widen()` still compile.
pub(crate) fn plan_widen_helper_names(targets: &[Type]) -> Vec<Option<Ident>> {
    let raw: Vec<Option<Ident>> = targets.iter().map(widen_target_fn_name).collect();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for name in raw.iter().flatten() {
        *counts.entry(name.to_string()).or_insert(0) += 1;
    }
    raw.into_iter()
        .map(|opt| opt.filter(|name| counts.get(&name.to_string()).copied() == Some(1)))
        .collect()
}

pub(crate) fn pascal_to_snake(name: &str) -> String {
    let mut out = String::new();
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Emit an isolated `#[verifier::external_type_specification]` wrapper for
/// `target` inside its own anonymous `const _: ()` block so the helper struct
/// name and its tuple constructor cannot shadow caller types, trait bounds,
/// widening targets, or domain bound constants.
fn emit_ex_type_spec(target: &Ident) -> TokenStream {
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(target));
    let ex_name = crate::fresh_hygienic_ident("__VerinExErr", &reserved);
    quote! {
        const _: () = {
            ::verin::__private::verus! {
                #[verifier::external_type_specification]
                #[doc(hidden)]
                pub struct #ex_name(#target);
            }
        };
    }
}

/// Emit an isolated opaque `#[verifier::external_type_specification]` +
/// `#[verifier::external_body]` bridge for a plain-Rust fallback domain or
/// model struct so enclosing Verus models and proofs can store, pass, and
/// clone values of `target` without Verus rejecting it as an ignored type.
pub(crate) fn emit_opaque_ex_type_spec(
    target: &Ident,
    generics: Option<&syn::Generics>,
    where_clause: Option<&TokenStream>,
    allow_dep: &TokenStream,
) -> TokenStream {
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(target));
    if let Some(wc) = where_clause {
        collect_token_idents(wc.clone(), &mut reserved);
    }
    let mut reject_recursive_attrs = Vec::new();
    let (self_alias_def, target_ref, lt, params, gt, ty_generics) = if let Some(g) = generics {
        crate::collect_generics_idents(g, &mut reserved);
        for tp in g.type_params() {
            let ident = &tp.ident;
            reject_recursive_attrs.push(quote! { #[verifier::reject_recursive_types(#ident)] });
        }
        let (alias_def, target_ident) = crate::emit_generic_self_alias(target, g, &reserved);
        reserved.insert(crate::unraw_ident(&target_ident));
        let (_, ty_g, _) = g.split_for_impl();
        (alias_def, target_ident, &g.lt_token, Some(&g.params), &g.gt_token, quote!(#ty_g))
    } else {
        (TokenStream::new(), target.clone(), &None, None, &None, TokenStream::new())
    };
    let ex_name = crate::fresh_hygienic_ident("__VerinExOpaque", &reserved);
    quote! {
        ::verin::__verin_if_verus! {
            #allow_dep
            const _: () = {
                #self_alias_def
                ::verin::__private::verus! {
                    #[verifier::external_type_specification]
                    #[verifier::external_body]
                    #(#reject_recursive_attrs)*
                    #[doc(hidden)]
                    pub struct #ex_name #lt #params #gt (#target_ref #ty_generics) #where_clause;
                }
            };
        }
    }
}

/// Emit `Clone` for a `Copy` error enum that [`emit_ex_type_spec`] bridges.
///
/// Verus ignores derives outside `verus!`, so a derived `Clone` gives callers
/// no postcondition on the cloned value. Plain Rust receives `*self`, and Verus
/// verifies the same body against `ensures out == *self`.
pub(crate) fn emit_error_clone(target: &Ident) -> TokenStream {
    let reserved = std::collections::BTreeSet::from([crate::unraw_ident(target)]);
    let out_var = crate::fresh_hygienic_ident("__verin_out", &reserved);
    let masks = crate::emit_local_masks(&[&out_var]);
    quote! {
        ::verin::__verin_if_not_verus! {
            #[automatically_derived]
            impl ::core::clone::Clone for #target {
                #[inline]
                fn clone(&self) -> Self {
                    *self
                }
            }
        }
        ::verin::__verin_if_verus! {
            const _: () = {
                #masks

                ::verin::__private::verus! {
                    impl ::core::clone::Clone for #target {
                        #[inline]
                        fn clone(&self) -> (#out_var: Self)
                            ensures
                                #out_var == *self,
                        {
                            *self
                        }
                    }
                }
            };
        }
    }
}

/// Return the `Clone` derive token and replacement impl for an error enum.
///
/// When `bridged` is `true`, `Clone` is omitted from `#[derive(...)]` and
/// provided via [`emit_error_clone`] so Verus sees the verified postcondition.
pub(crate) fn error_clone(target: &Ident, bridged: bool) -> (TokenStream, TokenStream) {
    if bridged {
        (TokenStream::new(), emit_error_clone(target))
    } else {
        (quote!(::core::clone::Clone,), TokenStream::new())
    }
}

/// Generate parameter bindings for Verus contracts where multiple locals live
/// side by side. When caller tokens include a macro call, switch prefix so
/// generated names differ from plain expansions while retaining local masks.
fn bindings(hidden: bool, reserved: &std::collections::BTreeSet<String>) -> impl Fn(&str) -> Ident {
    let prefix = if hidden { "__verin_domain" } else { "__verin" };
    move |name| crate::fresh_hygienic_ident(&format!("{prefix}_{name}"), reserved)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_numeric_verus(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    pred_ty: &TokenStream,
    err_name: &Ident,
    constraint: &NumericConstraint,
    signedness: IntSignedness,
    prim_ident: &Ident,
    widens_to: &[Type],
) -> TokenStream {
    let imp = verus_implies();
    let anon_traits = verus_anon_trait_imports();
    let ctor = quote!(::verin::__private::ConstCtor::<#inner_ty>);
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(err_name));
    collect_token_idents(quote!(#inner_ty #pred_ty), &mut reserved);
    for target in widens_to {
        collect_token_idents(quote!(#target), &mut reserved);
    }
    match constraint {
        NumericConstraint::Within { min, max } => {
            min.collect_idents(&mut reserved);
            max.collect_idents(&mut reserved);
        }
        NumericConstraint::AtLeast(bound) | NumericConstraint::AtMost(bound) => {
            bound.collect_idents(&mut reserved);
        }
        NumericConstraint::IndexBelow(bound) => {
            bound.collect_idents(&mut reserved);
        }
    }
    let hidden = crate::model::has_macro_call(quote!(#inner_ty #pred_ty));
    let binding = bindings(hidden, &reserved);
    let const_param = crate::fresh_hygienic_ident("__VERIN_VALUE", &reserved);
    let raw_var = binding("raw");
    let refined_var = binding("refined");
    let val_var = binding("val");
    let out_var = binding("out");
    let res_var = binding("res");
    let arr_var = binding("array");
    let delta_var = binding("rhs");
    let idx_var = binding("idx");
    let elem_ty_param = crate::fresh_hygienic_ident("__VerinElem", &reserved);
    let eq_var = eq_param(&reserved);
    let verus_masks = crate::emit_local_masks(&[
        &raw_var,
        &refined_var,
        &val_var,
        &out_var,
        &res_var,
        &arr_var,
        &delta_var,
        &idx_var,
        &eq_var,
    ]);

    let spec_inner_val = quote! { self.0.spec_inner()@ };
    let spec_refined_val = quote! { #refined_var.spec_inner()@ };
    let spec_raw_val = quote! { #raw_var@ };
    let spec_ref_out_val = quote! { (*#out_var)@ };
    let spec_val_out_val = quote! { #out_var@ };
    let nonzero_broadcast = quote! {
        broadcast use ::verin::__private::vstd::std_specs::nonzero::axiom_nonzero_is_not_zero;
    };
    let carrier_bounds = |value: &TokenStream| {
        let bounds = bounds_expr(name, constraint, signedness, value);
        quote! { (#bounds) && (#ctor::accepts(0) || (#value as ::verin::__private::vstd::prelude::int) != 0) }
    };
    let inv_on_inner = carrier_bounds(&spec_inner_val);
    let inv_on_refined = carrier_bounds(&spec_refined_val);
    let bounds_on_raw = carrier_bounds(&spec_raw_val);
    let bounds_on_n = bounds_expr(name, constraint, signedness, &quote! { #const_param });
    let bounds_on_ref_out = carrier_bounds(&spec_ref_out_val);
    let bounds_on_val_out = carrier_bounds(&spec_val_out_val);

    // State the exact rejected value and violated bound for each error variant.
    let rejects = |variant: &str, misses: TokenStream| {
        let variant = Ident::new(variant, proc_macro2::Span::mixed_site());
        quote! {
            #out_var matches ::core::result::Result::Err(#err_name::#variant { value: #val_var }) #imp (
                #val_var == #raw_var
                && (#spec_raw_val as ::verin::__private::vstd::prelude::int) #misses
            ),
        }
    };
    let below = |min: &crate::bounds::IntBound| {
        let min = min.verus_int_expr(name);
        rejects("BelowMin", quote!(< #min))
    };
    let above = |max: &crate::bounds::IntBound| {
        let max = max.verus_int_expr(name);
        rejects("AboveMax", quote!(> #max))
    };
    let rejected = match constraint {
        NumericConstraint::Within { min, max } => {
            let (below, above) = (below(min), above(max));
            quote!(#below #above)
        }
        NumericConstraint::AtLeast(min) => below(min),
        NumericConstraint::AtMost(max) => above(max),
        NumericConstraint::IndexBelow(n) => {
            let n = n.verus_usize_expr(name);
            rejects("OutOfRange", quote!(>= (#n as ::verin::__private::vstd::prelude::int)))
        }
    };

    let try_new_map = match constraint {
        NumericConstraint::Within { min, max } => {
            let v_min_arg = min.verus_const_i128_arg(name);
            let v_max_arg = max.verus_const_i128_arg(name);
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::Within<#v_min_arg, #v_max_arg>>::const_try_new(#raw_var) {
                    ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                    ::core::result::Result::Err(::verin::RangeError::BelowMin { value: #val_var }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                    }
                    ::core::result::Result::Err(::verin::RangeError::AboveMax { value: #val_var }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                    }
                }
            }
        }
        NumericConstraint::AtLeast(min) => {
            let v_min_arg = min.verus_const_i128_arg(name);
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::AtLeast<#v_min_arg>>::const_try_new(#raw_var) {
                    ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                    ::core::result::Result::Err(::verin::BelowMin { value: #val_var }) => {
                        ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                    }
                }
            }
        }
        NumericConstraint::AtMost(max) => {
            let v_max_arg = max.verus_const_i128_arg(name);
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::AtMost<#v_max_arg>>::const_try_new(#raw_var) {
                    ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                    ::core::result::Result::Err(::verin::AboveMax { value: #val_var }) => {
                        ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                    }
                }
            }
        }
        NumericConstraint::IndexBelow(bound) => {
            let v_n = bound.verus_const_usize_arg(name);
            quote! {
                match ::verin::Refined::<#inner_ty, ::verin::IndexBelow<#v_n>>::const_try_new(#raw_var) {
                    ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                    ::core::result::Result::Err(::verin::IndexOutOfRange { value: #val_var }) => {
                        ::core::result::Result::Err(#err_name::OutOfRange { value: #val_var })
                    }
                }
            }
        }
    };

    let verus_widen = match widens_to {
        [] => quote! {},
        [single] => {
            quote! {
                /// Verified zero-cost widening into the declared target domain type.
                #[inline]
                #[must_use]
                #vis fn widen(self) -> (#out_var: #single)
                    ensures
                        #out_var@ == self@,
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(&self);
                    }
                    <#single>::__verin_from_refined(::verin::Refined::weaken(self.0))
                }
            }
        }
        many => {
            let mut methods = Vec::new();
            for (target, fn_name) in many.iter().zip(plan_widen_helper_names(many)) {
                if let Some(fn_name) = fn_name {
                    methods.push(quote! {
                        /// Verified zero-cost widening into a declared target domain type.
                        #[inline]
                        #[must_use]
                        #vis fn #fn_name(self) -> (#out_var: #target)
                            ensures
                                #out_var@ == self@,
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            <#target>::__verin_from_refined(::verin::Refined::weaken(self.0))
                        }
                    });
                }
            }
            quote! { #(#methods)* }
        }
    };

    let extra_verus_methods = match constraint {
        NumericConstraint::IndexBelow(bound) => {
            let n = bound.verus_const_usize_arg(name);
            let n_expr = bound.verus_usize_expr(name);
            quote! {
                /// Verified panic-free shared indexing into `[T; N]`.
                #[inline]
                #[must_use]
                #vis const fn get_from<'a, #elem_ty_param>(&self, #arr_var: &'a [#elem_ty_param; #n]) -> (#out_var: &'a #elem_ty_param)
                    ensures
                        0 <= self@ && self@ < (#n_expr as ::verin::__private::vstd::prelude::int),
                        *#out_var == #arr_var[self@],
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    ::verin::Refined::get_from(&self.0, #arr_var)
                }

                /// Verified panic-free in-place element update in `[T; N]`.
                #[inline]
                #vis fn set_in<#elem_ty_param>(&self, #arr_var: &mut [#elem_ty_param; #n], #val_var: #elem_ty_param)
                    ensures
                        0 <= self@ && self@ < (#n_expr as ::verin::__private::vstd::prelude::int),
                        final(#arr_var)@ == ::verin::__private::vstd::prelude::old(#arr_var)@.update(self@, #val_var),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    ::verin::Refined::set_in(&self.0, #arr_var, #val_var);
                }

                /// Verified checked addition preserving `0..N`.
                #[inline]
                #[must_use]
                #vis const fn checked_add(&self, #delta_var: ::core::primitive::usize) -> (#out_var: ::core::option::Option<Self>)
                    ensures
                        #out_var matches ::core::option::Option::Some(#res_var) #imp (
                            #res_var@ == self@ + (#delta_var as ::verin::__private::vstd::prelude::int)
                            && 0 <= #res_var@
                            && #res_var@ < (#n_expr as ::verin::__private::vstd::prelude::int)
                        ),
                        #out_var matches ::core::option::Option::None #imp (
                            self@ + (#delta_var as ::verin::__private::vstd::prelude::int)
                                >= (#n_expr as ::verin::__private::vstd::prelude::int)
                        ),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    match ::verin::Refined::checked_add(self.0, #delta_var) {
                        ::core::option::Option::Some(#idx_var) => ::core::option::Option::Some(Self(#idx_var)),
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                }

                /// Verified checked subtraction preserving `0..N`.
                #[inline]
                #[must_use]
                #vis const fn checked_sub(&self, #delta_var: ::core::primitive::usize) -> (#out_var: ::core::option::Option<Self>)
                    ensures
                        #out_var matches ::core::option::Option::Some(#res_var) #imp (
                            #res_var@ == self@ - (#delta_var as ::verin::__private::vstd::prelude::int)
                            && 0 <= #res_var@
                            && #res_var@ < (#n_expr as ::verin::__private::vstd::prelude::int)
                        ),
                        #out_var matches ::core::option::Option::None #imp (
                            self@ < (#delta_var as ::verin::__private::vstd::prelude::int)
                        ),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    match ::verin::Refined::checked_sub(self.0, #delta_var) {
                        ::core::option::Option::Some(#idx_var) => ::core::option::Option::Some(Self(#idx_var)),
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                }
            }
        }
        NumericConstraint::Within { .. }
        | NumericConstraint::AtLeast(_)
        | NumericConstraint::AtMost(_) => quote! {},
    };

    let (verus_attrs, emit_verified_clone, clone_witness) = strip_non_copy_clone_derive(attrs);
    let allow_dep = crate::deprecated_allow_attr(crate::has_deprecated_attr(attrs));
    let extra_plain_verus_companion = if let NumericConstraint::IndexBelow(bound) = constraint {
        let n = bound.const_usize_arg(name);
        let companion_masks = crate::emit_local_masks(&[&arr_var]);
        quote! {
            #allow_dep
            const _: () = {
                #companion_masks

                impl #name {
                    /// Panic-free mutable indexing into `[T; N]` (dual-mode parity with plain Rust).
                    #[inline]
                    #[must_use]
                    #vis const fn get_mut_from<'a, #elem_ty_param>(&self, #arr_var: &'a mut [#elem_ty_param; #n]) -> &'a mut #elem_ty_param {
                        ::verin::Refined::get_mut_from(&self.0, #arr_var)
                    }
                }
            };
        }
    } else {
        quote! {}
    };

    let verified_clone_impl = if emit_verified_clone {
        quote! {
            impl ::core::clone::Clone for #name {
                #[inline]
                fn clone(&self) -> (#out_var: Self)
                    ensures
                        #out_var@ == self@,
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    Self(self.0)
                }
            }
        }
    } else {
        quote! {}
    };

    let const_gate_stmt = const_value_gate_stmt(name, &ctor, constraint, &const_param, prim_ident);
    let const_new_method = quote! {
        /// Compile-time checked constant representable by the carrier and in bounds.
        ///
        /// Out-of-range constants fail with a post-monomorphization error
        /// during `cargo build` or `cargo test` when the call is instantiated;
        /// `cargo check`, Clippy, rust-analyzer, and unreachable dead private
        /// code do not evaluate the const check.
        #[inline]
        #[must_use]
        #vis const fn const_new<const #const_param: ::core::primitive::#prim_ident>() -> (#out_var: Self)
            requires
                #ctor::accepts(#const_param as ::verin::__private::vstd::prelude::int),
                #bounds_on_n,
            ensures
                #out_var@ == (#const_param as ::verin::__private::vstd::prelude::int),
                #bounds_on_n,
        {
            #const_gate_stmt
            match #ctor::try_from_i128(#const_param as ::core::primitive::i128) {
                ::core::option::Option::Some(#raw_var) => match Self::try_new(#raw_var) {
                    ::core::result::Result::Ok(#refined_var) => #refined_var,
                    ::core::result::Result::Err(_) => {
                        proof { assert(false); }
                        loop invariant false, decreases 0int, {}
                    }
                },
                ::core::option::Option::None => {
                    proof { assert(false); }
                    loop invariant false, decreases 0int, {}
                }
            }
        }
    };
    let ex_err_spec = emit_ex_type_spec(err_name);
    let eq_spec =
        emit_eq_spec(vis, name, attrs, &quote!(true), &eq_var, &quote!(self@ == #eq_var@));

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #allow_dep
                #(#verus_attrs)*
                #[repr(transparent)]
                #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);
            }

            #ex_err_spec

            #allow_dep
            const _: () = {
                #anon_traits
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    #verified_clone_impl

                    #eq_spec

                    impl ::verin::__private::vstd::view::View for #name {
                        type V = ::verin::__private::vstd::prelude::int;

                        closed spec fn view(&self) -> ::verin::__private::vstd::prelude::int {
                            #spec_inner_val as ::verin::__private::vstd::prelude::int
                        }
                    }

                    #[allow(clippy::same_name_method)]
                    impl #name {
                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> ::core::primitive::bool {
                            #inv_on_inner
                        }

                        /// Internal Z3-checked constructor for zero-cost `widens_to`.
                        #[doc(hidden)]
                        #[inline]
                        #vis fn __verin_from_refined(
                            #refined_var: ::verin::Refined<#inner_ty, #pred_ty>,
                        ) -> (#out_var: Self)
                            requires
                                #inv_on_refined,
                            ensures
                                #out_var@ == (#spec_refined_val as ::verin::__private::vstd::prelude::int),
                        {
                            #nonzero_broadcast
                            Self(#refined_var)
                        }

                        /// Validate `raw` against the domain invariant and construct `Self`.
                        #[inline]
                        #vis const fn try_new(#raw_var: #inner_ty) -> (#out_var: ::core::result::Result<Self, #err_name>)
                            ensures
                                #out_var matches ::core::result::Result::Ok(#res_var) #imp (
                                    #res_var@ == (#spec_raw_val as ::verin::__private::vstd::prelude::int)
                                    && (#bounds_on_raw)
                                ),
                                #out_var matches ::core::result::Result::Err(_) #imp !(#bounds_on_raw),
                                #rejected
                        {
                            #nonzero_broadcast
                            #try_new_map
                        }

                        #const_new_method

                        /// Zero-cost shared borrow of the underlying value, exposing
                        /// the carried `#[verifier::type_invariant]` bounds to Z3.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> (#out_var: &#inner_ty)
                            ensures
                                (#spec_ref_out_val as ::verin::__private::vstd::prelude::int) == self@,
                                #bounds_on_ref_out,
                        {
                            proof {
                                #nonzero_broadcast
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying carrier.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> (#out_var: #inner_ty)
                            ensures
                                (#spec_val_out_val as ::verin::__private::vstd::prelude::int) == self@,
                                #bounds_on_val_out,
                        {
                            proof {
                                #nonzero_broadcast
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            ::verin::Refined::into_inner(self.0)
                        }

                        #verus_widen
                        #extra_verus_methods
                    }
                }
            };

            #extra_plain_verus_companion
        }
    }
}

pub(crate) fn is_canonical_std_derive(path: &syn::Path, module: &str, trait_name: &str) -> bool {
    let segs: Vec<String> = path.segments.iter().map(|s| crate::unraw_ident(&s.ident)).collect();
    match segs.as_slice() {
        [only] if path.leading_colon.is_none() => only == trait_name,
        [root, mid, leaf]
            if matches!(root.as_str(), "core" | "std") && mid == module && leaf == trait_name =>
        {
            true
        }
        [root, prelude, edition, leaf]
            if matches!(root.as_str(), "core" | "std")
                && prelude == "prelude"
                && matches!(
                    edition.as_str(),
                    "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024"
                )
                && leaf == trait_name =>
        {
            true
        }
        _ => false,
    }
}

fn is_absolute_std_derive(path: &syn::Path, module: &str, trait_name: &str) -> bool {
    path.leading_colon.is_some() && is_canonical_std_derive(path, module, trait_name)
}

/// Built-in attributes that a struct can carry before a derive. Rust rejects
/// any import or macro in scope that collides with one of these names.
const BUILTIN_STRUCT_ATTRS: [&str; 10] = [
    "allow",
    "deny",
    "deprecated",
    "doc",
    "expect",
    "forbid",
    "must_use",
    "non_exhaustive",
    "repr",
    "warn",
];

/// Emit compile-time witnesses ensuring an attribute standing at or before a
/// stripped `Clone` derive cannot alter or omit that derive in plain Rust.
///
/// Rust rejects a name when a glob import and an outer scope bind different
/// macros:
/// - For a `derive` attribute, import the caller's `derive` and `Clone` paths
///   beside the standard macros under the same local names.
/// - For any other single-segment attribute (e.g., `serde` helper attributes),
///   import the standard `derive` under that name so any macro with that name
///   fails to compile.
/// - For a multi-segment path, place it on a struct field where attribute
///   macros are disallowed, permitting only registered tool attributes.
///
/// Mixed-site spans ensure relative `use` paths resolve in the current scope
/// across Rust editions (including 2015).
fn emit_attr_witness(meta: &syn::Meta) -> TokenStream {
    let site = proc_macro2::Span::mixed_site();
    let path = meta.path();
    let first = &path.segments[0].ident;
    let first_name = crate::unraw_ident(first);
    match crate::parse_util::classify_builtin_attr(path) {
        crate::parse_util::BuiltinAttr::Derive => {
            let derive = current_edition_path(path);
            let mut clones = derive_paths(meta).unwrap_or_default();
            clones.retain(|path| is_canonical_std_derive(path, "clone", "Clone"));
            if clones.is_empty() {
                clones.push(syn::parse_quote_spanned!(site=> ::core::clone::Clone));
            }
            let clones = clones.iter().map(current_edition_path);
            quote_spanned! {site=>
                #(const _: () = {
                    use #derive as __verin_attr;
                    use #clones as __VerinClone;
                    #[__verin_attr(__VerinClone)]
                    struct __VerinCallerClone;
                    const _: () = {
                        mod __verin_std {
                            pub(crate) use ::core::clone::Clone as __VerinClone;
                            pub(crate) use ::core::prelude::v1::derive as __verin_attr;
                        }
                        use __verin_std::*;
                        #[__verin_attr(__VerinClone)]
                        struct __VerinCloneWitness;
                    };
                };)*
            }
        }
        _ if path.get_ident().is_some() => {
            if BUILTIN_STRUCT_ATTRS.contains(&first_name.as_str()) {
                return TokenStream::new();
            }
            quote_spanned! {site=>
                const _: () = {
                    mod __verin_std {
                        pub(crate) use ::core::prelude::v1::derive as #first;
                    }
                    use __verin_std::*;
                    #[#first(::core::clone::Clone)]
                    struct __VerinHelperWitness;
                };
            }
        }
        _ => quote_spanned! {site=>
            const _: () = {
                struct __VerinToolWitness {
                    #[#path]
                    __verin_field: (),
                }
            };
        },
    }
}

/// Anchor a relative path's leading segment in the current edition scope.
fn current_edition_path(path: &syn::Path) -> syn::Path {
    let mut path = path.clone();
    if path.leading_colon.is_none() {
        let first = &mut path.segments[0].ident;
        first.set_span(proc_macro2::Span::mixed_site().located_at(first.span()));
    }
    path
}

fn derive_paths(meta: &syn::Meta) -> Option<Vec<syn::Path>> {
    if crate::parse_util::classify_builtin_attr(meta.path())
        != crate::parse_util::BuiltinAttr::Derive
    {
        return None;
    }
    meta.require_list()
        .and_then(|list| {
            list.parse_args_with(
                syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
            )
        })
        .ok()
        .map(|paths| paths.into_iter().collect())
}

/// Hygienic RHS parameter name for [`emit_eq_spec`].
pub(crate) fn eq_param(reserved: &std::collections::BTreeSet<String>) -> Ident {
    crate::fresh_hygienic_ident("__verin_other", reserved)
}

/// Emit `vstd::std_specs::cmp::PartialEqSpecImpl` when `attrs` derives `PartialEq`
/// via a canonical standard path so Verus proves derived `==` against `equal`.
pub(crate) fn emit_eq_spec(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    obeys: &TokenStream,
    other: &Ident,
    equal: &TokenStream,
) -> TokenStream {
    let derived = attrs
        .iter()
        .filter_map(|attr| derive_paths(&attr.meta))
        .flatten()
        .any(|path| is_canonical_std_derive(&path, "cmp", "PartialEq"));
    if !derived {
        return TokenStream::new();
    }
    let spec_vis = trait_open_spec_vis(vis);
    quote! {
        impl ::verin::__private::vstd::std_specs::cmp::PartialEqSpecImpl for #name {
            #spec_vis spec fn obeys_eq_spec() -> ::core::primitive::bool {
                #obeys
            }

            #spec_vis spec fn eq_spec(&self, #other: &Self) -> ::core::primitive::bool {
                #equal
            }
        }
    }
}

/// Whether `ty` is an unqualified primitive/`String` (or `Option`/`Vec` thereof)
/// that carries a `vstd` `PartialEqSpec` specification.
fn has_std_eq_spec(ty: &Type) -> bool {
    let Type::Path(syn::TypePath { qself: None, path, .. }) = crate::peel_type_wrappers(ty) else {
        return false;
    };
    if path.leading_colon.is_some() {
        return false;
    }
    let Some(segment) = path.segments.first().filter(|_| path.segments.len() == 1) else {
        return false;
    };
    if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
        matches!(crate::unraw_ident(&segment.ident).as_str(), "Option" | "Vec")
            && args
                .args
                .iter()
                .all(|arg| matches!(arg, syn::GenericArgument::Type(ty) if has_std_eq_spec(ty)))
    } else {
        matches!(
            crate::unraw_ident(&segment.ident).as_str(),
            "u8" | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "bool"
                | "char"
                | "String"
        )
    }
}

/// Emit `PartialEqSpecImpl` for a model when every field uses a `vstd`-specified
/// standard type spelling.
fn emit_model_eq_spec(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    field_tys: &[Type],
    spec_getters: &[Ident],
    other: &Ident,
) -> TokenStream {
    if !field_tys.iter().all(has_std_eq_spec) {
        return TokenStream::new();
    }
    let spec = quote!(::verin::__private::vstd::std_specs::cmp::PartialEqSpec);
    emit_eq_spec(
        vis,
        name,
        attrs,
        &quote!(#(<#field_tys as #spec>::obeys_eq_spec() &&)* true),
        other,
        &quote!(#(#spec::eq_spec(&self.#spec_getters(), &#other.#spec_getters()) &&)* true),
    )
}

/// For Verus structs with `#[verifier::type_invariant]` that derive `Clone`
/// without an absolute `::core::marker::Copy` / `::std::marker::Copy`, strip
/// `Clone` from `#[derive(...)]` so Verus emitters can emit a Z3-verified
/// `Clone` implementation invoking `use_type_invariant(self)`. The returned
/// witness checks every attribute up to the last stripped derive so caller
/// macros cannot drop or hijack `Clone` in plain Rust.
fn strip_non_copy_clone_derive(attrs: &[Attribute]) -> (Vec<Attribute>, bool, TokenStream) {
    let mut has_absolute_copy = false;
    let mut checked = 0;
    for (index, attr) in attrs.iter().enumerate() {
        if let Some(paths) = derive_paths(&attr.meta) {
            for path in paths {
                if is_absolute_std_derive(&path, "marker", "Copy") {
                    has_absolute_copy = true;
                } else if is_canonical_std_derive(&path, "clone", "Clone") {
                    checked = index + 1;
                }
            }
        }
    }
    if has_absolute_copy || checked == 0 {
        return (attrs.to_vec(), false, TokenStream::new());
    }

    let mut out = Vec::with_capacity(attrs.len());
    for attr in attrs {
        if let Some(mut paths) = derive_paths(&attr.meta) {
            paths.retain(|path| !is_canonical_std_derive(path, "clone", "Clone"));
            if !paths.is_empty() {
                let derive_path = attr.path();
                out.push(syn::parse_quote!(#[#derive_path(#(#paths),*)]));
            }
        } else {
            out.push(attr.clone());
        }
    }
    let witness = attrs[..checked].iter().map(|attr| emit_attr_witness(&attr.meta)).collect();
    (out, true, witness)
}

/// Emit a Verus-verified clone expression for a model field place.
///
/// Verus does not support calling `Clone::clone` directly on tuple types
/// (`"Verus does not currently support this built-in instance: Misc"`), so
/// tuple fields (including nested tuples and `()`) are cloned elementwise.
fn emit_field_clone_expr(ty: &Type, place: &TokenStream) -> TokenStream {
    if let Type::Tuple(tuple) = crate::peel_type_wrappers(ty) {
        let elems = tuple.elems.iter().enumerate().map(|(idx, elem_ty)| {
            let idx = syn::Index::from(idx);
            let elem_place = quote!(#place.#idx);
            emit_field_clone_expr(elem_ty, &elem_place)
        });
        quote! { (#(#elems,)*) }
    } else {
        quote! { ::core::clone::Clone::clone(&#place) }
    }
}

/// Emit Verus `ensures` clauses for cloning a model field, decomposing
/// non-empty tuples elementwise so opaque non-`obeys_clone_eq` elements
/// inside tuples also verify.
fn push_field_clone_ensures(
    ty: &Type,
    lhs: &TokenStream,
    rhs: &TokenStream,
    out: &mut Vec<TokenStream>,
) {
    if let Type::Tuple(tuple) = crate::peel_type_wrappers(ty)
        && !tuple.elems.is_empty()
    {
        for (idx, elem_ty) in tuple.elems.iter().enumerate() {
            let idx = syn::Index::from(idx);
            let elem_lhs = quote!(#lhs.#idx);
            let elem_rhs = quote!(#rhs.#idx);
            push_field_clone_ensures(elem_ty, &elem_lhs, &elem_rhs, out);
        }
    } else {
        out.push(quote! { ::verin::__private::vstd::pervasive::cloned(#lhs, #rhs) });
    }
}

/// Build the per-field clone expressions and `ensures` clauses for a model's
/// verified `Clone` impl.
fn model_clone_clauses(
    field_idents: &[Ident],
    field_tys: &[Type],
    spec_getters: &[Ident],
    out_ident: &Ident,
) -> (Vec<TokenStream>, Vec<TokenStream>) {
    let mut ensures = Vec::new();
    let mut fields = Vec::with_capacity(field_idents.len());
    for ((ident, ty), getter) in field_idents.iter().zip(field_tys).zip(spec_getters) {
        let lhs = quote!(self.#getter());
        let rhs = quote!(#out_ident.#getter());
        push_field_clone_ensures(ty, &lhs, &rhs, &mut ensures);
        let place = quote!(self.#ident);
        let expr = emit_field_clone_expr(ty, &place);
        fields.push(quote!(#ident: #expr));
    }
    (ensures, fields)
}

/// Build the HRTB `VerusCloneEq` trait bound and proof lemma call for `ty`.
///
/// Proc macros only observe token spellings, so a type alias named like a
/// primitive (e.g. `type u64 = (u8, u8)`) may hide a non-primitive type.
/// Bounding `for<'__verin_a> #ty: VerusCloneEq` delegates the decision to the
/// compiler while the unused higher-ranked lifetime defers failure from the
/// impl declaration to any call site that invokes `clone()`.
fn clone_eq_law(ty: &Type) -> (TokenStream, TokenStream) {
    let law = quote!(::verin::__private::__verus_internal::VerusCloneEq);
    let lifetime = syn::Lifetime::new("'__verin_a", proc_macro2::Span::mixed_site());
    (quote!(for<#lifetime> #ty: #law), quote!(<#ty as #law>::lemma_clone_eq();))
}

/// Build the HRTB `VerusDistinctEq` bound for `ty` on distinct `Vec`
/// `try_new` and `try_push` methods.
///
/// Plain `Distinct` deduplicates via `Ord` (`BTreeSet`), whereas Verus proves
/// structural `==` distinctness. Deferring the sealed `VerusDistinctEq` bound
/// via a higher-ranked lifetime rejects shadowed scalar aliases (such as
/// `type u8 = Custom;`) at any Verus `try_new` or `try_push` call site without
/// rejecting unrelated declarations.
fn distinct_eq_where(ty: &Type) -> TokenStream {
    let law = quote!(::verin::__private::__verus_internal::VerusDistinctEq);
    let lifetime = syn::Lifetime::new("'__verin_a", proc_macro2::Span::mixed_site());
    quote!(where for<#lifetime> #ty: #law)
}

/// Verified check pair `(variant, exec_fn, spec_fn)` for `#[verin::model]`.
pub struct ModelVerusCheck<'a> {
    pub variant: &'a Ident,
    pub exec_expr: &'a TokenStream,
    pub spec_expr: &'a TokenStream,
}

/// Verified field-level predicate specification for `#[verin::model]`.
pub struct ModelVerusField {
    pub variant: Ident,
    pub spec_on_self: TokenStream,
    pub spec_on_getter: TokenStream,
    pub spec_on_arg: TokenStream,
    pub exec_fast: TokenStream,
    pub exec_all: TokenStream,
    /// Optional straight-line helper emitted inside the anonymous Verus const
    /// so `try_new_all_capped` contains zero per-field CFG branches.
    pub step_helper: Option<TokenStream>,
    /// Key type for a bounded `BTreeMap` field, used for Verus cmp/clone laws.
    pub key_ty: Option<Type>,
}

pub(crate) fn model_verus_reserved(
    name: &Ident,
    err_name: &Ident,
    seal_ident: &Ident,
    field_idents: &[Ident],
    field_tys: &[Type],
    check_exprs: impl IntoIterator<Item = TokenStream>,
) -> std::collections::BTreeSet<String> {
    let mut reserved: std::collections::BTreeSet<String> =
        field_idents.iter().map(crate::unraw_ident).collect();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(err_name));
    reserved.insert(crate::unraw_ident(seal_ident));
    for ty in field_tys {
        collect_token_idents(quote!(#ty), &mut reserved);
    }
    for expr in check_exprs {
        collect_token_idents(expr, &mut reserved);
    }
    reserved
}

pub(crate) fn collect_token_idents(
    tokens: TokenStream,
    out: &mut std::collections::BTreeSet<String>,
) {
    for tt in tokens {
        match tt {
            proc_macro2::TokenTree::Ident(id) => {
                out.insert(crate::unraw_ident(&id));
            }
            proc_macro2::TokenTree::Group(g) => collect_token_idents(g.stream(), out),
            _ => {}
        }
    }
}

fn is_direct_owner_receiver(items: &[TokenTree], head_idx: usize, owners: &[String]) -> bool {
    let TokenTree::Ident(head) = &items[head_idx] else {
        return false;
    };
    let head_raw = crate::unraw_ident(head);
    let preceded_by_colon =
        head_idx > 0 && matches!(&items[head_idx - 1], TokenTree::Punct(p) if p.as_char() == ':');
    if !preceded_by_colon {
        return owners.contains(&head_raw);
    }
    owners.contains(&head_raw)
        && head_idx >= 3
        && matches!(
            (&items[head_idx - 3], &items[head_idx - 2]),
            (TokenTree::Ident(root), TokenTree::Punct(c1))
                if matches!(crate::unraw_ident(root).as_str(), "self" | "crate")
                    && c1.as_char() == ':'
        )
        && !(head_idx >= 4
            && matches!(&items[head_idx - 4], TokenTree::Punct(p) if p.as_char() == ':'))
}

/// Collect associated method names that `tokens` may invoke on any of `owners`.
///
/// Angle-bracketed calls `<T>::method` are collected unless `T` is a bare
/// identifier matching one of `others`; path-qualified or arbitrary aliases in
/// brackets cannot be resolved by a proc macro and remain reserved on both.
fn collect_owner_method_idents(
    tokens: TokenStream,
    owners: &[String],
    others: &[String],
    out: &mut std::collections::BTreeSet<String>,
) {
    let items: Vec<TokenTree> = tokens.into_iter().collect();
    let mut i = 0;
    while i < items.len() {
        if let (
            Some(TokenTree::Punct(c1)),
            Some(TokenTree::Punct(c2)),
            Some(TokenTree::Ident(method)),
        ) = (items.get(i + 1), items.get(i + 2), items.get(i + 3))
            && c1.as_char() == ':'
            && c2.as_char() == ':'
            && is_direct_owner_receiver(&items, i, owners)
        {
            out.insert(crate::unraw_ident(method));
        }
        if let (
            Some(TokenTree::Punct(gt)),
            Some(TokenTree::Punct(c1)),
            Some(TokenTree::Punct(c2)),
            Some(TokenTree::Ident(method)),
        ) = (items.get(i), items.get(i + 1), items.get(i + 2), items.get(i + 3))
        {
            let before = &items[..i];
            let is_arrow = matches!(
                before,
                [.., TokenTree::Punct(p)] if matches!(p.as_char(), '-' | '=')
            );
            let is_other = matches!(
                before,
                [.., TokenTree::Punct(lt), TokenTree::Ident(id)]
                    if lt.as_char() == '<' && others.contains(&crate::unraw_ident(id))
            );
            if gt.as_char() == '>'
                && !is_arrow
                && !is_other
                && c1.as_char() == ':'
                && c2.as_char() == ':'
            {
                out.insert(crate::unraw_ident(method));
            }
        }
        if let TokenTree::Group(g) = &items[i] {
            collect_owner_method_idents(g.stream(), owners, others, out);
        }
        i += 1;
    }
}

/// Collect associated method names that `tokens` may invoke on model `name`.
pub(crate) fn collect_model_method_idents(
    tokens: TokenStream,
    name: &Ident,
    err_name: &Ident,
    out: &mut std::collections::BTreeSet<String>,
) {
    let model = ["Self".to_owned(), crate::unraw_ident(name)];
    collect_owner_method_idents(tokens, &model, &[crate::unraw_ident(err_name)], out);
}

/// Collect associated method names that `tokens` may invoke on error `err_name`.
fn collect_error_method_idents(
    tokens: TokenStream,
    name: &Ident,
    err_name: &Ident,
    out: &mut std::collections::BTreeSet<String>,
) {
    let model = ["Self".to_owned(), crate::unraw_ident(name)];
    collect_owner_method_idents(tokens, &[crate::unraw_ident(err_name)], &model, out);
}

pub(crate) fn allocate_model_spec_getters(
    field_idents: &[Ident],
    reserved: &std::collections::BTreeSet<String>,
) -> Vec<Ident> {
    let mut out: Vec<Ident> =
        field_idents.iter().map(|id| format_ident!("spec_{}", crate::unraw_ident(id))).collect();
    let mut used = reserved.clone();
    let mut collided: Vec<(String, usize)> = Vec::new();
    for (idx, id) in field_idents.iter().enumerate() {
        let raw = crate::unraw_ident(id);
        let natural = format!("spec_{raw}");
        if !used.insert(natural) {
            collided.push((raw, idx));
        }
    }
    collided.sort();
    for (raw, idx) in collided {
        let getter = crate::model::fresh_local(&format!("spec_{raw}"), &used);
        used.insert(crate::unraw_ident(&getter));
        out[idx] = getter;
    }
    out
}

fn model_deprecations(
    struct_attrs: &[Attribute],
    clean_fields: &[TokenStream],
) -> (TokenStream, Vec<Vec<Attribute>>) {
    let mut allow = crate::parse_util::member_allow(struct_attrs);
    allow.extend(crate::parse_util::type_allow(struct_attrs));
    let fields = clean_fields
        .iter()
        .map(|field| {
            let attrs = syn::parse::Parser::parse2(syn::Field::parse_named, field.clone())
                .map_or_default(|field| field.attrs);
            allow.extend(crate::parse_util::type_allow(&attrs));
            crate::extract_deprecated_attrs(&attrs)
        })
        .collect();
    (allow, fields)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_model_verus(
    vis: &Visibility,
    name: &Ident,
    struct_attrs: &[Attribute],
    clean_fields: &[TokenStream],
    field_idents: &[Ident],
    field_tys: &[Type],
    seal_ident: &Ident,
    err_name: &Ident,
    field_checks: &[ModelVerusField],
    checks: &[ModelVerusCheck<'_>],
    into_parts_ret: &TokenStream,
    into_parts_body: &TokenStream,
) -> TokenStream {
    let imp = verus_implies();
    let anon_traits = verus_anon_trait_imports();
    let field_names: std::collections::BTreeSet<String> =
        field_idents.iter().map(crate::unraw_ident).collect();
    let reserved = model_verus_reserved(
        name,
        err_name,
        seal_ident,
        field_idents,
        field_tys,
        checks.iter().flat_map(|c| [c.exec_expr.clone(), c.spec_expr.clone()]),
    );
    let mut spec_getter_reserved = field_names;
    for c in checks {
        collect_model_method_idents(c.exec_expr.clone(), name, err_name, &mut spec_getter_reserved);
        collect_model_method_idents(c.spec_expr.clone(), name, err_name, &mut spec_getter_reserved);
    }
    let spec_getters = allocate_model_spec_getters(field_idents, &spec_getter_reserved);
    let mut method_reserved = spec_getter_reserved;
    for g in &spec_getters {
        method_reserved.insert(crate::unraw_ident(g));
    }
    let arg_idents: Vec<Ident> = (0..field_idents.len())
        .map(|idx| crate::fresh_hygienic_ident(&format!("__verin_arg_{idx}"), &reserved))
        .collect();
    let collector_ident = crate::fresh_hygienic_ident("__verin_collector", &reserved);
    let max_errors_ident = crate::fresh_hygienic_ident("__verin_max_errors", &reserved);
    let out_ident = crate::fresh_hygienic_ident("__verin_out", &reserved);
    let res_ident = crate::fresh_hygienic_ident("__verin_res", &reserved);
    let err_rep_ident = crate::fresh_hygienic_ident("__verin_rep", &reserved);
    let report_ident = crate::fresh_hygienic_ident("__verin_report", &reserved);
    let tags_ident = crate::fresh_hygienic_ident("__verin_tags", &reserved);
    let k_ident = crate::fresh_hygienic_ident("__verin_k", &reserved);
    let err_item_ident = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let actual_ident = crate::fresh_hygienic_ident("__verin_actual", &reserved);
    let c_ident = crate::fresh_hygienic_ident("__verin_c", &reserved);
    let trunc_ident = crate::fresh_hygienic_ident("__verin_trunc", &reserved);
    let limit_ident = crate::fresh_hygienic_ident("__verin_limit", &reserved);
    let err_code_ident = crate::fresh_hygienic_ident("__verin_tag", &reserved);
    let spec_inv_ident = crate::model::fresh_local("spec_invariant", &method_reserved);
    method_reserved.insert(crate::unraw_ident(&spec_inv_ident));
    let mut all_reserved = reserved.clone();
    all_reserved.extend(method_reserved);
    let type_inv_ident = crate::fresh_hygienic_ident("__verin_type_invariant", &all_reserved);
    all_reserved.insert(crate::unraw_ident(&type_inv_ident));
    let err_tag_fn = crate::model::fresh_local("__verin_spec_err_tag", &all_reserved);
    all_reserved.insert(crate::unraw_ident(&err_tag_fn));
    let expected_tags_fn =
        crate::model::fresh_local("__verin_spec_expected_err_tags", &all_reserved);
    let matches_fn = crate::fresh_hygienic_ident("__verin_matches", &reserved);
    let push_step_fn = crate::fresh_hygienic_ident("__verin_push_step", &reserved);

    let mut mask_idents: Vec<&Ident> = vec![
        &collector_ident,
        &max_errors_ident,
        &out_ident,
        &res_ident,
        &err_rep_ident,
        &report_ident,
        &tags_ident,
        &k_ident,
        &err_item_ident,
        &actual_ident,
        &c_ident,
        &trunc_ident,
        &limit_ident,
        &err_code_ident,
    ];
    mask_idents.extend(arg_idents.iter());
    let eq_var = eq_param(&reserved);
    mask_idents.push(&eq_var);
    let verus_masks = crate::emit_local_masks(&mask_idents);

    let mod_field_tys: Vec<TokenStream> = field_tys
        .iter()
        .map(|ty| crate::parse_util::replace_model_self(quote!(#ty), name))
        .collect();
    let mod_into_parts_ret = crate::parse_util::replace_model_self(into_parts_ret.clone(), name);
    // Check callbacks expand directly inside `impl #name`, so `Self` already
    // resolves to `#name` without rewriting tokens.
    let mod_exec_exprs: Vec<TokenStream> = checks.iter().map(|c| c.exec_expr.clone()).collect();
    let mod_spec_exprs: Vec<TokenStream> = checks.iter().map(|c| c.spec_expr.clone()).collect();

    let key_tys: Vec<&Type> = field_checks.iter().filter_map(|f| f.key_ty.as_ref()).collect();
    let (requires_clause, btree_broadcast) = if key_tys.is_empty() {
        (TokenStream::new(), TokenStream::new())
    } else {
        (
            quote! {
                requires
                    #(::verin::__private::vstd::std_specs::btree::key_obeys_cmp_spec::<#key_tys>(),)*
            },
            quote! {
                proof {
                    broadcast use ::verin::__private::vstd::std_specs::btree::group_btree_axioms;
                }
            },
        )
    };

    let (verus_struct_attrs, emit_verified_clone, clone_witness) =
        strip_non_copy_clone_derive(struct_attrs);
    let (allow_dep, field_dep_attrs) = model_deprecations(struct_attrs, clean_fields);
    let field_allow: TokenStream =
        field_dep_attrs.iter().map(|attrs| crate::parse_util::member_allow(attrs)).collect();
    let open_vis = open_spec_vis(vis);
    let spec_vis = if emit_verified_clone {
        quote! { pub }
    } else {
        quote! { #vis }
    };

    let spec_getter_fns: Vec<TokenStream> = field_idents
        .iter()
        .zip(mod_field_tys.iter())
        .zip(spec_getters.iter())
        .zip(&field_dep_attrs)
        .map(|(((ident, ty), spec_fn), attrs)| {
            let allow = crate::parse_util::member_allow(attrs);
            let doc = format!("Verus specification accessor for the `{ident}` field.");
            quote! {
                #[doc = #doc]
                #allow
                #spec_vis closed spec fn #spec_fn(&self) -> #ty {
                    self.#ident
                }
            }
        })
        .collect();

    let mut inv_on_self_fields: Vec<TokenStream> =
        field_checks.iter().map(|f| f.spec_on_self.clone()).collect();
    inv_on_self_fields.extend(mod_spec_exprs.iter().map(|spec| {
        quote! { (#spec)(#(self.#field_idents),*) }
    }));

    let mut inv_on_self_spec_getters: Vec<TokenStream> =
        field_checks.iter().map(|f| f.spec_on_getter.clone()).collect();
    inv_on_self_spec_getters.extend(mod_spec_exprs.iter().map(|spec| {
        quote! { (#spec)(#(self.#spec_getters()),*) }
    }));

    let field_inv_on_args: Vec<TokenStream> =
        field_checks.iter().map(|f| f.spec_on_arg.clone()).collect();
    let check_inv_on_args: Vec<TokenStream> =
        mod_spec_exprs.iter().map(|spec| quote! { (#spec)(#(#arg_idents),*) }).collect();
    let mut inv_on_args = field_inv_on_args.clone();
    inv_on_args.extend(check_inv_on_args.iter().cloned());

    let field_tag_base = field_checks.len();
    let mut err_tag_arms: Vec<TokenStream> = field_checks
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let variant = &f.variant;
            quote! { #err_name::#variant(_) => #idx as ::verin::__private::vstd::prelude::int, }
        })
        .collect();
    err_tag_arms.extend((field_tag_base..).zip(checks.iter()).map(|(tag, c)| {
        let variant = c.variant;
        quote! { #err_name::#variant => #tag as ::verin::__private::vstd::prelude::int, }
    }));

    let spec_field_tag_steps: Vec<TokenStream> = field_inv_on_args
        .iter()
        .enumerate()
        .map(|(idx, inv)| {
            quote! {
                let #tags_ident = ::verin::__private::__verus_internal::spec_push_if(
                    #tags_ident,
                    !(#inv),
                    #idx as ::verin::__private::vstd::prelude::int,
                );
            }
        })
        .collect();
    let spec_check_tag_steps: Vec<TokenStream> = (field_tag_base..)
        .zip(check_inv_on_args.iter())
        .map(|(tag, inv)| {
            quote! {
                let #tags_ident = ::verin::__private::__verus_internal::spec_push_if(
                    #tags_ident,
                    !(#inv),
                    #tag as ::verin::__private::vstd::prelude::int,
                );
            }
        })
        .collect();
    let spec_expected_tags_body = match (
        spec_field_tag_steps.is_empty(),
        spec_check_tag_steps.is_empty(),
    ) {
        (false, false) => quote! {
            let #tags_ident: ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int> =
                ::verin::__private::vstd::seq::Seq::empty();
            #(#spec_field_tag_steps)*
            if #tags_ident.len() > 0 {
                #tags_ident
            } else {
                #(#spec_check_tag_steps)*
                #tags_ident
            }
        },
        (false, true) => quote! {
            let #tags_ident: ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int> =
                ::verin::__private::vstd::seq::Seq::empty();
            #(#spec_field_tag_steps)*
            #tags_ident
        },
        (true, _) => quote! {
            let #tags_ident: ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int> =
                ::verin::__private::vstd::seq::Seq::empty();
            #(#spec_check_tag_steps)*
            #tags_ident
        },
    };

    let field_exec_fast: Vec<&TokenStream> = field_checks.iter().map(|f| &f.exec_fast).collect();
    let field_exec_all: Vec<&TokenStream> = field_checks.iter().map(|f| &f.exec_all).collect();
    let field_step_helpers: Vec<&TokenStream> =
        field_checks.iter().filter_map(|f| f.step_helper.as_ref()).collect();

    let exec_checks: Vec<TokenStream> = checks
        .iter()
        .zip(mod_exec_exprs.iter())
        .map(|(c, exec)| {
            let variant = c.variant;
            quote! {
                if !(#exec)(#(&#arg_idents),*) {
                    return ::core::result::Result::Err(#err_name::#variant);
                }
            }
        })
        .collect();

    let exec_checks_all: Vec<TokenStream> = (field_tag_base..)
        .zip(checks.iter().zip(mod_exec_exprs.iter()))
        .map(|(tag, (c, exec))| {
            let variant = c.variant;
            quote! {
                #tags_ident = #push_step_fn(
                    (#exec)(#(&#arg_idents),*),
                    &mut #collector_ident,
                    #err_name::#variant,
                    #tags_ident,
                    #tag,
                );
            }
        })
        .collect();

    let all_checks_body = match (field_exec_all.is_empty(), exec_checks_all.is_empty()) {
        (false, false) => quote! {
            #(#field_exec_all)*
            proof {
                assert((#collector_ident@.len() == 0) == (#tags_ident@.len() == 0)) by {
                    reveal(#matches_fn);
                }
            }
            if ::verin::ValidationCollector::is_empty(&#collector_ident) {
                #(#exec_checks_all)*
            }
        },
        (false, true) => quote! {
            #(#field_exec_all)*
        },
        (true, _) => quote! {
            #(#exec_checks_all)*
        },
    };

    let verified_getters: Vec<TokenStream> = field_idents
        .iter()
        .zip(mod_field_tys.iter())
        .zip(spec_getters.iter())
        .zip(field_dep_attrs.iter())
        .map(|(((ident, ty), spec_fn), dep_attrs)| {
            let allow = crate::parse_util::member_allow(dep_attrs);
            let doc = format!(
                "Borrow the validated `{ident}` field, exposing the carried `#[verifier::type_invariant]` to Z3."
            );
            quote! {
                #[doc = #doc]
                #(#dep_attrs)*
                #allow
                #[inline]
                #[must_use]
                #vis const fn #ident(&self) -> (#out_ident: &#ty)
                    ensures
                        *#out_ident == self.#spec_fn(),
                        self.#spec_inv_ident(),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    &self.#ident
                }
            }
        })
        .collect();

    let mut err_reserved = std::collections::BTreeSet::new();
    for f in field_checks {
        err_reserved.insert(crate::unraw_ident(&f.variant));
    }
    for c in checks {
        err_reserved.insert(crate::unraw_ident(c.variant));
        collect_error_method_idents(c.exec_expr.clone(), name, err_name, &mut err_reserved);
        collect_error_method_idents(c.spec_expr.clone(), name, err_name, &mut err_reserved);
    }
    let has_err_tag_variant = err_reserved.contains("spec_err_tag");
    let has_expected_tags_variant = err_reserved.contains("spec_expected_err_tags");
    let err_tag_shim = if has_err_tag_variant {
        quote! {}
    } else {
        quote! {
            /// Deterministic declaration-order tag identifying each error variant of [`#err_name`].
            #open_vis spec fn spec_err_tag(#err_item_ident: Self) -> ::verin::__private::vstd::prelude::int {
                #name::#err_tag_fn(#err_item_ident)
            }
        }
    };
    let expected_tags_shim = if has_expected_tags_variant {
        quote! {}
    } else {
        quote! {
            /// Exact declaration-order sequence of failing variant tags for `try_new_all`.
            #open_vis spec fn spec_expected_err_tags(
                #(#arg_idents: #mod_field_tys),*
            ) -> ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int> {
                #name::#expected_tags_fn(#(#arg_idents),*)
            }
        }
    };
    let err_spec_impl = if has_err_tag_variant && has_expected_tags_variant {
        quote! {}
    } else {
        quote! {
            impl #err_name {
                #err_tag_shim
                #expected_tags_shim
            }
        }
    };

    let eq_spec = emit_model_eq_spec(vis, name, struct_attrs, field_tys, &spec_getters, &eq_var);

    let into_parts_ensures = if let [sg] = spec_getters.as_slice() {
        quote! { #out_ident == self.#sg() }
    } else {
        quote! { #out_ident == (#(self.#spec_getters()),*) }
    };

    let verified_clone_impl = if emit_verified_clone {
        let (bounds, laws): (Vec<_>, Vec<_>) = key_tys.iter().map(|ty| clone_eq_law(ty)).unzip();
        let clone_where = crate::extend_where_clause(None, &bounds);
        let (clone_ensures, clone_fields) =
            model_clone_clauses(field_idents, field_tys, &spec_getters, &out_ident);
        quote! {
            impl ::core::clone::Clone for #name #clone_where {
                #[inline]
                #field_allow
                fn clone(&self) -> (#out_ident: Self)
                    ensures
                        #(#clone_ensures,)*
                {
                    proof {
                        broadcast use {
                            ::verin::__private::vstd::laws_eq::group_laws_eq,
                            ::verin::__private::vstd::std_specs::btree::group_btree_axioms,
                        };
                        #(#laws)*
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    Self {
                        #(#clone_fields,)*
                        #seal_ident: ::verin::__private::ModelSeal::new(),
                    }
                }
            }
        }
    } else {
        quote! {}
    };

    let ex_err_spec = emit_ex_type_spec(err_name);

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #(#verus_struct_attrs)*
                #vis struct #name {
                    #(#clean_fields,)*
                    /// Private construction seal preventing derive bypasses.
                    #[doc(hidden)]
                    #seal_ident: ::verin::__private::ModelSeal,
                }
            }

            #ex_err_spec

            #allow_dep
            const _: () = {
                #anon_traits
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    // Local to this anonymous const; mark pub closed + doc(hidden) so
                    // Verus does not emit an erased private stub with allow(unused_imports).
                    #[verifier::opaque]
                    #[doc(hidden)]
                    pub closed spec fn #matches_fn(
                        #c_ident: ::verin::__private::vstd::seq::Seq<#err_name>,
                        #trunc_ident: ::core::primitive::bool,
                        #limit_ident: ::verin::__private::vstd::prelude::int,
                        #tags_ident: ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>,
                    ) -> ::core::primitive::bool {
                        #c_ident.len() == (if #tags_ident.len() <= #limit_ident {
                            #tags_ident.len() as ::verin::__private::vstd::prelude::int
                        } else {
                            #limit_ident
                        })
                        && #trunc_ident == (#tags_ident.len() > #limit_ident)
                        && (forall|#k_ident: ::verin::__private::vstd::prelude::int|
                            0 <= #k_ident && #k_ident < #c_ident.len() #imp (
                                #name::#err_tag_fn(#[trigger] #c_ident[#k_ident]) == #tags_ident[#k_ident]
                            )
                        )
                    }

                    #[inline]
                    fn #push_step_fn(
                        #actual_ident: ::core::primitive::bool,
                        #collector_ident: &mut ::verin::ValidationCollector<#err_name>,
                        #err_item_ident: #err_name,
                        #tags_ident: ::verin::__private::vstd::prelude::Ghost<::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>>,
                        #err_code_ident: ::core::primitive::usize,
                    ) -> (#out_ident: ::verin::__private::vstd::prelude::Ghost<::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>>)
                        requires
                            ::verin::__private::vstd::prelude::old(#collector_ident).spec_wf(),
                            #name::#err_tag_fn(#err_item_ident) == (#err_code_ident as ::verin::__private::vstd::prelude::int),
                            #matches_fn(
                                ::verin::__private::vstd::prelude::old(#collector_ident)@,
                                ::verin::__private::vstd::prelude::old(#collector_ident).spec_truncated(),
                                ::verin::__private::vstd::prelude::old(#collector_ident).spec_limit(),
                                #tags_ident@,
                            ),
                        ensures
                            final(#collector_ident).spec_wf(),
                            final(#collector_ident).spec_limit() == ::verin::__private::vstd::prelude::old(#collector_ident).spec_limit(),
                            #out_ident@ == ::verin::__private::__verus_internal::spec_push_if(
                                #tags_ident@,
                                !#actual_ident,
                                #err_code_ident as ::verin::__private::vstd::prelude::int,
                            ),
                            #matches_fn(
                                final(#collector_ident)@,
                                final(#collector_ident).spec_truncated(),
                                final(#collector_ident).spec_limit(),
                                #out_ident@,
                            ),
                    {
                        if !#actual_ident {
                            ::verin::ValidationCollector::push(#collector_ident, #err_item_ident);
                            proof {
                                reveal(#matches_fn);
                            }
                            {
                                use ::verin::__private::vstd::prelude::Ghost;
                                Ghost(#tags_ident@.push(#err_code_ident as ::verin::__private::vstd::prelude::int))
                            }
                        } else {
                            #tags_ident
                        }
                    }

                    #(#field_step_helpers)*

                    #err_spec_impl

                    #verified_clone_impl

                    #eq_spec

                    impl #name {
                        #(#spec_getter_fns)*

                        /// Deterministic declaration-order tag identifying each error variant of [`#err_name`].
                        #[doc(hidden)]
                        #open_vis spec fn #err_tag_fn(#err_item_ident: #err_name) -> ::verin::__private::vstd::prelude::int {
                            match #err_item_ident {
                                #(#err_tag_arms)*
                            }
                        }

                        /// Exact declaration-order sequence of failing variant tags for `try_new_all`.
                        #[doc(hidden)]
                        #open_vis spec fn #expected_tags_fn(
                            #(#arg_idents: #mod_field_tys),*
                        ) -> ::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int> {
                            #spec_expected_tags_body
                        }

                        /// Combined field and cross-field specification invariant for this model.
                        #open_vis spec fn #spec_inv_ident(&self) -> ::core::primitive::bool {
                            #(#inv_on_self_spec_getters &&)* true
                        }

                        #[verifier::type_invariant]
                        #field_allow
                        spec fn #type_inv_ident(self) -> ::core::primitive::bool {
                            #(#inv_on_self_fields &&)* true
                        }

                        /// Fail-fast Z3-verified constructor enforcing every declared
                        /// field constraint and cross-field invariant before constructing `Self`.
                        #[inline]
                        #field_allow
                        #vis fn try_new(#(#arg_idents: #mod_field_tys),*) -> (#out_ident: ::core::result::Result<Self, #err_name>)
                            #requires_clause
                            ensures
                                #out_ident matches ::core::result::Result::Ok(#res_ident) #imp (
                                    #(#res_ident.#spec_getters() == #arg_idents &&)*
                                    #(#inv_on_args &&)*
                                    true
                                ),
                                #out_ident matches ::core::result::Result::Err(#err_item_ident) #imp (
                                    !(#(#inv_on_args &&)* true)
                                    && Self::#expected_tags_fn(#(#arg_idents),*).len() > 0
                                    && Self::#err_tag_fn(#err_item_ident)
                                        == Self::#expected_tags_fn(#(#arg_idents),*)[0]
                                ),
                        {
                            hide(::verin::__private::__verus_internal::spec_push_if);
                            proof {
                                broadcast use ::verin::__private::__verus_internal::lemma_spec_push_if;
                            }
                            #btree_broadcast
                            #(#field_exec_fast)*
                            #(#exec_checks)*
                            ::core::result::Result::Ok(Self {
                                #(#field_idents: #arg_idents,)*
                                #seal_ident: ::verin::__private::ModelSeal::new(),
                            })
                        }

                        /// Exhaustive Z3-verified constructor collecting all failing
                        /// field constraints or cross-field invariants into a non-empty bounded [`::verin::ValidationReport`].
                        #[inline]
                        #vis fn try_new_all(
                            #(#arg_idents: #mod_field_tys),*
                        ) -> (#out_ident: ::core::result::Result<Self, ::verin::ValidationReport<#err_name>>)
                            #requires_clause
                            ensures
                                #out_ident matches ::core::result::Result::Ok(#res_ident) #imp (
                                    #(#res_ident.#spec_getters() == #arg_idents &&)*
                                    #(#inv_on_args &&)*
                                    true
                                ),
                                #out_ident matches ::core::result::Result::Err(#err_rep_ident) #imp (
                                    #err_rep_ident@.len() >= 1
                                    && #err_rep_ident@.len() <= (::verin::DEFAULT_MAX_REPORT_ERRORS as ::verin::__private::vstd::prelude::int)
                                    && #err_rep_ident@.len() == (
                                        if Self::#expected_tags_fn(#(#arg_idents),*).len()
                                            <= (::verin::DEFAULT_MAX_REPORT_ERRORS as ::verin::__private::vstd::prelude::int)
                                        {
                                            Self::#expected_tags_fn(#(#arg_idents),*).len() as ::verin::__private::vstd::prelude::int
                                        } else {
                                            ::verin::DEFAULT_MAX_REPORT_ERRORS as ::verin::__private::vstd::prelude::int
                                        }
                                    )
                                    && #err_rep_ident.spec_is_truncated() == (
                                        Self::#expected_tags_fn(#(#arg_idents),*).len()
                                            > (::verin::DEFAULT_MAX_REPORT_ERRORS as ::verin::__private::vstd::prelude::int)
                                    )
                                    && !(#(#inv_on_args &&)* true)
                                    && (forall|#k_ident: ::verin::__private::vstd::prelude::int|
                                        0 <= #k_ident && #k_ident < #err_rep_ident@.len() #imp (
                                            Self::#err_tag_fn(#[trigger] #err_rep_ident@[#k_ident])
                                                == Self::#expected_tags_fn(#(#arg_idents),*)[#k_ident]
                                        )
                                    )
                                ),
                        {
                            Self::try_new_all_capped(
                                ::verin::DEFAULT_MAX_REPORT_ERRORS,
                                #(#arg_idents),*
                            )
                        }

                        /// Exhaustive Z3-verified constructor with an explicit error cap.
                        #[inline]
                        #field_allow
                        #vis fn try_new_all_capped(
                            #max_errors_ident: ::core::primitive::usize,
                            #(#arg_idents: #mod_field_tys),*
                        ) -> (#out_ident: ::core::result::Result<Self, ::verin::ValidationReport<#err_name>>)
                            #requires_clause
                            ensures
                                #out_ident matches ::core::result::Result::Ok(#res_ident) #imp (
                                    #(#res_ident.#spec_getters() == #arg_idents &&)*
                                    #(#inv_on_args &&)*
                                    true
                                ),
                                #out_ident matches ::core::result::Result::Err(#err_rep_ident) #imp (
                                    #err_rep_ident@.len() >= 1
                                    && #err_rep_ident@.len() <= (
                                        if #max_errors_ident >= 1 {
                                            #max_errors_ident as ::verin::__private::vstd::prelude::int
                                        } else {
                                            1int
                                        }
                                    )
                                    && #err_rep_ident@.len() == (
                                        if Self::#expected_tags_fn(#(#arg_idents),*).len()
                                            <= (if #max_errors_ident >= 1 {
                                                #max_errors_ident as ::verin::__private::vstd::prelude::int
                                            } else {
                                                1int
                                            })
                                        {
                                            Self::#expected_tags_fn(#(#arg_idents),*).len() as ::verin::__private::vstd::prelude::int
                                        } else if #max_errors_ident >= 1 {
                                            #max_errors_ident as ::verin::__private::vstd::prelude::int
                                        } else {
                                            1int
                                        }
                                    )
                                    && #err_rep_ident.spec_is_truncated() == (
                                        Self::#expected_tags_fn(#(#arg_idents),*).len()
                                            > (if #max_errors_ident >= 1 {
                                                #max_errors_ident as ::verin::__private::vstd::prelude::int
                                            } else {
                                                1int
                                            })
                                    )
                                    && !(#(#inv_on_args &&)* true)
                                    && (forall|#k_ident: ::verin::__private::vstd::prelude::int|
                                        0 <= #k_ident && #k_ident < #err_rep_ident@.len() #imp (
                                            Self::#err_tag_fn(#[trigger] #err_rep_ident@[#k_ident])
                                                == Self::#expected_tags_fn(#(#arg_idents),*)[#k_ident]
                                        )
                                    )
                                ),
                        {
                            hide(::verin::__private::__verus_internal::spec_push_if);
                            proof {
                                broadcast use ::verin::__private::__verus_internal::lemma_spec_push_if;
                            }
                            #btree_broadcast
                            let mut #collector_ident = ::verin::ValidationCollector::<#err_name>::with_limit(
                                #max_errors_ident,
                            );
                            let mut #tags_ident: ::verin::__private::vstd::prelude::Ghost<::verin::__private::vstd::seq::Seq<::verin::__private::vstd::prelude::int>> = {
                                use ::verin::__private::vstd::prelude::Ghost;
                                Ghost(::verin::__private::vstd::seq::Seq::empty())
                            };
                            proof {
                                assert(#matches_fn(
                                    #collector_ident@,
                                    #collector_ident.spec_truncated(),
                                    #collector_ident.spec_limit(),
                                    #tags_ident@,
                                )) by {
                                    reveal(#matches_fn);
                                }
                            }
                            #all_checks_body
                            proof {
                                assert(#tags_ident@ == Self::#expected_tags_fn(#(#arg_idents),*));
                                reveal(#matches_fn);
                            }
                            match ::verin::ValidationCollector::into_report(#collector_ident) {
                                ::core::option::Option::Some(#report_ident) => ::core::result::Result::Err(#report_ident),
                                ::core::option::Option::None => {
                                    ::core::result::Result::Ok(Self {
                                        #(#field_idents: #arg_idents,)*
                                        #seal_ident: ::verin::__private::ModelSeal::new(),
                                    })
                                }
                            }
                        }

                        #(#verified_getters)*

                        /// Consume the model and return its validated fields in declaration order.
                        #[inline]
                        #[must_use]
                        #field_allow
                        #vis fn into_parts(self) -> (#out_ident: #mod_into_parts_ret)
                            ensures
                                #into_parts_ensures,
                                self.#spec_inv_ident(),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            #into_parts_body
                        }
                    }
                }
            };
        }
    }
}

/// Emit automatic Verus `spec_*` + infallible `new` verification for composite
/// `#[verin::model]` structs with no inline field constraints or cross-field
/// checks. They omit `#[verifier::type_invariant]` so module code can borrow
/// fields with `&mut` while each field type keeps its own invariant.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_composite_model_verus(
    vis: &Visibility,
    name: &Ident,
    struct_attrs: &[Attribute],
    clean_fields: &[TokenStream],
    field_idents: &[Ident],
    field_tys: &[Type],
    seal_ident: &Ident,
    into_parts_ret: &TokenStream,
    into_parts_body: &TokenStream,
) -> TokenStream {
    let anon_traits = verus_anon_trait_imports();
    let mod_field_tys: Vec<TokenStream> = field_tys
        .iter()
        .map(|ty| crate::parse_util::replace_model_self(quote!(#ty), name))
        .collect();
    let mod_into_parts_ret = crate::parse_util::replace_model_self(into_parts_ret.clone(), name);

    let field_names: std::collections::BTreeSet<String> =
        field_idents.iter().map(crate::unraw_ident).collect();
    let mut reserved = field_names.clone();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(seal_ident));
    for ty in &mod_field_tys {
        collect_token_idents(ty.clone(), &mut reserved);
    }

    let arg_idents: Vec<Ident> = (0..field_idents.len())
        .map(|idx| crate::fresh_hygienic_ident(&format!("__verin_arg_{idx}"), &reserved))
        .collect();
    let out_ident = crate::fresh_hygienic_ident("__verin_out", &reserved);
    let mut mask_idents: Vec<&Ident> = vec![&out_ident];
    mask_idents.extend(arg_idents.iter());
    let eq_var = eq_param(&reserved);
    mask_idents.push(&eq_var);
    let verus_masks = crate::emit_local_masks(&mask_idents);

    let spec_getters = allocate_model_spec_getters(field_idents, &field_names);
    let (verus_struct_attrs, emit_verified_clone, clone_witness) =
        strip_non_copy_clone_derive(struct_attrs);
    let (allow_dep, field_dep_attrs) = model_deprecations(struct_attrs, clean_fields);
    let field_allow: TokenStream =
        field_dep_attrs.iter().map(|attrs| crate::parse_util::member_allow(attrs)).collect();
    let spec_vis = if emit_verified_clone {
        quote! { pub }
    } else {
        quote! { #vis }
    };

    let spec_getter_fns: Vec<TokenStream> = field_idents
        .iter()
        .zip(mod_field_tys.iter())
        .zip(spec_getters.iter())
        .zip(&field_dep_attrs)
        .map(|(((ident, ty), spec_fn), attrs)| {
            let allow = crate::parse_util::member_allow(attrs);
            let doc = format!("Verus specification accessor for the `{ident}` field.");
            quote! {
                #[doc = #doc]
                #allow
                #spec_vis closed spec fn #spec_fn(&self) -> #ty {
                    self.#ident
                }
            }
        })
        .collect();

    let verified_getters: Vec<TokenStream> = field_idents
        .iter()
        .zip(mod_field_tys.iter())
        .zip(spec_getters.iter())
        .zip(field_dep_attrs.iter())
        .map(|(((ident, ty), spec_fn), dep_attrs)| {
            let allow = crate::parse_util::member_allow(dep_attrs);
            let doc = format!("Read-only reference to the validated `{ident}` field.");
            quote! {
                #[doc = #doc]
                #(#dep_attrs)*
                #allow
                #[inline]
                #[must_use]
                #vis const fn #ident(&self) -> (#out_ident: &#ty)
                    ensures
                        *#out_ident == self.#spec_fn(),
                {
                    &self.#ident
                }
            }
        })
        .collect();

    let eq_spec = emit_model_eq_spec(vis, name, struct_attrs, field_tys, &spec_getters, &eq_var);

    let into_parts_ensures = if let [sg] = spec_getters.as_slice() {
        quote! { #out_ident == self.#sg() }
    } else {
        quote! { #out_ident == (#(self.#spec_getters()),*) }
    };

    let verified_clone_impl = if emit_verified_clone {
        let (clone_ensures, clone_fields) =
            model_clone_clauses(field_idents, field_tys, &spec_getters, &out_ident);
        quote! {
            impl ::core::clone::Clone for #name {
                #[inline]
                #field_allow
                fn clone(&self) -> (#out_ident: Self)
                    ensures
                        #(#clone_ensures,)*
                {
                    proof {
                        broadcast use {
                            ::verin::__private::vstd::laws_eq::group_laws_eq,
                            ::verin::__private::vstd::std_specs::btree::group_btree_axioms,
                        };
                    }
                    Self {
                        #(#clone_fields,)*
                        #seal_ident: ::verin::__private::ModelSeal::new(),
                    }
                }
            }
        }
    } else {
        quote! {}
    };

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #(#verus_struct_attrs)*
                #vis struct #name {
                    #(#clean_fields,)*
                    /// Private construction seal preventing derive bypasses.
                    #[doc(hidden)]
                    #seal_ident: ::verin::__private::ModelSeal,
                }
            }

            #allow_dep
            const _: () = {
                #anon_traits
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    #verified_clone_impl

                    #eq_spec

                    impl #name {
                        #(#spec_getter_fns)*

                        /// Infallible Z3-verified constructor for composite models whose
                        /// fields already carry their own domain invariants.
                        #[inline]
                        #[must_use]
                        #[allow(clippy::new_without_default, clippy::too_many_arguments)]
                        #field_allow
                        #vis const fn new(#(#arg_idents: #mod_field_tys),*) -> (#out_ident: Self)
                            ensures
                                #(#out_ident.#spec_getters() == #arg_idents &&)*
                                true,
                        {
                            Self {
                                #(#field_idents: #arg_idents,)*
                                #seal_ident: ::verin::__private::ModelSeal::new(),
                            }
                        }

                        #(#verified_getters)*

                        /// Consume the model and return its validated fields in declaration order.
                        #[inline]
                        #[must_use]
                        #field_allow
                        #vis fn into_parts(self) -> (#out_ident: #mod_into_parts_ret)
                            ensures
                                #into_parts_ensures,
                        {
                            #into_parts_body
                        }
                    }
                }
            };
        }
    }
}

/// Collection-domain constraint kind supported by automatic Verus emission.
#[derive(Clone, Copy)]
pub enum VecVerusKind<'a> {
    /// Bounded length `min..=max` without distinctness.
    Len(&'a UsizeBound, &'a UsizeBound),
    /// Pairwise distinct elements without length bounds.
    Distinct,
    /// Bounded length `min..=max` combined with pairwise distinct elements.
    LenDistinct(&'a UsizeBound, &'a UsizeBound),
}

/// Emit automatic Verus `#[verifier::type_invariant]` + `View<V = Seq<u8>>`
/// verification for string domains (with optional verified normalizers and borrowed view).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_str_verus(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    user_pred_ty: &TokenStream,
    post_pred_ty: Option<&TokenStream>,
    err_name: &Ident,
    ref_err_name: Option<&Ident>,
    implied_post_witness: Option<&TokenStream>,
    map_arms: &[TokenStream],
    verus_norm_fns: &[(TokenStream, TokenStream)],
    borrowed: Option<&Ident>,
) -> TokenStream {
    let imp = verus_implies();
    let anon_traits = verus_anon_trait_imports();
    let (verus_attrs, emit_verified_clone, clone_witness) = strip_non_copy_clone_derive(attrs);
    let allow_dep = crate::deprecated_allow_attr(crate::has_deprecated_attr(attrs));
    let inner_pred_ty = match post_pred_ty {
        Some(post) => quote!(::verin::And<#user_pred_ty, #post>),
        None => user_pred_ty.clone(),
    };
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(err_name));
    if let Some(ref_err) = ref_err_name {
        reserved.insert(crate::unraw_ident(ref_err));
    }
    if let Some(ref_name) = borrowed {
        reserved.insert(crate::unraw_ident(ref_name));
    }
    collect_token_idents(inner_pred_ty.clone(), &mut reserved);
    for (exec_fn, spec_fn) in verus_norm_fns {
        collect_token_idents(exec_fn.clone(), &mut reserved);
        collect_token_idents(spec_fn.clone(), &mut reserved);
    }
    let hidden = crate::model::has_macro_call(quote!(#inner_pred_ty));
    let binding = bindings(hidden, &reserved);
    let raw_var = binding("raw");
    let out_var = binding("out");
    let res_var = binding("res");
    let refined_var = binding("refined");
    let err_var = binding("err");
    let inner_var = binding("inner");
    let actual_var = binding("actual");
    let byte_offset_var = binding("byte_offset");
    let byte_var = binding("byte");
    let ch_var = binding("ch");
    let verus_masks = crate::emit_local_masks(&[
        &raw_var,
        &out_var,
        &res_var,
        &refined_var,
        &err_var,
        &inner_var,
        &actual_var,
        &byte_offset_var,
        &byte_var,
        &ch_var,
    ]);
    let verus_try_new_call = if post_pred_ty.is_some() {
        quote!(::verin::Refined::<::verin::__private::String, ::verin::StrRule<#inner_pred_ty>>::verus_try_new_post(#raw_var))
    } else {
        quote!(::verin::Refined::<::verin::__private::String, ::verin::StrRule<#inner_pred_ty>>::verus_try_new(#raw_var))
    };

    let verified_clone_impl = if emit_verified_clone {
        quote! {
            impl ::core::clone::Clone for #name {
                #[inline]
                fn clone(&self) -> (#out_var: Self)
                    ensures
                        #out_var@ == self@,
                        #out_var.spec_chars() == self.spec_chars(),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    Self(self.0.verus_clone())
                }
            }
        }
    } else {
        quote! {}
    };

    let norm_spec_expr =
        verus_norm_fns.iter().fold(quote!(#raw_var@), |acc, (_, spec_fn)| quote!(#spec_fn(#acc)));
    let norm_exec_fns: Vec<&TokenStream> =
        verus_norm_fns.iter().map(|(exec_fn, _)| exec_fn).collect();
    let try_new_ensures = quote! {
        #out_var matches ::core::result::Result::Ok(#res_var) #imp (
            #res_var.spec_chars() == #norm_spec_expr
            && #res_var@ == ::verin::__private::vstd::utf8::encode_utf8(#norm_spec_expr)
            && <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#res_var.spec_chars())
        ),
        #out_var matches ::core::result::Result::Err(_) #imp !<#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(
            #norm_spec_expr
        ),
    };
    // Propagate the exact kernel error reason into the domain's Err postcondition.
    let rejected = |pred: &TokenStream, chars: &TokenStream, mapped: &TokenStream| {
        let pred = quote!(<#pred as ::verin::__private::__verus_internal::VerusStrPred>);
        quote! {
            #out_var matches ::core::result::Result::Err(#res_var) #imp (
                exists|#err_var: #pred::VerusErr|
                    #![trigger #pred::spec_str_err(#chars, #err_var)]
                    #pred::spec_str_err(#chars, #err_var) && #res_var == (#mapped)
            ),
        }
    };
    let try_new_rejected =
        rejected(user_pred_ty, &norm_spec_expr, &quote!(match #err_var { #(#map_arms)* }));
    let norm_stmts = quote! {
        #(let #raw_var = #norm_exec_fns(#raw_var);)*
    };

    let (borrowed_struct_def, borrowed_verus_impl, as_domain_ref_method) = if let Some(ref_name) =
        borrowed
    {
        let (borrowed_err_ty, borrowed_try_new_call, borrowed_err_match) = if let Some(ref_err) =
            ref_err_name
        {
            if let Some(witness) = implied_post_witness {
                (
                    quote!(#ref_err),
                    quote!(
                        ::verin::Refined::<&'a ::core::primitive::str, ::verin::StrRule<#inner_pred_ty>>::verus_try_new_ref_implied_post::<#witness>(#raw_var)
                    ),
                    quote! {
                        #ref_err::Domain(match #err_var {
                            #(#map_arms)*
                        })
                    },
                )
            } else {
                (
                    quote!(#ref_err),
                    quote!(
                        ::verin::Refined::<&'a ::core::primitive::str, ::verin::StrRule<#inner_pred_ty>>::verus_try_new_ref(#raw_var)
                    ),
                    quote! {
                        match #err_var {
                            ::verin::Either::Left(#inner_var) => #ref_err::Domain(match #inner_var {
                                #(#map_arms)*
                            }),
                            ::verin::Either::Right(_) => #ref_err::NotNormalized,
                        }
                    },
                )
            }
        } else {
            (
                quote!(#err_name),
                quote!(
                    ::verin::Refined::<&'a ::core::primitive::str, ::verin::StrRule<#inner_pred_ty>>::verus_try_new_ref(#raw_var)
                ),
                quote! {
                    match #err_var {
                        #(#map_arms)*
                    }
                },
            )
        };
        // With an implied-post witness, borrowed validation checks only the user predicate.
        let borrowed_pred =
            if implied_post_witness.is_some() { user_pred_ty } else { &inner_pred_ty };
        let borrowed_rejected = rejected(borrowed_pred, &quote!(#raw_var@), &borrowed_err_match);
        (
            quote! {
                /// Zero-allocation, `Copy` borrowed view preserving this domain invariant.
                #allow_dep
                #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::cmp::PartialOrd, ::core::cmp::Ord, ::core::hash::Hash)]
                #[repr(transparent)]
                #vis struct #ref_name<'a>(
                    ::verin::Refined<&'a ::core::primitive::str, ::verin::StrRule<#inner_pred_ty>>,
                );
            },
            quote! {
                impl ::verin::__private::vstd::view::View for #ref_name<'_> {
                    type V = ::verin::__private::vstd::seq::Seq<::core::primitive::u8>;

                    closed spec fn view(&self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::u8> {
                        ::verin::__private::vstd::utf8::encode_utf8(self.0.spec_inner()@)
                    }
                }

                #[allow(clippy::same_name_method)]
                impl<'a> #ref_name<'a> {
                    /// Mathematical sequence of Unicode scalar values carried by this borrowed view.
                    #vis closed spec fn spec_chars(&self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::char> {
                        self.0.spec_inner()@
                    }

                    #[verifier::type_invariant]
                    spec fn verin_type_invariant(self) -> ::core::primitive::bool {
                        <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(
                            self.0.spec_inner()@
                        )
                    }

                    /// Validate a borrowed `&str` without copying the text.
                    ///
                    /// The checks themselves can still allocate, for example for an error.
                    #[inline]
                    #vis fn try_new(#raw_var: &'a ::core::primitive::str) -> (#out_var: ::core::result::Result<Self, #borrowed_err_ty>)
                        ensures
                            #out_var matches ::core::result::Result::Ok(#res_var) #imp (
                                #res_var.spec_chars() == #raw_var@
                                && #res_var@ == ::verin::__private::vstd::utf8::encode_utf8(#raw_var@)
                                && <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#res_var.spec_chars())
                            ),
                            #out_var matches ::core::result::Result::Err(_) #imp !<#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(
                                #raw_var@
                            ),
                            #borrowed_rejected
                    {
                        match #borrowed_try_new_call {
                            ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                            ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(#borrowed_err_match),
                        }
                    }

                    /// Borrow the validated string slice, exposing the carried invariant to Z3.
                    #[inline]
                    #[must_use]
                    #vis const fn as_str(&self) -> (#out_var: &'a ::core::primitive::str)
                        ensures
                            #out_var@ == self.spec_chars(),
                            #out_var.spec_bytes() == self@,
                            <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#out_var@),
                    {
                        proof {
                            ::verin::__private::vstd::prelude::use_type_invariant(self);
                        }
                        self.0.verus_as_str_ref()
                    }
                }
            },
            quote! {
                /// Obtain a zero-cost, proof-carrying borrowed view of `self`.
                #[inline]
                #[must_use]
                #vis fn as_domain_ref(&self) -> (#out_var: #ref_name<'_>)
                    ensures
                        #out_var@ == self@,
                        #out_var.spec_chars() == self.spec_chars(),
                {
                    proof {
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    #ref_name(self.0.verus_as_str_refined())
                }
            },
        )
    } else {
        (quote! {}, quote! {}, quote! {})
    };

    let ex_err_spec = emit_ex_type_spec(err_name);
    let ex_ref_err_spec = ref_err_name.map(emit_ex_type_spec);

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #allow_dep
                #(#verus_attrs)*
                #[repr(transparent)]
                #vis struct #name(::verin::Refined<::verin::__private::String, ::verin::StrRule<#inner_pred_ty>>);

                #borrowed_struct_def
            }

            #ex_err_spec
            #ex_ref_err_spec

            #allow_dep
            const _: () = {
                #anon_traits
                use ::verin::__private::vstd::string::StringSliceAdditionalSpecFns as _;
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    #verified_clone_impl
                    #borrowed_verus_impl

                    impl ::verin::__private::vstd::view::View for #name {
                        type V = ::verin::__private::vstd::seq::Seq<::core::primitive::u8>;

                        closed spec fn view(&self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::u8> {
                            ::verin::__private::vstd::utf8::encode_utf8(self.0.spec_inner()@)
                        }
                    }

                    #[allow(clippy::same_name_method)]
                    impl #name {
                        /// Mathematical sequence of Unicode scalar values carried by this string domain.
                        ///
                        /// Kept `pub` (inherent to `#name`, ghost-only) because `Clone::clone`
                        /// is a public trait method whose `ensures` clause cites `spec_chars`.
                        pub closed spec fn spec_chars(&self) -> ::verin::__private::vstd::seq::Seq<::core::primitive::char> {
                            self.0.spec_inner()@
                        }

                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> ::core::primitive::bool {
                            <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(
                                self.0.spec_inner()@
                            )
                        }

                        /// Validate `raw` against the string domain invariant and construct `Self`.
                        #[inline]
                        #vis fn try_new(#raw_var: ::verin::__private::String) -> (#out_var: ::core::result::Result<Self, #err_name>)
                            ensures
                                #try_new_ensures
                                #try_new_rejected
                        {
                            #norm_stmts
                            match #verus_try_new_call {
                                ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                                ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(match #err_var {
                                    #(#map_arms)*
                                }),
                            }
                        }

                        /// Zero-cost shared `&str` borrow exposing the carried string invariant to Z3.
                        #[inline]
                        #[must_use]
                        #vis fn as_str(&self) -> (#out_var: &::core::primitive::str)
                            ensures
                                #out_var@ == self.spec_chars(),
                                #out_var.spec_bytes() == self@,
                                <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            self.0.verus_as_str()
                        }

                        /// Zero-cost shared borrow of the underlying `String`.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> (#out_var: &::verin::__private::String)
                            ensures
                                #out_var@ == self.spec_chars(),
                                ::verin::__private::vstd::utf8::encode_utf8(#out_var@) == self@,
                                <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying `String`.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> (#out_var: ::verin::__private::String)
                            ensures
                                #out_var@ == self.spec_chars(),
                                ::verin::__private::vstd::utf8::encode_utf8(#out_var@) == self@,
                                <#inner_pred_ty as ::verin::__private::__verus_internal::VerusStrPred>::spec_str_holds(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            ::verin::Refined::into_inner(self.0)
                        }

                        #as_domain_ref_method
                    }
                }
            };
        }
    }
}

/// Emit automatic Verus `#[verifier::type_invariant]` + `View<V = Seq<T>>`
/// verification for `Vec<T>` domains (`len(...)`, `distinct`, or both).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_vec_verus(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    attrs: &[Attribute],
    inner_ty: &Type,
    elem_ty: &Type,
    pred_ty: &TokenStream,
    err_name: &Ident,
    kind: VecVerusKind<'_>,
) -> TokenStream {
    let imp = verus_implies();
    let anon_traits = verus_anon_trait_imports();
    let open_vis = open_spec_vis(vis);
    let (verus_attrs, emit_verified_clone, clone_witness) = strip_non_copy_clone_derive(attrs);
    let allow_dep = crate::deprecated_allow_attr(crate::has_deprecated_attr(attrs));
    let is_generic = !generics.params.is_empty();
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(err_name));
    crate::collect_generics_idents(generics, &mut reserved);
    collect_token_idents(quote!(#inner_ty #elem_ty #pred_ty), &mut reserved);
    match kind {
        VecVerusKind::Len(min, max) | VecVerusKind::LenDistinct(min, max) => {
            min.collect_idents(&mut reserved);
            max.collect_idents(&mut reserved);
        }
        VecVerusKind::Distinct => {}
    }
    let hidden = crate::model::has_macro_call(quote!(#generics #base_where #inner_ty #pred_ty));
    let binding = bindings(hidden, &reserved);
    let seq_var = binding("seq");
    let raw_var = binding("raw");
    let item_var = binding("item");
    let out_var = binding("out");
    let res_var = binding("res");
    let refined_var = binding("refined");
    let next_var = binding("next");
    let err_var = binding("err");
    let actual_var = binding("actual");
    let index_var = binding("index");
    let j_var = binding("j");
    let verus_masks = crate::emit_local_masks(&[
        &seq_var,
        &raw_var,
        &item_var,
        &out_var,
        &res_var,
        &refined_var,
        &next_var,
        &err_var,
        &actual_var,
        &index_var,
        &j_var,
    ]);
    let struct_where = if is_generic {
        crate::extend_where_clause(
            base_where,
            &[quote!(#elem_ty: ::verin::Value), quote!(#inner_ty: ::verin::Value)],
        )
    } else {
        TokenStream::new()
    };
    let clone_where = if is_generic {
        let mut extra: Vec<TokenStream> = generics
            .type_params()
            .map(|tp| {
                let ident = &tp.ident;
                quote!(#ident: ::core::clone::Clone)
            })
            .collect();
        extra.push(quote!(#elem_ty: ::verin::Value + ::core::clone::Clone));
        extra.push(quote!(#inner_ty: ::verin::Value));
        crate::extend_where_clause(base_where, &extra)
    } else {
        TokenStream::new()
    };
    let push_where = if is_generic {
        quote! { where #elem_ty: ::core::clone::Clone }
    } else {
        TokenStream::new()
    };
    let reject_recursive_attrs: Vec<TokenStream> = generics
        .type_params()
        .map(|tp| {
            let ident = &tp.ident;
            quote! { #[verifier::reject_recursive_types(#ident)] }
        })
        .collect();

    let (
        inv_on_seq,
        needs_eq,
        is_non_empty,
        try_new_err_ensures,
        try_push_err_ensures,
        map_err_expr,
    ) = match kind {
        VecVerusKind::Len(min, max) => {
            let min_e = min.verus_usize_expr(name);
            let max_e = max.verus_usize_expr(name);
            (
                quote! {
                    (#min_e as ::verin::__private::vstd::prelude::int) <= #seq_var.len()
                        && #seq_var.len() <= (#max_e as ::verin::__private::vstd::prelude::int)
                },
                false,
                min.lit_value().is_some_and(|m| m >= 1),
                quote! {
                    #out_var matches ::core::result::Result::Err(#err_name::Len { actual: #actual_var }) #imp (
                        (#actual_var as ::verin::__private::vstd::prelude::int) == #raw_var@.len()
                        && (#raw_var@.len() < (#min_e as ::verin::__private::vstd::prelude::int)
                            || #raw_var@.len() > (#max_e as ::verin::__private::vstd::prelude::int))
                    ),
                },
                quote! {
                    #out_var matches ::core::result::Result::Err(#err_name::Len { actual: #actual_var }) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                        && ::verin::__private::vstd::prelude::old(self)@.len() == (#max_e as ::verin::__private::vstd::prelude::int)
                        && (#actual_var as ::verin::__private::vstd::prelude::int) == (
                            if #max_e == ::core::primitive::usize::MAX {
                                ::core::primitive::usize::MAX as ::verin::__private::vstd::prelude::int
                            } else {
                                (#max_e as ::verin::__private::vstd::prelude::int) + 1
                            }
                        )
                    ),
                },
                quote! {
                    match #err_var {
                        ::verin::LenError { actual: #actual_var } => #err_name::Len { actual: #actual_var },
                    }
                },
            )
        }
        VecVerusKind::Distinct => (
            quote! {
                ::verin::__private::__verus_internal::spec_distinct(#seq_var)
            },
            true,
            false,
            quote! {
                #out_var matches ::core::result::Result::Err(#err_name::Duplicate { index: #index_var }) #imp (
                    !::verin::__private::__verus_internal::spec_distinct(#raw_var@)
                    && 0 <= (#index_var as ::verin::__private::vstd::prelude::int)
                    && (#index_var as ::verin::__private::vstd::prelude::int) < #raw_var@.len()
                    && ::verin::__private::__verus_internal::spec_distinct(
                        #raw_var@.subrange(0, #index_var as ::verin::__private::vstd::prelude::int)
                    )
                    && (exists|#j_var: ::verin::__private::vstd::prelude::int|
                        0 <= #j_var && #j_var < (#index_var as ::verin::__private::vstd::prelude::int)
                        && #[trigger] #raw_var@[#j_var] == #raw_var@[#index_var as ::verin::__private::vstd::prelude::int])
                ),
            },
            quote! {
                #out_var matches ::core::result::Result::Err(#err_name::Duplicate { index: #index_var }) #imp (
                    final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                    && !::verin::__private::__verus_internal::spec_distinct(::verin::__private::vstd::prelude::old(self)@.push(#item_var))
                    && (#index_var as ::verin::__private::vstd::prelude::int) == ::verin::__private::vstd::prelude::old(self)@.len()
                ),
            },
            quote! {
                match #err_var {
                    ::verin::DuplicateError { index: #index_var } => #err_name::Duplicate { index: #index_var },
                }
            },
        ),
        VecVerusKind::LenDistinct(min, max) => {
            let min_e = min.verus_usize_expr(name);
            let max_e = max.verus_usize_expr(name);
            (
                quote! {
                    (#min_e as ::verin::__private::vstd::prelude::int) <= #seq_var.len()
                        && #seq_var.len() <= (#max_e as ::verin::__private::vstd::prelude::int)
                        && ::verin::__private::__verus_internal::spec_distinct(#seq_var)
                },
                true,
                min.lit_value().is_some_and(|m| m >= 1),
                quote! {
                    #out_var matches ::core::result::Result::Err(#err_name::Len { actual: #actual_var }) #imp (
                        (#actual_var as ::verin::__private::vstd::prelude::int) == #raw_var@.len()
                        && (#raw_var@.len() < (#min_e as ::verin::__private::vstd::prelude::int)
                            || #raw_var@.len() > (#max_e as ::verin::__private::vstd::prelude::int))
                    ),
                    #out_var matches ::core::result::Result::Err(#err_name::Duplicate { index: #index_var }) #imp (
                        (#min_e as ::verin::__private::vstd::prelude::int) <= #raw_var@.len()
                        && #raw_var@.len() <= (#max_e as ::verin::__private::vstd::prelude::int)
                        && !::verin::__private::__verus_internal::spec_distinct(#raw_var@)
                        && 0 <= (#index_var as ::verin::__private::vstd::prelude::int)
                        && (#index_var as ::verin::__private::vstd::prelude::int) < #raw_var@.len()
                        && ::verin::__private::__verus_internal::spec_distinct(
                            #raw_var@.subrange(0, #index_var as ::verin::__private::vstd::prelude::int)
                        )
                        && (exists|#j_var: ::verin::__private::vstd::prelude::int|
                            0 <= #j_var && #j_var < (#index_var as ::verin::__private::vstd::prelude::int)
                            && #[trigger] #raw_var@[#j_var] == #raw_var@[#index_var as ::verin::__private::vstd::prelude::int])
                    ),
                },
                quote! {
                    #out_var matches ::core::result::Result::Err(#err_name::Len { actual: #actual_var }) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                        && ::verin::__private::vstd::prelude::old(self)@.len() == (#max_e as ::verin::__private::vstd::prelude::int)
                        && (#actual_var as ::verin::__private::vstd::prelude::int) == (
                            if #max_e == ::core::primitive::usize::MAX {
                                ::core::primitive::usize::MAX as ::verin::__private::vstd::prelude::int
                            } else {
                                (#max_e as ::verin::__private::vstd::prelude::int) + 1
                            }
                        )
                    ),
                    #out_var matches ::core::result::Result::Err(#err_name::Duplicate { index: #index_var }) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                        && ::verin::__private::vstd::prelude::old(self)@.len() < (#max_e as ::verin::__private::vstd::prelude::int)
                        && !::verin::__private::__verus_internal::spec_distinct(::verin::__private::vstd::prelude::old(self)@.push(#item_var))
                        && (#index_var as ::verin::__private::vstd::prelude::int) == ::verin::__private::vstd::prelude::old(self)@.len()
                    ),
                },
                quote! {
                    match #err_var {
                        ::verin::Either::Left(::verin::LenError { actual: #actual_var }) => #err_name::Len { actual: #actual_var },
                        ::verin::Either::Right(::verin::DuplicateError { index: #index_var }) => #err_name::Duplicate { index: #index_var },
                    }
                },
            )
        }
    };

    let broadcast_eq = if needs_eq {
        quote! {
            broadcast use ::verin::__private::vstd::laws_eq::group_laws_eq;
        }
    } else {
        quote! {}
    };
    let try_new_where = if needs_eq {
        distinct_eq_where(elem_ty)
    } else {
        quote! {}
    };
    let try_new_requires = if needs_eq {
        quote! {
            requires
                ::verin::__private::vstd::laws_eq::obeys_concrete_eq::<#elem_ty>(),
        }
    } else {
        quote! {}
    };

    let verified_clone_impl = if emit_verified_clone {
        if needs_eq {
            let (bound, law) = clone_eq_law(elem_ty);
            quote! {
                impl #impl_generics ::core::clone::Clone for #name #ty_generics where #bound {
                    #[inline]
                    fn clone(&self) -> (#out_var: Self)
                        ensures
                            #out_var@ == self@,
                    {
                        proof {
                            #law
                            ::verin::__private::vstd::prelude::use_type_invariant(self);
                        }
                        Self(self.0.verus_clone_eq())
                    }
                }
            }
        } else {
            quote! {
                impl #impl_generics ::core::clone::Clone for #name #ty_generics #clone_where {
                    #[inline]
                    fn clone(&self) -> (#out_var: Self)
                        ensures
                            #out_var@.len() == self@.len(),
                            forall|#j_var: ::verin::__private::vstd::prelude::int|
                                0 <= #j_var && #j_var < self@.len() #imp
                                ::verin::__private::vstd::pervasive::cloned(
                                    self@[#j_var],
                                    #[trigger] #out_var@[#j_var],
                                ),
                            ::verin::__private::vstd::pervasive::obeys_clone_eq::<#elem_ty>() #imp
                                #out_var@ == self@,
                    {
                        proof {
                            ::verin::__private::vstd::prelude::use_type_invariant(self);
                        }
                        Self(self.0.verus_clone_len())
                    }
                }
            }
        }
    } else {
        quote! {}
    };

    let non_empty_methods = if is_non_empty {
        quote! {
            /// Verified panic-free borrow of the first item (`len >= 1` is guaranteed).
            #[inline]
            #[must_use]
            #vis fn first(&self) -> (#out_var: &#elem_ty)
                ensures
                    self@.len() >= 1,
                    Self::spec_invariant(self@),
                    *#out_var == self@[0],
            {
                proof {
                    ::verin::__private::vstd::prelude::use_type_invariant(self);
                }
                self.0.verus_first()
            }

            /// Verified panic-free borrow of the last item (`len >= 1` is guaranteed).
            #[inline]
            #[must_use]
            #vis fn last(&self) -> (#out_var: &#elem_ty)
                ensures
                    self@.len() >= 1,
                    Self::spec_invariant(self@),
                    *#out_var == self@[self@.len() - 1],
            {
                proof {
                    ::verin::__private::vstd::prelude::use_type_invariant(self);
                }
                self.0.verus_last()
            }
        }
    } else {
        quote! {}
    };

    let try_push_method = if needs_eq {
        quote! {
            /// Push `item` while preserving all collection invariants atomically.
            #[inline]
            #vis fn try_push(&mut self, #item_var: #elem_ty) -> (#out_var: ::core::result::Result<(), #err_name>)
                #try_new_where
                requires
                    ::verin::__private::vstd::laws_eq::obeys_concrete_eq::<#elem_ty>(),
                    ::verin::__private::vstd::pervasive::obeys_clone_eq::<#elem_ty>(),
                ensures
                    Self::spec_invariant(final(self)@),
                    #out_var matches ::core::result::Result::Ok(()) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@.push(#item_var)
                    ),
                    #out_var matches ::core::result::Result::Err(_) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                        && !Self::spec_invariant(::verin::__private::vstd::prelude::old(self)@.push(#item_var))
                    ),
                    #try_push_err_ensures
            {
                proof {
                    #broadcast_eq
                    ::verin::__private::vstd::prelude::use_type_invariant(&*self);
                }
                match ::verin::Refined::<#inner_ty, #pred_ty>::verus_try_push_cloned(&self.0, #item_var) {
                    ::core::result::Result::Ok(#next_var) => {
                        *self = Self(#next_var);
                        ::core::result::Result::Ok(())
                    }
                    ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(#map_err_expr),
                }
            }
        }
    } else {
        quote! {
            /// Push `item` while preserving all collection invariants atomically.
            #[inline]
            #vis fn try_push(&mut self, #item_var: #elem_ty) -> (#out_var: ::core::result::Result<(), #err_name>)
                #push_where
                ensures
                    Self::spec_invariant(final(self)@),
                    #out_var matches ::core::result::Result::Ok(()) #imp (
                        final(self)@.len() == ::verin::__private::vstd::prelude::old(self)@.len() + 1
                        && final(self)@[::verin::__private::vstd::prelude::old(self)@.len() as ::verin::__private::vstd::prelude::int] == #item_var
                        && (forall|#j_var: ::verin::__private::vstd::prelude::int|
                            0 <= #j_var && #j_var < ::verin::__private::vstd::prelude::old(self)@.len() #imp
                            ::verin::__private::vstd::pervasive::cloned(
                                ::verin::__private::vstd::prelude::old(self)@[#j_var],
                                #[trigger] final(self)@[#j_var],
                            ))
                        && (::verin::__private::vstd::pervasive::obeys_clone_eq::<#elem_ty>() #imp
                            final(self)@ == ::verin::__private::vstd::prelude::old(self)@.push(#item_var))
                    ),
                    #out_var matches ::core::result::Result::Err(_) #imp (
                        final(self)@ == ::verin::__private::vstd::prelude::old(self)@
                        && !Self::spec_invariant(::verin::__private::vstd::prelude::old(self)@.push(#item_var))
                    ),
                    #try_push_err_ensures
            {
                proof {
                    #broadcast_eq
                    ::verin::__private::vstd::prelude::use_type_invariant(&*self);
                }
                match ::verin::Refined::<#inner_ty, #pred_ty>::verus_try_push_cloned(&self.0, #item_var) {
                    ::core::result::Result::Ok(#next_var) => {
                        *self = Self(#next_var);
                        ::core::result::Result::Ok(())
                    }
                    ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(#map_err_expr),
                }
            }
        }
    };

    let lt = &generics.lt_token;
    let params = &generics.params;
    let gt = &generics.gt_token;
    let ex_err_spec = emit_ex_type_spec(err_name);

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #allow_dep
                #(#verus_attrs)*
                #(#reject_recursive_attrs)*
                #[repr(transparent)]
                #vis struct #name #lt #params #gt (::verin::Refined<#inner_ty, #pred_ty>) #struct_where;
            }

            #ex_err_spec

            #allow_dep
            const _: () = {
                #anon_traits
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    #verified_clone_impl

                    impl #impl_generics ::verin::__private::vstd::view::View for #name #ty_generics #struct_where {
                        type V = ::verin::__private::vstd::seq::Seq<#elem_ty>;

                        closed spec fn view(&self) -> ::verin::__private::vstd::seq::Seq<#elem_ty> {
                            self.0.spec_inner()@
                        }
                    }

                    #[allow(clippy::same_name_method)]
                    impl #impl_generics #name #ty_generics #struct_where {
                        /// Specification predicate defining the collection domain invariant.
                        #open_vis spec fn spec_invariant(#seq_var: ::verin::__private::vstd::seq::Seq<#elem_ty>) -> ::core::primitive::bool {
                            #inv_on_seq
                        }

                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> ::core::primitive::bool {
                            Self::spec_invariant(self.0.spec_inner()@)
                        }

                        /// Validate `raw` against the collection invariant and construct `Self`.
                        #[inline]
                        #vis fn try_new(#raw_var: #inner_ty) -> (#out_var: ::core::result::Result<Self, #err_name>)
                            #try_new_where
                            #try_new_requires
                            ensures
                                #out_var matches ::core::result::Result::Ok(#res_var) #imp (
                                    #res_var@ == #raw_var@
                                    && Self::spec_invariant(#res_var@)
                                ),
                                #out_var matches ::core::result::Result::Err(_) #imp !Self::spec_invariant(#raw_var@),
                                #try_new_err_ensures
                        {
                            #broadcast_eq
                            match ::verin::Refined::<#inner_ty, #pred_ty>::verus_try_new(#raw_var) {
                                ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                                ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(#map_err_expr),
                            }
                        }

                        #try_push_method

                        /// Zero-cost shared borrow of the underlying vector.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> (#out_var: &#inner_ty)
                            ensures
                                #out_var@ == self@,
                                Self::spec_invariant(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying vector.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> (#out_var: #inner_ty)
                            ensures
                                #out_var@ == self@,
                                Self::spec_invariant(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            ::verin::Refined::into_inner(self.0)
                        }

                        #non_empty_methods
                    }
                }
            };
        }
    }
}

/// Emit automatic Verus `#[verifier::type_invariant]` + `View<V = Map<K, V>>`
/// verification for `BTreeMap<K, V>` `len(min..=max)` domains.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_map_verus(
    vis: &Visibility,
    name: &Ident,
    generics: &syn::Generics,
    attrs: &[Attribute],
    inner_ty: &Type,
    key_ty: &Type,
    val_ty: &Type,
    min: &UsizeBound,
    max: &UsizeBound,
    err_name: &Ident,
) -> TokenStream {
    let imp = verus_implies();
    let anon_traits = verus_anon_trait_imports();
    let open_vis = open_spec_vis(vis);
    let (verus_attrs, emit_verified_clone, clone_witness) = strip_non_copy_clone_derive(attrs);
    let allow_dep = crate::deprecated_allow_attr(crate::has_deprecated_attr(attrs));
    let min_const = min.const_usize_arg(name);
    let max_const = max.const_usize_arg(name);
    let min_expr = min.verus_usize_expr(name);
    let max_expr = max.verus_usize_expr(name);
    let is_generic = !generics.params.is_empty();
    let (impl_generics, ty_generics, base_where) = generics.split_for_impl();
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    reserved.insert(crate::unraw_ident(err_name));
    crate::collect_generics_idents(generics, &mut reserved);
    collect_token_idents(quote!(#inner_ty #key_ty #val_ty), &mut reserved);
    min.collect_idents(&mut reserved);
    max.collect_idents(&mut reserved);
    let hidden =
        crate::model::has_macro_call(quote!(#generics #base_where #inner_ty #min_const #max_const));
    let binding = bindings(hidden, &reserved);
    let m_var = binding("m");
    let raw_var = binding("raw");
    let out_var = binding("out");
    let res_var = binding("res");
    let refined_var = binding("refined");
    let actual_var = binding("actual");
    let key_var = binding("key");
    let verus_masks = crate::emit_local_masks(&[
        &m_var,
        &raw_var,
        &out_var,
        &res_var,
        &refined_var,
        &actual_var,
        &key_var,
    ]);
    let struct_where = if is_generic {
        crate::extend_where_clause(
            base_where,
            &[
                quote!(#key_ty: ::verin::Value),
                quote!(#key_ty: ::core::cmp::Ord),
                quote!(#val_ty: ::verin::Value),
                quote!(#inner_ty: ::verin::Value),
            ],
        )
    } else {
        TokenStream::new()
    };
    let (key_bound, key_law) = clone_eq_law(key_ty);
    let clone_where = if is_generic {
        let mut extra: Vec<TokenStream> = generics
            .type_params()
            .map(|tp| {
                let ident = &tp.ident;
                quote!(#ident: ::core::clone::Clone)
            })
            .collect();
        extra.push(quote!(#key_ty: ::verin::Value));
        extra.push(quote!(#key_ty: ::core::cmp::Ord));
        extra.push(quote!(#val_ty: ::verin::Value + ::core::clone::Clone));
        extra.push(quote!(#inner_ty: ::verin::Value));
        extra.push(key_bound);
        crate::extend_where_clause(base_where, &extra)
    } else {
        quote! { where #key_bound }
    };

    let reject_recursive_attrs: Vec<TokenStream> = generics
        .type_params()
        .map(|tp| {
            let ident = &tp.ident;
            quote! { #[verifier::reject_recursive_types(#ident)] }
        })
        .collect();

    let verified_clone_impl = if emit_verified_clone {
        quote! {
            impl #impl_generics ::core::clone::Clone for #name #ty_generics #clone_where {
                #[inline]
                fn clone(&self) -> (#out_var: Self)
                    ensures
                        #out_var@.dom() == self@.dom(),
                        #out_var@.len() == self@.len(),
                        forall|#key_var: #key_ty| self@.dom().contains(#key_var) #imp
                            ::verin::__private::vstd::pervasive::cloned(
                                self@[#key_var],
                                #[trigger] #out_var@[#key_var],
                            ),
                        ::verin::__private::vstd::pervasive::obeys_clone_eq::<#val_ty>() #imp
                            #out_var@ == self@,
                {
                    proof {
                        #key_law
                        ::verin::__private::vstd::prelude::use_type_invariant(self);
                    }
                    Self(self.0.verus_clone_map())
                }
            }
        }
    } else {
        quote! {}
    };

    let lt = &generics.lt_token;
    let params = &generics.params;
    let gt = &generics.gt_token;
    let ex_err_spec = emit_ex_type_spec(err_name);

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #allow_dep
                #(#verus_attrs)*
                #(#reject_recursive_attrs)*
                #[repr(transparent)]
                #vis struct #name #lt #params #gt (::verin::Refined<#inner_ty, ::verin::LenEntries<#min_const, #max_const>>) #struct_where;
            }

            #ex_err_spec

            #allow_dep
            const _: () = {
                #anon_traits
                #verus_masks
                #clone_witness

                ::verin::__private::verus! {
                    impl #impl_generics ::verin::__private::vstd::view::View for #name #ty_generics #struct_where {
                        type V = ::verin::__private::vstd::map::Map<#key_ty, #val_ty>;

                        closed spec fn view(&self) -> ::verin::__private::vstd::map::Map<#key_ty, #val_ty> {
                            self.0.spec_inner()@
                        }
                    }

                    #verified_clone_impl

                    #[allow(clippy::same_name_method)]
                    impl #impl_generics #name #ty_generics #struct_where {
                        /// Mathematical invariant carried by this map domain type.
                        #open_vis spec fn spec_invariant(
                            #m_var: ::verin::__private::vstd::map::Map<#key_ty, #val_ty>,
                        ) -> ::core::primitive::bool {
                            (#min_expr as ::verin::__private::vstd::prelude::nat) <= #m_var.len()
                                && #m_var.len() <= (#max_expr as ::verin::__private::vstd::prelude::nat)
                        }

                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> ::core::primitive::bool {
                            Self::spec_invariant(self.0.spec_inner()@)
                        }

                        /// Validate `raw` against the map entry-count invariant and construct `Self`.
                        #[inline]
                        #vis fn try_new(#raw_var: #inner_ty) -> (#out_var: ::core::result::Result<Self, #err_name>)
                            requires
                                ::verin::__private::vstd::std_specs::btree::key_obeys_cmp_spec::<#key_ty>(),
                            ensures
                                #out_var matches ::core::result::Result::Ok(#res_var) #imp (
                                    #res_var@ == #raw_var@
                                    && Self::spec_invariant(#res_var@)
                                ),
                                #out_var matches ::core::result::Result::Err(#err_name::Len { actual: #actual_var }) #imp (
                                    (#actual_var as ::verin::__private::vstd::prelude::nat) == #raw_var@.len()
                                    && !Self::spec_invariant(#raw_var@)
                                ),
                        {
                            broadcast use ::verin::__private::vstd::std_specs::btree::group_btree_axioms;
                            match ::verin::Refined::<#inner_ty, ::verin::LenEntries<#min_const, #max_const>>::verus_try_new(#raw_var) {
                                ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                                ::core::result::Result::Err(::verin::LenError { actual: #actual_var }) => {
                                    ::core::result::Result::Err(#err_name::Len { actual: #actual_var })
                                }
                            }
                        }

                        /// Entry count exposing the carried `min..=max` invariant to Z3.
                        #[inline]
                        #[must_use]
                        #vis fn len(&self) -> (#out_var: ::core::primitive::usize)
                            requires
                                ::verin::__private::vstd::std_specs::btree::key_obeys_cmp_spec::<#key_ty>(),
                            ensures
                                (#out_var as ::verin::__private::vstd::prelude::nat) == self@.len(),
                                Self::spec_invariant(self@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            self.0.verus_len()
                        }

                        /// Returns `true` when the map has zero entries.
                        #[inline]
                        #[must_use]
                        #vis fn is_empty(&self) -> (#out_var: ::core::primitive::bool)
                            requires
                                ::verin::__private::vstd::std_specs::btree::key_obeys_cmp_spec::<#key_ty>(),
                            ensures
                                #out_var == (self@.len() == 0),
                                Self::spec_invariant(self@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            self.0.verus_is_empty()
                        }

                        /// Zero-cost shared borrow of the underlying map.
                        #[inline]
                        #[must_use]
                        #vis const fn as_inner(&self) -> (#out_var: &#inner_ty)
                            ensures
                                #out_var@ == self@,
                                Self::spec_invariant(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(self);
                            }
                            ::verin::Refined::as_inner(&self.0)
                        }

                        /// Consume this domain value and return the underlying map.
                        #[inline]
                        #[must_use]
                        #vis fn into_inner(self) -> (#out_var: #inner_ty)
                            ensures
                                #out_var@ == self@,
                                Self::spec_invariant(#out_var@),
                        {
                            proof {
                                ::verin::__private::vstd::prelude::use_type_invariant(&self);
                            }
                            ::verin::Refined::into_inner(self.0)
                        }
                    }
                }
            };
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod test_support {
    use proc_macro2::{TokenStream, TokenTree};

    /// Inspect how an expansion provides `Clone` for error enum `name`:
    /// `(derived_clone, plain_impls, verus_proved_impls, verus_bridges)`.
    pub(crate) fn error_clone_sources(
        tokens: &TokenStream,
        name: &str,
    ) -> (bool, usize, usize, usize) {
        let text = tokens.to_string();
        let (before, _) = text.split_once(&format!(" enum {name} {{")).unwrap();
        let (_, derive) = before.rsplit_once("derive (").unwrap();
        let head = format!("Clone for {name} {{");
        let plain = branches(tokens.clone(), "__verin_if_not_verus");
        let verus = branches(tokens.clone(), "__verin_if_verus");
        let has_ensures = |imp: &&str| {
            let (_, contract) = imp.split_once("ensures").unwrap_or_default();
            contract.contains("== * self ,")
        };
        (
            derive.contains(":: core :: clone :: Clone"),
            plain.matches(&head).count(),
            verus.split(&head).skip(1).filter(has_ensures).count(),
            text.matches(&format!("({name}) ;")).count(),
        )
    }

    fn branches(tokens: TokenStream, name: &str) -> String {
        let items: Vec<TokenTree> = tokens.into_iter().collect();
        let mut out = String::new();
        for (index, item) in items.iter().enumerate() {
            let TokenTree::Group(group) = item else { continue };
            let before = &items[..index];
            if matches!(before, [.., TokenTree::Ident(id), TokenTree::Punct(_)] if id == name) {
                out.push_str(&group.stream().to_string());
            } else {
                out.push_str(&branches(group.stream(), name));
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod collect_token_idents {
        use std::collections::BTreeSet;

        use quote::quote;

        use super::super::collect_token_idents;

        #[test]
        fn collects_flat_and_nested_idents_stripping_raw_prefix() {
            let mut out = BTreeSet::new();
            collect_token_idents(quote!(Self::spec_check(r#match, [super::alpha + 1])), &mut out);
            assert!(out.contains("Self"));
            assert!(out.contains("spec_check"));
            assert!(out.contains("match"));
            assert!(out.contains("super"));
            assert!(out.contains("alpha"));
            assert_eq!(out.len(), 5);
        }
    }

    mod collect_model_method_idents {
        use std::collections::BTreeSet;

        use quote::{format_ident, quote};

        use super::super::{collect_error_method_idents, collect_model_method_idents};

        #[test]
        fn collects_self_owner_alias_and_angle_qualified_associated_methods() {
            let owner = format_ident!("Order");
            let mut out = BTreeSet::new();
            collect_model_method_idents(
                quote!(
                    free_spec(
                        Self::spec_a,
                        Order::spec_b,
                        self::Order::spec_self_owner,
                        crate::Order::r#spec_crate_owner,
                        <Self>::spec_angle_self,
                        <crate::bridge::ReExport>::spec_angle_reexport,
                        <Älias>::spec_unicode_alias,
                        Helpers::spec_upper_mod,
                        outer::Order::spec_nested_mod,
                        ::crate::Order::spec_abs_crate,
                        crate::spec_free,
                        super::spec_parent,
                        helpers::spec_helper,
                        Order : + spec_plus,
                        Order -> spec_arrow,
                        Order -> ::spec_ret,
                        Order => ::spec_arm,
                        a + ::spec_not_gt,
                        a > + : spec_not_c1,
                        a > : + spec_not_c2,
                        (Self::spec_nested)
                    )
                ),
                &owner,
                &format_ident!("OrderError"),
                &mut out,
            );
            assert!(out.contains("spec_a"));
            assert!(out.contains("spec_b"));
            assert!(out.contains("spec_self_owner"));
            assert!(out.contains("spec_crate_owner"));
            assert!(out.contains("spec_angle_self"));
            assert!(out.contains("spec_angle_reexport"));
            assert!(out.contains("spec_unicode_alias"));
            assert!(out.contains("spec_nested"));
            assert!(!out.contains("free_spec"));
            assert!(!out.contains("spec_upper_mod"));
            assert!(!out.contains("spec_nested_mod"));
            assert!(!out.contains("spec_abs_crate"));
            assert!(!out.contains("spec_free"));
            assert!(!out.contains("spec_parent"));
            assert!(!out.contains("spec_helper"));
            assert!(!out.contains("spec_ret"));
            assert!(!out.contains("spec_arm"));
            assert!(!out.contains("spec_not_gt"));
            assert!(!out.contains("spec_not_c1"));
            assert!(!out.contains("spec_not_c2"));
            assert_eq!(out.len(), 8);

            let lower_owner = format_ident!("order");
            let mut lower_out = BTreeSet::new();
            collect_model_method_idents(
                quote!(::order::spec_abs_lead),
                &lower_owner,
                &format_ident!("OrderError"),
                &mut lower_out,
            );
            collect_model_method_idents(
                quote!(>::spec_lead, order::spec_low, self + : order::spec_single_colon),
                &lower_owner,
                &format_ident!("OrderError"),
                &mut lower_out,
            );
            assert!(lower_out.contains("spec_lead"));
            assert!(lower_out.contains("spec_low"));
            assert!(!lower_out.contains("spec_abs_lead"));
            assert!(!lower_out.contains("spec_single_colon"));
        }

        #[test]
        fn assigns_bracketed_calls_to_named_owner() {
            let name = format_ident!("Order");
            let err_name = format_ident!("OrderError");
            for (tokens, on_model, on_error) in [
                (quote!(<Self>::spec_x), true, false),
                (quote!(<Order>::spec_x), true, false),
                (quote!(<r#Order>::spec_x), true, false),
                (quote!(<crate::Order>::spec_x), true, true),
                (quote!(<bridge::Order>::spec_x), true, true),
                (quote!(<OrderError>::spec_x), false, true),
                (quote!(<bridge::OrderError>::spec_x), true, true),
                (quote!(<Alias>::spec_x), true, true),
                (quote!(<crate::bridge::Alias>::spec_x), true, true),
                (quote!(crate::other::Order::spec_x), false, false),
                (quote!(crate::other::OrderError::spec_x), false, false),
            ] {
                let mut model = BTreeSet::new();
                let mut error = BTreeSet::new();
                collect_model_method_idents(tokens.clone(), &name, &err_name, &mut model);
                collect_error_method_idents(tokens.clone(), &name, &err_name, &mut error);
                assert_eq!(model.contains("spec_x"), on_model, "{tokens}");
                assert_eq!(error.contains("spec_x"), on_error, "{tokens}");
            }
        }
    }

    mod emit_eq_spec {
        use quote::{format_ident, quote};
        use syn::parse_quote;

        use super::super::{emit_eq_spec, has_std_eq_spec};

        fn emit(vis: &syn::Visibility, attrs: &[syn::Attribute]) -> String {
            let obeys = quote!(true);
            emit_eq_spec(
                vis,
                &format_ident!("Port"),
                attrs,
                &obeys,
                &format_ident!("other"),
                &quote!(self@ == other@),
            )
            .to_string()
        }

        #[test]
        fn states_equality_only_for_derived_partial_eq() {
            let public = parse_quote!(pub);
            for attr in [
                parse_quote!(#[derive(Debug, PartialEq, Eq)]),
                parse_quote!(#[derive(::core::cmp::PartialEq)]),
            ] {
                let spec = emit(&public, &[parse_quote!(#[must_use]), attr]);
                assert!(spec.contains("open spec fn eq_spec"));
                assert!(spec.contains("self @ == other @"));
            }
            for attr in [
                parse_quote!(#[derive(Debug, Eq)]),
                parse_quote!(#[derive(fake::PartialEq)]),
                parse_quote!(#[doc = "PartialEq"]),
            ] {
                assert_eq!(emit(&public, &[attr]), "");
            }
        }

        #[test]
        fn recognizes_only_standard_types() {
            for ty in [
                parse_quote!(u64),
                parse_quote!(Option<Vec<String>>),
                parse_quote!(r#Vec<r#bool>),
                parse_quote!(Option<(u64)>),
            ] {
                assert!(has_std_eq_spec(&ty));
            }
            for ty in [
                parse_quote!(Port),
                parse_quote!(Option<Port>),
                parse_quote!(Vec<'a>),
                parse_quote!(Box<u8>),
                parse_quote!(m::u8),
                parse_quote!(::String),
                parse_quote!(<u8 as Rule>::Out),
                parse_quote!((u8, u8)),
            ] {
                assert!(!has_std_eq_spec(&ty));
            }
        }

        #[test]
        fn keeps_private_type_spec_closed() {
            let spec = emit(&syn::Visibility::Inherited, &[parse_quote!(#[derive(PartialEq)])]);
            assert!(spec.contains("closed spec fn eq_spec"));
        }
    }

    mod strip_non_copy_clone_derive {
        use quote::quote;

        use super::super::strip_non_copy_clone_derive;

        #[test]
        fn strips_only_canonical_clone_and_ignores_non_canonical_aliases() {
            for attr in [
                syn::parse_quote!(#[derive(Clone)]),
                syn::parse_quote!(#[derive(core::clone::Clone)]),
                syn::parse_quote!(#[derive(core::prelude::v1::Clone)]),
                syn::parse_quote!(#[derive(std::prelude::rust_2015::Clone)]),
                syn::parse_quote!(#[derive(core::prelude::rust_2018::Clone)]),
                syn::parse_quote!(#[derive(core::prelude::rust_2021::Clone)]),
                syn::parse_quote!(#[derive(std::prelude::rust_2024::Clone)]),
                syn::parse_quote!(#[derive(::core::clone::Clone)]),
                syn::parse_quote!(#[::core::derive(Clone)]),
                syn::parse_quote!(#[::core::prelude::v1::derive(::std::clone::Clone)]),
                syn::parse_quote!(#[::core::derive(::core::clone::Clone)]),
                syn::parse_quote!(#[::std::derive(::core::prelude::v1::Clone)]),
            ] {
                let (kept, emit, witness) = strip_non_copy_clone_derive(&[attr]);
                assert!(emit);
                assert_eq!(kept.len(), 0);
                assert!(witness.to_string().contains("__VerinCloneWitness"));
            }

            for abs_copy_attr in [
                syn::parse_quote!(#[derive(Clone, ::core::marker::Copy)]),
                syn::parse_quote!(#[derive(Clone, ::std::marker::Copy)]),
                syn::parse_quote!(#[derive(Clone, ::core::prelude::v1::Copy)]),
                syn::parse_quote!(#[derive(::core::clone::Clone, ::std::prelude::rust_2024::Copy)]),
            ] {
                let (_, emit, witness) = strip_non_copy_clone_derive(&[abs_copy_attr]);
                assert!(!emit);
                assert!(witness.is_empty());
            }

            // Relative `Copy` paths (which may be shadowed by `Debug`/`PartialOrd`) do NOT
            // suppress verified `Clone`, and stay on `#[derive(...)]`.
            for rel_copy_attr in [
                syn::parse_quote!(#[derive(Clone, Copy)]),
                syn::parse_quote!(#[derive(::core::clone::Clone, core::marker::Copy)]),
                syn::parse_quote!(#[derive(::core::clone::Clone, std::prelude::v1::Copy)]),
                syn::parse_quote!(#[derive(fake::Copy, Clone)]),
            ] {
                let (kept, emit, _) = strip_non_copy_clone_derive(&[rel_copy_attr]);
                assert!(emit);
                assert_eq!(kept.len(), 1);
            }

            // Aliased/non-canonical `Clone` or `Copy` paths must NOT trigger stripping or suppression.
            for fake_clone in [
                syn::parse_quote!(#[derive(fake::Clone)]),
                syn::parse_quote!(#[derive(::Clone)]),
                syn::parse_quote!(#[derive(fake::clone::Clone)]),
                syn::parse_quote!(#[derive(core::fmt::Clone)]),
                syn::parse_quote!(#[derive(core::clone::Other)]),
                syn::parse_quote!(#[derive(fake::prelude::v1::Clone)]),
                syn::parse_quote!(#[derive(core::other::v1::Clone)]),
                syn::parse_quote!(#[derive(core::prelude::v2::Clone)]),
                syn::parse_quote!(#[derive(core::prelude::v1::Debug)]),
            ] {
                let (kept, emit, witness) =
                    strip_non_copy_clone_derive(std::slice::from_ref(&fake_clone));
                assert!(!emit, "must not strip non-canonical derive: {fake_clone:?}");
                assert_eq!(kept.len(), 1);
                assert!(witness.is_empty());
            }
        }

        #[test]
        fn witnesses_each_attribute_up_to_removed_derive() {
            let (kept, _, witness) = strip_non_copy_clone_derive(&[
                syn::parse_quote!(#[allow(dead_code)]),
                syn::parse_quote!(#[std::derive(Debug)]),
                syn::parse_quote!(#[serde(transparent)]),
                syn::parse_quote!(#[verifier::ext_equal]),
                syn::parse_quote!(#[allow::nested(x)]),
                syn::parse_quote!(#[::rustfmt::skip]),
                syn::parse_quote!(#[derive(Clone)]),
                syn::parse_quote!(#[late]),
                syn::parse_quote!(#[other::late]),
            ]);
            assert_eq!(kept.len(), 8);
            let derive = |attr, clone| {
                quote!(
                    const _: () = {
                        use #attr as __verin_attr;
                        use #clone as __VerinClone;
                        #[__verin_attr(__VerinClone)]
                        struct __VerinCallerClone;
                        const _: () = {
                            mod __verin_std {
                                pub(crate) use ::core::clone::Clone as __VerinClone;
                                pub(crate) use ::core::prelude::v1::derive as __verin_attr;
                            }
                            use __verin_std::*;
                            #[__verin_attr(__VerinClone)]
                            struct __VerinCloneWitness;
                        };
                    };
                )
            };
            let first = derive(quote!(std::derive), quote!(::core::clone::Clone));
            let last = derive(quote!(derive), quote!(Clone));
            let expected = quote!(
                #first
                const _: () = {
                    mod __verin_std {
                        pub(crate) use ::core::prelude::v1::derive as serde;
                    }
                    use __verin_std::*;
                    #[serde(::core::clone::Clone)]
                    struct __VerinHelperWitness;
                };
                const _: () = {
                    struct __VerinToolWitness {
                        #[verifier::ext_equal]
                        __verin_field: (),
                    }
                };
                const _: () = {
                    struct __VerinToolWitness {
                        #[allow::nested]
                        __verin_field: (),
                    }
                };
                const _: () = {
                    struct __VerinToolWitness {
                        #[::rustfmt::skip]
                        __verin_field: (),
                    }
                };
                #last
            );
            assert_eq!(witness.to_string(), expected.to_string());
        }
    }

    mod allocate_model_spec_getters {
        use std::collections::{BTreeMap, BTreeSet};

        use quote::format_ident;

        use super::super::allocate_model_spec_getters;

        #[test]
        fn produces_unique_permutation_invariant_getters() {
            let fields = [
                format_ident!("x"),
                format_ident!("x_"),
                format_ident!("spec_x"),
                format_ident!("check"),
            ];
            let mut reserved: BTreeSet<String> = fields.iter().map(crate::unraw_ident).collect();
            reserved.insert("spec_check".to_owned());
            let getters = allocate_model_spec_getters(&fields, &reserved);
            let names: Vec<String> = getters.iter().map(ToString::to_string).collect();
            let unique: BTreeSet<&String> = names.iter().collect();
            assert_eq!(unique.len(), fields.len());
            assert_eq!(names, vec!["spec_x__", "spec_x_", "spec_spec_x", "spec_check_"]);
            for name in &names {
                assert!(!reserved.contains(name));
            }

            let expected_map: BTreeMap<String, String> =
                fields.iter().map(crate::unraw_ident).zip(names).collect();
            let reversed: Vec<_> = fields.iter().rev().cloned().collect();
            let rev_getters = allocate_model_spec_getters(&reversed, &reserved);
            let rev_map: BTreeMap<String, String> = reversed
                .iter()
                .map(crate::unraw_ident)
                .zip(rev_getters.iter().map(ToString::to_string))
                .collect();
            assert_eq!(rev_map, expected_map);
        }
    }

    mod is_verus_int_key_type {
        use super::super::is_verus_int_key_type;

        #[test]
        fn accepts_only_unqualified_primitive_integer_types() {
            for ty_str in [
                "((::std::primitive::u8))",
                "i8",
                "i16",
                "i32",
                "i64",
                "i128",
                "isize",
                "u8",
                "u16",
                "u32",
                "u64",
                "u128",
                "usize",
                "core::primitive::u8",
                "::std::primitive::i32",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(is_verus_int_key_type(&ty), "expected int key: {ty_str}");
            }
            for ty_str in [
                "bool",
                "char",
                "String",
                "f64",
                "crate::primitive::u8",
                "core::other::u8",
                "core::<u8>::primitive::u8",
                "core::primitive::<u8>::u8",
                "<u8 as Into<u8>>::Output",
                "u8<i32>",
                "(u8,)",
                "MyType",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(!is_verus_int_key_type(&ty), "expected non-int key: {ty_str}");
            }
        }
    }

    mod is_verus_scalar_type {
        use super::super::is_verus_scalar_type;

        #[test]
        fn accepts_only_unqualified_primitive_scalar_types() {
            for ty_str in [
                "((::std::primitive::u8))",
                "bool",
                "char",
                "i8",
                "i16",
                "i32",
                "i64",
                "i128",
                "isize",
                "u8",
                "u16",
                "u32",
                "u64",
                "u128",
                "usize",
                "core::primitive::u8",
                "::std::primitive::bool",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(is_verus_scalar_type(&ty), "expected scalar: {ty_str}");
            }
            for ty_str in [
                "String",
                "f64",
                "crate::primitive::u8",
                "core::other::bool",
                "core::<u8>::primitive::bool",
                "core::primitive::<u8>::bool",
                "<u8 as Into<u8>>::Output",
                "u8<i32>",
                "(u8,)",
                "MyType",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(!is_verus_scalar_type(&ty), "expected non-scalar: {ty_str}");
            }
        }
    }

    mod is_std_string_type {
        use super::super::is_std_string_type;

        #[test]
        fn accepts_only_unqualified_alloc_or_std_string_paths() {
            for good in [
                "String",
                "alloc::string::String",
                "std::string::String",
                "::alloc::string::String",
                "::std::string::String",
            ] {
                let ty: syn::Type = syn::parse_str(good).unwrap();
                assert!(is_std_string_type(&ty), "expected std String: {good}");
            }
            for bad in [
                "my_mod::String",
                "my_mod::string::String",
                "std::other::String",
                "std<u8>::string::String",
                "std::string<u8>::String",
                "String<u8>",
                "std::string::Str",
                "<String as ToOwned>::Owned",
                "(String,)",
            ] {
                let ty: syn::Type = syn::parse_str(bad).unwrap();
                assert!(!is_std_string_type(&ty), "expected non-std String: {bad}");
            }
        }
    }

    mod is_verus_builtin_type {
        use super::super::is_verus_builtin_type;

        #[test]
        fn accepts_scalars_strings_and_recursively_valid_collections() {
            for ty_str in [
                "BTreeMap<u32, String>",
                "Vec<BTreeMap<u64, u8>>",
                "u32",
                "bool",
                "String",
                "std::string::String",
                "alloc::string::String",
                "Vec<u16>",
                "Vec<String>",
                "Vec<Vec<u8>>",
                "BTreeMap<u32, u64>",
                "std::collections::BTreeMap<u64, Vec<String>>",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(is_verus_builtin_type(&ty), "expected builtin: {ty_str}");
            }
            for ty_str in [
                "Custom",
                "Vec<Custom>",
                "BTreeMap<u32, Custom>",
                "(u8,)",
                "CustomItem",
                "my_mod::String",
                "my_mod::u32",
                "Vec<CustomItem>",
                "BTreeMap<bool, u64>",
                "BTreeMap<char, u64>",
                "BTreeMap<String, u64>",
                "BTreeMap<u32, CustomItem>",
                "<String as ToOwned>::Owned",
                "String<u8>",
                "(u8, u8)",
            ] {
                let ty: syn::Type = syn::parse_str(ty_str).unwrap();
                assert!(!is_verus_builtin_type(&ty), "expected non-builtin: {ty_str}");
            }
        }
    }

    mod verus_ext_eq {
        use super::super::verus_ext_eq;

        #[test]
        fn builds_joint_extensional_equality_token_sequence() {
            let ts = verus_ext_eq();
            assert_eq!(ts.clone().into_iter().count(), 3);
            assert_eq!(ts.to_string(), "=~=");
        }
    }

    mod verus_implies {
        use super::super::verus_implies;

        #[test]
        fn builds_joint_implication_token_sequence() {
            let ts = verus_implies();
            assert_eq!(ts.clone().into_iter().count(), 3);
            assert_eq!(ts.to_string(), "==>");
        }
    }

    mod open_spec_vis {
        use quote::quote;

        use super::super::{open_spec_vis, trait_open_spec_vis};

        #[test]
        fn maps_all_visibility_variants_for_caller_scope_open_spec() {
            let cases = [
                (quote!(pub), "pub open", "open"),
                (quote!(), "", "closed"),
                (quote!(pub(self)), "", "closed"),
                (
                    quote!(pub(crate)),
                    "# [allow (unreachable_pub)] pub open (crate)",
                    "open (crate)",
                ),
                (
                    quote!(pub(super)),
                    "# [allow (unreachable_pub)] pub open (super)",
                    "open (super)",
                ),
                (
                    quote!(pub(in crate::foo)),
                    "# [allow (unreachable_pub)] pub open (in crate :: foo)",
                    "open (in crate :: foo)",
                ),
            ];
            for (vis_ts, expected_open, expected_trait) in cases {
                let vis: syn::Visibility = syn::parse2(vis_ts).unwrap();
                assert_eq!(open_spec_vis(&vis).to_string(), expected_open);
                assert_eq!(trait_open_spec_vis(&vis).to_string(), expected_trait);
            }
        }
    }

    mod extract_primitive_ident {
        use super::super::extract_primitive_ident;

        #[test]
        fn extracts_unqualified_and_primitive_qualified_idents_and_rejects_others() {
            let valid: &[(syn::Type, &str)] = &[
                (syn::parse_quote!(u32), "u32"),
                (syn::parse_quote!(core::primitive::f32), "f32"),
                (syn::parse_quote!(std::primitive::bool), "bool"),
                (syn::parse_quote!(::core::primitive::usize), "usize"),
                (syn::parse_quote!(::std::primitive::char), "char"),
            ];
            for (ty, expected) in valid {
                assert_eq!(
                    extract_primitive_ident(ty).map(ToString::to_string).as_deref(),
                    Some(*expected)
                );
            }
            let rejected: &[syn::Type] = &[
                syn::parse_quote!(&u32),
                syn::parse_quote!(<T as Trait>::Item),
                syn::parse_quote!(Vec<u8>),
                syn::parse_quote!(std::u32),
                syn::parse_quote!(other::primitive::u32),
                syn::parse_quote!(core::other::u32),
                syn::parse_quote!(core<u8>::primitive::u32),
                syn::parse_quote!(core::primitive<u8>::u32),
                syn::parse_quote!(core::primitive::u32<u8>),
            ];
            for ty in rejected {
                assert!(extract_primitive_ident(ty).is_none());
            }

            let valid_nz: &[(syn::Type, &str)] = &[
                (syn::parse_quote!(NonZeroU8), "u8"),
                (syn::parse_quote!(NonZeroU16), "u16"),
                (syn::parse_quote!(NonZeroU32), "u32"),
                (syn::parse_quote!(NonZeroU64), "u64"),
                (syn::parse_quote!(NonZeroUsize), "usize"),
                (syn::parse_quote!(NonZeroI8), "i8"),
                (syn::parse_quote!(NonZeroI16), "i16"),
                (syn::parse_quote!(NonZeroI32), "i32"),
                (syn::parse_quote!(NonZeroI64), "i64"),
                (syn::parse_quote!(NonZeroI128), "i128"),
                (syn::parse_quote!(NonZeroIsize), "isize"),
                (syn::parse_quote!(core::num::NonZeroU8), "u8"),
                (syn::parse_quote!(::std::num::NonZeroI32), "i32"),
                (syn::parse_quote!(NonZero<u8>), "u8"),
                (syn::parse_quote!(NonZero<u16>), "u16"),
                (syn::parse_quote!(NonZero<u32>), "u32"),
                (syn::parse_quote!(NonZero<u64>), "u64"),
                (syn::parse_quote!(NonZero<usize>), "usize"),
                (syn::parse_quote!(NonZero<i8>), "i8"),
                (syn::parse_quote!(NonZero<i16>), "i16"),
                (syn::parse_quote!(NonZero<i32>), "i32"),
                (syn::parse_quote!(NonZero<i64>), "i64"),
                (syn::parse_quote!(NonZero<i128>), "i128"),
                (syn::parse_quote!(NonZero<isize>), "isize"),
                (syn::parse_quote!(core::num::NonZero<u16>), "u16"),
                (syn::parse_quote!(::std::num::NonZero<i64>), "i64"),
            ];
            for (ty, expected) in valid_nz {
                assert_eq!(super::super::extract_nonzero_primitive(ty), Some(*expected));
            }
            let rejected_nz: &[syn::Type] = &[
                syn::parse_quote!(&NonZeroU8),
                syn::parse_quote!(<u8 as Trait>::Item),
                syn::parse_quote!(other::num::NonZeroU8),
                syn::parse_quote!(core::other::NonZeroU8),
                syn::parse_quote!(core<u8>::num::NonZeroU8),
                syn::parse_quote!(core::num<u8>::NonZeroU8),
                syn::parse_quote!(std::NonZeroU8),
                syn::parse_quote!(NonZero),
                syn::parse_quote!(NonZero<u8, u16>),
                syn::parse_quote!(NonZero<'a>),
                syn::parse_quote!(NonZero<u128>),
                syn::parse_quote!(NonZero<bool>),
                syn::parse_quote!(NonZeroU8<u8>),
                syn::parse_quote!(NonZeroU128),
                syn::parse_quote!(u8),
            ];
            for ty in rejected_nz {
                assert!(super::super::extract_nonzero_primitive(ty).is_none());
            }
        }
    }

    mod widen_target_fn_name {
        use super::super::widen_target_fn_name;

        #[test]
        fn formats_pascal_path_targets_and_rejects_non_paths() {
            let simple: syn::Type = syn::parse_quote!(PositiveScore);
            assert_eq!(
                widen_target_fn_name(&simple).unwrap().to_string(),
                "widen_to_positive_score"
            );

            let qualified: syn::Type = syn::parse_quote!(crate::types::RateLimit);
            assert_eq!(
                widen_target_fn_name(&qualified).unwrap().to_string(),
                "widen_to_rate_limit"
            );

            let raw: syn::Type = syn::parse_quote!(r#type);
            assert_eq!(widen_target_fn_name(&raw).unwrap().to_string(), "widen_to_type");

            let non_path: syn::Type = syn::parse_quote!((u8, u8));
            assert!(widen_target_fn_name(&non_path).is_none());
        }
    }

    mod plan_widen_helper_names {
        use super::super::plan_widen_helper_names;

        #[test]
        fn suppresses_colliding_helper_names_while_keeping_unique_ones() {
            let targets: Vec<syn::Type> = vec![
                syn::parse_quote!(left::Limit),
                syn::parse_quote!(right::Limit),
                syn::parse_quote!(r#type),
                syn::parse_quote!((u8, u8)),
            ];
            let planned = plan_widen_helper_names(&targets);
            assert!(planned[0].is_none());
            assert!(planned[1].is_none());
            assert_eq!(planned[2].as_ref().unwrap().to_string(), "widen_to_type");
            assert!(planned[3].is_none());
        }
    }

    mod emit_error_clone {
        use quote::format_ident;

        use super::super::emit_error_clone;

        #[test]
        fn emits_verified_clone_with_hygienic_return_binding() {
            let err = emit_error_clone(&format_ident!("Fault")).to_string();
            assert_eq!(err.matches("Clone for Fault {").count(), 2);
            assert!(err.contains("-> (__verin_out : Self) ensures __verin_out == * self ,"));

            let colliding = emit_error_clone(&format_ident!("__verin_out")).to_string();
            assert_eq!(colliding.matches("Clone for __verin_out {").count(), 2);
            assert!(!colliding.contains("(__verin_out : Self)"));
        }
    }

    mod error_clone {
        use quote::format_ident;

        use super::super::{emit_error_clone, error_clone};

        #[test]
        fn selects_derive_or_verified_impl_from_bridge_flag() {
            let fault = format_ident!("Fault");
            let [derived, bridged] = [false, true].map(|is_bridged| {
                let (derive, imp) = error_clone(&fault, is_bridged);
                (derive.to_string(), imp.to_string())
            });
            assert_eq!(derived, (":: core :: clone :: Clone ,".to_owned(), String::new()));
            assert_eq!(bridged, (String::new(), emit_error_clone(&fault).to_string()));
        }
    }

    mod emit_numeric_verus {
        use quote::{format_ident, quote};

        use super::super::{IntSignedness, emit_numeric_verus};
        use crate::bounds::{IntBound, UsizeBound};
        use crate::domain::NumericConstraint;

        #[test]
        fn emits_verus_modules_for_within_at_least_and_at_most_constraints() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Rate");
            let err_name = format_ident!("RateError");
            let u8_ty: syn::Type = syn::parse_quote!(u8);
            let i8_ty: syn::Type = syn::parse_quote!(i8);
            let target_a: syn::Type = syn::parse_quote!(WideA);
            let target_b: syn::Type = syn::parse_quote!(WideB);

            let attrs_debug_clone: Vec<syn::Attribute> = vec![
                syn::parse_quote!(#[doc = "doc comment"]),
                syn::parse_quote!(#[derive(Debug, Clone)]),
            ];
            let attrs_clone_only: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Clone)])];
            let attrs_copy_clone: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(::core::marker::Copy, Clone)])];
            let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

            let within_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_debug_clone,
                &u8_ty,
                &quote!(::verin::Within<1, 100>),
                &err_name,
                &NumericConstraint::Within { min: IntBound::Lit(1), max: IntBound::Lit(100) },
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&u8_ty, None),
                std::slice::from_ref(&target_a),
            )
            .to_string();
            let ok_arm =
                "__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> (";
            let gate = "const_value_gate :: u8 < { __VERIN_VALUE } , 1i128 , 100i128 >";
            assert!(within_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(within_out.contains("pub fn widen"));
            assert!(!within_out.contains("pub fn widen < __VerinElem"));
            assert!(within_out.contains("derive (Debug)"));
            assert!(!within_out.contains("derive (Debug , Clone)"));
            assert!(within_out.contains("doc = \"doc comment\""));
            assert!(within_out.contains(ok_arm));
            assert!(within_out.contains(gate));
            assert!(!within_out.contains("allow (unused_imports"));
            assert!(!within_out.contains("allow (missing_docs"));
            assert!(within_out.contains("pub struct __VerinExErr (RateError)"));
            assert!(within_out.contains("fn __verin_raw () { }"));

            let non_path: syn::Type = syn::parse_quote!((u8,));
            let at_least_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_clone_only,
                &i8_ty,
                &quote!(::verin::AtLeast<-5>),
                &err_name,
                &NumericConstraint::AtLeast(IntBound::Lit(-5)),
                IntSignedness::Signed,
                &crate::domain::const_param_ident(&i8_ty, None),
                &[target_a.clone(), target_b, non_path],
            )
            .to_string();
            assert!(at_least_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(!at_least_out.contains("pub fn widen < __VerinElem"));
            assert!(at_least_out.contains("pub fn widen_to_wide_a"));
            assert!(at_least_out.contains("pub fn widen_to_wide_b"));
            assert!(!at_least_out.contains("derive ("));

            let at_most_unsigned_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &u8_ty,
                &quote!(::verin::AtMost<100>),
                &err_name,
                &NumericConstraint::AtMost(IntBound::Lit(100)),
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&u8_ty, None),
                &[],
            )
            .to_string();
            assert!(!at_most_unsigned_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(!at_most_unsigned_out.contains("pub fn widen < __VerinElem"));
            assert!(at_most_unsigned_out.contains("derive (:: core :: marker :: Copy , Clone)"));
            assert!(at_most_unsigned_out.contains("0 <="));

            let at_most_signed_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_non_path,
                &i8_ty,
                &quote!(::verin::AtMost<0>),
                &err_name,
                &NumericConstraint::AtMost(IntBound::Lit(0)),
                IntSignedness::Signed,
                &crate::domain::const_param_ident(&i8_ty, None),
                &[],
            )
            .to_string();
            assert!(!at_most_signed_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(at_most_signed_out.contains("derive (123)"));
            assert!(!at_most_signed_out.contains("0 <="));
            assert!(at_most_signed_out.contains(
                "as :: verin :: __private :: vstd :: prelude :: int) <= (0i128 as :: verin :: __private :: vstd :: prelude :: int)"
            ));
            assert!(!at_most_signed_out.contains("mod __verin_verus_"));
            assert!(!at_most_signed_out.contains("use vstd :: prelude :: *"));
        }

        #[test]
        fn emits_const_new_with_native_or_fallback_gate() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Rate");
            let err_name = format_ident!("RateError");

            for (qual_ty, width) in [
                (syn::parse_quote!(core::primitive::u8), "u8"),
                (syn::parse_quote!(::std::primitive::i16), "i16"),
                (syn::parse_quote!(core::num::NonZeroU8), "u8"),
                (syn::parse_quote!(::std::num::NonZero<i16>), "i16"),
                (syn::parse_quote!(i8), "i8"),
                (syn::parse_quote!(usize), "usize"),
                (syn::parse_quote!(NonZeroU8), "u8"),
                (syn::parse_quote!(Alias), "i128"),
            ] {
                let q_out = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &qual_ty,
                    &quote!(::verin::Within<1, 100>),
                    &err_name,
                    &NumericConstraint::Within { min: IntBound::Lit(1), max: IntBound::Lit(100) },
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&qual_ty, None),
                    &[],
                )
                .to_string();
                assert!(q_out.contains(&format!(
                    "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: {width} >"
                )));
                assert!(q_out.contains(&format!(
                    "const_value_gate :: {width} < {{ __VERIN_VALUE }} , 1i128 , 100i128 >"
                )));
                let bridge = quote!(::verin::__private::ConstCtor::<#qual_ty>).to_string();
                assert!(q_out.contains(&format!("{bridge} :: try_from_i128")));
                assert!(q_out.contains(&format!("{bridge} :: accepts (0)")));
                assert!(q_out.contains(&format!("{bridge} :: MIN")));
                assert!(q_out.contains(&format!("{bridge} :: MAX")));
                assert!(q_out.contains(&format!("{bridge} :: ALLOWS_ZERO")));
            }
            for fallback_ty in [
                syn::parse_quote!((u8,)),
                syn::parse_quote!(<u8 as Copy>::Item),
                syn::parse_quote!(crate::Alias),
                syn::parse_quote!(crate::primitive::u8),
                syn::parse_quote!(core::other::u8),
                syn::parse_quote!(core::<u8>::primitive::u8),
                syn::parse_quote!(core::primitive::<u8>::u8),
                syn::parse_quote!(u8<T>),
                syn::parse_quote!(CustomInt),
            ] {
                let fb = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &fallback_ty,
                    &quote!(::verin::Within<1, 100>),
                    &err_name,
                    &NumericConstraint::Within { min: IntBound::Lit(1), max: IntBound::Lit(100) },
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&fallback_ty, None),
                    &[],
                )
                .to_string();
                assert!(fb.contains("const_value_gate :: i128"));
                assert!(fb.contains(
                    "const fn const_new < const __VERIN_VALUE : :: core :: primitive :: i128"
                ));
            }
        }

        #[test]
        fn preserves_private_and_crate_visibilities_without_pub_leaks() {
            let name = format_ident!("Rate");
            let err_name = format_ident!("RateError");
            let u8_ty: syn::Type = syn::parse_quote!(u8);
            let target_a: syn::Type = syn::parse_quote!(WideA);
            let attrs_debug_clone: Vec<syn::Attribute> = vec![
                syn::parse_quote!(#[doc = "doc comment"]),
                syn::parse_quote!(#[derive(Debug, Clone)]),
            ];

            let priv_vis: syn::Visibility = syn::Visibility::Inherited;
            let priv_out = emit_numeric_verus(
                &priv_vis,
                &name,
                &attrs_debug_clone,
                &u8_ty,
                &quote!(::verin::Within<1, 100>),
                &err_name,
                &NumericConstraint::Within { min: IntBound::Lit(1), max: IntBound::Lit(100) },
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&u8_ty, None),
                std::slice::from_ref(&target_a),
            )
            .to_string();
            assert!(priv_out.contains("fn widen"));
            assert!(priv_out.contains("const fn try_new"));
            assert!(priv_out.contains("const fn const_new"));
            assert!(priv_out.contains("const fn as_inner"));
            assert!(priv_out.contains("fn into_inner"));
            assert!(!priv_out.contains("pub (super)"));
            assert!(!priv_out.contains("pub fn widen"));
            assert!(!priv_out.contains("pub const fn try_new"));

            let crate_vis: syn::Visibility = syn::parse_quote!(pub(crate));
            let crate_out = emit_numeric_verus(
                &crate_vis,
                &name,
                &[],
                &syn::parse_quote!(usize),
                &quote!(::verin::IndexBelow<4>),
                &err_name,
                &NumericConstraint::IndexBelow(UsizeBound::Lit(4)),
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&syn::parse_quote!(usize), None),
                &[],
            )
            .to_string();
            assert!(crate_out.contains("pub (crate) const fn get_from"));
            assert!(crate_out.contains("pub (crate) const fn get_mut_from"));
            assert!(crate_out.contains("pub (crate) fn set_in"));
            assert!(crate_out.contains("pub (crate) const fn checked_add (& self"));
            assert!(crate_out.contains("pub (crate) const fn checked_sub (& self"));
            assert!(!crate_out.contains("pub const fn get_from"));
        }

        #[test]
        fn emits_index_below_verus_module_with_checked_ops() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Rate");
            let err_name = format_ident!("RateError");
            let usize_ty: syn::Type = syn::parse_quote!(usize);

            let idx_out = emit_numeric_verus(
                &vis,
                &name,
                &[],
                &usize_ty,
                &quote!(::verin::IndexBelow<4>),
                &err_name,
                &NumericConstraint::IndexBelow(UsizeBound::Lit(4)),
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&usize_ty, None),
                &[],
            )
            .to_string();
            assert!(idx_out.contains("pub const fn get_from"));
            assert!(idx_out.contains("pub const fn checked_add (& self"));
            assert!(idx_out.contains("pub const fn checked_sub (& self"));
            assert!(idx_out.contains(
                "__verin_out matches :: core :: option :: Option :: Some (__verin_res) ==> ("
            ));
            assert!(
                idx_out.contains("__verin_out matches :: core :: option :: Option :: None ==> (")
            );
            assert!(
                idx_out.contains("const_value_gate :: usize < { __VERIN_VALUE } , 0i128 , 3i128 >")
            );

            let const_idx_out = emit_numeric_verus(
                &vis,
                &name,
                &[],
                &usize_ty,
                &quote!(::verin::IndexBelow<{ MAX_SLOTS }>),
                &err_name,
                &NumericConstraint::IndexBelow(UsizeBound::Const(Box::new(syn::parse_quote!(
                    MAX_SLOTS
                )))),
                IntSignedness::Unsigned,
                &crate::domain::const_param_ident(&usize_ty, None),
                &[],
            )
            .to_string();
            assert!(const_idx_out.contains("MAX_SLOTS"));

            for fallback_ty in [
                syn::parse_quote!((u8,)),
                syn::parse_quote!(crate::Alias),
                syn::parse_quote!(CustomInt),
            ] {
                let fallback_out = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &fallback_ty,
                    &quote!(::verin::Within<0, 10>),
                    &err_name,
                    &NumericConstraint::Within { min: IntBound::Lit(0), max: IntBound::Lit(10) },
                    IntSignedness::Unsigned,
                    &crate::domain::const_param_ident(&fallback_ty, None),
                    &[],
                )
                .to_string();
                assert!(fallback_out.contains("const_value_gate :: i128"));
            }
        }
    }

    mod emit_composite_model_verus {
        use quote::{format_ident, quote};

        use super::super::emit_composite_model_verus;

        #[test]
        fn emits_composite_model_verus_for_single_and_multi_fields_with_and_without_clone() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("EventId");
            let seal = format_ident!("__verin_seal");
            let f_a = format_ident!("producer");
            let f_b = format_ident!("seq");
            let ty_a: syn::Type = syn::parse_quote!(ProducerId);
            let ty_b: syn::Type = syn::parse_quote!(LocalSeq);

            let copy_attrs: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(Debug, Clone, ::core::marker::Copy)])];
            let single = emit_composite_model_verus(
                &vis,
                &name,
                &copy_attrs,
                &[quote!(producer: ProducerId)],
                core::slice::from_ref(&f_a),
                core::slice::from_ref(&ty_a),
                &seal,
                &quote!(ProducerId),
                &quote!(self.producer),
            )
            .to_string();
            assert!(single.contains("pub const fn new"));
            assert!(single.contains("spec_producer"));
            assert!(single.contains("fn __verin_out () { }"));
            assert!(!single.contains("impl :: core :: clone :: Clone for EventId"));

            let clone_attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone)])];
            let multi = emit_composite_model_verus(
                &vis,
                &name,
                &clone_attrs,
                &[quote!(producer: ProducerId), quote!(seq: LocalSeq)],
                &[f_a, f_b],
                &[ty_a, ty_b],
                &seal,
                &quote!((ProducerId, LocalSeq)),
                &quote!((self.producer, self.seq)),
            )
            .to_string();
            assert!(multi.contains("pub const fn new"));
            assert!(multi.contains("spec_producer"));
            assert!(multi.contains("spec_seq"));
            assert!(multi.contains("impl :: core :: clone :: Clone for EventId"));

            let dep_attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[deprecated])];
            let dep_struct = emit_composite_model_verus(
                &vis,
                &name,
                &dep_attrs,
                &[quote!(producer: ProducerId)],
                &[format_ident!("producer")],
                &[syn::parse_quote!(ProducerId)],
                &seal,
                &quote!(ProducerId),
                &quote!(self.producer),
            )
            .to_string();
            assert!(dep_struct.contains("# [allow (deprecated)]"));
            let dep_field = emit_composite_model_verus(
                &vis,
                &name,
                &[],
                &[quote!(#[deprecated] producer: ProducerId)],
                &[format_ident!("producer")],
                &[syn::parse_quote!(ProducerId)],
                &seal,
                &quote!(ProducerId),
                &quote!(self.producer),
            )
            .to_string();
            assert!(dep_field.contains("# [allow (deprecated)]"));

            let tuple_copy_attrs: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(Debug, Clone, Copy)])];
            let tuple_out = emit_composite_model_verus(
                &vis,
                &name,
                &tuple_copy_attrs,
                &[quote!(pair: (u8, (u16,))), quote!(unit: ())],
                &[format_ident!("pair"), format_ident!("unit")],
                &[syn::parse_quote!((u8, (u16,))), syn::parse_quote!(())],
                &seal,
                &quote!(((u8, (u16,)), ())),
                &quote!((self.pair, self.unit)),
            )
            .to_string();
            assert!(tuple_out.contains("Clone :: clone (& self . pair . 0)"));
            assert!(tuple_out.contains("Clone :: clone (& self . pair . 1 . 0)"));
            assert!(tuple_out.contains("unit : ()"));
            assert!(tuple_out.contains("self . spec_pair () . 1 . 0"));
            assert!(tuple_out.contains("cloned (self . spec_unit ()"));
        }
    }

    mod emit_opaque_ex_type_spec {
        use quote::{format_ident, quote};

        use super::super::emit_opaque_ex_type_spec;

        #[test]
        fn emits_opaque_external_type_spec_for_plain_and_generic_targets() {
            let plain_opaque =
                emit_opaque_ex_type_spec(&format_ident!("Dur"), None, None, &quote!()).to_string();
            assert!(plain_opaque.contains("external_type_specification"));
            assert!(plain_opaque.contains("external_body"));
            assert!(plain_opaque.contains("pub struct __VerinExOpaque (Dur)"));

            let generics: syn::Generics = syn::parse_quote!(<T>);
            let wc = quote!(where T: Copy);
            let gen_opaque = emit_opaque_ex_type_spec(
                &format_ident!("Rows"),
                Some(&generics),
                Some(&wc),
                &quote!(#[allow(deprecated)]),
            )
            .to_string();
            assert!(gen_opaque.contains("reject_recursive_types (T)"));
            assert!(
                gen_opaque.contains("pub struct __VerinExOpaque < T > (Rows < T >) where T : Copy")
            );

            // L72: type parameter sharing the struct's name must alias the outer struct.
            let self_gen: syn::Generics = syn::parse_quote!(<Lookup, V>);
            let self_opaque = emit_opaque_ex_type_spec(
                &format_ident!("Lookup"),
                Some(&self_gen),
                None,
                &quote!(),
            )
            .to_string();
            assert!(self_opaque.contains("type __VerinDomainOwner < __VerinP0 , __VerinP1 > = Lookup < __VerinP0 , __VerinP1 >"));
            assert!(self_opaque.contains(
                "pub struct __VerinExOpaque < Lookup , V > (__VerinDomainOwner < Lookup , V >)"
            ));

            // L73: outer trait/type named `__VerinExOpaque` in bounds or `where` must not be shadowed.
            let bound_gen: syn::Generics = syn::parse_quote!(<T: __VerinExOpaque>);
            let bound_wc = quote!(where T: __VerinExOpaque_);
            let bound_opaque = emit_opaque_ex_type_spec(
                &format_ident!("Rows"),
                Some(&bound_gen),
                Some(&bound_wc),
                &quote!(),
            )
            .to_string();
            assert!(bound_opaque.contains("pub struct __VerinExOpaque__ < T : __VerinExOpaque > (Rows < T >) where T : __VerinExOpaque_"));
        }
    }

    mod emit_model_verus {
        use quote::{format_ident, quote};

        use super::super::{ModelVerusCheck, ModelVerusField, emit_model_verus};

        #[test]
        #[allow(clippy::too_many_lines)]
        fn emits_model_verus_for_single_and_multi_field_and_clone_derives() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Span");
            let err_name = format_ident!("SpanError");
            let variant = format_ident!("Empty");
            let exec_expr = quote!(Self::check_span);
            let spec_expr = quote!(Self::spec_span);
            let checks = [ModelVerusCheck {
                variant: &variant,
                exec_expr: &exec_expr,
                spec_expr: &spec_expr,
            }];
            let field_checks = [ModelVerusField {
                variant: format_ident!("Start"),
                spec_on_self: quote!((self.start@ as int) >= 1),
                spec_on_getter: quote!((self.spec_start()@ as int) >= 1),
                spec_on_arg: quote!((start@ as int) >= 1),
                exec_fast: quote!(if start < 1 {
                    return ::core::result::Result::Err(SpanError::Empty);
                }),
                exec_all: quote!(if start < 1 {
                    ::verin::ValidationCollector::push(&mut __verin_collector, SpanError::Empty);
                }),
                step_helper: Some(quote!(
                    fn __verin_step_stub() {}
                )),
                key_ty: None,
            }];
            let field_checks_with_req = [ModelVerusField {
                variant: format_ident!("Start"),
                spec_on_self: quote!((self.start@ as int) >= 1),
                spec_on_getter: quote!((self.spec_start()@ as int) >= 1),
                spec_on_arg: quote!((start@ as int) >= 1),
                exec_fast: quote!(),
                exec_all: quote!(),
                step_helper: None,
                key_ty: Some(syn::parse_quote!(u8)),
            }];
            let usize_ty: syn::Type = syn::parse_quote!(usize);

            let f1 = format_ident!("start");
            let f2 = format_ident!("end");
            let clean1 = [quote!(start: usize)];
            let clean2 = [quote!(start: usize), quote!(end: usize)];
            let attrs_clone: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[doc = "doc"]), syn::parse_quote!(#[derive(Clone)])];
            let attrs_debug_clone: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(Debug, Clone)])];
            let attrs_copy_clone: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(::core::marker::Copy, Clone)])];
            let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

            let seal_ident = format_ident!("__verin_model_seal");
            let single_out = emit_model_verus(
                &vis,
                &name,
                &attrs_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &checks,
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(single_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(single_out.contains(
                "vstd :: pervasive :: cloned (self . spec_start () , __verin_out . spec_start ())"
            ));
            assert!(single_out.contains("doc = \"doc\""));
            assert!(!single_out.contains("derive (Clone)"));
            assert!(single_out.contains("__verin_out == self . spec_start ()"));
            assert!(single_out.contains(
                "__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> ("
            ));
            assert!(single_out.contains(
                "__verin_out matches :: core :: result :: Result :: Err (__verin_err) ==> (! ("
            ));
            assert!(single_out.contains(
                "Self :: __verin_spec_err_tag (__verin_err) == Self :: __verin_spec_expected_err_tags"
            ));
            assert!(single_out.contains("DEFAULT_MAX_REPORT_ERRORS"));
            assert!(single_out.contains("spec_is_truncated"));
            assert!(single_out.contains("SpanError :: Empty"));
            assert!(single_out.contains("# [doc (hidden)]"));
            assert!(single_out.contains("pub struct __VerinExErr (SpanError)"));
            assert!(single_out.contains("pub closed spec fn __verin_matches"));
            assert!(!single_out.contains("pub enum SpanError"));
            assert!(!single_out.contains("mod __verin_verus_"));

            let req_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks_with_req,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(req_out.contains("key_obeys_cmp_spec :: < u8 > ()"));
            assert!(req_out.contains("group_btree_axioms"));

            let dep_struct_attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[deprecated])];
            let dep_struct_out = emit_model_verus(
                &vis,
                &name,
                &dep_struct_attrs,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(dep_struct_out.contains("# [allow (deprecated)]"));
            let dep_field_clean = [quote!(#[deprecated] start: usize)];
            let dep_field_out = emit_model_verus(
                &vis,
                &name,
                &[],
                &dep_field_clean,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(dep_field_out.contains("# [allow (deprecated)]"));

            let multi_out = emit_model_verus(
                &vis,
                &name,
                &attrs_debug_clone,
                &clean2,
                &[f1.clone(), f2],
                &[usize_ty.clone(), usize_ty.clone()],
                &seal_ident,
                &err_name,
                &field_checks,
                &checks,
                &quote!((usize, usize)),
                &quote!((self.start, self.end)),
            )
            .to_string();
            assert!(multi_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(multi_out.contains("derive (Debug)"));
            assert!(!multi_out.contains("derive (Debug , Clone)"));
            assert!(
                multi_out.contains("__verin_out == (self . spec_start () , self . spec_end ())")
            );
            assert!(
                multi_out.contains(
                    "if :: verin :: ValidationCollector :: is_empty (& __verin_collector)"
                )
            );
            assert!(
                multi_out.contains(
                    "SpanError :: Start (_) => 0usize as :: verin :: __private :: vstd :: prelude :: int"
                )
            );
            assert!(multi_out.contains(
                "SpanError :: Empty => 1usize as :: verin :: __private :: vstd :: prelude :: int"
            ));
            assert!(multi_out.contains("__verin_push_step ("));
            assert!(multi_out.contains("& mut __verin_collector ,"));
            assert!(multi_out.contains("spec_push_if"));

            let copy_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(!copy_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(copy_out.contains("derive (:: core :: marker :: Copy , Clone)"));
            assert!(
                !copy_out.contains(
                    "if :: verin :: ValidationCollector :: is_empty (& __verin_collector)"
                )
            );

            let non_path_out = emit_model_verus(
                &vis,
                &name,
                &attrs_non_path,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &checks,
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(!non_path_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(non_path_out.contains("derive (123)"));

            let priv_vis: syn::Visibility = syn::Visibility::Inherited;
            let priv_no_clone = emit_model_verus(
                &priv_vis,
                &name,
                &attrs_copy_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(priv_no_clone.contains("closed spec fn spec_start"));
            assert!(!priv_no_clone.contains("pub (super)"));
            assert!(!priv_no_clone.contains("pub closed spec fn spec_start"));

            let priv_clone = emit_model_verus(
                &priv_vis,
                &name,
                &attrs_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(priv_clone.contains("pub closed spec fn spec_start"));
            assert!(priv_clone.contains(
                "vstd :: pervasive :: cloned (self . spec_start () , __verin_out . spec_start ())"
            ));

            let colliding_ident = format_ident!("__verin_collector");
            let colliding_clean = [quote!(__verin_collector: usize)];
            let colliding_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &colliding_clean,
                std::slice::from_ref(&colliding_ident),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &checks,
                &quote!(usize),
                &quote!(self.__verin_collector),
            )
            .to_string();
            assert!(colliding_out.contains("let mut __verin_collector_ ="));
            assert!(colliding_out.contains("impl SpanError"));
            assert!(colliding_out.contains("pub open spec fn spec_err_tag"));
            assert!(colliding_out.contains("pub open spec fn spec_expected_err_tags"));
            assert!(colliding_out.contains("spec fn __verin_spec_err_tag"));
            assert!(colliding_out.contains("spec fn __verin_spec_expected_err_tags"));
            assert!(!colliding_out.contains("Self :: __verin_push_step"));
            assert!(colliding_out.contains("__verin_push_step ("));
            assert!(colliding_out.contains("& mut __verin_collector_ ,"));

            // Enumerate all 4 collision combinations across all 6 visibilities for both
            // variant names and `SpanError::...` callbacks so each forwarding shim is emitted
            // iff its own name is free (L198).
            let tag_v = format_ident!("spec_err_tag");
            let expected_v = format_ident!("spec_expected_err_tags");
            let plain_v = format_ident!("Bad");
            let all_vis: [(syn::Visibility, &str); 6] = [
                (syn::parse_quote!(pub), "pub open spec fn"),
                (syn::parse_quote!(pub(crate)), "pub open (crate) spec fn"),
                (syn::parse_quote!(pub(super)), "pub open (super) spec fn"),
                (syn::parse_quote!(pub(self)), "spec fn"),
                (syn::parse_quote!(pub(in self)), "spec fn"),
                (syn::parse_quote!(), "spec fn"),
            ];
            let call_pairs = [(false, false), (true, false), (false, true), (true, true)];
            let tag_cb = quote!(SpanError::spec_err_tag);
            let expected_cb = quote!(SpanError::spec_expected_err_tags);
            for (v, expected_spec_vis) in &all_vis {
                let no_cb = &[(false, false)][..];
                for (tag_variant, expected_variant, slice_range, cb_cases) in [
                    (false, false, 0..1, no_cb),
                    (true, false, 0..1, no_cb),
                    (false, true, 1..2, no_cb),
                    (false, false, 0..2, &call_pairs),
                    (true, false, 0..2, &call_pairs),
                    (false, true, 0..2, &call_pairs),
                    (true, true, 0..2, &call_pairs),
                ] {
                    for &(tag_call, expected_call) in cb_cases {
                        let matrix_checks = [
                            ModelVerusCheck {
                                variant: if tag_variant { &tag_v } else { &plain_v },
                                exec_expr: if tag_call { &tag_cb } else { &exec_expr },
                                spec_expr: &spec_expr,
                            },
                            ModelVerusCheck {
                                variant: if expected_variant { &expected_v } else { &variant },
                                exec_expr: &exec_expr,
                                spec_expr: if expected_call { &expected_cb } else { &spec_expr },
                            },
                        ];
                        let rendered = emit_model_verus(
                            v,
                            &name,
                            &attrs_copy_clone,
                            &colliding_clean,
                            std::slice::from_ref(&colliding_ident),
                            std::slice::from_ref(&usize_ty),
                            &seal_ident,
                            &err_name,
                            &[],
                            &matrix_checks[slice_range.clone()],
                            &quote!(usize),
                            &quote!(self.__verin_collector),
                        )
                        .to_string();
                        let owner_body = |hdr: &str| {
                            rendered.split("impl ").find_map(|seg| seg.strip_prefix(hdr))
                        };
                        let err_body = owner_body("SpanError {");
                        let model_body = owner_body("Span {").unwrap();
                        let expect_tag = !tag_variant && !tag_call;
                        let expect_expected = !expected_variant && !expected_call;
                        assert_eq!(err_body.is_some(), expect_tag || expect_expected);
                        for (method, expected) in [
                            ("spec_err_tag", expect_tag),
                            ("spec_expected_err_tags", expect_expected),
                        ] {
                            let sig = format!("{expected_spec_vis} {method} (");
                            assert_eq!(
                                err_body.unwrap_or_default().matches(&sig).count(),
                                usize::from(expected)
                            );
                            assert!(model_body.contains(&format!("spec fn __verin_{method} (")));
                        }
                    }
                }
            }

            // Callbacks on `SpanError` referencing `spec_err_tag` or `spec_expected_err_tags` omit
            // those shims; angle-qualified / crate-qualified `Span` callbacks rename `spec_invariant`,
            // while uppercase free-module callbacks (`Helpers::...`) keep getters intact, and model
            // fields named `spec_err_tag` never hide `SpanError::spec_err_tag`.
            let cb_tag_v = format_ident!("BadTag");
            let cb_exp_v = format_ident!("BadExp");
            let cb_coll_checks = [
                ModelVerusCheck {
                    variant: &cb_tag_v,
                    exec_expr: &quote!(SpanError::spec_err_tag),
                    spec_expr: &quote!(SpanError::spec_expected_err_tags),
                },
                ModelVerusCheck {
                    variant: &cb_exp_v,
                    exec_expr: &quote!(crate::Span::spec_invariant),
                    spec_expr: &quote!(Helpers::spec_nz),
                },
            ];
            let cb_coll_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &colliding_clean,
                std::slice::from_ref(&colliding_ident),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &cb_coll_checks,
                &quote!(usize),
                &quote!(self.__verin_collector),
            )
            .to_string();
            assert!(!cb_coll_out.contains("impl SpanError"));
            assert!(cb_coll_out.contains("pub open spec fn spec_invariant_"));
            assert!(cb_coll_out.contains("spec fn __verin_type_invariant"));

            // `Self::spec_err_tag` and `<Self>::spec_expected_err_tags` refer to the model
            // struct (`Span`), never `SpanError`, so `SpanError` keeps both shims intact;
            // non-`Self` angle-qualified aliases (`<ErrAlias>::...`, `<m::ErrAlias>::...`)
            // still reserve their matching method name.
            let self_err_name_checks = [
                ModelVerusCheck {
                    variant: &cb_tag_v,
                    exec_expr: &quote!(Self::spec_err_tag),
                    spec_expr: &quote!(<Self>::spec_expected_err_tags),
                },
                ModelVerusCheck {
                    variant: &cb_exp_v,
                    exec_expr: &quote!(<ErrAlias>::other_a),
                    spec_expr: &quote!(<m::ErrAlias>::other_b),
                },
            ];
            let self_err_name_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &colliding_clean,
                std::slice::from_ref(&colliding_ident),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &self_err_name_checks,
                &quote!(usize),
                &quote!(self.__verin_collector),
            )
            .to_string();
            assert!(self_err_name_out.contains("pub open spec fn spec_err_tag"));
            assert!(self_err_name_out.contains("pub open spec fn spec_expected_err_tags"));

            let field_named_err_tag = format_ident!("spec_err_tag");
            let clean_err_tag = [quote!(spec_err_tag: usize)];
            let field_err_tag_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &clean_err_tag,
                std::slice::from_ref(&field_named_err_tag),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[ModelVerusField {
                    variant: format_ident!("SpecErrTag"),
                    spec_on_self: quote!(self.spec_err_tag >= 1),
                    spec_on_getter: quote!(self.spec_spec_err_tag() >= 1),
                    spec_on_arg: quote!(__verin_arg_0 >= 1),
                    exec_fast: quote!(if __verin_arg_0 < 1 {
                        return Err(SpanError::SpecErrTag(()));
                    }),
                    exec_all: quote!(if __verin_arg_0 < 1 {}),
                    step_helper: None,
                    key_ty: None,
                }],
                &[],
                &quote!(usize),
                &quote!(self.spec_err_tag),
            )
            .to_string();
            assert!(field_err_tag_out.contains("pub open spec fn spec_err_tag"));
            assert!(field_err_tag_out.contains("pub open spec fn spec_expected_err_tags"));

            // Inert tool attributes (`rustfmt::derive(Clone)`, `rustfmt::derive(Copy)`) never
            // invent or suppress verified `Clone`, while qualified `core::prelude::v1::derive` does.
            let inert_clone_attrs: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[rustfmt::derive(Clone)])];
            let inert_clone_out = emit_model_verus(
                &vis,
                &name,
                &inert_clone_attrs,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(!inert_clone_out.contains("impl :: core :: clone :: Clone for Span"));

            let qual_clone_attrs: Vec<syn::Attribute> = vec![
                syn::parse_quote!(#[rustfmt::derive(Copy)]),
                syn::parse_quote!(#[core::prelude::v1::derive(Debug, Clone)]),
            ];
            let qual_clone_out = emit_model_verus(
                &vis,
                &name,
                &qual_clone_attrs,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &field_checks,
                &[],
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(qual_clone_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(qual_clone_out.contains("core :: prelude :: v1 :: derive (Debug)"));

            // Free callback `spec_check` does not rename field getter `spec_check` on `check`,
            // while `Self::spec_check` reserves it and renames to `spec_check_`.
            let cb_field = format_ident!("check");
            let cb_clean = [quote!(check: usize)];
            let cb_exec = quote!((|v: &usize| __verin_arg_0(v)));
            let cb_spec = quote!((spec_check));
            let cb_checks =
                [ModelVerusCheck { variant: &variant, exec_expr: &cb_exec, spec_expr: &cb_spec }];
            let cb_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &cb_clean,
                std::slice::from_ref(&cb_field),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &cb_checks,
                &quote!(usize),
                &quote!(self.check),
            )
            .to_string();
            assert!(cb_out.contains("fn try_new (__verin_arg_0_ : usize)"));
            assert!(cb_out.contains("(& __verin_arg_0_)"));
            assert!(cb_out.contains("closed spec fn spec_check (& self)"));

            let self_cb_spec = quote!(Self::spec_check);
            let self_cb_checks = [ModelVerusCheck {
                variant: &variant,
                exec_expr: &cb_exec,
                spec_expr: &self_cb_spec,
            }];
            let self_cb_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &cb_clean,
                std::slice::from_ref(&cb_field),
                std::slice::from_ref(&usize_ty),
                &seal_ident,
                &err_name,
                &[],
                &self_cb_checks,
                &quote!(usize),
                &quote!(self.check),
            )
            .to_string();
            assert!(self_cb_out.contains("closed spec fn spec_check_ (& self)"));

            // Shared `spec_invariant` keeps expansion token growth linear (O(N)) rather than O(N^2).
            let measure_tokens = |n: usize| -> usize {
                let ids: Vec<syn::Ident> = (0..n).map(|i| format_ident!("f{i}")).collect();
                let tys: Vec<syn::Type> = vec![usize_ty.clone(); n];
                let field_decls: Vec<proc_macro2::TokenStream> =
                    ids.iter().map(|id| quote!(#id: usize)).collect();
                let fchecks: Vec<ModelVerusField> = (0..n)
                    .map(|i| {
                        let id = &ids[i];
                        let sg = format_ident!("spec_f{i}");
                        let arg = format_ident!("__verin_arg_{i}");
                        let v = format_ident!("F{i}");
                        ModelVerusField {
                            variant: v,
                            spec_on_self: quote!(1 <= (self.#id@ as int) && (self.#id@ as int) <= 10),
                            spec_on_getter: quote!(1 <= (self.#sg()@ as int) && (self.#sg()@ as int) <= 10),
                            spec_on_arg: quote!(1 <= (#arg@ as int) && (#arg@ as int) <= 10),
                            exec_fast: quote!(),
                            exec_all: quote!(),
                            step_helper: None,
                            key_ty: None,
                        }
                    })
                    .collect();
                emit_model_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &field_decls,
                    &ids,
                    &tys,
                    &seal_ident,
                    &err_name,
                    &fchecks,
                    &[],
                    &quote!((#(#tys),*)),
                    &quote!((#(self.#ids),*)),
                )
                .to_string()
                .split_whitespace()
                .count()
            };
            let t8 = measure_tokens(8);
            let t16 = measure_tokens(16);
            let t32 = measure_tokens(32);
            let d1 = t16 - t8;
            let d2 = t32 - t16;
            // Linear scaling gives d2 / d1 == 2.0; quadratic scaling gives >= 3.0.
            assert!(
                d2 * 10 <= d1 * 23,
                "expected linear token growth, got t8={t8}, t16={t16}, t32={t32}"
            );
            assert!(cb_out.contains("(__verin_arg_0_)"));
            assert!(!cb_out.contains("(& check)"));
        }
    }

    mod emit_str_verus {
        use quote::{format_ident, quote};

        use super::super::emit_str_verus;

        #[test]
        #[allow(clippy::too_many_lines)]
        fn emits_str_verus_with_and_without_verified_clone() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Code");
            let err_name = format_ident!("CodeError");
            let pred_ty = quote!(::verin::NormalRelativePath);
            let map_arms = [quote!(::verin::PathError::Empty => CodeError::Empty,)];

            let attrs_clone: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone)])];
            let attrs_plain: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug)])];

            let ref_name = format_ident!("CodeRef");
            let ref_err_name = format_ident!("CodeRefError");
            let post_ty = quote!(::verin::IsAsciiUppercase);
            let with_clone = emit_str_verus(
                &vis,
                &name,
                &attrs_clone,
                &pred_ty,
                None,
                &err_name,
                None,
                None,
                &map_arms,
                &[],
                Some(&ref_name),
            )
            .to_string();
            assert!(with_clone.contains("impl :: core :: clone :: Clone for Code"));
            assert!(with_clone.contains("verus_clone"));
            assert!(with_clone.contains("verin_type_invariant"));
            assert!(with_clone.contains("pub fn as_str"));
            assert!(with_clone.contains("pub fn as_domain_ref"));
            assert!(with_clone.contains("struct CodeRef"));
            assert!(with_clone.contains(
                "__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> ("
            ));
            assert!(
                with_clone
                    .contains("__verin_out matches :: core :: result :: Result :: Err (_) ==> !")
            );
            assert!(with_clone.contains("pub struct __VerinExErr (CodeError)"));
            assert!(with_clone.contains("fn __verin_raw () { }"));

            let norm_fns = [(
                quote!(::verin::__private::__verus_internal::verus_ascii_uppercase_string),
                quote!(::verin::__private::__verus_internal::spec_ascii_upper_chars),
            )];
            let with_norm = emit_str_verus(
                &vis,
                &name,
                &attrs_plain,
                &pred_ty,
                Some(&post_ty),
                &err_name,
                Some(&ref_err_name),
                None,
                &map_arms,
                &norm_fns,
                Some(&ref_name),
            )
            .to_string();
            assert!(!with_norm.contains("impl :: core :: clone :: Clone for Code"));
            assert!(with_norm.contains("verus_try_new_post"));
            assert!(with_norm.contains("pub struct __VerinExErr (CodeRefError)"));
            assert!(!with_norm.contains("pub enum CodeRefError"));
            assert!(with_norm.contains("verus_ascii_uppercase_string"));

            let witness = quote!(::verin::__private::StrImpliesHere);
            let with_implied = emit_str_verus(
                &vis,
                &name,
                &attrs_plain,
                &pred_ty,
                Some(&post_ty),
                &err_name,
                Some(&ref_err_name),
                Some(&witness),
                &map_arms,
                &norm_fns,
                Some(&ref_name),
            )
            .to_string();
            assert!(with_implied.contains("verus_try_new_ref_implied_post"));
            assert!(!with_implied.contains("NotNormalized"));

            let with_norm_no_ref = emit_str_verus(
                &vis,
                &name,
                &attrs_plain,
                &pred_ty,
                Some(&post_ty),
                &err_name,
                None,
                None,
                &map_arms,
                &norm_fns,
                None,
            )
            .to_string();
            assert!(!with_norm_no_ref.contains("as_domain_ref"));
            assert!(with_norm.contains("derive (Debug)"));

            let priv_vis: syn::Visibility = syn::Visibility::Inherited;
            let priv_str = emit_str_verus(
                &priv_vis,
                &name,
                &attrs_plain,
                &pred_ty,
                None,
                &err_name,
                None,
                None,
                &map_arms,
                &[],
                Some(&ref_name),
            )
            .to_string();
            assert!(priv_str.contains("closed spec fn spec_chars"));
            assert!(priv_str.contains("fn as_domain_ref"));
            assert!(!priv_str.contains("pub (super)"));
            assert!(!priv_str.contains("pub fn as_domain_ref"));
        }
    }

    mod emit_map_verus {
        use quote::format_ident;

        use super::super::emit_map_verus;

        #[test]
        fn emits_verus_map_module_with_len_bounds_and_view() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("SmallMap");
            let err_name = format_ident!("SmallMapError");
            let no_gen = syn::Generics::default();
            let gen_v: syn::Generics = syn::parse_quote!(<V>);
            let inner_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, u64>);
            let gen_inner: syn::Type = syn::parse_quote!(BTreeMap<u32, V>);
            let key_ty: syn::Type = syn::parse_quote!(u32);
            let val_ty: syn::Type = syn::parse_quote!(u64);
            let gen_val: syn::Type = syn::parse_quote!(V);
            let attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone)])];

            let b0 = crate::bounds::UsizeBound::Lit(0);
            let b1 = crate::bounds::UsizeBound::Lit(1);
            let b4 = crate::bounds::UsizeBound::Lit(4);
            let b8 = crate::bounds::UsizeBound::Lit(8);
            let out = emit_map_verus(
                &vis, &name, &no_gen, &attrs, &inner_ty, &key_ty, &val_ty, &b1, &b4, &err_name,
            )
            .to_string();
            assert!(out.contains("verin_type_invariant"));
            assert!(
                out.contains("type V = :: verin :: __private :: vstd :: map :: Map < u32 , u64 >")
            );
            assert!(!out.contains("mod __verin_verus_"));
            assert!(out.contains("pub fn try_new"));
            assert!(out.contains("pub fn len"));
            assert!(out.contains("pub fn is_empty"));
            assert!(out.contains("verus_try_new"));
            assert!(out.contains("verus_clone_map"));
            assert!(out.contains("pub struct __VerinExErr (SmallMapError)"));
            assert!(out.contains("fn __verin_m () { }"));

            let gen_out = emit_map_verus(
                &vis, &name, &gen_v, &attrs, &gen_inner, &key_ty, &gen_val, &b0, &b8, &err_name,
            )
            .to_string();
            assert!(gen_out.contains("reject_recursive_types (V)"));
            assert!(gen_out.contains("verus_clone_map"));
            assert!(gen_out.contains("where V : :: core :: clone :: Clone"));

            let ref_gen: syn::Generics = syn::parse_quote!(<Tag: 'static>);
            let ref_inner: syn::Type = syn::parse_quote!(BTreeMap<u32, &'static Tag>);
            let ref_val: syn::Type = syn::parse_quote!(&'static Tag);
            let ref_out = emit_map_verus(
                &vis, &name, &ref_gen, &attrs, &ref_inner, &key_ty, &ref_val, &b0, &b8, &err_name,
            )
            .to_string();
            assert!(ref_out.contains("where Tag : :: core :: clone :: Clone"));

            let attrs_no_clone: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug)])];
            let no_clone = emit_map_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_no_clone,
                &inner_ty,
                &key_ty,
                &val_ty,
                &b1,
                &b4,
                &err_name,
            )
            .to_string();
            assert!(!no_clone.contains("verus_clone_map"));
        }
    }

    mod emit_vec_verus {
        use quote::{format_ident, quote};

        use super::super::{VecVerusKind, emit_vec_verus};
        use crate::bounds::UsizeBound;

        #[test]
        #[allow(clippy::too_many_lines)]
        fn emits_vec_verus_for_len_distinct_and_non_empty_variants() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Ids");
            let err_name = format_ident!("IdsError");
            let no_gen = syn::Generics::default();
            let gen_t: syn::Generics = syn::parse_quote!(<Item>);
            let vec_ty: syn::Type = syn::parse_quote!(Vec<u16>);
            let elem_ty: syn::Type = syn::parse_quote!(u16);
            let gen_vec_ty: syn::Type = syn::parse_quote!(Vec<Item>);
            let gen_elem_ty: syn::Type = syn::parse_quote!(Item);
            let pred_ty = quote!(::verin::LenItems<1, 4>);
            let attrs_clone: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug, Clone)])];
            let attrs_plain: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug)])];
            let b0 = UsizeBound::Lit(0);
            let b1 = UsizeBound::Lit(1);
            let b4 = UsizeBound::Lit(4);
            let b16 = UsizeBound::Lit(16);

            let len_non_empty = emit_vec_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_clone,
                &vec_ty,
                &elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::Len(&b1, &b4),
            )
            .to_string();
            assert!(len_non_empty.contains("verus_clone_len"));
            assert!(len_non_empty.contains("verus_try_push_cloned"));
            assert!(len_non_empty.contains("pub fn first"));
            assert!(len_non_empty.contains("pub fn last"));
            assert!(len_non_empty.contains("IdsError :: Len { actual : __verin_actual }"));
            assert!(len_non_empty.contains("pub struct __VerinExErr (IdsError)"));
            assert!(!len_non_empty.contains("pub enum IdsError"));
            assert!(!len_non_empty.contains("broadcast use group_laws_eq"));

            let gen_vec = emit_vec_verus(
                &vis,
                &name,
                &gen_t,
                &attrs_clone,
                &gen_vec_ty,
                &gen_elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::Len(&b0, &b16),
            )
            .to_string();
            assert!(gen_vec.contains("reject_recursive_types (Item)"));
            assert!(gen_vec.contains("where Item : :: core :: clone :: Clone"));

            let ref_gen: syn::Generics = syn::parse_quote!(<Tag: 'static>);
            let ref_vec_ty: syn::Type = syn::parse_quote!(Vec<&'static Tag>);
            let ref_elem_ty: syn::Type = syn::parse_quote!(&'static Tag);
            let ref_vec = emit_vec_verus(
                &vis,
                &name,
                &ref_gen,
                &attrs_clone,
                &ref_vec_ty,
                &ref_elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::Len(&b0, &b16),
            )
            .to_string();
            assert!(ref_vec.contains("where Tag : :: core :: clone :: Clone"));

            let len_empty_ok = emit_vec_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_plain,
                &vec_ty,
                &elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::Len(&b0, &b4),
            )
            .to_string();
            assert!(!len_empty_ok.contains("pub fn first"));
            assert!(!len_empty_ok.contains("impl :: core :: clone :: Clone for Ids"));

            let distinct_only = emit_vec_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_clone,
                &vec_ty,
                &elem_ty,
                &quote!(::verin::Distinct),
                &err_name,
                VecVerusKind::Distinct,
            )
            .to_string();
            assert!(distinct_only.contains("group_laws_eq"));
            assert!(distinct_only.contains("obeys_concrete_eq :: < u16 > ()"));
            assert!(distinct_only.contains("obeys_clone_eq :: < u16 > ()"));
            assert_eq!(
                distinct_only
                    .matches("for < '__verin_a > u16 : :: verin :: __private :: __verus_internal :: VerusDistinctEq")
                    .count(),
                2
            );
            assert!(distinct_only.contains("verus_clone_eq"));
            assert!(distinct_only.contains("verus_try_push_cloned"));
            assert!(distinct_only.contains("IdsError :: Duplicate { index : __verin_index }"));
            assert!(!distinct_only.contains("pub fn first"));

            let len_distinct_empty = emit_vec_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_plain,
                &vec_ty,
                &elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::LenDistinct(&b0, &b4),
            )
            .to_string();
            assert!(len_distinct_empty.contains("spec_distinct"));
            assert_eq!(
                len_distinct_empty
                    .matches("for < '__verin_a > u16 : :: verin :: __private :: __verus_internal :: VerusDistinctEq")
                    .count(),
                2
            );
            assert!(len_distinct_empty.contains("IdsError :: Len { actual : __verin_actual }"));
            assert!(len_distinct_empty.contains("IdsError :: Duplicate { index : __verin_index }"));
            assert!(!len_distinct_empty.contains("pub fn first"));

            let len_distinct_non_empty = emit_vec_verus(
                &vis,
                &name,
                &no_gen,
                &attrs_clone,
                &vec_ty,
                &elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::LenDistinct(&b1, &b4),
            )
            .to_string();
            assert!(len_distinct_non_empty.contains("spec_distinct"));
            assert!(len_distinct_non_empty.contains("pub fn first"));
            assert!(len_distinct_non_empty.contains("pub fn last"));
            assert!(len_distinct_non_empty.contains("verus_clone_eq"));
        }

        #[test]
        fn preserves_private_visibility_on_spec_invariant() {
            let name = format_ident!("Ids");
            let err_name = format_ident!("IdsError");
            let no_gen = syn::Generics::default();
            let vec_ty: syn::Type = syn::parse_quote!(Vec<u16>);
            let elem_ty: syn::Type = syn::parse_quote!(u16);
            let pred_ty = quote!(::verin::LenItems<1, 4>);
            let attrs_plain: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug)])];
            let b1 = UsizeBound::Lit(1);
            let b4 = UsizeBound::Lit(4);

            let priv_vis: syn::Visibility = syn::Visibility::Inherited;
            let priv_vec = emit_vec_verus(
                &priv_vis,
                &name,
                &no_gen,
                &attrs_plain,
                &vec_ty,
                &elem_ty,
                &pred_ty,
                &err_name,
                VecVerusKind::Len(&b1, &b4),
            )
            .to_string();
            assert!(priv_vec.contains("spec fn spec_invariant"));
            assert!(!priv_vec.contains("pub (super)"));
            assert!(!priv_vec.contains("pub open spec fn spec_invariant"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use proptest::test_runner::{Config, TestRunner};

    fn runner() -> TestRunner {
        TestRunner::new(Config {
            cases: 32,
            max_local_rejects: 0,
            max_global_rejects: 0,
            failure_persistence: None,
            ..Config::default()
        })
    }

    fn check_primitive_paths(names: &'static [&'static str], classify: fn(&syn::Type) -> bool) {
        runner()
            .run(&(proptest::sample::select(names), 1usize..=5), |(name, depth)| {
                for path in [
                    name.to_owned(),
                    format!("core::primitive::{name}"),
                    format!("::std::primitive::{name}"),
                ] {
                    let ty = syn::parse_str(&path).unwrap();
                    proptest::prop_assert!(classify(&ty));
                    let wrapped = format!("{}{path}{}", "(".repeat(depth), ")".repeat(depth));
                    proptest::prop_assert!(classify(&syn::parse_str(&wrapped).unwrap()));
                }
                for path in [
                    format!("core::primitive::<{name}>::{name}"),
                    format!("crate::primitive::{name}"),
                    format!("({name},)"),
                ] {
                    proptest::prop_assert!(!classify(&syn::parse_str(&path).unwrap()));
                }
                Ok(())
            })
            .unwrap();
    }

    mod collect_model_method_idents {
        use std::collections::BTreeSet;

        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{collect_error_method_idents, collect_model_method_idents};

        proptest! {
            #[test]
            fn reserves_method_only_where_receiver_can_match(
                receiver in 0_usize..3,
                bracketed in any::<bool>(),
                rooted in any::<bool>(),
                nested in any::<bool>(),
                suffix in "[a-z][a-z0-9]{0,6}",
            ) {
                let name = format_ident!("Row{suffix}");
                let err_name = format_ident!("Row{suffix}Error");
                let alias = format_ident!("Alias{suffix}");
                let method = format_ident!("spec_{suffix}");
                let ty = [&name, &err_name, &alias][receiver];
                let path = if rooted { quote!(crate::#ty) } else { quote!(#ty) };
                let mut tokens =
                    if bracketed { quote!(<#path>::#method) } else { quote!(#path::#method) };
                if nested {
                    tokens = quote!(call(|value| -> bool { #tokens(value) }));
                }
                let mut model = BTreeSet::new();
                let mut error = BTreeSet::new();
                collect_model_method_idents(tokens.clone(), &name, &err_name, &mut model);
                collect_error_method_idents(tokens, &name, &err_name, &mut error);
                let reserved = BTreeSet::from([method.to_string()]);
                let alias_call = bracketed && (rooted || receiver == 2);
                prop_assert_eq!(model == reserved, receiver == 0 || alias_call);
                prop_assert_eq!(error == reserved, receiver == 1 || alias_call);
                prop_assert!(model.is_empty() || model == reserved);
                prop_assert!(error.is_empty() || error == reserved);
            }
        }
    }

    mod collect_token_idents {
        use std::collections::BTreeSet;

        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::collect_token_idents;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn extracts_every_outer_and_grouped_ident(a in 1_u32..500_u32, b in 1_u32..500_u32) {
                let outer = format_ident!("outer_{a}");
                let inner = format_ident!("inner_{b}");
                let mut out = BTreeSet::new();
                collect_token_idents(quote!(#outer(r#type, [#inner + 1])), &mut out);
                prop_assert!(out.contains(&outer.to_string()));
                prop_assert!(out.contains(&inner.to_string()));
                prop_assert!(out.contains("type"));
                prop_assert_eq!(out.len(), 3);
            }
        }
    }

    mod allocate_model_spec_getters {
        use std::collections::BTreeSet;

        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::allocate_model_spec_getters;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_allocates_disjoint_getters_outside_reserved(n in 1_u32..200_u32) {
                let base = format_ident!("f{n}");
                let suffixed = format_ident!("f{n}_");
                let prefixed = format_ident!("spec_f{n}");
                let cb = format_ident!("cb{n}");
                let fields = [base, suffixed, prefixed, cb];
                let mut reserved: BTreeSet<String> =
                    fields.iter().map(crate::unraw_ident).collect();
                reserved.insert(format!("spec_cb{n}"));
                let getters = allocate_model_spec_getters(&fields, &reserved);
                let names: Vec<String> = getters.iter().map(ToString::to_string).collect();
                let unique: BTreeSet<&String> = names.iter().collect();
                prop_assert_eq!(unique.len(), fields.len());
                for name in &names {
                    prop_assert!(!reserved.contains(name));
                }
                let reversed: Vec<_> = fields.iter().rev().cloned().collect();
                let rev_getters = allocate_model_spec_getters(&reversed, &reserved);
                let fwd_map: std::collections::BTreeMap<String, String> = fields
                    .iter()
                    .map(crate::unraw_ident)
                    .zip(names)
                    .collect();
                let rev_map: std::collections::BTreeMap<String, String> = reversed
                    .iter()
                    .map(crate::unraw_ident)
                    .zip(rev_getters.iter().map(ToString::to_string))
                    .collect();
                prop_assert_eq!(rev_map, fwd_map);
            }
        }
    }

    mod is_verus_int_key_type {
        use super::super::is_verus_int_key_type;

        #[test]
        fn recognizes_wrapped_primitives_only_on_standard_paths() {
            const INTS: [&str; 12] = [
                "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
                "usize",
            ];
            super::check_primitive_paths(&INTS, is_verus_int_key_type);
        }
    }

    mod is_verus_scalar_type {
        use super::super::is_verus_scalar_type;

        #[test]
        fn recognizes_wrapped_primitives_only_on_standard_paths() {
            const SCALARS: [&str; 14] = [
                "bool", "char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32",
                "u64", "u128", "usize",
            ];
            super::check_primitive_paths(&SCALARS, is_verus_scalar_type);
        }
    }

    mod is_std_string_type {
        use super::super::is_std_string_type;

        #[test]
        fn ignores_parentheses_but_rejects_arguments() {
            super::runner()
                .run(
                    &(proptest::sample::select(&["alloc", "std"][..]), 1usize..=5),
                    |(root, depth)| {
                        let path = format!("{root}::string::String");
                        let good = format!("{}{path}{}", "(".repeat(depth), ")".repeat(depth));
                        let bad = format!("{path}<{good}>");
                        proptest::prop_assert!(is_std_string_type(&syn::parse_str(&good).unwrap()));
                        proptest::prop_assert!(!is_std_string_type(&syn::parse_str(&bad).unwrap()));
                        Ok(())
                    },
                )
                .unwrap();
        }
    }

    mod is_verus_builtin_type {
        use super::super::is_verus_builtin_type;

        #[test]
        fn checks_the_leaf_through_nested_collections() {
            super::runner()
                .run(&proptest::collection::vec(proptest::bool::ANY, 1..=6), |layers| {
                    let nested = |leaf: &str| {
                        let mut ty = syn::parse_str::<syn::Type>(leaf).unwrap();
                        for map in [false, true].into_iter().chain(layers.iter().copied()) {
                            ty = if map {
                                syn::parse_quote!(BTreeMap<u32, #ty>)
                            } else {
                                syn::parse_quote!(Vec<#ty>)
                            };
                        }
                        ty
                    };
                    proptest::prop_assert!(is_verus_builtin_type(&nested("String")));
                    proptest::prop_assert!(!is_verus_builtin_type(&nested("Custom")));
                    proptest::prop_assert!(!is_verus_builtin_type(&nested("BTreeMap<bool, u8>")));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod open_spec_vis {
        use super::super::{open_spec_vis, trait_open_spec_vis};

        #[test]
        fn maps_pub_in_paths_at_varying_depths() {
            super::runner()
                .run(&(1u32..500, 1usize..=4), |(suffix, depth)| {
                    let tail = format!(" :: m_{suffix}").repeat(depth);
                    let vis = syn::parse_str(&format!("pub(in crate{tail})")).unwrap();
                    proptest::prop_assert_eq!(
                        open_spec_vis(&vis).to_string(),
                        format!("# [allow (unreachable_pub)] pub open (in crate{tail})")
                    );
                    proptest::prop_assert_eq!(
                        trait_open_spec_vis(&vis).to_string(),
                        format!("open (in crate{tail})")
                    );
                    Ok(())
                })
                .unwrap();
        }
    }

    mod extract_primitive_ident {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::extract_primitive_ident;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn extracts_only_plain_and_core_std_primitive_paths(idx in 0usize..6usize) {
                let prims = ["u8", "u32", "i64", "usize", "f32", "bool"];
                let ident = format_ident!("{}", prims[idx]);
                let bare: syn::Type = syn::parse_quote!(#ident);
                let core_ty: syn::Type = syn::parse_quote!(core::primitive::#ident);
                let std_ty: syn::Type = syn::parse_quote!(::std::primitive::#ident);
                prop_assert_eq!(extract_primitive_ident(&bare), Some(&ident));
                prop_assert_eq!(extract_primitive_ident(&core_ty), Some(&ident));
                prop_assert_eq!(extract_primitive_ident(&std_ty), Some(&ident));

                let rejected: [syn::Type; 9] = [
                    syn::parse_quote!(&#ident),
                    syn::parse_quote!(<#ident as Trait>::Assoc),
                    syn::parse_quote!(#ident<u8>),
                    syn::parse_quote!(std::#ident),
                    syn::parse_quote!(other::primitive::#ident),
                    syn::parse_quote!(core::other::#ident),
                    syn::parse_quote!(core<u8>::primitive::#ident),
                    syn::parse_quote!(core::primitive<u8>::#ident),
                    syn::parse_quote!(core::primitive::#ident<u8>),
                ];
                for ty in rejected {
                    prop_assert!(extract_primitive_ident(&ty).is_none());
                }
            }
        }
    }

    mod widen_target_fn_name {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::widen_target_fn_name;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn prefixes_snake_cased_target_and_returns_none_for_tuples(
                a in proptest::string::string_regex("[a-z]{1,4}").expect("valid pattern"),
                b in proptest::string::string_regex("[a-z]{1,4}").expect("valid pattern"),
            ) {
                let mut first = a.clone();
                first[..1].make_ascii_uppercase();
                let mut second = b.clone();
                second[..1].make_ascii_uppercase();
                let ident = format_ident!("{first}{second}");
                let ty: syn::Type = syn::parse_quote!(#ident);
                let expected = format!("widen_to_{a}_{b}");
                prop_assert_eq!(widen_target_fn_name(&ty).unwrap().to_string(), expected);

                let tuple: syn::Type = syn::parse_quote!((#ident,));
                prop_assert!(widen_target_fn_name(&tuple).is_none());
            }
        }
    }

    mod plan_widen_helper_names {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::plan_widen_helper_names;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn drops_duplicate_suffixes_and_retains_unique_names(
                a in proptest::string::string_regex("[a-z]{1,4}").expect("valid pattern"),
                b in proptest::string::string_regex("[a-z]{1,4}").expect("valid pattern"),
            ) {
                let mut dup_name = a.clone();
                dup_name[..1].make_ascii_uppercase();
                let dup_ident = format_ident!("{dup_name}");
                let mut tail = b.clone();
                tail[..1].make_ascii_uppercase();
                let uniq_ident = format_ident!("Unique{tail}");
                let targets: Vec<syn::Type> = vec![
                    syn::parse_quote!(left::#dup_ident),
                    syn::parse_quote!(right::#dup_ident),
                    syn::parse_quote!(#uniq_ident),
                ];
                let planned = plan_widen_helper_names(&targets);
                prop_assert!(planned[0].is_none());
                prop_assert!(planned[1].is_none());
                prop_assert_eq!(
                    planned[2].as_ref().unwrap().to_string(),
                    format!("widen_to_unique_{b}")
                );
            }
        }
    }

    mod emit_error_clone {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_error_clone;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_plain_and_verus_clone_impls_for_any_error_name(
                suffix in "[a-z][a-z0-9]{0,6}",
            ) {
                let name = format!("Fault{suffix}");
                let text = emit_error_clone(&format_ident!("{name}")).to_string();
                let heads = text.matches(&format!("Clone for {name} {{")).count();
                prop_assert_eq!(heads, 2);
                prop_assert_eq!(text.matches("ensures __verin_out == * self ,").count(), 1);
            }
        }
    }

    mod error_clone {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::error_clone;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_mutually_exclusive_derive_and_impl(
                suffix in "[a-z][a-z0-9]{0,6}",
                bridged in any::<bool>(),
            ) {
                let (derive, imp) = error_clone(&format_ident!("Fault{suffix}"), bridged);
                prop_assert_eq!(derive.is_empty(), bridged);
                prop_assert_eq!(imp.is_empty(), !bridged);
            }
        }
    }

    mod emit_numeric_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{IntSignedness, emit_numeric_verus};
        use crate::bounds::{IntBound, UsizeBound};
        use crate::domain::NumericConstraint;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_all_numeric_verus_variants_for_any_bounds(
                suffix in 1u32..500u32,
                lo in -50i128..=50i128,
                span in 0i128..=50i128,
                idx_bound in 1u64..=64u64,
            ) {
                let hi = lo + span;
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Num{suffix}");
                let err_name = format_ident!("Num{suffix}Error");
                let u8_ty: syn::Type = syn::parse_quote!(u8);
                let i8_ty: syn::Type = syn::parse_quote!(i8);
                let usize_ty: syn::Type = syn::parse_quote!(usize);
                let target_a: syn::Type = syn::parse_quote!(WideA);
                let target_b: syn::Type = syn::parse_quote!(WideB);

                let attrs_debug_clone: Vec<syn::Attribute> = vec![
                    syn::parse_quote!(#[doc = "doc"]),
                    syn::parse_quote!(#[derive(Debug, Clone)]),
                ];
                let attrs_clone_only: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Clone)])];
                let attrs_copy_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(::core::marker::Copy, Clone)])];
                let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

                let w = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_debug_clone,
                    &i8_ty,
                    &quote!(::verin::Within<#lo, #hi>),
                    &err_name,
                    &NumericConstraint::Within { min: IntBound::Lit(lo), max: IntBound::Lit(hi) },
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&i8_ty, None),
                    std::slice::from_ref(&target_a),
                )
                .to_string();
                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                let expected_ex = format!("pub struct __VerinExErr ({err_name})");
                prop_assert!(!w.contains("allow (unused_imports"));
                prop_assert!(!w.contains("allow (missing_docs"));
                prop_assert!(w.contains("pub fn widen"));
                prop_assert!(!w.contains("pub fn widen < __VerinElem"));
                prop_assert!(w.contains(&expected_clone));
                prop_assert!(w.contains(&expected_ex));
                let mask_raw = "fn __verin_raw () { }";
                prop_assert!(w.contains(mask_raw));
                prop_assert!(w.contains("derive (Debug)"));
                prop_assert!(!w.contains("derive (Debug , Clone)"));
                prop_assert!(w.contains("doc = \"doc\""));
                prop_assert!(
                    w.contains("__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> (")
                );
                prop_assert!(w.contains("const_value_gate :: i8"));

                for (qual_ty, expected_gate) in [
                    (syn::parse_quote!(core::primitive::u8), "const_value_gate :: u8"),
                    (syn::parse_quote!(::std::primitive::i16), "const_value_gate :: i16"),
                    (syn::parse_quote!(core::num::NonZeroU8), "const_value_gate :: u8"),
                    (syn::parse_quote!(::std::num::NonZero<i16>), "const_value_gate :: i16"),
                ] {
                    let q_out = emit_numeric_verus(
                        &vis,
                        &name,
                        &[],
                        &qual_ty,
                        &quote!(::verin::Within<#lo, #hi>),
                        &err_name,
                        &NumericConstraint::Within { min: IntBound::Lit(lo), max: IntBound::Lit(hi) },
                        IntSignedness::Signed,
                        &crate::domain::const_param_ident(&qual_ty, None),
                        &[],
                    )
                    .to_string();
                    prop_assert!(q_out.contains("const fn const_new"));
                    prop_assert!(q_out.contains(expected_gate));
                }

                for fallback_ty in [
                    syn::parse_quote!((u8,)),
                    syn::parse_quote!(<u8 as Copy>::Item),
                    syn::parse_quote!(crate::Alias),
                    syn::parse_quote!(crate::primitive::u8),
                    syn::parse_quote!(core::other::u8),
                    syn::parse_quote!(core::<u8>::primitive::u8),
                    syn::parse_quote!(core::primitive::<u8>::u8),
                    syn::parse_quote!(u8<T>),
                    syn::parse_quote!(CustomInt),
                ] {
                    let fb = emit_numeric_verus(
                        &vis,
                        &name,
                        &[],
                        &fallback_ty,
                        &quote!(::verin::Within<#lo, #hi>),
                        &err_name,
                        &NumericConstraint::Within { min: IntBound::Lit(lo), max: IntBound::Lit(hi) },
                        IntSignedness::Signed,
                        &crate::domain::const_param_ident(&fallback_ty, None),
                        &[],
                    )
                    .to_string();
                    prop_assert!(fb.contains("const_value_gate :: i128"));
                    prop_assert!(fb.contains("const fn const_new"));
                }

                let non_path: syn::Type = syn::parse_quote!((u8,));
                let al = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_clone_only,
                    &i8_ty,
                    &quote!(::verin::AtLeast<#lo>),
                    &err_name,
                    &NumericConstraint::AtLeast(IntBound::Lit(lo)),
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&i8_ty, None),
                    &[target_a.clone(), target_b, non_path],
                )
                .to_string();
                prop_assert!(al.contains(&expected_clone));
                prop_assert!(!al.contains("pub fn widen < __VerinElem"));
                prop_assert!(al.contains("pub fn widen_to_wide_a"));
                prop_assert!(al.contains("pub fn widen_to_wide_b"));
                prop_assert!(!al.contains("derive ("));

                let am_u = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &u8_ty,
                    &quote!(::verin::AtMost<#hi>),
                    &err_name,
                    &NumericConstraint::AtMost(IntBound::Lit(hi)),
                    IntSignedness::Unsigned,
                    &crate::domain::const_param_ident(&u8_ty, None),
                    &[],
                )
                .to_string();
                prop_assert!(!am_u.contains(&expected_clone));
                prop_assert!(!am_u.contains("pub fn widen < __VerinElem"));
                prop_assert!(am_u.contains("derive (:: core :: marker :: Copy , Clone)"));
                prop_assert!(am_u.contains("0 <="));

                let am_i = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_non_path,
                    &i8_ty,
                    &quote!(::verin::AtMost<#hi>),
                    &err_name,
                    &NumericConstraint::AtMost(IntBound::Lit(hi)),
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&i8_ty, None),
                    &[],
                )
                .to_string();
                prop_assert!(!am_i.contains(&expected_clone));
                prop_assert!(am_i.contains("derive (123)"));
                prop_assert!(!am_i.contains("0 <="));
                prop_assert!(am_i.contains("verin_type_invariant"));

                let idx_lit = proc_macro2::Literal::u64_unsuffixed(idx_bound);
                let idx = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &usize_ty,
                    &quote!(::verin::IndexBelow<#idx_lit>),
                    &err_name,
                    &NumericConstraint::IndexBelow(UsizeBound::Lit(idx_bound)),
                    IntSignedness::Unsigned,
                    &crate::domain::const_param_ident(&usize_ty, None),
                    &[],
                )
                .to_string();
                prop_assert!(idx.contains("pub const fn get_from"));
                prop_assert!(idx.contains("pub const fn get_mut_from"));
                prop_assert!(idx.contains("pub const fn checked_add (& self"));
                prop_assert!(idx.contains("pub const fn checked_sub (& self"));
                prop_assert!(
                    idx.contains("__verin_out matches :: core :: option :: Option :: Some (__verin_res) ==> (")
                );
                prop_assert!(idx.contains("__verin_out matches :: core :: option :: Option :: None ==> ("));

                let const_idx = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &usize_ty,
                    &quote!(::verin::IndexBelow<{ MAX_SLOTS }>),
                    &err_name,
                    &NumericConstraint::IndexBelow(UsizeBound::Const(Box::new(syn::parse_quote!(
                        MAX_SLOTS
                    )))),
                    IntSignedness::Unsigned,
                    &crate::domain::const_param_ident(&usize_ty, None),
                    &[],
                )
                .to_string();
                prop_assert!(const_idx.contains("MAX_SLOTS"));

                let priv_vis: syn::Visibility = syn::Visibility::Inherited;
                let priv_w = emit_numeric_verus(
                    &priv_vis,
                    &name,
                    &[],
                    &i8_ty,
                    &quote!(::verin::Within<#lo, #hi>),
                    &err_name,
                    &NumericConstraint::Within { min: IntBound::Lit(lo), max: IntBound::Lit(hi) },
                    IntSignedness::Signed,
                    &crate::domain::const_param_ident(&i8_ty, None),
                    std::slice::from_ref(&target_a),
                )
                .to_string();
                prop_assert!(priv_w.contains("fn widen"));
                prop_assert!(priv_w.contains("const fn try_new"));
                prop_assert!(!priv_w.contains("pub (super)"));
                prop_assert!(!priv_w.contains("pub fn widen"));
            }
        }
    }

    mod emit_composite_model_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_composite_model_verus;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_composite_model_verus_for_single_and_multi_field_models(
                suffix in 1u32..500u32,
                is_copy in any::<bool>(),
            ) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Comp{suffix}");
                let seal = format_ident!("__verin_seal");
                let f_a = format_ident!("a_{suffix}");
                let f_b = format_ident!("b_{suffix}");
                let ty_a: syn::Type = syn::parse_quote!(ProducerId);
                let ty_b: syn::Type = syn::parse_quote!(LocalSeq);
                let attrs: Vec<syn::Attribute> = if is_copy {
                    vec![syn::parse_quote!(#[derive(Debug, Clone, ::core::marker::Copy)])]
                } else {
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])]
                };

                let single = emit_composite_model_verus(
                    &vis,
                    &name,
                    &attrs,
                    &[quote!(#f_a: ProducerId)],
                    core::slice::from_ref(&f_a),
                    core::slice::from_ref(&ty_a),
                    &seal,
                    &quote!(ProducerId),
                    &quote!(self.#f_a),
                )
                .to_string();
                let multi = emit_composite_model_verus(
                    &vis,
                    &name,
                    &attrs,
                    &[quote!(#f_a: ProducerId), quote!(#f_b: LocalSeq)],
                    &[f_a.clone(), f_b.clone()],
                    &[ty_a, ty_b],
                    &seal,
                    &quote!((ProducerId, LocalSeq)),
                    &quote!((self.#f_a, self.#f_b)),
                )
                .to_string();

                prop_assert!(single.contains("pub const fn new"));
                let mask_out = "fn __verin_out () { }";
                prop_assert!(single.contains(mask_out));
                prop_assert!(multi.contains("pub const fn new"));
                let clone_hdr = format!("impl :: core :: clone :: Clone for {name}");
                prop_assert_eq!(single.contains(&clone_hdr), !is_copy);
                prop_assert_eq!(multi.contains(&clone_hdr), !is_copy);

                let dep_attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[deprecated])];
                let dep_struct = emit_composite_model_verus(
                    &vis,
                    &name,
                    &dep_attrs,
                    &[quote!(#f_a: ProducerId)],
                    std::slice::from_ref(&f_a),
                    &[syn::parse_quote!(ProducerId)],
                    &seal,
                    &quote!(ProducerId),
                    &quote!(self.#f_a),
                )
                .to_string();
                prop_assert!(dep_struct.contains("# [allow (deprecated)]"));
                let dep_field = emit_composite_model_verus(
                    &vis,
                    &name,
                    &[],
                    &[quote!(#[deprecated] #f_a: ProducerId)],
                    std::slice::from_ref(&f_a),
                    &[syn::parse_quote!(ProducerId)],
                    &seal,
                    &quote!(ProducerId),
                    &quote!(self.#f_a),
                )
                .to_string();
                prop_assert!(dep_field.contains("# [allow (deprecated)]"));
            }
        }
    }

    mod emit_model_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{ModelVerusCheck, ModelVerusField, emit_model_verus};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_model_verus_for_single_and_multi_field_models(suffix in 1u32..500u32) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Model{suffix}");
                let err_name = format_ident!("Model{suffix}Error");
                let variant = format_ident!("Bad{suffix}");
                let exec_expr = quote!((Self::__verin_arg_0));
                let spec_expr = quote!((Self::spec_ok));
                let checks = [ModelVerusCheck {
                    variant: &variant,
                    exec_expr: &exec_expr,
                    spec_expr: &spec_expr,
                }];
                let usize_ty: syn::Type = syn::parse_quote!(usize);
                let f1 = format_ident!("a_{suffix}");
                let f2 = format_ident!("b_{suffix}");
                let field_variant = format_ident!("A{suffix}");
                let field_checks = [ModelVerusField {
                    variant: field_variant,
                    spec_on_self: quote!((self.#f1@ as int) >= 1),
                    spec_on_getter: quote!((self.spec_a()@ as int) >= 1),
                    spec_on_arg: quote!((#f1@ as int) >= 1),
                    exec_fast: quote!(if #f1 < 1 { return ::core::result::Result::Err(#err_name::#variant); }),
                    exec_all: quote!(if #f1 < 1 { ::verin::ValidationCollector::push(&mut __verin_collector, #err_name::#variant); }),
                    step_helper: None,
                    key_ty: Some(syn::parse_quote!(u8)),
                }];
                let clean1 = [quote!(#f1: usize)];
                let clean2 = [quote!(#f1: usize), quote!(#f2: usize)];

                let attrs_clone: Vec<syn::Attribute> = vec![
                    syn::parse_quote!(#[doc = "doc"]),
                    syn::parse_quote!(#[derive(Clone)]),
                ];
                let attrs_debug_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])];
                let attrs_copy_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(::core::marker::Copy, Clone)])];
                let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

                let seal_ident = format_ident!("__verin_model_seal");
                let s_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &[],
                    &checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                let expected_cloned_field = format!(
                    "vstd :: pervasive :: cloned (self . spec_{f1} () , __verin_out . spec_{f1} ())"
                );
                let expected_single_parts = format!("__verin_out == self . spec_{f1} ()");
                let expected_ex = format!("pub struct __VerinExErr ({err_name})");
                prop_assert!(s_out.contains(&expected_clone));
                prop_assert!(s_out.contains(&expected_cloned_field));
                prop_assert!(s_out.contains(&expected_ex));
                prop_assert!(s_out.contains("pub closed spec fn __verin_matches"));
                prop_assert!(s_out.contains("doc = \"doc\""));
                prop_assert!(!s_out.contains("derive (Clone)"));
                prop_assert!(s_out.contains(&expected_single_parts));
                prop_assert!(
                    s_out.contains(
                        "__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> ("
                    )
                );
                prop_assert!(s_out.contains(
                    "__verin_out matches :: core :: result :: Result :: Err (__verin_err) ==> (! ("
                ));
                prop_assert!(s_out.contains(
                    "Self :: __verin_spec_err_tag (__verin_err) == Self :: __verin_spec_expected_err_tags"
                ));
                let expected_err_impl = format!("impl {err_name}");
                prop_assert!(s_out.contains(&expected_err_impl));
                prop_assert!(s_out.contains("open spec fn spec_err_tag"));
                prop_assert!(s_out.contains("open spec fn spec_expected_err_tags"));
                prop_assert!(s_out.contains("open spec fn spec_invariant"));
                prop_assert!(s_out.contains("spec fn __verin_spec_err_tag"));
                prop_assert!(s_out.contains("spec fn __verin_spec_expected_err_tags"));

                let dep_attrs: Vec<syn::Attribute> = vec![syn::parse_quote!(#[deprecated])];
                let dep_struct_out = emit_model_verus(
                    &vis,
                    &name,
                    &dep_attrs,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &field_checks,
                    &[],
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(dep_struct_out.contains("# [allow (deprecated)]"));
                let dep_field_clean = [quote!(#[deprecated] #f1: usize)];
                let dep_field_out = emit_model_verus(
                    &vis,
                    &name,
                    &[],
                    &dep_field_clean,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &field_checks,
                    &[],
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(dep_field_out.contains("# [allow (deprecated)]"));

                // All 4 collision combinations across visibility kinds emit each forwarding
                // shim iff its own name is free (L198).
                let tag_v = format_ident!("spec_err_tag");
                let expected_v = format_ident!("spec_expected_err_tags");
                let vis_variants: [(syn::Visibility, &str); 6] = [
                    (syn::parse_quote!(pub), "pub open spec fn"),
                    (syn::parse_quote!(pub(crate)), "pub open (crate) spec fn"),
                    (syn::parse_quote!(pub(super)), "pub open (super) spec fn"),
                    (syn::parse_quote!(pub(self)), "spec fn"),
                    (syn::parse_quote!(pub(in self)), "spec fn"),
                    (syn::parse_quote!(), "spec fn"),
                ];
                let (ref matrix_vis, matrix_spec_vis) =
                    vis_variants[usize::try_from(suffix).unwrap() % vis_variants.len()];
                let both_coll_checks = [
                    ModelVerusCheck {
                        variant: &tag_v,
                        exec_expr: &exec_expr,
                        spec_expr: &spec_expr,
                    },
                    ModelVerusCheck {
                        variant: &expected_v,
                        exec_expr: &exec_expr,
                        spec_expr: &spec_expr,
                    },
                ];
                for (slice, expect_tag, expect_expected) in [
                    (&checks[..], true, true),
                    (&both_coll_checks[..1], false, true),
                    (&both_coll_checks[1..], true, false),
                    (&both_coll_checks[..], false, false),
                ] {
                    let rendered = emit_model_verus(
                        matrix_vis,
                        &name,
                        &attrs_clone,
                        &clean1,
                        std::slice::from_ref(&f1),
                        std::slice::from_ref(&usize_ty),
                        &seal_ident,
                        &err_name,
                        &[],
                        slice,
                        &quote!(usize),
                        &quote!(self.#f1),
                    )
                    .to_string();
                    let expect_tag_sig = format!("{matrix_spec_vis} spec_err_tag");
                    let expect_exp_sig = format!("{matrix_spec_vis} spec_expected_err_tags");
                    prop_assert_eq!(
                        rendered.contains(&expected_err_impl),
                        expect_tag || expect_expected
                    );
                    prop_assert_eq!(rendered.contains(&expect_tag_sig), expect_tag);
                    prop_assert_eq!(rendered.contains(&expect_exp_sig), expect_expected);
                }

                let cb_tag_v = format_ident!("CbTag{suffix}");
                let cb_inv_v = format_ident!("CbInv{suffix}");
                let cb_coll_checks = [
                    ModelVerusCheck {
                        variant: &cb_tag_v,
                        exec_expr: &quote!(#err_name::spec_err_tag),
                        spec_expr: &quote!(#err_name::spec_expected_err_tags),
                    },
                    ModelVerusCheck {
                        variant: &cb_inv_v,
                        exec_expr: &quote!(crate::#name::spec_invariant),
                        spec_expr: &quote!(Helpers::spec_nz),
                    },
                ];
                let cb_coll_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &[],
                    &cb_coll_checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(!cb_coll_out.contains(&expected_err_impl));
                prop_assert!(cb_coll_out.contains("open spec fn spec_invariant_"));

                let self_tag_checks = [
                    ModelVerusCheck {
                        variant: &cb_tag_v,
                        exec_expr: &quote!(Self::spec_err_tag),
                        spec_expr: &quote!(<Self>::spec_expected_err_tags),
                    },
                    ModelVerusCheck {
                        variant: &cb_inv_v,
                        exec_expr: &quote!(<ErrAlias>::other_a),
                        spec_expr: &quote!(<m::ErrAlias>::other_b),
                    },
                ];
                let self_tag_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &[],
                    &self_tag_checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(self_tag_out.contains(&expected_err_impl));
                prop_assert!(self_tag_out.contains("pub open spec fn spec_err_tag"));
                prop_assert!(self_tag_out.contains("pub open spec fn spec_expected_err_tags"));
                prop_assert!(s_out.contains("__VerinCloneWitness"));
                prop_assert!(s_out.contains("__verin_push_step ("));
                prop_assert!(s_out.contains("spec_push_if"));
                prop_assert!(s_out.contains("DEFAULT_MAX_REPORT_ERRORS"));
                prop_assert!(s_out.contains("spec_is_truncated"));
                prop_assert!(s_out.contains("fn try_new (__verin_arg_0_ : usize)"));

                let m_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_debug_clone,
                    &clean2,
                    &[f1.clone(), f2.clone()],
                    &[usize_ty.clone(), usize_ty.clone()],
                    &seal_ident,
                    &err_name,
                    &field_checks,
                    &checks,
                    &quote!((usize, usize)),
                    &quote!((self.#f1, self.#f2)),
                )
                .to_string();
                let expected_multi_parts =
                    format!("__verin_out == (self . spec_{f1} () , self . spec_{f2} ())");
                prop_assert!(m_out.contains(":: verin :: __private :: verus !"));
                prop_assert!(!m_out.contains("mod __verin_verus_"));
                prop_assert!(m_out.contains(&expected_clone));
                prop_assert!(m_out.contains("derive (Debug)"));
                prop_assert!(!m_out.contains("derive (Debug , Clone)"));
                prop_assert!(m_out.contains(&expected_multi_parts));
                prop_assert!(m_out.contains("key_obeys_cmp_spec :: < u8 > ()"));
                prop_assert!(m_out.contains("group_btree_axioms"));
                prop_assert!(m_out.contains("if :: verin :: ValidationCollector :: is_empty (& __verin_collector)"));
                prop_assert!(
                    m_out.contains("=> 0usize as :: verin :: __private :: vstd :: prelude :: int")
                );
                prop_assert!(
                    m_out.contains("=> 1usize as :: verin :: __private :: vstd :: prelude :: int")
                );
                prop_assert!(m_out.contains("__verin_push_step ("));
                prop_assert!(m_out.contains("& mut __verin_collector ,"));

                let c_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &field_checks,
                    &[],
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(!c_out.contains("impl :: core :: clone :: Clone"));
                prop_assert!(c_out.contains("derive (:: core :: marker :: Copy , Clone)"));
                prop_assert!(!c_out.contains("if :: verin :: ValidationCollector :: is_empty (& __verin_collector)"));

                let n_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_non_path,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &seal_ident,
                    &err_name,
                    &[],
                    &checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(!n_out.contains("impl :: core :: clone :: Clone"));
                prop_assert!(n_out.contains("derive (123)"));
            }
        }
    }

    mod emit_str_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_str_verus;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_str_verus_modules_for_arbitrary_names(suffix in 1u32..500u32) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Str{suffix}");
                let err_name = format_ident!("Str{suffix}Error");
                let pred_ty = quote!(::verin::NonEmpty);
                let map_arms = [quote!(::verin::EmptyError => #err_name::Empty,)];
                let attrs_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])];
                let attrs_plain: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug)])];

                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                let expected_ex = format!("pub struct __VerinExErr ({err_name})");
                let ref_name = format_ident!("Str{suffix}Ref");
                let ref_err_name = format_ident!("Str{suffix}RefError");
                let post_ty = quote!(::verin::IsAsciiUppercase);
                let with_clone = emit_str_verus(
                    &vis,
                    &name,
                    &attrs_clone,
                    &pred_ty,
                    None,
                    &err_name,
                    None,
                    None,
                    &map_arms,
                    &[],
                    Some(&ref_name),
                )
                .to_string();
                prop_assert!(with_clone.contains(&expected_clone));
                prop_assert!(with_clone.contains(&expected_ex));
                let mask_raw = "fn __verin_raw () { }";
                prop_assert!(with_clone.contains(mask_raw));
                prop_assert!(with_clone.contains("verus_clone"));
                prop_assert!(with_clone.contains("pub fn as_str"));
                prop_assert!(with_clone.contains("pub fn as_domain_ref"));
                prop_assert!(
                    with_clone.contains("__verin_out matches :: core :: result :: Result :: Ok (__verin_res) ==> (")
                );

                let norm_fns = [(
                    quote!(::verin::__private::__verus_internal::verus_ascii_uppercase_string),
                    quote!(::verin::__private::__verus_internal::spec_ascii_upper_chars),
                )];
                let with_norm = emit_str_verus(
                    &vis,
                    &name,
                    &attrs_plain,
                    &pred_ty,
                    Some(&post_ty),
                    &err_name,
                    Some(&ref_err_name),
                    None,
                    &map_arms,
                    &norm_fns,
                    Some(&ref_name),
                )
                .to_string();
                let expected_ref_ex = format!("pub struct __VerinExErr ({ref_err_name})");
                prop_assert!(!with_norm.contains(&expected_clone));
                prop_assert!(with_norm.contains(&expected_ref_ex));
                prop_assert!(with_norm.contains("verus_try_new_post"));
                prop_assert!(with_norm.contains("verus_ascii_uppercase_string"));
                prop_assert!(with_norm.contains("verin_type_invariant"));
                prop_assert!(with_norm.contains("NotNormalized"));

                let implied_witness = quote!(::verin::__private::StrImpliesHere);
                let with_implied = emit_str_verus(
                    &vis,
                    &name,
                    &attrs_plain,
                    &pred_ty,
                    Some(&post_ty),
                    &err_name,
                    Some(&ref_err_name),
                    Some(&implied_witness),
                    &map_arms,
                    &norm_fns,
                    Some(&ref_name),
                )
                .to_string();
                prop_assert!(with_implied.contains("verus_try_new_ref_implied_post"));
                prop_assert!(!with_implied.contains("NotNormalized"));

                let with_norm_no_ref = emit_str_verus(
                    &vis,
                    &name,
                    &attrs_plain,
                    &pred_ty,
                    Some(&post_ty),
                    &err_name,
                    None,
                    None,
                    &map_arms,
                    &norm_fns,
                    None,
                )
                .to_string();
                prop_assert!(!with_norm_no_ref.contains("as_domain_ref"));

                let priv_vis: syn::Visibility = syn::Visibility::Inherited;
                let priv_s = emit_str_verus(
                    &priv_vis,
                    &name,
                    &attrs_plain,
                    &pred_ty,
                    None,
                    &err_name,
                    None,
                    None,
                    &map_arms,
                    &[],
                    Some(&ref_name),
                )
                .to_string();
                prop_assert!(priv_s.contains("closed spec fn spec_chars"));
                prop_assert!(priv_s.contains("fn as_domain_ref"));
                prop_assert!(!priv_s.contains("pub (super)"));
                prop_assert!(!priv_s.contains("pub fn as_domain_ref"));
            }
        }
    }

    mod emit_map_verus {
        use proptest::prelude::*;
        use quote::format_ident;

        use super::super::emit_map_verus;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_verus_map_module_for_arbitrary_bounds(
                suffix in 1u32..500u32,
                min in 0usize..=4usize,
                extra in 0usize..=8usize,
            ) {
                let max = min + extra;
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("MapDom{suffix}");
                let err_name = format_ident!("MapDom{suffix}Error");
                let no_gen = syn::Generics::default();
                let gen_v: syn::Generics = syn::parse_quote!(<V>);
                let inner_ty: syn::Type = syn::parse_quote!(BTreeMap<u32, u64>);
                let gen_inner: syn::Type = syn::parse_quote!(BTreeMap<u32, V>);
                let key_ty: syn::Type = syn::parse_quote!(u32);
                let val_ty: syn::Type = syn::parse_quote!(u64);
                let gen_val: syn::Type = syn::parse_quote!(V);
                let attrs_plain: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Debug)])];
                let attrs_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])];

                let b_min = crate::bounds::UsizeBound::Lit(min);
                let b_max = crate::bounds::UsizeBound::Lit(max);
                let out = emit_map_verus(
                    &vis, &name, &no_gen, &attrs_plain, &inner_ty, &key_ty, &val_ty, &b_min,
                    &b_max, &err_name,
                )
                .to_string();
                let expected_ex = format!("pub struct __VerinExErr ({err_name})");
                prop_assert!(out.contains("verin_type_invariant"));
                prop_assert!(out.contains(&expected_ex));
                let mask_m = "fn __verin_m () { }";
                prop_assert!(out.contains(mask_m));
                prop_assert!(out.contains("type V = :: verin :: __private :: vstd :: map :: Map < u32 , u64 >"));
                prop_assert!(!out.contains("mod __verin_verus_"));
                prop_assert!(out.contains("pub fn try_new"));
                prop_assert!(out.contains("pub fn len"));
                prop_assert!(out.contains("pub fn is_empty"));
                prop_assert!(!out.contains("verus_clone_map"));

                let out_clone = emit_map_verus(
                    &vis, &name, &no_gen, &attrs_clone, &inner_ty, &key_ty, &val_ty, &b_min,
                    &b_max, &err_name,
                )
                .to_string();
                prop_assert!(out_clone.contains("verus_clone_map"));

                let out_gen = emit_map_verus(
                    &vis, &name, &gen_v, &attrs_clone, &gen_inner, &key_ty, &gen_val, &b_min,
                    &b_max, &err_name,
                )
                .to_string();
                prop_assert!(out_gen.contains("reject_recursive_types (V)"));
                prop_assert!(out_gen.contains("verus_clone_map"));
                prop_assert!(out_gen.contains("where V : :: core :: clone :: Clone"));

                let ref_gen: syn::Generics = syn::parse_quote!(<Tag: 'static>);
                let ref_inner: syn::Type = syn::parse_quote!(BTreeMap<u32, &'static Tag>);
                let ref_val: syn::Type = syn::parse_quote!(&'static Tag);
                let out_ref = emit_map_verus(
                    &vis, &name, &ref_gen, &attrs_clone, &ref_inner, &key_ty, &ref_val, &b_min,
                    &b_max, &err_name,
                )
                .to_string();
                prop_assert!(out_ref.contains("where Tag : :: core :: clone :: Clone"));
            }
        }
    }

    mod emit_vec_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{VecVerusKind, emit_vec_verus};
        use crate::bounds::UsizeBound;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_vec_verus_for_all_kinds_and_min_boundaries(
                suffix in 1u32..500u32,
                hi in 2usize..32usize,
            ) {
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Vec{suffix}");
                let err_name = format_ident!("Vec{suffix}Error");
                let no_gen = syn::Generics::default();
                let gen_t: syn::Generics = syn::parse_quote!(<Item>);
                let vec_ty: syn::Type = syn::parse_quote!(Vec<u16>);
                let elem_ty: syn::Type = syn::parse_quote!(u16);
                let gen_vec_ty: syn::Type = syn::parse_quote!(Vec<Item>);
                let gen_elem_ty: syn::Type = syn::parse_quote!(Item);
                let pred_ty = quote!(::verin::LenItems<1, #hi>);
                let attrs_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])];
                let attrs_plain: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug)])];
                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                let expected_ex = format!("pub struct __VerinExErr ({err_name})");
                let expected_len_err = format!("{err_name} :: Len {{ actual : __verin_actual }}");
                let expected_dup_err = format!("{err_name} :: Duplicate {{ index : __verin_index }}");
                let b0 = UsizeBound::Lit(0);
                let b1 = UsizeBound::Lit(1);
                let b_hi = UsizeBound::Lit(hi);

                let l1 = emit_vec_verus(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs_clone,
                    &vec_ty,
                    &elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::Len(&b1, &b_hi),
                )
                .to_string();
                prop_assert!(l1.contains(&expected_clone));
                prop_assert!(l1.contains(&expected_ex));
                prop_assert!(l1.contains("verus_clone_len"));
                prop_assert!(l1.contains("verus_try_push_cloned"));
                prop_assert!(l1.contains("pub fn first"));
                prop_assert!(l1.contains(&expected_len_err));
                prop_assert!(!l1.contains("broadcast use group_laws_eq"));

                let gen_v = emit_vec_verus(
                    &vis,
                    &name,
                    &gen_t,
                    &attrs_clone,
                    &gen_vec_ty,
                    &gen_elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::Len(&b0, &b_hi),
                )
                .to_string();
                prop_assert!(gen_v.contains("reject_recursive_types (Item)"));
                prop_assert!(gen_v.contains("where Item : :: core :: clone :: Clone"));

                let ref_gen: syn::Generics = syn::parse_quote!(<Tag: 'static>);
                let ref_vec_ty: syn::Type = syn::parse_quote!(Vec<&'static Tag>);
                let ref_elem_ty: syn::Type = syn::parse_quote!(&'static Tag);
                let ref_v = emit_vec_verus(
                    &vis,
                    &name,
                    &ref_gen,
                    &attrs_clone,
                    &ref_vec_ty,
                    &ref_elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::Len(&b0, &b_hi),
                )
                .to_string();
                prop_assert!(ref_v.contains("where Tag : :: core :: clone :: Clone"));

                let l0 = emit_vec_verus(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs_plain,
                    &vec_ty,
                    &elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::Len(&b0, &b_hi),
                )
                .to_string();
                prop_assert!(!l0.contains(&expected_clone));
                prop_assert!(!l0.contains("pub fn first"));

                let d = emit_vec_verus(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs_clone,
                    &vec_ty,
                    &elem_ty,
                    &quote!(::verin::Distinct),
                    &err_name,
                    VecVerusKind::Distinct,
                )
                .to_string();
                prop_assert!(d.contains("group_laws_eq"));
                prop_assert!(d.contains("obeys_concrete_eq :: < u16 > ()"));
                prop_assert!(d.contains("obeys_clone_eq :: < u16 > ()"));
                prop_assert_eq!(
                    d.matches("for < '__verin_a > u16 : :: verin :: __private :: __verus_internal :: VerusDistinctEq")
                        .count(),
                    2
                );
                prop_assert!(d.contains("verus_clone_eq"));
                prop_assert!(d.contains("verus_try_push_cloned"));
                prop_assert!(d.contains(&expected_dup_err));
                prop_assert!(!d.contains("pub fn first"));

                let ld0 = emit_vec_verus(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs_plain,
                    &vec_ty,
                    &elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::LenDistinct(&b0, &b_hi),
                )
                .to_string();
                prop_assert!(ld0.contains("spec_distinct"));
                prop_assert_eq!(
                    ld0.matches("for < '__verin_a > u16 : :: verin :: __private :: __verus_internal :: VerusDistinctEq")
                        .count(),
                    2
                );
                prop_assert!(ld0.contains(&expected_len_err));
                prop_assert!(ld0.contains(&expected_dup_err));
                prop_assert!(!ld0.contains("pub fn first"));

                let ld1 = emit_vec_verus(
                    &vis,
                    &name,
                    &no_gen,
                    &attrs_clone,
                    &vec_ty,
                    &elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::LenDistinct(&b1, &b_hi),
                )
                .to_string();
                prop_assert!(ld1.contains("spec_distinct"));
                prop_assert!(ld1.contains("pub fn first"));
                prop_assert!(ld1.contains("pub fn last"));

                let priv_vis: syn::Visibility = syn::Visibility::Inherited;
                let priv_v = emit_vec_verus(
                    &priv_vis,
                    &name,
                    &no_gen,
                    &attrs_plain,
                    &vec_ty,
                    &elem_ty,
                    &pred_ty,
                    &err_name,
                    VecVerusKind::Len(&b1, &b_hi),
                )
                .to_string();
                prop_assert!(priv_v.contains("spec fn spec_invariant"));
                prop_assert!(!priv_v.contains("pub (super)"));
                prop_assert!(!priv_v.contains("pub open spec fn spec_invariant"));
            }
        }
    }
}
