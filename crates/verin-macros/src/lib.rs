//! `verin-macros` — procedural macros for `verin` domain types, models, and closed sets.

#![forbid(unsafe_code)]

use proc_macro::TokenStream;

/// Define a nominal, zero-cost refined domain type with a private inner field
/// and a predicate-specific error enum. The macro omits a variant when it can
/// prove no value triggers it; see the README for cases where a variant stays.
///
/// Place `#[verin::domain(...)]` as the outermost attribute (above any
/// `#[derive(...)]`) so it can reject invariant-bypassing derives such as
/// `#[derive(Deserialize)]`.
///
/// For an integer domain (including an index), pass `const_param(u8)` (or any
/// other integer primitive except `u128`) to set the const parameter type of
/// `const_new`; unrecognized carrier aliases default to `i128`. Both forms
/// check carrier representability and domain bounds at compile time.
///
/// On non-generic domains (including concrete collections), `manual_serde`,
/// `manual_schemars`, and `manual_proptest` verify the promised external trait
/// at the declaration site only when the matching `verin` Cargo feature
/// (`serde`, `schemars`, or `proptest`) is enabled (generic collections defer
/// checking until use). Do not gate a handwritten `manual_*` impl behind a
/// crate-local optional feature: workspace feature unification enabling that
/// `verin` feature will fail to compile when the local feature is off. Use
/// `serde_cfg(...)` / `schemars_cfg(...)` to gate generated impls instead, and
/// for `manual_proptest` (no `proptest_cfg`), keep `Arbitrary` and `proptest`
/// available whenever `verin/proptest` can be enabled.
#[proc_macro_attribute]
pub fn domain(attr: TokenStream, item: TokenStream) -> TokenStream {
    verin_macros_impl::domain::expand(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Define a closed set of unit enum variants backed by canonical wire strings.
///
/// Place `#[verin::closed_set]` as the outermost attribute (above any
/// `#[derive(...)]`) so it can reject `#[derive(Deserialize)]` even when the
/// `serde` feature is disabled. The macro checks derive names and cannot resolve
/// aliases; a renamed `Deserialize` can read Rust variant names instead of the
/// wire strings accepted by `parse`. Enable Verin's `serde` feature and let it
/// provide the only deserializer.
///
/// `manual_serde`, `manual_schemars`, and `manual_proptest` verify the
/// promised external trait at the declaration site only when the matching
/// `verin` Cargo feature (`serde`, `schemars`, or `proptest`) is enabled. Do
/// not gate a handwritten `manual_*` impl behind a crate-local optional
/// feature, or workspace feature unification enabling that `verin` feature
/// will fail to compile when the local feature is off; use `serde_cfg(...)` /
/// `schemars_cfg(...)` to gate generated impls, and for `manual_proptest`
/// keep `Arbitrary` and `proptest` available whenever `verin/proptest` can be
/// enabled.
#[proc_macro_attribute]
pub fn closed_set(attr: TokenStream, item: TokenStream) -> TokenStream {
    verin_macros_impl::closed_set::expand(&attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Define a multi-field product model with private fields, inline field
/// constraints (`#[verin(...)]`), and cross-field invariants
/// (`#[verin::check(Variant, "message", Self::method)]`).
///
/// Place `#[verin::model]` as the outermost attribute (above any
/// `#[derive(...)]`) so it can reject invariant-bypassing `#[derive(Default)]`
/// and `#[derive(Deserialize)]`.
///
/// With `serde`, human-readable inputs must be maps with text field names.
/// Decode compact struct sequences directly: Serde replays buffered
/// `#[serde(untagged)]` variants as human-readable, so a compact sequence
/// looks like a list and may fall through to another variant. Use named maps
/// (such as `rmp_serde::to_vec_named`) inside untagged envelopes, and ensure
/// every field decodes in human-readable mode.
///
/// Generated Serde decoding delegates to `try_new` for checked models, so both
/// forms of `#[verin::check]` must still hold on decoded fields for a round
/// trip to succeed. Check sequence contents rather than allocation capacity,
/// since codecs do not preserve spare capacity. Generated Serde boundaries
/// also reject `Option<T>` payloads whose inner wire form encodes as JSON
/// `null` (`Option<Option<T>>`, `Option<()>`, `Option<PhantomData<T>>`) at
/// compile time so `Some(...)` cannot collapse onto `None` on the wire. Model
/// explicit presence with a tagged enum, or opt out with
/// `#[verin::model(no_serde)]` or `#[verin::model(manual_serde)]`.
///
/// Models always ask Serde for a struct. A human-readable format that supports
/// only maps therefore rejects the map it serialized for a model. Requesting a
/// struct provides `#[serde(flatten)]` with the field names it needs to forward
/// only the model's own keys to its deserializer.
///
/// Conversely, formats that require named structs reject the map serialized by
/// a model in human-readable mode. The `csv` crate cannot write a model as a
/// row, because it rejects maps; serialize a plain Serde row struct instead.
/// With a header row, `csv` reads each record as a map keyed by the header
/// names, so it can read a model directly. Without headers it passes a
/// sequence, which a model rejects in human-readable mode. `quick-xml` can
/// read a model as a root element, but `to_string` refuses to write an
/// unnamed map; use `to_string_with_root`.
///
/// With `proptest`, length-constrained text mixes lowercase ASCII with
/// representative UTF-8 widths. `non_empty` samples 1–65 characters.
/// Explicit text limits use a 65-count window and a light tail through
/// 65,536 characters when the window ends earlier. Collection maxima
/// through 64 use the full interval; larger maxima use the first 17 counts.
/// A model may expand four times on one path. Repeated models share eight
/// expansions per root draw on the same runner. Standard recursive carriers
/// (`Option`, `Box`, `Vec`, `BTreeMap`, `BTreeSet`, `Box<[T]>`, `Result`,
/// tuples, fixed arrays, `Cow`, and `TotalMap`) build child strategies lazily
/// so constructing `any::<Self>()` does not overflow the stack, including when
/// paired with handwritten `Arbitrary` siblings or hidden behind type aliases.
/// At either recursion limit, optional fields draw `None`, zero-minimum
/// collections (constrained or unconstrained) draw empty, `Result` probes a
/// non-recursive arm without changing arms during shrinking, and
/// length-constrained vectors of leaf-capable elements draw their minimum
/// length with those leaves. Opaque aliases combining a handwritten non-Verin
/// `Arbitrary` sibling with a recursive collection (such as
/// `type Pair = (Hand, Vec<Node>)`) or mixing `Result` with a recursive branch
/// (such as `type Branch = Result<Box<Node>, Hand>`) still build `any::<Self>()`
/// lazily without overflowing the stack, but fall back to ordinary `Arbitrary`
/// so most collection draws return a recursion-limit error and mixed `Result`
/// aliases do not get bounded-depth draws or arm-preserving shrinking; write
/// the container or `Result` directly to get those guarantees. Uninhabited
/// cycles (such as required `Box<Self>` or `Result<Box<Self>, Box<Self>>`)
/// return an error if eight draws of the same model are active and models
/// under the root have repeated 32 times; use `#[verin::model(no_proptest)]`
/// and a custom strategy for such cycles.
/// Handwritten calls to `bounded_vec_strategy` keep their usual length sampling.
/// For selective checks, use `#[verin::model(manual_proptest)]` (or
/// `no_proptest` when omitting `Arbitrary`) and implement `Arbitrary` with a
/// strategy that maps known inputs through `try_new`.
///
/// `manual_serde`, `manual_schemars`, and `manual_proptest` verify the
/// promised external trait at the declaration site only when the matching
/// `verin` Cargo feature (`serde`, `schemars`, or `proptest`) is enabled. Do
/// not gate a handwritten `manual_*` impl behind a crate-local optional
/// feature, or workspace feature unification enabling that `verin` feature
/// will fail to compile when the local feature is off; use `serde_cfg(...)` /
/// `schemars_cfg(...)` to gate generated impls, and for `manual_proptest`
/// keep `Arbitrary` and `proptest` available whenever `verin/proptest` can be
/// enabled.
#[proc_macro_attribute]
pub fn model(attr: TokenStream, item: TokenStream) -> TokenStream {
    verin_macros_impl::model::expand(&attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derive `verin::Value` for an immutable struct or enum, verifying at compile
/// time that every field implements `verin::Value` (no interior mutability).
///
/// For self-referential types, the derive bounds each largest stored sub-type
/// off the recursive path (`Self`, `Name`, or `self::Name`) that mentions a
/// type parameter (including macro invocations in a field type, which may
/// expand to a parameter). Cycles hidden behind `crate::Name`, type aliases,
/// macro calls, or mutual recursion are not automatically detected; override
/// the inferred bounds with `#[verin_value_bounds(...)]`:
///
/// ```ignore
/// type Children<T> = Vec<Tree<T>>;
///
/// #[derive(verin::Value)]
/// #[verin_value_bounds(T)]
/// struct Tree<T>(T, Children<T>);
/// ```
///
/// The list may be empty. Every field is still checked for `verin::Value`.
///
/// The derive propagates field boundary capability flags across up to eight
/// nested or mutually recursive derived wrappers so enclosing `#[verin::model]`
/// and `#[verin::domain]` items stay feature-additive. If a derived wrapper
/// supplies a custom boundary impl (such as `#[serde(with = ...)]` or a
/// handwritten `Serialize`/`Deserialize`/`JsonSchema`/`Arbitrary`) over
/// flagged fields, opt out of the enclosing macro's check with `manual_serde`,
/// `manual_schemars`, or `manual_proptest`.
#[proc_macro_derive(Value, attributes(verin_value_bounds))]
pub fn derive_value(input: TokenStream) -> TokenStream {
    verin_macros_impl::value::expand(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declare functions with Verus specification clauses (`requires`, `ensures`,
/// `decreases`, named returns `-> (out: T)`, and `proof { ... }` blocks) that
/// verify under `cargo verus verify` and compile cleanly under plain `cargo`
/// with zero Verus dependency and zero runtime overhead.
///
/// Plain `cargo` also erases the statements `let ghost ..;`, `let tracked ..;`,
/// `assert(..);` (including `by`), `assert forall .. by { .. }`, and
/// `assume(..);`. Because Verus gives unqualified `assert(..)` and `assume(..)`
/// proof semantics, call any local function of those names via a path such as
/// `self::assert(..)`. Place other ghost calls (such as `reveal(f)`) inside
/// `proof { ... }`. This macro does not define `Ghost` or `Tracked` in plain
/// Rust, and leaves rare forms such as `let ghost .. else { .. }` intact.
///
/// In a block, `proof {}` starts a proof statement even at the end of the
/// block or before an array (for example, `proof {} [7].len()` evaluates to
/// `1`). In expression position, `(proof {})` evaluates to `()`. To construct
/// or index an empty Rust struct named `proof`, write `r#proof {}` or
/// `(r#proof {})[i]`; parentheses alone do not escape the Verus keyword.
#[proc_macro]
pub fn verus(input: TokenStream) -> TokenStream {
    let ts: proc_macro2::TokenStream = input.into();
    verin_macros_impl::verus_attr::expand(&ts).unwrap_or_else(syn::Error::into_compile_error).into()
}
