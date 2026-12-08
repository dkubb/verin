//! `verin-macros` — procedural macros for `verin` domain types, models, and closed sets.

#![forbid(unsafe_code)]

mod closed_set;
mod domain;
mod domain_duration;
mod domain_str;
mod value;

use proc_macro::TokenStream;

/// Define a nominal, zero-cost refined domain type with a private inner field
/// and an exact, zero-dead-variant error enum.
#[proc_macro_attribute]
pub fn domain(attr: TokenStream, item: TokenStream) -> TokenStream {
    match domain::expand(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Define a closed set of unit enum variants backed by canonical wire strings.
#[proc_macro_attribute]
pub fn closed_set(attr: TokenStream, item: TokenStream) -> TokenStream {
    match closed_set::expand(&attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derive `verin::Value` for an immutable struct or enum, verifying at compile
/// time that every field implements `verin::Value` (no interior mutability).
#[proc_macro_derive(Value)]
pub fn derive_value(input: TokenStream) -> TokenStream {
    match value::expand(input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use proc_macro2::TokenStream;
    use quote::quote;

    use crate::{closed_set, domain, value};

    fn assert_domain_ok(attr: TokenStream, item: TokenStream) {
        assert!(domain::expand(attr, item).is_ok());
    }

    fn assert_domain_err(attr: TokenStream, item: TokenStream) {
        assert!(domain::expand(attr, item).is_err());
    }

    #[test]
    fn domain_expand_valid_forms() {
        assert_domain_ok(
            quote!(..=100),
            quote!(
                pub struct Pct(u8);
            ),
        );
        assert_domain_ok(
            quote!(0..=100),
            quote!(
                pub struct Pct(u8);
            ),
        );
        assert_domain_ok(
            quote!(-10..=10),
            quote!(
                pub struct Off(i8);
            ),
        );
        assert_domain_ok(
            quote!(5..),
            quote!(
                pub struct Min(u16);
            ),
        );
        assert_domain_ok(
            quote!(index_below(4)),
            quote!(
                pub struct Idx(usize);
            ),
        );
        assert_domain_ok(
            quote!(1..=5, widens_to(A, B)),
            quote!(
                pub struct Tight(u16);
            ),
        );
        assert_domain_ok(
            quote!(1..=5, widens_to(A)),
            quote!(
                pub struct One(u16);
            ),
        );
        assert_domain_ok(
            quote!(0..=10),
            quote!(
                pub struct NonPath((u8, u8));
            ),
        );
    }

    #[test]
    fn domain_expand_invalid_forms() {
        assert_domain_err(
            quote!(),
            quote!(
                pub struct Empty(u8);
            ),
        );
        assert_domain_err(
            quote!(unknown_clause),
            quote!(
                pub struct Bad(u8);
            ),
        );
        assert_domain_err(
            quote!(0..10),
            quote!(
                pub struct HalfOpen(u8);
            ),
        );
        assert_domain_err(
            quote!(..),
            quote!(
                pub struct Unbounded(u8);
            ),
        );
        assert_domain_err(
            quote!(0..=10, 1..=5),
            quote!(
                pub struct Dup(u8);
            ),
        );
        assert_domain_err(
            quote!(0..=10 1..=5),
            quote!(
                pub struct NoComma(u8);
            ),
        );
        assert_domain_err(
            quote!(index_below(0)),
            quote!(
                pub struct Zero(usize);
            ),
        );
        assert_domain_err(
            quote!(index_below(4), index_below(8)),
            quote!(
                pub struct DupI(usize);
            ),
        );
        assert_domain_err(
            quote!(index_below(4 5)),
            quote!(
                pub struct ExtraI(usize);
            ),
        );
        assert_domain_err(
            quote!("bad"..=10),
            quote!(
                pub struct NonInt(u8);
            ),
        );
        assert_domain_err(
            quote!(-"bad"..=10),
            quote!(
                pub struct BadNeg(i8);
            ),
        );
        assert_domain_err(
            quote!(-9999999999999999999999999999999999999999999..=0),
            quote!(
                pub struct OverflowNeg(i128);
            ),
        );
        assert_domain_err(
            quote!(..=10),
            quote!(
                pub struct Generic<T>(T);
            ),
        );
        assert_domain_err(
            quote!(..=10),
            quote!(
                pub struct Named {
                    x: u8,
                }
            ),
        );
        assert_domain_err(
            quote!(..=10),
            quote!(
                pub struct Pair(u8, u8);
            ),
        );
        assert_domain_err(
            quote!(..=10),
            quote!(
                pub struct PubField(pub u8);
            ),
        );
    }

    #[test]
    fn derive_value_expand_covers_struct_enum_and_union_error() {
        assert!(
            value::expand(quote!(
                struct S {
                    a: u8,
                    b: u16,
                }
            ))
            .is_ok()
        );
        assert!(
            value::expand(quote!(
                enum E {
                    A,
                    B(u8),
                    C { x: u16 },
                }
            ))
            .is_ok()
        );
        assert!(value::expand(quote!(union U { a: u8, b: i8 })).is_err());
        assert!(
            value::expand(quote!(
                fn not_a_type() {}
            ))
            .is_err()
        );
    }

    #[test]
    fn domain_expand_edge_parse_errors() {
        assert_domain_err(
            quote!(index_below("x")),
            quote!(
                pub struct BadLit(usize);
            ),
        );
        assert_domain_err(
            quote!(index_below(999999999999999999999999999999)),
            quote!(
                pub struct HugeIdx(usize);
            ),
        );
        assert_domain_err(
            quote!(1..=5, widens_to()),
            quote!(
                pub struct EmptyWiden(u8);
            ),
        );
        assert_domain_err(
            quote!(42),
            quote!(
                pub struct NotARange(u8);
            ),
        );
        assert_domain_err(
            quote!(0..="bad"),
            quote!(
                pub struct NonIntEnd(u8);
            ),
        );
        assert_domain_err(
            quote!(..="bad"),
            quote!(
                pub struct NonIntAtMost(u8);
            ),
        );
        assert_domain_err(
            quote!("bad"..),
            quote!(
                pub struct NonIntAtLeast(u8);
            ),
        );
        assert_domain_err(
            quote!(..=10),
            quote!(
                fn not_a_struct() {}
            ),
        );
    }

    #[test]
    fn domain_str_valid_forms() {
        assert_domain_ok(
            quote!(
                normalize(trim, ascii_uppercase, ascii_lowercase),
                chars(3..=8),
                bytes(1..=16),
                non_empty,
                each_char(
                    ascii_uppercase
                        | ascii_lowercase
                        | ascii_digit
                        | ascii_alphabetic
                        | ascii_alphanumeric
                        | '-'
                ),
                printable_line,
                normal_relative_path,
                predicate(MyCheck),
                borrowed = CodeRef,
            ),
            quote!(
                pub struct Code(String);
            ),
        );
        assert_domain_ok(
            quote!(normal_relative_path),
            quote!(
                pub struct P(String);
            ),
        );
    }

    #[test]
    fn domain_str_invalid_syntax() {
        for bad in [
            quote!(normalize()),
            quote!(normalize(bad_norm)),
            quote!(normalize(trim)),
            quote!(0..=10, non_empty),
            quote!(chars(1..8)),
            quote!(chars("a"..=8)),
            quote!(chars(1..="b")),
            quote!(chars(1..=8 9)),
            quote!(each_char()),
            quote!(each_char(bogus)),
            quote!(predicate((u8, u8))),
            quote!(predicate(A B)),
            quote!(bytes("x")),
            quote!(non_empty, borrowed Foo),
            quote!(non_empty, borrowed = 123),
            quote!(normalize(123)),
            quote!(normalize(trim ascii_uppercase)),
            quote!(chars(42)),
            quote!(each_char(123)),
            quote!(each_char(ascii_digit ascii_uppercase)),
            quote!(predicate(123)),
        ] {
            assert_domain_err(
                bad,
                quote!(
                    pub struct S(String);
                ),
            );
        }
    }

    #[test]
    fn domain_duration_forms() {
        for ok in
            [quote!(1ns..=2us), quote!(250ms..=30s), quote!(1m..=2h), quote!(..=1d), quote!(10ms..)]
        {
            assert_domain_ok(
                ok,
                quote!(
                    pub struct D(Duration);
                ),
            );
        }

        for bad in [
            quote!(30s..=250ms),
            quote!(1s..10s),
            quote!(1foo..=2s),
            quote!(..=1foo),
            quote!(1s..="bad"),
            quote!(99999999999999999999999999999999999999999s..=1d),
            quote!(18446744073709551616s..),
            quote!(1s..=2s, non_empty),
        ] {
            assert_domain_err(
                bad,
                quote!(
                    pub struct D(Duration);
                ),
            );
        }
    }

    #[test]
    fn closed_set_forms() {
        assert!(
            closed_set::expand(
                &quote!(),
                quote!(
                    #[derive(Clone, Copy)]
                    pub enum C {
                        /// Documented variant exercising retained attributes.
                        #[verin(wire = "a")]
                        A,
                        B,
                    }
                ),
            )
            .is_ok()
        );

        for (attr, item) in [
            (
                quote!(extra),
                quote!(
                    pub enum E {
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    fn not_enum() {}
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum G<T> {
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum Empty {}
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum NonUnit {
                        A(u8),
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum Dup {
                        #[verin(wire = "x")]
                        A,
                        #[verin(wire = "x")]
                        B,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum DupAttr {
                        #[verin(wire = "x")]
                        #[verin(wire = "y")]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum BadAttr {
                        #[verin]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum BadKey {
                        #[verin(other = "x")]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum BadVal {
                        #[verin(wire = 123)]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum EmptyList {
                        #[verin()]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum NoEq {
                        #[verin(wire)]
                        A,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub enum BadExpr {
                        #[verin(wire = )]
                        A,
                    }
                ),
            ),
        ] {
            assert!(closed_set::expand(&attr, item).is_err());
        }
    }
}
