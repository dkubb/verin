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

fn finish_tokens(res: syn::Result<proc_macro2::TokenStream>) -> proc_macro2::TokenStream {
    match res {
        Ok(tokens) => tokens,
        Err(err) => err.to_compile_error(),
    }
}

/// Define a nominal, zero-cost refined domain type with a private inner field
/// and an exact, zero-dead-variant error enum.
#[proc_macro_attribute]
pub fn domain(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish_tokens(domain::expand(attr.into(), item.into())).into()
}

/// Define a closed set of unit enum variants backed by canonical wire strings.
#[proc_macro_attribute]
pub fn closed_set(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish_tokens(closed_set::expand(&attr.into(), item.into())).into()
}

/// Define a multi-field product model with private fields, inline field
/// constraints (`#[verin(...)]`), and cross-field invariants
/// (`#[verin::check(Variant, "message", Self::method)]`).
#[proc_macro_attribute]
pub fn model(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish_tokens(model::expand(&attr.into(), item.into())).into()
}

/// Derive `verin::Value` for an immutable struct or enum, verifying at compile
/// time that every field implements `verin::Value` (no interior mutability).
#[proc_macro_derive(Value)]
pub fn derive_value(input: TokenStream) -> TokenStream {
    finish_tokens(value::expand(input.into())).into()
}

/// Declare functions with Verus specification clauses (`requires`, `ensures`,
/// `decreases`, named returns `-> (out: T)`, and `proof { ... }` blocks) that
/// verify under `cargo verus verify` and compile cleanly under plain `cargo`
/// with zero Verus dependency and zero runtime overhead.
#[proc_macro]
pub fn verus(input: TokenStream) -> TokenStream {
    let ts: proc_macro2::TokenStream = input.into();
    finish_tokens(verus_attr::expand(&ts)).into()
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use proc_macro2::TokenStream;
    use quote::quote;

    use crate::{closed_set, domain, model, value};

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
            quote!(..=0),
            quote!(
                pub struct NonPos(i32);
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
        for ok in [
            quote!(chars(3), each_char(ascii_hexdigit)),
            quote!(bytes(40), each_char(ascii_hexdigit_upper)),
            quote!(bytes(40 | 64), each_char(ascii_hexdigit_lower)),
            quote!(non_empty, predicate(Custom), error_copy, no_proptest),
        ] {
            assert_domain_ok(
                ok,
                quote!(
                    pub struct H(String);
                ),
            );
        }

        assert_domain_ok(
            quote!(1..=10, no_proptest),
            quote!(
                pub struct N(u8);
            ),
        );

        for bad in [
            quote!(normalize()),
            quote!(normalize(bad_norm)),
            quote!(normalize(trim)),
            quote!(0..=10, non_empty),
            quote!(chars(1..8)),
            quote!(chars("a"..=8)),
            quote!(chars(1..="b")),
            quote!(chars(1..=8 9)),
            quote!(chars("x")),
            quote!(chars(42 extra)),
            quote!(chars(999999999999999999999999999999999999)),
            quote!(each_char()),
            quote!(each_char(bogus)),
            quote!(predicate((u8, u8))),
            quote!(predicate(A B)),
            quote!(bytes("x")),
            quote!(bytes(40 extra)),
            quote!(bytes(40 | 64 extra)),
            quote!(bytes(40 | "x")),
            quote!(bytes(999999999999999999999999999999999999)),
            quote!(bytes(40 | 999999999999999999999999999999999999)),
            quote!(non_empty, borrowed Foo),
            quote!(non_empty, borrowed = 123),
            quote!(normalize(123)),
            quote!(normalize(trim ascii_uppercase)),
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

        assert!(
            closed_set::expand(
                &quote!(),
                quote!(
                    enum PrivSet {
                        #[verin(wire = "a")]
                        A,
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

    #[test]
    fn domain_collection_forms() {
        for (attr, item) in [
            (
                quote!(len(1..=64), distinct_by(Item::id)),
                quote!(
                    pub struct Items(Vec<Item>);
                ),
            ),
            (
                quote!(len(0..=10)),
                quote!(
                    pub struct MaybeEmpty(Vec<u8>);
                ),
            ),
            (
                quote!(len(1..=5), distinct),
                quote!(
                    pub struct UniqueVec(Vec<u8>);
                ),
            ),
            (
                quote!(distinct),
                quote!(
                    pub struct JustDistinct(Vec<u8>);
                ),
            ),
            (
                quote!(distinct_by(Item::id)),
                quote!(
                    pub struct JustDistinctBy(Vec<Item>);
                ),
            ),
            (
                quote!(len_entries(0..=8)),
                quote!(
                    pub struct EnvMap(BTreeMap<String, String>);
                ),
            ),
        ] {
            assert_domain_ok(attr, item);
        }

        for (attr, item) in [
            (
                quote!(len(1..=2), len(2..=4)),
                quote!(
                    pub struct DupLen(Vec<u8>);
                ),
            ),
            (
                quote!(len_entries(0..=2), len_entries(1..=3)),
                quote!(
                    pub struct DupMap(BTreeMap<u8, u8>);
                ),
            ),
            (
                quote!(distinct, distinct),
                quote!(
                    pub struct DupDist(Vec<u8>);
                ),
            ),
            (
                quote!(distinct, distinct_by(Item::id)),
                quote!(
                    pub struct DupDistBy(Vec<Item>);
                ),
            ),
            (
                quote!(distinct_by(Item::id extra)),
                quote!(
                    pub struct BadDistBy(Vec<Item>);
                ),
            ),
            (
                quote!(len(1..=4)),
                quote!(
                    pub struct NotAVec(String);
                ),
            ),
            (
                quote!(len(1..=4), len_entries(0..=2)),
                quote!(
                    pub struct Mixed(Vec<u8>);
                ),
            ),
            (
                quote!(len("bad")),
                quote!(
                    pub struct BadLen(Vec<u8>);
                ),
            ),
            (
                quote!(len_entries("bad")),
                quote!(
                    pub struct BadMapLen(BTreeMap<u8, u8>);
                ),
            ),
            (
                quote!(distinct_by(123)),
                quote!(
                    pub struct BadDistKey(Vec<u8>);
                ),
            ),
        ] {
            assert_domain_err(attr, item);
        }
    }

    #[test]
    fn model_forms() {
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    /// Doc comment kept on model.
                    #[verin::check(BadOrder, "end before start", Self::valid)]
                    pub struct Multi {
                        #[verin(2024-02-29..=2035-04-30)]
                        a: NaiveDate,
                        #[verin(2025-01-01..)]
                        b: NaiveDate,
                        #[verin(..=2035-12-31)]
                        c: NaiveDate,
                        #[verin(len(1..=3))]
                        d: Vec<u8>,
                        #[verin(len_entries(0..=8))]
                        e: BTreeMap<u8, u8>,
                        #[verin(bytes(1..=16))]
                        f: String,
                        #[verin(chars(1..=16))]
                        g: String,
                        #[verin(non_empty)]
                        h: String,
                        #[verin(-5..=5)]
                        i: i8,
                        #[verin(1..)]
                        j: u8,
                        #[verin(..=10)]
                        k: u8,
                        /// Plain domain field without inline attr.
                        plain: u8,
                    }
                ),
            )
            .is_ok()
        );

        assert!(
            model::expand(
                &quote!(),
                quote!(
                    pub struct Single {
                        #[verin(0000-01-01..=2026-01-01)]
                        only: NaiveDate,
                    }
                ),
            )
            .is_ok()
        );

        // Verus-verified `exec = ..., spec = ...` models (both 1-field and multi-field):
        for ok in [
            quote!(
                #[verin::check(Bad, "bad", exec = Self::check_ok, spec = Self::spec_ok)]
                pub struct VerifiedOne {
                    value: usize,
                }
            ),
            quote!(
                #[verin::check(Empty, "start < end", exec = Self::check_span, spec = Self::spec_span)]
                pub struct VerifiedTwo {
                    start: usize,
                    end: usize,
                }
            ),
        ] {
            assert!(model::expand(&quote!(), ok).is_ok());
        }

        for bad in [
            quote!(
                #[verin::check(Bad, "bad", wrong = Self::a, spec = Self::b)]
                pub struct BadExecKey {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a, wrong = Self::b)]
                pub struct BadSpecKey {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", 123 = Self::a, spec = Self::b)]
                pub struct BadExecIdent {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = , spec = Self::b)]
                pub struct BadExecExpr {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a spec = Self::b)]
                pub struct MissingComma {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a, 123 = Self::b)]
                pub struct BadSpecIdent {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a, spec Self::b)]
                pub struct MissingSpecEq {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a, spec = )]
                pub struct BadSpecExpr {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(Bad, "bad", exec = Self::a, spec = Self::b extra)]
                pub struct ExtraSpecToks {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                #[verin::check(B, "b", Self::b)]
                pub struct MixedCheckModes {
                    a: usize,
                }
            ),
            quote!(
                #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                pub struct MixedFieldConstraint {
                    #[verin(1..=10)]
                    a: u8,
                }
            ),
        ] {
            assert!(model::expand(&quote!(), bad).is_err());
        }

        // Non-Copy `Clone` models & numeric domains emit verified `Clone` impls
        // while preserving other derives, doc attrs, Copy+Clone, and non-path derives:
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    /// Non-Copy clone-only model.
                    #[derive(Clone)]
                    #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                    pub struct CloneOnlyModel {
                        a: Vec<u8>,
                    }
                ),
            )
            .is_ok()
        );
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    /// Non-Copy debug+clone model.
                    #[derive(Debug, Clone)]
                    #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                    pub struct DebugCloneModel {
                        a: Vec<u8>,
                    }
                ),
            )
            .is_ok()
        );
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    /// Copy+Clone model keeps derive unchanged.
                    #[derive(Copy, Clone)]
                    #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                    pub struct CopyCloneModel {
                        a: usize,
                    }
                ),
            )
            .is_ok()
        );
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    /// Non-path derive arg falls through unchanged.
                    #[derive(123)]
                    #[verin::check(A, "a", exec = Self::a, spec = Self::sa)]
                    pub struct NonPathDeriveModel {
                        a: usize,
                    }
                ),
            )
            .is_ok()
        );
        assert!(
            domain::expand(
                quote!(..=100),
                quote!(
                    /// Non-Copy clone numeric domain.
                    #[derive(Debug, Clone)]
                    pub struct CloneOnlyRate(u8);
                ),
            )
            .is_ok()
        );

        for (attr, item) in [
            (
                quote!(extra),
                quote!(
                    pub struct A {
                        #[verin(1..=2)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    fn not_struct() {}
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct Gen<T> {
                        #[verin(1..=2)]
                        x: T,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct Tuple(u8);
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct Empty {}
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct PubField {
                        #[verin(1..=2)]
                        pub x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct NoChecks {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct DupFieldAttr {
                        #[verin(1..=2)]
                        #[verin(1..=3)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadFieldClause {
                        #[verin(bogus)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateDayZero {
                        #[verin(2025-01-00..=2025-01-02)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateMonth {
                        #[verin(2025-13-01..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateLeap {
                        #[verin(2025-02-29..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateOverflow {
                        #[verin(999999999-01-01..=999999999-01-02)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct InvertedDate {
                        #[verin(2026-01-01..=2025-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct HalfOpenDate {
                        #[verin(2025-01-01..2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BareDate {
                        #[verin(2025-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct HalfOpenNum {
                        #[verin(1..10)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BareNum {
                        #[verin(1)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadNeg {
                        #[verin(-999999999999999999999999999999999999999999..=0)]
                        x: i128,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct TrailingTokens {
                        #[verin(non_empty extra)]
                        x: String,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(V, "msg", Self::ok extra)]
                    pub struct BadCheck {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateYear {
                        #[verin(2025-01-01..=2025-01-99)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateAtMost {
                        #[verin(..=2025-02-29)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadNumRange {
                        #[verin("x"..=1)]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadNeg2 {
                        #[verin(-"x"..=1)]
                        x: i8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadEndDate {
                        #[verin(2025-01-01..=2025-99-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadEndNum {
                        #[verin(1..="x")]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadAtMostNum {
                        #[verin(..="x")]
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateAtLeast {
                        #[verin(2025-02-29..)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse1 {
                        #[verin(2025-01-01..="x")]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse2 {
                        #[verin(9999999999999999999999999999999-01-01..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse3 {
                        #[verin(2025-01-01..=2026+01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse4 {
                        #[verin(2025-01-01..=2026-x-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse5 {
                        #[verin(2025-9999999999999999999999999-01..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse6 {
                        #[verin(2025-01+01..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse7 {
                        #[verin(2025-01-x..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadDateParse8 {
                        #[verin(2025-01-9999999999999999999999999..=2026-01-01)]
                        d: NaiveDate,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadLenInModel {
                        #[verin(len("x"))]
                        v: Vec<u8>,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadMapInModel {
                        #[verin(len_entries("x"))]
                        v: BTreeMap<u8, u8>,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadBytesInModel {
                        #[verin(bytes("x"))]
                        v: String,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    pub struct BadCharsInModel {
                        #[verin(chars("x"))]
                        v: String,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(123, "msg", Self::ok)]
                    pub struct BadCheck1 {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(V "msg", Self::ok)]
                    pub struct BadCheck2 {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(V, 123, Self::ok)]
                    pub struct BadCheck3 {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(V, "msg" Self::ok)]
                    pub struct BadCheck4 {
                        x: u8,
                    }
                ),
            ),
            (
                quote!(),
                quote!(
                    #[verin::check(V, "msg", @)]
                    pub struct BadCheck5 {
                        x: u8,
                    }
                ),
            ),
        ] {
            assert!(model::expand(&attr, item).is_err());
        }
    }

    #[test]
    fn domain_boundary_forms() {
        for (attr, item) in [
            (
                quote!(0.0..=1.0),
                quote!(
                    pub struct Prob(f64);
                ),
            ),
            (
                quote!(-1.5..=2),
                quote!(
                    pub struct SignedFloat(f32);
                ),
            ),
            (
                quote!(-2..=1.5),
                quote!(
                    pub struct MixedFloat(f64);
                ),
            ),
            (
                quote!(finite),
                quote!(
                    pub struct Fin(f64);
                ),
            ),
            (
                quote!(0.01..=999_999.99, max_scale = 2),
                quote!(
                    pub struct Price(Decimal);
                ),
            ),
            (
                quote!(0.0..=100.0),
                quote!(
                    pub struct Pct(Decimal);
                ),
            ),
            (
                quote!(max_scale = 4),
                quote!(
                    pub struct Scaled(Decimal);
                ),
            ),
            (
                quote!(http_url),
                quote!(
                    pub struct Hook(Url);
                ),
            ),
            (
                quote!(0.0..=1.0),
                quote!(
                    pub struct NonPath((f64,));
                ),
            ),
        ] {
            assert_domain_ok(attr, item);
        }

        for (attr, item) in [
            (
                quote!(0.0..1.0),
                quote!(
                    pub struct HalfOpen(f64);
                ),
            ),
            (
                quote!(1e2..=2.0),
                quote!(
                    pub struct Sci(f64);
                ),
            ),
            (
                quote!(0.00000000000000000000000000001..=1.0),
                quote!(
                    pub struct Scale29(Decimal);
                ),
            ),
            (
                quote!(999999999999999999999999999999999999999999.0..=1.0),
                quote!(
                    pub struct OverflowMant(Decimal);
                ),
            ),
            (
                quote!(-"x"..=1.0),
                quote!(
                    pub struct BadNegStart(f64);
                ),
            ),
            (
                quote!("x"..=1.0),
                quote!(
                    pub struct BadStart(f64);
                ),
            ),
            (
                quote!(0.0..="x"),
                quote!(
                    pub struct BadEnd(f64);
                ),
            ),
            (
                quote!(9999999999999999999999.0..=9999999999999999999999.5),
                quote!(
                    pub struct HugeFloatNum(f64);
                ),
            ),
            (
                quote!(0.0..=9999999999999999999999.5),
                quote!(
                    pub struct HugeFloatMaxNum(f64);
                ),
            ),
            (
                quote!(0.000000000000000000001..=1.0),
                quote!(
                    pub struct HugeFloatDen(f64);
                ),
            ),
            (
                quote!(0.0..=1.0, max_scale = 2),
                quote!(
                    pub struct FloatWithScale(f64);
                ),
            ),
            (
                quote!(max_scale = 2),
                quote!(
                    pub struct FloatScaleOnly(f32);
                ),
            ),
            (
                quote!(max_scale = 29),
                quote!(
                    pub struct ScaleTooBig(Decimal);
                ),
            ),
            (
                quote!(max_scale = 2, max_scale = 3),
                quote!(
                    pub struct DupScale(Decimal);
                ),
            ),
            (
                quote!(max_scale 2),
                quote!(
                    pub struct NoEqScale(Decimal);
                ),
            ),
            (
                quote!(max_scale = "x"),
                quote!(
                    pub struct NonIntScale(Decimal);
                ),
            ),
            (
                quote!(max_scale = 99999999999999999),
                quote!(
                    pub struct HugeScale(Decimal);
                ),
            ),
            (
                quote!(finite, http_url),
                quote!(
                    pub struct MixedBound(f64);
                ),
            ),
            (
                quote!(0.0..=1.0, 0.5..=2.0),
                quote!(
                    pub struct DupFloatRange(f64);
                ),
            ),
            (
                quote!(0.0..=1.0, non_empty),
                quote!(
                    pub struct MixFamily(f64);
                ),
            ),
        ] {
            assert_domain_err(attr, item);
        }
    }

    #[test]
    fn verus_macro_strips_specs_and_validates_errors() {
        assert!(
            !crate::finish_tokens(Ok(quote!(
                fn ok() {}
            )))
            .is_empty()
        );
        assert!(
            crate::finish_tokens(Err(syn::Error::new(proc_macro2::Span::call_site(), "boom")))
                .to_string()
                .contains("compile_error")
        );

        let ok = crate::verus_attr::expand(&quote! {
            fn f(a: u64) -> (out: u64)
                requires a < 100,
                ensures out <= 100,
            {
                proof { assert(a < 100); }
                let _ = other_fn(a);
                proof(a)
            }
            fn g(a: u64) -> (u64, u64)
                ensures true,
            {
                (a, a)
            }
            fn h(a: u64) -> [u64; 1] {
                [a]
            }
            fn plain(a: u64) -> u64 {
                a
            }
            fn empty_tuple() -> () {}
            fn with_where<T>(x: T) -> T
                where T: core::fmt::Debug
            {
                x
            }
            fn with_bracket_gen<[u8; 1]>(a: u64) -> u64 {
                a
            }
            fn dash_not_arrow() -+ {}
            fn unit_fn(a: u64) {
                let _ = a;
            }
            impl Foo {
                pub open spec fn s(a: u64) -> bool { a > 0 }
                proof fn p(a: u64) {}
                pub fn with_match_comma(a: u64) -> (out: u64)
                    ensures
                        match out { 0 => true, _ => true },
                {
                    a
                }
                pub fn with_match_brace(a: u64) -> (out: u64)
                    ensures match out { 0 => true, _ => true }
                {
                    a
                }
                pub fn with_match_clause(a: u64) -> (out: u64)
                    ensures match out { 0 => true, _ => true }
                    decreases a
                {
                    a
                }
                pub fn with_if_else_clause(a: u64) -> (out: u64)
                    ensures if a > 0 { out > 0 } else { out == 0 } == true
                {
                    if a > 0 {
                        proof { assert(a > 0); }
                        a
                    } else {
                        0
                    }
                }
                #[inline]
                pub fn with_path_tuple() -> (core::option::Option<u8>, bool) {
                    (None, true)
                }
                pub fn with_impl_ret() -> impl Copy {
                    0u8
                }
                pub fn with_ensures_eof(a: u64) -> (out: u64)
                    ensures true
                {
                    a
                }
            }
        });
        assert!(ok.is_ok());
        let rendered = crate::finish_tokens(ok).to_string();
        assert!(rendered.contains("__verin_if_verus"));
        assert!(rendered.contains("fn f (a : u64) -> u64"));
        assert!(rendered.contains("fn g (a : u64) -> (u64 , u64)"));
        assert!(rendered.contains("fn plain (a : u64) -> u64"));
        assert!(rendered.contains("impl Foo"));
        assert!(rendered.contains("core :: option :: Option < u8 >"));
        let plain_part = rendered.split("__verin_if_verus").next().unwrap();
        assert!(!plain_part.contains("assert (a > 0)"));

        for bad in [
            quote!(),
            quote!(
                struct NotAFn {}
            ),
            quote!(
                impl Foo {
                    struct BadInsideImpl {}
                }
            ),
            quote!(fn missing_params {}),
            quote!(fn trailing_no_body(x: u64)),
        ] {
            assert!(crate::verus_attr::expand(&bad).is_err(), "expected error");
        }
    }

    #[test]
    fn branch_edge_cases_across_macro_parsers() {
        // `child_mod_vis` covers all visibility variants:
        for vis_ts in [
            quote!(pub),
            quote!(),
            quote!(pub(crate)),
            quote!(pub(self)),
            quote!(pub(super)),
            quote!(pub(in crate::foo)),
        ] {
            let vis: syn::Visibility = syn::parse2(vis_ts).unwrap();
            assert!(!crate::verus_emit::child_mod_vis(&vis).is_empty());
        }
        // Misplaced modifier clauses (`widens_to`, `no_proptest`, `error_copy`) fail closed:
        for (attr, item) in [
            (
                quote!(1..=10, error_copy),
                quote!(
                    pub struct A(u8);
                ),
            ),
            (
                quote!(1s..=5s, widens_to(X)),
                quote!(
                    pub struct A(Duration);
                ),
            ),
            (
                quote!(1s..=5s, no_proptest),
                quote!(
                    pub struct A(Duration);
                ),
            ),
            (
                quote!(1s..=5s, error_copy),
                quote!(
                    pub struct A(Duration);
                ),
            ),
            (
                quote!(non_empty, widens_to(X)),
                quote!(
                    pub struct A(String);
                ),
            ),
            (
                quote!(len(1..=4), widens_to(X)),
                quote!(
                    pub struct A(Vec<u8>);
                ),
            ),
            (
                quote!(len(1..=4), no_proptest),
                quote!(
                    pub struct A(Vec<u8>);
                ),
            ),
            (
                quote!(len(1..=4), error_copy),
                quote!(
                    pub struct A(Vec<u8>);
                ),
            ),
            (
                quote!(len_entries(1..=4), widens_to(X)),
                quote!(
                    pub struct A(BTreeMap<u8, u8>);
                ),
            ),
            (
                quote!(len_entries(1..=4), no_proptest),
                quote!(
                    pub struct A(BTreeMap<u8, u8>);
                ),
            ),
            (
                quote!(len_entries(1..=4), error_copy),
                quote!(
                    pub struct A(BTreeMap<u8, u8>);
                ),
            ),
            (
                quote!(finite, widens_to(X)),
                quote!(
                    pub struct A(f64);
                ),
            ),
            (
                quote!(finite, no_proptest),
                quote!(
                    pub struct A(f64);
                ),
            ),
            (
                quote!(finite, error_copy),
                quote!(
                    pub struct A(f64);
                ),
            ),
        ] {
            assert_domain_err(attr, item);
        }
        // Duplicate duration range hits `dur_constraint.is_some()` branch in `domain.rs`.
        assert_domain_err(
            quote!(250ms..=30s, 1s..=5s),
            quote!(
                pub struct DupDur(Duration);
            ),
        );
        // `extract_vec_elem_type` branches: qualified `alloc::vec::Vec<u8>`, non-Path,
        // bare `Vec`, wrong arg count `Vec<u8, u8>`, non-Type arg `Vec<'a>`.
        assert_domain_ok(
            quote!(len(1..=4)),
            quote!(
                pub struct QualVec(alloc::vec::Vec<u8>);
            ),
        );
        for bad_ty in [quote!((u8,)), quote!(Vec), quote!(Vec<u8, u8>), quote!(Vec<'a>)] {
            assert_domain_err(
                quote!(len(1..=4)),
                quote!(
                    pub struct BadVec(#bad_ty);
                ),
            );
        }
        // `is_verin_check_attr` branches: 2-segment non-verin (`foo::check`) and `verin::other`.
        assert!(
            model::expand(
                &quote!(),
                quote!(
                    #[foo::check]
                    #[verin::other]
                    pub struct ModelWithOtherAttrs {
                        #[verin(1..=10)]
                        x: u8,
                    }
                )
            )
            .is_ok()
        );
    }
}
