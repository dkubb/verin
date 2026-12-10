#![no_main]

use core::str::FromStr;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use proc_macro2::TokenStream;

#[derive(Debug, Arbitrary)]
struct MacroInput {
    selector: u8,
    attr: String,
    body: String,
    inner_ty: u8,
}

fn pick_inner_ty(selector: u8) -> &'static str {
    match selector % 13 {
        0 => "u8",
        1 => "i64",
        2 => "usize",
        3 => "String",
        4 => "Duration",
        5 => "f64",
        6 => "Decimal",
        7 => "Url",
        8 => "Vec<u16>",
        9 => "BTreeMap<String, u32>",
        10 => "NaiveDate",
        11 => "Uuid",
        _ => "CustomCarrier",
    }
}

fuzz_target!(|input: MacroInput| {
    // Limit token length to keep fuzz iterations fast while exploring deep syntax trees.
    if input.attr.len() > 512 || input.body.len() > 1024 {
        return;
    }

    let ty = pick_inner_ty(input.inner_ty);

    match input.selector % 8 {
        // 1. Raw arbitrary attr + item into `domain::expand`.
        0 => {
            if let (Ok(attr), Ok(item)) =
                (TokenStream::from_str(&input.attr), TokenStream::from_str(&input.body))
            {
                let _ = verin_macros_impl::domain::expand(attr, item);
            }
        }
        // 2. Templated `#[verin::domain(<attr>)] pub struct FuzzDom(<ty>);` to penetrate deep parsers.
        1 => {
            let item_src = format!("#[derive(Debug, Clone)] pub struct FuzzDom({ty});");
            if let (Ok(attr), Ok(item)) =
                (TokenStream::from_str(&input.attr), TokenStream::from_str(&item_src))
            {
                let _ = verin_macros_impl::domain::expand(attr, item);
            }
        }
        // 3. Raw arbitrary attr + item into `model::expand`.
        2 => {
            if let (Ok(attr), Ok(item)) =
                (TokenStream::from_str(&input.attr), TokenStream::from_str(&input.body))
            {
                let _ = verin_macros_impl::model::expand(&attr, item);
            }
        }
        // 4. Templated `#[verin::model]` struct with fuzzed field constraint + check attribute.
        3 => {
            let item_src = format!(
                "#[verin::check({})] #[derive(Debug)] pub struct FuzzModel {{ #[verin({})] field: {ty}, }}",
                input.body, input.attr
            );
            if let Ok(item) = TokenStream::from_str(&item_src) {
                let _ = verin_macros_impl::model::expand(&TokenStream::new(), item);
            }
        }
        // 5. Templated `#[verin::closed_set]` enum with fuzzed variant wire attributes.
        4 => {
            let item_src = format!(
                "#[derive(Debug, Clone, Copy)] pub enum FuzzSet {{ #[verin({})] A, #[verin({})] B, }}",
                input.attr, input.body
            );
            if let Ok(item) = TokenStream::from_str(&item_src) {
                let _ = verin_macros_impl::closed_set::expand(&TokenStream::new(), item);
            }
        }
        // 6. Raw arbitrary attr + item into `closed_set::expand`.
        5 => {
            if let (Ok(attr), Ok(item)) =
                (TokenStream::from_str(&input.attr), TokenStream::from_str(&input.body))
            {
                let _ = verin_macros_impl::closed_set::expand(&attr, item);
            }
        }
        // 7. Arbitrary item into `#[derive(verin::Value)]`.
        6 => {
            if let Ok(item) = TokenStream::from_str(&input.body) {
                let _ = verin_macros_impl::value::expand(item);
            }
        }
        // 8. Arbitrary token stream into `verin::verus! { ... }`.
        _ => {
            if let Ok(tokens) = TokenStream::from_str(&input.body) {
                let _ = verin_macros_impl::verus_attr::expand(&tokens);
            }
            let fn_src =
                format!("pub fn fuzz_fn(x: u8) -> (out: u8) {} {{ {} }}", input.attr, input.body);
            if let Ok(tokens) = TokenStream::from_str(&fn_src) {
                let _ = verin_macros_impl::verus_attr::expand(&tokens);
            }
        }
    }
});
