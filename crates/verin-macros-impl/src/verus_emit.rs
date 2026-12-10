//! Verus `#[verifier::type_invariant]` and `View` emission for `#[verin::domain]`.
//!
//! Emits `#[allow(unexpected_cfgs)] #[cfg(verus_keep_ghost)]` blocks that wrap
//! the domain struct and its verified methods in `::verin::__private::verus!`.
//! Under ordinary `cargo` (`#[cfg(not(verus_keep_ghost))]`), none of these
//! items are compiled or resolved, keeping plain builds completely free of `vstd`.

use proc_macro2::{Punct, Spacing, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::{Attribute, Ident, Type, Visibility};

use crate::domain::NumericConstraint;

/// Compute visibility for items declared inside a private child module
/// (`mod __verin_verus_*`) so they match the enclosing item's visibility
/// without violating `unreachable_pub` or Verus visibility rules.
pub fn child_mod_vis(vis: &Visibility) -> TokenStream {
    match vis {
        Visibility::Public(_) => quote!(pub),
        Visibility::Inherited => quote!(pub(super)),
        Visibility::Restricted(r) => {
            if r.path.is_ident("crate") {
                quote!(pub(crate))
            } else if r.path.is_ident("self") {
                quote!(pub(super))
            } else if r.path.is_ident("super") {
                quote!(pub(in super::super))
            } else {
                quote!(pub(crate))
            }
        }
    }
}

/// Build Verus's 3-character `==>` implication token with `Spacing::Joint`
/// (plain `quote! { ==> }` splits into `==` (Alone) + `>`).
fn verus_implies() -> TokenStream {
    [
        TokenTree::Punct(Punct::new('=', Spacing::Joint)),
        TokenTree::Punct(Punct::new('=', Spacing::Joint)),
        TokenTree::Punct(Punct::new('>', Spacing::Alone)),
    ]
    .into_iter()
    .collect()
}

fn bounds_expr(
    constraint: &NumericConstraint,
    is_unsigned: bool,
    expr: &TokenStream,
) -> TokenStream {
    match *constraint {
        NumericConstraint::Within(min, max) => quote! {
            (#min as int) <= (#expr as int) && (#expr as int) <= (#max as int)
        },
        NumericConstraint::AtLeast(min) => quote! {
            (#min as int) <= (#expr as int)
        },
        NumericConstraint::AtMost(max) => {
            if is_unsigned {
                quote! {
                    0 <= (#expr as int) && (#expr as int) <= (#max as int)
                }
            } else {
                quote! {
                    (#expr as int) <= (#max as int)
                }
            }
        }
        NumericConstraint::IndexBelow(n) => quote! {
            0 <= (#expr as int) && (#expr as int) < (#n as int)
        },
    }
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
    is_unsigned: bool,
    try_new_map: &TokenStream,
    widens_to: &[Type],
) -> TokenStream {
    let mod_name = format_ident!("__verin_verus_{name}");
    let imp = verus_implies();
    let inv_on_inner = bounds_expr(constraint, is_unsigned, &quote! { self.0.spec_inner() });
    let inv_on_refined = bounds_expr(constraint, is_unsigned, &quote! { refined.spec_inner() });
    let bounds_on_raw = bounds_expr(constraint, is_unsigned, &quote! { raw });
    let bounds_on_ref_out = bounds_expr(constraint, is_unsigned, &quote! { *out });
    let bounds_on_val_out = bounds_expr(constraint, is_unsigned, &quote! { out });

    let verus_widen = match widens_to {
        [single] => quote! {
            /// Verified zero-cost widening into the declared target domain type.
            #[inline]
            #[must_use]
            pub fn widen(self) -> (out: #single)
                ensures
                    out@ == self@,
            {
                proof {
                    use_type_invariant(&self);
                }
                <#single>::__verin_from_refined(self.0.weaken())
            }
        },
        _ => quote! {},
    };

    let extra_verus_methods = match *constraint {
        NumericConstraint::IndexBelow(n) => quote! {
            /// Verified panic-free shared indexing into `[T; N]`.
            #[inline]
            #[must_use]
            pub fn get_from<'a, T>(&self, array: &'a [T; #n]) -> (out: &'a T)
                ensures
                    0 <= self@ && self@ < (#n as int),
                    *out == array[self@],
            {
                proof {
                    use_type_invariant(self);
                }
                self.0.get_from(array)
            }

            /// Verified checked addition preserving `0..N`.
            #[inline]
            #[must_use]
            pub fn checked_add(self, rhs: usize) -> (out: Option<Self>)
                ensures
                    out matches Some(res) #imp (
                        res@ == self@ + (rhs as int)
                        && 0 <= res@
                        && res@ < (#n as int)
                    ),
                    out matches None #imp (
                        self@ + (rhs as int) >= (#n as int)
                    ),
            {
                proof {
                    use_type_invariant(&self);
                }
                match self.0.checked_add(rhs) {
                    Some(idx) => Some(Self(idx)),
                    None => None,
                }
            }

            /// Verified checked subtraction preserving `0..N`.
            #[inline]
            #[must_use]
            pub fn checked_sub(self, rhs: usize) -> (out: Option<Self>)
                ensures
                    out matches Some(res) #imp (
                        res@ == self@ - (rhs as int)
                        && 0 <= res@
                        && res@ < (#n as int)
                    ),
                    out matches None #imp (
                        self@ < (rhs as int)
                    ),
            {
                proof {
                    use_type_invariant(&self);
                }
                match self.0.checked_sub(rhs) {
                    Some(idx) => Some(Self(idx)),
                    None => None,
                }
            }
        },
        NumericConstraint::Within(_, _)
        | NumericConstraint::AtLeast(_)
        | NumericConstraint::AtMost(_) => quote! {},
    };

    let (verus_attrs, emit_verified_clone) = strip_non_copy_clone_derive(attrs);
    let verified_clone_impl = if emit_verified_clone {
        quote! {
            impl ::core::clone::Clone for #name {
                #[inline]
                fn clone(&self) -> (out: Self)
                    ensures
                        out@ == self@,
                {
                    proof {
                        use_type_invariant(self);
                    }
                    Self(self.0)
                }
            }
        }
    } else {
        quote! {}
    };

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #(#verus_attrs)*
                #[repr(transparent)]
                #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);
            }

            #[allow(non_snake_case, unused_imports, unreachable_pub)]
            mod #mod_name {
                use super::*;
                use ::verin::__private::vstd::prelude::*;

                ::verin::__private::verus! {
                    #[verifier::external_type_specification]
                    #[allow(missing_docs, unreachable_pub)]
                    pub struct ExDomainErr(#err_name);

                    #verified_clone_impl

                    impl View for #name {
                        type V = int;

                        closed spec fn view(&self) -> int {
                            self.0.spec_inner() as int
                        }
                    }

                    #[allow(clippy::same_name_method)]
                    impl #name {
                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> bool {
                            #inv_on_inner
                        }

                        /// Internal Z3-checked constructor for zero-cost `widens_to`.
                        #[doc(hidden)]
                        #[inline]
                        pub fn __verin_from_refined(
                            refined: ::verin::Refined<#inner_ty, #pred_ty>,
                        ) -> (out: Self)
                            requires
                                #inv_on_refined,
                            ensures
                                out@ == (refined.spec_inner() as int),
                        {
                            Self(refined)
                        }

                        /// Validate `raw` against the domain invariant and construct `Self`.
                        #[inline]
                        pub fn try_new(raw: #inner_ty) -> (out: Result<Self, #err_name>)
                            ensures
                                out matches Ok(res) #imp (
                                    res@ == (raw as int)
                                    && (#bounds_on_raw)
                                ),
                        {
                            #try_new_map
                        }

                        /// Zero-cost shared borrow of the underlying value, exposing
                        /// the carried `#[verifier::type_invariant]` bounds to Z3.
                        #[inline]
                        #[must_use]
                        pub fn as_inner(&self) -> (out: &#inner_ty)
                            ensures
                                (*out as int) == self@,
                                #bounds_on_ref_out,
                        {
                            proof {
                                use_type_invariant(self);
                            }
                            self.0.as_inner()
                        }

                        /// Consume this domain value and return the underlying carrier.
                        #[inline]
                        #[must_use]
                        pub fn into_inner(self) -> (out: #inner_ty)
                            ensures
                                (out as int) == self@,
                                #bounds_on_val_out,
                        {
                            proof {
                                use_type_invariant(&self);
                            }
                            self.0.into_inner()
                        }

                        #verus_widen
                        #extra_verus_methods
                    }
                }
            }
        }
    }
}

fn derive_ends_with(path: &syn::Path, target: &str) -> bool {
    path.segments.last().is_some_and(|seg| seg.ident == target)
}

fn derive_paths(attr: &Attribute) -> Option<Vec<syn::Path>> {
    if !attr.path().is_ident("derive") {
        return None;
    }
    attr.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated)
        .ok()
        .map(|paths| paths.into_iter().collect())
}

/// For Verus structs with `#[verifier::type_invariant]` that derive `Clone`
/// without `Copy`, strip `Clone` from `#[derive(...)]` so Verus emitters can
/// emit a Z3-verified `Clone` implementation invoking `use_type_invariant(self)`.
fn strip_non_copy_clone_derive(attrs: &[Attribute]) -> (Vec<Attribute>, bool) {
    let mut has_copy = false;
    let mut has_clone = false;
    for attr in attrs {
        if let Some(paths) = derive_paths(attr) {
            for path in paths {
                if derive_ends_with(&path, "Copy") {
                    has_copy = true;
                } else if derive_ends_with(&path, "Clone") {
                    has_clone = true;
                }
            }
        }
    }
    if has_copy || !has_clone {
        return (attrs.to_vec(), false);
    }

    let mut out = Vec::with_capacity(attrs.len());
    for attr in attrs {
        if let Some(paths) = derive_paths(attr) {
            let kept: Vec<syn::Path> =
                paths.into_iter().filter(|p| !derive_ends_with(p, "Clone")).collect();
            if !kept.is_empty() {
                out.push(syn::parse_quote!(#[derive(#(#kept),*)]));
            }
        } else {
            out.push(attr.clone());
        }
    }
    (out, true)
}

/// Verified check pair `(variant, exec_fn, spec_fn)` for `#[verin::model]`.
pub struct ModelVerusCheck<'a> {
    pub variant: &'a Ident,
    pub exec_expr: &'a syn::Expr,
    pub spec_expr: &'a syn::Expr,
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn emit_model_verus(
    vis: &Visibility,
    name: &Ident,
    struct_attrs: &[Attribute],
    clean_fields: &[TokenStream],
    field_idents: &[Ident],
    field_tys: &[Type],
    err_name: &Ident,
    checks: &[ModelVerusCheck<'_>],
    into_parts_ret: &TokenStream,
    into_parts_body: &TokenStream,
) -> TokenStream {
    let verus_mod = format_ident!("__verin_verus_model_{name}");
    let mvis = child_mod_vis(vis);
    let imp = verus_implies();
    let spec_getters: Vec<Ident> =
        field_idents.iter().map(|id| format_ident!("spec_{id}")).collect();

    let spec_getter_fns: Vec<TokenStream> = field_idents
        .iter()
        .zip(field_tys.iter())
        .zip(spec_getters.iter())
        .map(|((ident, ty), spec_fn)| {
            let doc = format!("Verus specification accessor for the `{ident}` field.");
            quote! {
                #[doc = #doc]
                #mvis closed spec fn #spec_fn(&self) -> #ty {
                    self.#ident
                }
            }
        })
        .collect();

    let inv_on_self_fields: Vec<TokenStream> = checks
        .iter()
        .map(|c| {
            let spec = c.spec_expr;
            quote! { (#spec)(#(self.#field_idents),*) }
        })
        .collect();

    let inv_on_self_spec_getters: Vec<TokenStream> = checks
        .iter()
        .map(|c| {
            let spec = c.spec_expr;
            quote! { (#spec)(#(self.#spec_getters()),*) }
        })
        .collect();

    let inv_on_args: Vec<TokenStream> = checks
        .iter()
        .map(|c| {
            let spec = c.spec_expr;
            quote! { (#spec)(#(#field_idents),*) }
        })
        .collect();

    let exec_checks: Vec<TokenStream> = checks
        .iter()
        .map(|c| {
            let exec = c.exec_expr;
            let variant = c.variant;
            quote! {
                if !(#exec)(#(&#field_idents),*) {
                    return ::core::result::Result::Err(#err_name::#variant);
                }
            }
        })
        .collect();

    let verified_getters: Vec<TokenStream> = field_idents
        .iter()
        .zip(field_tys.iter())
        .zip(spec_getters.iter())
        .map(|((ident, ty), spec_fn)| {
            let doc = format!(
                "Borrow the validated `{ident}` field, exposing the carried `#[verifier::type_invariant]` to Z3."
            );
            quote! {
                #[doc = #doc]
                #[inline]
                #[must_use]
                #mvis const fn #ident(&self) -> (out: &#ty)
                    ensures
                        *out == self.#spec_fn(),
                        #(#inv_on_self_spec_getters,)*
                {
                    proof {
                        use_type_invariant(self);
                    }
                    &self.#ident
                }
            }
        })
        .collect();

    let into_parts_ensures = if spec_getters.len() == 1 {
        let sg = &spec_getters[0];
        quote! { out == self.#sg() }
    } else {
        quote! { out == (#(self.#spec_getters()),*) }
    };

    let (verus_struct_attrs, emit_verified_clone) = strip_non_copy_clone_derive(struct_attrs);
    let verified_clone_impl = if emit_verified_clone {
        quote! {
            impl ::core::clone::Clone for #name {
                #[inline]
                fn clone(&self) -> (out: Self) {
                    proof {
                        use_type_invariant(self);
                    }
                    Self {
                        #(#field_idents: ::core::clone::Clone::clone(&self.#field_idents),)*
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
                }
            }

            #[allow(non_snake_case, unused_imports, unreachable_pub)]
            mod #verus_mod {
                use super::*;
                use ::verin::__private::vstd::prelude::*;

                ::verin::__private::verus! {
                    #[verifier::external_type_specification]
                    #[allow(missing_docs, unreachable_pub)]
                    pub struct ExModelErr(#err_name);

                    #verified_clone_impl

                    impl #name {
                        #(#spec_getter_fns)*

                        #[verifier::type_invariant]
                        spec fn verin_type_invariant(self) -> bool {
                            #(#inv_on_self_fields &&)* true
                        }

                        /// Fail-fast Z3-verified constructor enforcing every declared
                        /// cross-field invariant before constructing `Self`.
                        #[inline]
                        #mvis fn try_new(#(#field_idents: #field_tys),*) -> (out: Result<Self, #err_name>)
                            ensures
                                out matches Ok(res) #imp (
                                    #(res.#spec_getters() == #field_idents &&)*
                                    #(#inv_on_args &&)*
                                    true
                                ),
                                out matches Err(_) #imp !(#(#inv_on_args &&)* true),
                        {
                            #(#exec_checks)*
                            ::core::result::Result::Ok(Self { #(#field_idents),* })
                        }

                        #(#verified_getters)*

                        /// Consume the model and return its validated fields in declaration order.
                        #[inline]
                        #[must_use]
                        #mvis fn into_parts(self) -> (out: #into_parts_ret)
                            ensures
                                #into_parts_ensures,
                                #(#inv_on_self_spec_getters,)*
                        {
                            proof {
                                use_type_invariant(&self);
                            }
                            #into_parts_body
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod child_mod_vis {
        use quote::quote;

        use super::super::child_mod_vis;

        #[test]
        fn maps_all_visibility_variants_for_child_module() {
            let cases = [
                (quote!(pub), "pub"),
                (quote!(), "pub (super)"),
                (quote!(pub(crate)), "pub (crate)"),
                (quote!(pub(self)), "pub (super)"),
                (quote!(pub(super)), "pub (in super :: super)"),
                (quote!(pub(in crate::foo)), "pub (crate)"),
            ];
            for (vis_ts, expected) in cases {
                let vis: syn::Visibility = syn::parse2(vis_ts).unwrap();
                assert_eq!(child_mod_vis(&vis).to_string(), expected);
            }
        }
    }

    mod emit_numeric_verus {
        use quote::{format_ident, quote};

        use super::super::emit_numeric_verus;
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
            let try_new = quote!(Ok(Self(refined)));

            let attrs_debug_clone: Vec<syn::Attribute> = vec![
                syn::parse_quote!(#[doc = "doc comment"]),
                syn::parse_quote!(#[derive(Debug, Clone)]),
            ];
            let attrs_clone_only: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(Clone)])];
            let attrs_copy_clone: Vec<syn::Attribute> =
                vec![syn::parse_quote!(#[derive(Copy, Clone)])];
            let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

            let within_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_debug_clone,
                &u8_ty,
                &quote!(::verin::Within<1, 100>),
                &err_name,
                &NumericConstraint::Within(1, 100),
                true,
                &try_new,
                std::slice::from_ref(&target_a),
            )
            .to_string();
            assert!(within_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(within_out.contains("pub fn widen"));
            assert!(within_out.contains("derive (Debug)"));
            assert!(!within_out.contains("derive (Debug , Clone)"));
            assert!(within_out.contains("doc = \"doc comment\""));
            assert!(within_out.contains("out matches Ok (res) ==> ("));

            let at_least_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_clone_only,
                &i8_ty,
                &quote!(::verin::AtLeast<-5>),
                &err_name,
                &NumericConstraint::AtLeast(-5),
                false,
                &try_new,
                &[target_a, target_b],
            )
            .to_string();
            assert!(at_least_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(!at_least_out.contains("pub fn widen"));
            assert!(!at_least_out.contains("derive ("));

            let at_most_unsigned_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &u8_ty,
                &quote!(::verin::AtMost<100>),
                &err_name,
                &NumericConstraint::AtMost(100),
                true,
                &try_new,
                &[],
            )
            .to_string();
            assert!(!at_most_unsigned_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(at_most_unsigned_out.contains("derive (Copy , Clone)"));
            assert!(at_most_unsigned_out.contains("0 <="));

            let at_most_signed_out = emit_numeric_verus(
                &vis,
                &name,
                &attrs_non_path,
                &i8_ty,
                &quote!(::verin::AtMost<0>),
                &err_name,
                &NumericConstraint::AtMost(0),
                false,
                &try_new,
                &[],
            )
            .to_string();
            assert!(!at_most_signed_out.contains("impl :: core :: clone :: Clone for Rate"));
            assert!(at_most_signed_out.contains("derive (123)"));
            assert!(!at_most_signed_out.contains("0 <="));
            assert!(at_most_signed_out.contains("as int) <= (0i128 as int)"));
        }

        #[test]
        fn emits_index_below_verus_module_with_checked_ops() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Rate");
            let err_name = format_ident!("RateError");
            let usize_ty: syn::Type = syn::parse_quote!(usize);
            let try_new = quote!(Ok(Self(refined)));

            let idx_out = emit_numeric_verus(
                &vis,
                &name,
                &[],
                &usize_ty,
                &quote!(::verin::IndexBelow<4>),
                &err_name,
                &NumericConstraint::IndexBelow(4),
                true,
                &try_new,
                &[],
            )
            .to_string();
            assert!(idx_out.contains("pub fn get_from"));
            assert!(idx_out.contains("pub fn checked_add"));
            assert!(idx_out.contains("pub fn checked_sub"));
            assert!(idx_out.contains("out matches Some (res) ==> ("));
            assert!(idx_out.contains("out matches None ==> ("));
        }
    }

    mod emit_model_verus {
        use quote::{format_ident, quote};

        use super::super::{ModelVerusCheck, emit_model_verus};

        #[test]
        fn emits_model_verus_for_single_and_multi_field_and_clone_derives() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Span");
            let err_name = format_ident!("SpanError");
            let variant = format_ident!("Empty");
            let exec_expr: syn::Expr = syn::parse_quote!(Self::check_span);
            let spec_expr: syn::Expr = syn::parse_quote!(Self::spec_span);
            let checks = [ModelVerusCheck {
                variant: &variant,
                exec_expr: &exec_expr,
                spec_expr: &spec_expr,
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
                vec![syn::parse_quote!(#[derive(Copy, Clone)])];
            let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

            let single_out = emit_model_verus(
                &vis,
                &name,
                &attrs_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &err_name,
                &checks,
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(single_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(single_out.contains("doc = \"doc\""));
            assert!(!single_out.contains("derive ("));
            assert!(single_out.contains("out == self . spec_start ()"));
            assert!(single_out.contains("out matches Ok (res) ==> ("));
            assert!(single_out.contains("out matches Err (_) ==> ! ("));

            let multi_out = emit_model_verus(
                &vis,
                &name,
                &attrs_debug_clone,
                &clean2,
                &[f1.clone(), f2],
                &[usize_ty.clone(), usize_ty.clone()],
                &err_name,
                &checks,
                &quote!((usize, usize)),
                &quote!((self.start, self.end)),
            )
            .to_string();
            assert!(multi_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(multi_out.contains("derive (Debug)"));
            assert!(!multi_out.contains("derive (Debug , Clone)"));
            assert!(multi_out.contains("out == (self . spec_start () , self . spec_end ())"));

            let copy_out = emit_model_verus(
                &vis,
                &name,
                &attrs_copy_clone,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &err_name,
                &checks,
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(!copy_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(copy_out.contains("derive (Copy , Clone)"));

            let non_path_out = emit_model_verus(
                &vis,
                &name,
                &attrs_non_path,
                &clean1,
                std::slice::from_ref(&f1),
                std::slice::from_ref(&usize_ty),
                &err_name,
                &checks,
                &quote!(usize),
                &quote!(self.start),
            )
            .to_string();
            assert!(!non_path_out.contains("impl :: core :: clone :: Clone for Span"));
            assert!(non_path_out.contains("derive (123)"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod child_mod_vis {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::child_mod_vis;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_produces_nonempty_child_visibility(suffix in 1u32..500u32) {
                let sub = format_ident!("m_{suffix}");
                let cases = [
                    (quote!(pub), "pub"),
                    (quote!(), "pub (super)"),
                    (quote!(pub(crate)), "pub (crate)"),
                    (quote!(pub(self)), "pub (super)"),
                    (quote!(pub(super)), "pub (in super :: super)"),
                    (quote!(pub(in crate::#sub)), "pub (crate)"),
                ];
                for (vis_ts, expected) in cases {
                    let vis: syn::Visibility = syn::parse2(vis_ts).unwrap();
                    prop_assert_eq!(child_mod_vis(&vis).to_string(), expected);
                }
            }
        }
    }

    mod emit_numeric_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::emit_numeric_verus;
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
                idx_bound in 1usize..=64usize,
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
                let try_new = quote!(Ok(Self(refined)));

                let attrs_debug_clone: Vec<syn::Attribute> = vec![
                    syn::parse_quote!(#[doc = "doc"]),
                    syn::parse_quote!(#[derive(Debug, Clone)]),
                ];
                let attrs_clone_only: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Clone)])];
                let attrs_copy_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Copy, Clone)])];
                let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

                let w = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_debug_clone,
                    &i8_ty,
                    &quote!(::verin::Within<#lo, #hi>),
                    &err_name,
                    &NumericConstraint::Within(lo, hi),
                    false,
                    &try_new,
                    std::slice::from_ref(&target_a),
                )
                .to_string();
                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                prop_assert!(w.contains("pub fn widen"));
                prop_assert!(w.contains(&expected_clone));
                prop_assert!(w.contains("derive (Debug)"));
                prop_assert!(!w.contains("derive (Debug , Clone)"));
                prop_assert!(w.contains("doc = \"doc\""));
                prop_assert!(w.contains("out matches Ok (res) ==> ("));

                let al = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_clone_only,
                    &i8_ty,
                    &quote!(::verin::AtLeast<#lo>),
                    &err_name,
                    &NumericConstraint::AtLeast(lo),
                    false,
                    &try_new,
                    &[target_a, target_b],
                )
                .to_string();
                prop_assert!(al.contains(&expected_clone));
                prop_assert!(!al.contains("pub fn widen"));
                prop_assert!(!al.contains("derive ("));

                let am_u = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &u8_ty,
                    &quote!(::verin::AtMost<#hi>),
                    &err_name,
                    &NumericConstraint::AtMost(hi),
                    true,
                    &try_new,
                    &[],
                )
                .to_string();
                prop_assert!(!am_u.contains(&expected_clone));
                prop_assert!(am_u.contains("derive (Copy , Clone)"));
                prop_assert!(am_u.contains("0 <="));

                let am_i = emit_numeric_verus(
                    &vis,
                    &name,
                    &attrs_non_path,
                    &i8_ty,
                    &quote!(::verin::AtMost<#hi>),
                    &err_name,
                    &NumericConstraint::AtMost(hi),
                    false,
                    &try_new,
                    &[],
                )
                .to_string();
                prop_assert!(!am_i.contains(&expected_clone));
                prop_assert!(am_i.contains("derive (123)"));
                prop_assert!(!am_i.contains("0 <="));
                prop_assert!(am_i.contains("verin_type_invariant"));

                let idx = emit_numeric_verus(
                    &vis,
                    &name,
                    &[],
                    &usize_ty,
                    &quote!(::verin::IndexBelow<#idx_bound>),
                    &err_name,
                    &NumericConstraint::IndexBelow(idx_bound),
                    true,
                    &try_new,
                    &[],
                )
                .to_string();
                prop_assert!(idx.contains("pub fn get_from"));
                prop_assert!(idx.contains("pub fn checked_add"));
                prop_assert!(idx.contains("pub fn checked_sub"));
                prop_assert!(idx.contains("out matches Some (res) ==> ("));
                prop_assert!(idx.contains("out matches None ==> ("));
            }
        }
    }

    mod emit_model_verus {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{ModelVerusCheck, emit_model_verus};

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
                let exec_expr: syn::Expr = syn::parse_quote!(Self::check_ok);
                let spec_expr: syn::Expr = syn::parse_quote!(Self::spec_ok);
                let checks = [ModelVerusCheck {
                    variant: &variant,
                    exec_expr: &exec_expr,
                    spec_expr: &spec_expr,
                }];
                let usize_ty: syn::Type = syn::parse_quote!(usize);
                let f1 = format_ident!("a_{suffix}");
                let f2 = format_ident!("b_{suffix}");
                let clean1 = [quote!(#f1: usize)];
                let clean2 = [quote!(#f1: usize), quote!(#f2: usize)];

                let attrs_clone: Vec<syn::Attribute> = vec![
                    syn::parse_quote!(#[doc = "doc"]),
                    syn::parse_quote!(#[derive(Clone)]),
                ];
                let attrs_debug_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Debug, Clone)])];
                let attrs_copy_clone: Vec<syn::Attribute> =
                    vec![syn::parse_quote!(#[derive(Copy, Clone)])];
                let attrs_non_path: Vec<syn::Attribute> = vec![syn::parse_quote!(#[derive(123)])];

                let s_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &err_name,
                    &checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                let expected_clone = format!("impl :: core :: clone :: Clone for {name}");
                let expected_single_parts = format!("out == self . spec_{f1} ()");
                prop_assert!(s_out.contains(&expected_clone));
                prop_assert!(s_out.contains("doc = \"doc\""));
                prop_assert!(!s_out.contains("derive ("));
                prop_assert!(s_out.contains(&expected_single_parts));
                prop_assert!(s_out.contains("out matches Ok (res) ==> ("));
                prop_assert!(s_out.contains("out matches Err (_) ==> ! ("));

                let m_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_debug_clone,
                    &clean2,
                    &[f1.clone(), f2.clone()],
                    &[usize_ty.clone(), usize_ty.clone()],
                    &err_name,
                    &checks,
                    &quote!((usize, usize)),
                    &quote!((self.#f1, self.#f2)),
                )
                .to_string();
                let expected_mod = format!("__verin_verus_model_{name}");
                let expected_multi_parts =
                    format!("out == (self . spec_{f1} () , self . spec_{f2} ())");
                prop_assert!(m_out.contains(&expected_mod));
                prop_assert!(m_out.contains(&expected_clone));
                prop_assert!(m_out.contains("derive (Debug)"));
                prop_assert!(!m_out.contains("derive (Debug , Clone)"));
                prop_assert!(m_out.contains(&expected_multi_parts));

                let c_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_copy_clone,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &err_name,
                    &checks,
                    &quote!(usize),
                    &quote!(self.#f1),
                )
                .to_string();
                prop_assert!(!c_out.contains("impl :: core :: clone :: Clone"));
                prop_assert!(c_out.contains("derive (Copy , Clone)"));

                let n_out = emit_model_verus(
                    &vis,
                    &name,
                    &attrs_non_path,
                    &clean1,
                    std::slice::from_ref(&f1),
                    std::slice::from_ref(&usize_ty),
                    &err_name,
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
}
