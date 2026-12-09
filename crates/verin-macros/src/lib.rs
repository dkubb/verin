//! `verin-macros` — procedural macros for `verin` domain types, models, and closed sets.

#![forbid(unsafe_code)]

mod closed_set;
mod domain;
mod domain_boundary;
mod domain_collection;
mod domain_duration;
mod domain_str;
mod model;
mod schema_emit;
mod serde_emit;
mod value;
mod verus_attr;
mod verus_emit;

use proc_macro::TokenStream;

/// Define a nominal, zero-cost refined domain type with a private inner field
/// and an exact, zero-dead-variant error enum.
#[proc_macro_attribute]
pub fn domain(attr: TokenStream, item: TokenStream) -> TokenStream {
    domain::expand(attr.into(), item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Define a closed set of unit enum variants backed by canonical wire strings.
#[proc_macro_attribute]
pub fn closed_set(attr: TokenStream, item: TokenStream) -> TokenStream {
    closed_set::expand(&attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Define a multi-field product model with private fields, inline field
/// constraints (`#[verin(...)]`), and cross-field invariants
/// (`#[verin::check(Variant, "message", Self::method)]`).
#[proc_macro_attribute]
pub fn model(attr: TokenStream, item: TokenStream) -> TokenStream {
    model::expand(&attr.into(), item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Derive `verin::Value` for an immutable struct or enum, verifying at compile
/// time that every field implements `verin::Value` (no interior mutability).
#[proc_macro_derive(Value)]
pub fn derive_value(input: TokenStream) -> TokenStream {
    value::expand(input.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Declare functions with Verus specification clauses (`requires`, `ensures`,
/// `decreases`, named returns `-> (out: T)`, and `proof { ... }` blocks) that
/// verify under `cargo verus verify` and compile cleanly under plain `cargo`
/// with zero Verus dependency and zero runtime overhead.
#[proc_macro]
pub fn verus(input: TokenStream) -> TokenStream {
    let ts: proc_macro2::TokenStream = input.into();
    verus_attr::expand(&ts).unwrap_or_else(syn::Error::into_compile_error).into()
}
