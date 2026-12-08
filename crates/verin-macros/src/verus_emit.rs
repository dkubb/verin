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

    quote! {
        ::verin::__verin_if_verus! {
            ::verin::__private::verus! {
                #(#attrs)*
                #[repr(transparent)]
                #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);
            }

            #[allow(non_snake_case, unused_imports)]
            mod #mod_name {
                use super::*;
                use ::verin::__private::vstd::prelude::*;

                ::verin::__private::verus! {
                    #[verifier::external_type_specification]
                    #[allow(missing_docs)]
                    pub struct ExDomainErr(#err_name);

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
