//! Implementation of `#[derive(verin::Value)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, WherePredicate, parse_quote};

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
