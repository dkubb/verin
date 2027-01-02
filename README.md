# `verin`

Verus-verified, parse-don't-validate refinement types for Rust.

A `verin` domain constructor normalizes external input when requested and
checks the resulting value once at ingress. The kernel wraps a value in
`#[repr(transparent)]` `Refined<T, P>` once its predicate has been established
— only the kernel can call `Refined::from_proven` (`pub(in crate::kernel)`).
Downstream code receives zero-cost domain types with predicate-specific
error enums, size-limited `serde`, OpenAPI `schemars` export, constructive
`proptest` generators, and optional machine-checked Verus proofs.

## Design Guarantees

- **Zero `unsafe`:** `#![forbid(unsafe_code)]` across `verin`, `verin-core`,
    and `verin-macros`.
- **Single construction boundary:** `Refined::from_proven` is
    `pub(in crate::kernel)` and AST-audited by `xtask/src/verify.rs`.
- **Pure carried invariants:** `Predicate<T>` borrows `&T`; ingress
    canonicalizers implement `Normalize<T>` and run strictly before checking.
- **No interior mutability:** Carriers implement `Value`, sealed behind the
    `#[doc(hidden)]` macro-only `verin::__private::ValueSeal` hook so ordinary
    manual `impl verin::Value` blocks fail to compile (derive
    `#[derive(verin::Value)]` on immutable types; never implement the hidden
    seal manually); `Cell`, `RefCell`, and `Mutex` fail to compile.
- **Zero-cost widening:** Sealed `Implies` edges power `widens_to(Target)`
    between domains sharing the same integer carrier type with compile-time gate
    checks and zero runtime re-validation.
- **Size-limited `serde`:** `verin` checks borrowed string lengths before
    copying and aborts collections at the first excess item or key, while
    `#[verin::model]` rejects unknown and duplicate keys. Because parsers such
    as `serde_json` may read and buffer an entire string before handing it to
    `verin`, enforce an outer request-size limit as well.
- **Optional Verus formal verification:** Without the `verus` feature, builds
    pull zero `vstd` and pay zero runtime cost. With it, `cargo verus verify`
    checks `verin-core` and proofs for eligible downstream domains, models, and
    `verin::verus!` code.

## Quick Start

```rust
use verin::prelude::*;

#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscountRate(u8);

#[verin::domain(
    normalize(trim, ascii_uppercase),
    chars(2..=3),
    each_char(ascii_uppercase | ascii_digit),
    borrowed = CarrierCodeRef
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarrierCode(String);

fn main() {
    let rate = DiscountRate::const_new::<20>();
    assert_eq!(*rate.as_inner(), 20);
    assert!(DiscountRate::try_new(101).is_err());

    let code = CarrierCode::try_from(" lh ").expect("valid carrier code");
    assert_eq!(code.as_ref(), "LH");
    assert_eq!(code.as_domain_ref().as_str(), "LH");
}
```

## Least-Power Ladder

Reach for the smallest tool that expresses your invariant:

1. **Numeric bounds, `NonZero<T>`, & finite indices:**
    `#[verin::domain(1024..=65535)]`, `#[verin::domain(..=100)]`,
    `#[verin::domain(1..=MAX_PLACES)]`, and `widens_to(Target)` support
    primitive integers and their `NonZero<T>` forms except `u128` and
    `NonZeroU128`; `widens_to(Target)` requires source and target domains to
    share the same integer carrier type (convert across integer widths
    explicitly via `try_new`). The nonzero forms preserve `Option<Self>` niches
    and exclude zero from signed schemas and generated values. Use
    `#[verin::domain(index_below(4))]` only on `usize`. When exactly one
    endpoint of a two-sided range is a literal equal to a known carrier limit,
    the macro drops that endpoint
    (e.g., `0..=100` on `u8` becomes `..=100`). Because proc macros cannot see
    through type aliases (`type Octet = u8`), write explicit one-sided bounds
    (`..=100` or `1..`) there. Bounds that exclude no values (`0..`, `..=255`,
    or `0..=255` on `u8`) keep their error variants even though no value
    triggers them. For pointer-sized domains and model fields, only the unsigned
    minimum (`0` for `usize`, `1` for `NonZeroUsize`) is known across targets,
    and it is dropped only when the other endpoint is a literal; for a named
    bound, write `..=CAP` rather than `0..=CAP`, and on 64-bit `usize` write
    `1..` rather than `1..=18446744073709551615` to omit the upper error.
    Out-of-range `const_new::<N>()` (and duration `const_from_*::<N>()`) checks
    are post-monomorphization errors reported by `cargo build` and `cargo test`
    when the call is instantiated; `cargo check`, Clippy, rust-analyzer, and
    unreachable dead private code do not evaluate them (unlike
    `widens_to(Target)` soundness checks, which `cargo check` catches).
1. **Closed finite sets:** `#[verin::closed_set]` + `TotalMap<K, V>` for
    total, panic-free lookup tables over every enum variant.
1. **Normalized pure strings & paths:** `normalize(...)` + `chars(...)` /
    `bytes(N)` / `bytes(A | B)` / `bytes(min..=max)` / `each_char(...)`
    (including `ascii_hexdigit`, `ascii_hexdigit_lower`, `ascii_hexdigit_upper`)
    / `printable_line` / `normal_relative_path`, with optional
    `borrowed = FooRef`, `no_proptest`, `manual_proptest`, and `error_copy`.
    Checks run in order: a positive literal
    length before a path check drops `Empty`, and `chars(1), bytes(1..=4)` drops
    `ByteLen` because a Unicode scalar occupies one to four bytes. Stacked
    length and character-width clauses that admit no valid string are rejected
    at compile time (positional trim or path interactions may still defer to
    `try_new`). Borrowed views omit `NotNormalized` whenever the macro proves
    the checks imply normalization (some cases keep it even when unreachable,
    such as Unicode `trim` on `chars(0..=CAP)` where `CAP` is a named constant
    of zero). In generated JSON Schemas, `each_char(...)` is exact for ASCII
    characters, but any non-ASCII literal widens the schema pattern to accept
    every non-ASCII Unicode scalar while Rust `try_new` and `Deserialize` still
    enforce the exact literal set.
1. **Durations & collections:** `#[verin::domain(250ms..=30s)]`,
    `#[verin::domain(len(1..=20), distinct_by(Item::sku, wire_key_preserving))]`,
    `#[verin::domain(len_entries(1..=16))]` (or exact `len(N)` /
    `len_entries(N)`), including generic collection
    domains (`Vec<T>`, `BTreeMap<K, V>`), named `const` bounds, and public
    `verin::serde_caps` helpers. Unlike string domains (which run checks in
    declared order), collection domains always check `len(...)` before
    `distinct` or `distinct_by` regardless of attribute order so length caps
    bound work and match streaming `serde` caps. Duration bounds that exclude no
    values (`0ms..` or an inclusive ceiling at `Duration::MAX`) keep their error
    variants, and map domains and model fields keep their length error even when
    the key type makes failure impossible (e.g., `len_entries(0..=2)` on `bool`
    keys).
    In-memory `distinct_by` checks need no opt-in
    even with `serde` enabled; generated codecs require `wire_key_preserving`,
    asserting that equal keys stay equal and distinct keys stay distinct across
    encode/decode under every supported format and feature set.
1. **Multi-field models:** `#[verin::model]` for composite models of existing
    `verin` types (infallible `new`) or checked models with a single inline
    `#[verin(...)]` constraint per field (supported inline clauses: literal
    integer ranges, literal-bounded `len`, `len_entries`, `chars`, and `bytes`,
    `non_empty`, and `chrono::NaiveDate` literal ranges; inline constraints do
    not apply to `Option<T>` fields, named constants, or other domain
    clauses — define a `#[verin::domain(...)]` type instead),
    `#[verin::check(Variant, "msg", Self::method)]`
    (or `exec = ..., spec = ...` for Z3-verified `#[verifier::type_invariant]`
    models), fail-fast `try_new`, and bounded `try_new_all`. Field and
    collection-element acceptance is feature-additive across Cargo feature sets:
    raw foreign boundary carriers (`rust_decimal::Decimal`, `uuid::Uuid`,
    `url::Url`) require a `#[verin::domain(...)]` newtype — `chrono::NaiveDate`
    accepts either a `#[verin::domain(...)]` newtype or an inline date-literal
    range (unless opting out with `no_proptest, no_schemars`), borrowed
    references (`&T` and borrowed views) require an
    owned type such as `String`, `Box<str>`, or `Cow<'static, str>` (unless
    opting out with `no_proptest, no_serde`, or adding `no_schemars` for
    borrowed domain views), `len_entries` map keys require
    `Ord`, `BTreeMap` keys in `serde`-emitting models and collection domains
    reject non-JSON-encodable key types (such as `Option`, tuples, `Vec`,
    arrays, sets, maps, `Result`, `()`, `Duration`, and `#[verin::model]`)
    across all Cargo feature sets unless `no_serde`, `manual_serde`, or
    inactive `serde_cfg(...)` is set, `distinct` vector
    elements require `WireInjective` even without
    `serde` (unless `no_serde` or `manual_serde` is set; a `manual_serde`
    element inside a default `distinct` vector needs a handwritten
    `WireInjective` impl), and fields or elements omitting
    generated `proptest::Arbitrary` (via `no_proptest`, custom string
    predicates, non-ASCII-only `each_char`, or unsafe-only path charsets)
    require `no_proptest` or `manual_proptest` on the enclosing model or
    collection (use `manual_proptest` on a type with a handwritten `Arbitrary`
    impl; generic `manual_proptest` collections clear only
    `VALUE_FLAG_NO_PROPTEST` on behalf of their elements and own any element
    bounds their handwritten impl needs, while raw foreign carriers and
    borrowed elements still require a concrete collection or enclosing
    opt-out),
    and fields or elements omitting generated `serde` impls (via `no_serde`, an
    inactive `serde_cfg(...)`, or in-memory `distinct_by` without
    `wire_key_preserving`) require `no_serde`, `manual_serde`, or matching
    `serde_cfg(...)` on the enclosing model or collection (use `manual_serde`
    on a type with handwritten `Serialize`/`Deserialize` impls; generic
    `manual_serde` collections clear `VALUE_FLAG_NO_SERDE`,
    `VALUE_FLAG_LOSSY_OPTION`, and `VALUE_FLAG_NON_JSON_MAP_KEY` on behalf of
    their elements and own any element bounds their handwritten impls need,
    while raw foreign carriers and borrowed elements still require a concrete
    collection or enclosing opt-out), and fields or
    elements omitting generated `schemars::JsonSchema` (via `no_schemars`, an
    inactive `schemars_cfg(...)`, or a borrowed domain view) require
    `no_schemars`, `manual_schemars`, or matching `schemars_cfg(...)` on the
    enclosing model or collection (use `manual_schemars` on a type with a
    handwritten `JsonSchema` impl; generic `manual_schemars` collections clear
    only `VALUE_FLAG_NO_SCHEMARS` on behalf of their elements and own any
    element bounds their handwritten impl needs, while raw foreign carriers and
    borrowed elements still require a concrete collection or enclosing
    opt-out).
    Per-type `no_serde`, `manual_serde`, `no_schemars`, `manual_schemars`,
    `serde_cfg(...)`, and `schemars_cfg(...)` controls isolate workspace
    feature unification across `domain`, `closed_set`, and `model`.
    For non-generic declarations (`domain`, `closed_set`, `model`, and concrete
    collections), `manual_serde`, `manual_schemars`, and `manual_proptest` check
    the promised external trait at the declaration site only when the matching
    `verin` Cargo feature (`serde`, `schemars`, or `proptest`) is enabled
    (generic collections defer checking until use), because `verin` cannot name
    an external trait without that feature. Do not gate a handwritten `manual_*`
    impl behind a crate-local optional feature: workspace feature unification
    enabling `verin/serde`, `verin/schemars`, or `verin/proptest` will fail to
    compile when that local feature is off. Use `serde_cfg(feature = "...")` or
    `schemars_cfg(feature = "...")` to gate generated `serde` or `schemars`
    impls on a crate-local feature; for `manual_proptest` (which has no
    `proptest_cfg`), keep the handwritten `Arbitrary` impl and `proptest`
    dependency available whenever `verin/proptest` can be enabled. Under
    `schemars`, plain (unannotated) model fields delegate to `schemars`' own
    schema, which remains a sound superset of valid canonical
    JSON-representable (finite) outputs (plain `f32`/`f64` non-finite values
    cannot serialize to JSON) but can accept payloads decoding refuses
    (integers 32 bits or wider without `maximum`, `f32` overflow values, extra
    keys on `Result` variants and plain `Duration` fields, `Duration`
    `nanos >= 1_000_000_000` on plain fields, and unannotated `BTreeMap` key
    length bounds); `Duration` decoding (both domains and plain model fields)
    accepts only canonical `{"secs": S, "nanos": N}` objects with
    `N < 1_000_000_000` in human-readable formats (rejecting overflow `nanos`
    and `[secs, nanos]` arrays) and 2-element `(secs, nanos)` sequences with
    `nanos < 1_000_000_000` in compact non-human-readable codecs (matching
    `#[verin::model]`); `Duration` domain schemas accept only canonical
    `{"secs": S, "nanos": N}` objects with `N < 1_000_000_000`. Integer schemas
    emit `{"type": "integer"}`, which JSON
    Schema validates by numeric value (accepting `5.0`, `5e0`, and `-0`), while
    decoding additionally requires an integer literal such as `5`. Several
    domain and model constraints likewise remain enforced by `try_new` /
    `Deserialize` while JSON Schema emits a sound superset: trim, NFC, relative
    paths, non-singleton dates, `distinct_by`, `Duration` domain ranges,
    `MatchesRegex`, `bytes(...)` (JSON Schema counts characters rather than
    UTF-8 bytes), `#[verin::check]` model invariants, and `http_url` (which
    also admits userinfo, fragments, unparseable URLs, and non-ASCII strings
    under 2,048 characters that exceed 2,048 bytes).
1. **Quarantined boundary carriers:** `finite`, closed two-sided float
    (`f32`/`f64`) and `Decimal` ranges (`lo..=hi`; half-open ranges like
    `0.5..` or `..=10.0` are rejected, unlike integer and `Duration` domains;
    float bounds must be decimal literals without scientific notation that
    reduce to an exact fraction whose numerator fits `i64` and denominator fits
    `u64`, so magnitudes stay below about `9.2e18` and very long or very small
    bounds may be refused; float bounds are widened to nearest-even `f64`, and
    `f32` intervals round strictly inward relative to those `f64` bounds so
    every accepted `f32` lies inside the nearest-even `f64` interval
    `min_f64 <= f64::from(x) <= max_f64` — for example, `0.1..=0.3` admits
    `0.1_f32..=0.29999998_f32` because `f64::from(0.3_f32) > 0.3`, and
    `0.7..=0.9` admits `0.70000005_f32..=0.9_f32` because
    `f64::from(0.7_f32) < 0.7`, with out-of-range errors reporting the `f64`
    bound and, when the bound is not exactly representable as `f32`, the
    effective `f32` endpoint),
    `max_scale = N` (validated against `value.normalize().scale()` so trailing
    zeros such as `1.230` or `1.0` are ignored while preserving the stored
    `Decimal`), `http_url`, RFC 9562 `uuid_v1`, `uuid_v3`, `uuid_v4`,
    `uuid_v5`, `uuid_v6`, `uuid_v7`, `uuid_v8`, `chrono` date ranges
    (`lo..=hi`, `lo..`, `..=hi` in `#[verin::domain]` and `#[verin::model]`),
    `regex`, `unicode` NFC. `Decimal` domain JSON Schemas emit
    `{"type": ["string", "number"]}` with no numeric bounds because
    `rust_decimal` accepts both string and number wire forms depending on
    `serde` features and JSON numbers are IEEE-754 binary floats. Map key JSON
    Schemas follow an exact-or-drop `propertyNames` contract: `propertyNames`
    is emitted only when every constraint on the key schema translates
    faithfully (string schemas, self-contained string unions, plain `bool`,
    and integer schemas using `minimum`/`maximum`/`exclusiveMinimum`/
    `exclusiveMaximum`/`const`/`enum`/exact `not` exclusions) and omitted
    otherwise rather than emitting partial constraints.
1. **Formal proofs:** `verin::verus! { ... }` (supporting `fn`, `impl`,
    `struct`, `enum`, `const`, `type`, `ghost struct`, and loop specification
    clauses) with carried `#[verifier::type_invariant]` bounds and zero `vstd`
    dependencies without the `verus` feature. Under `cargo verus verify`, Verus
    does not assume 64-bit `usize`, so Verus-verified `usize` length and index
    bounds (`index_below`, `len`, `len_entries`, `chars`, and `bytes`) must stay
    strictly below `2^32` (bounds `>= 2^32` or `usize::MAX` const paths fail
    Verus verification, while bounds `< 2^32` verify). Non-eligible domain
    shapes (floats, durations, UUIDs, Unicode `trim`, `distinct_by`, and
    `predicate(Custom)`) emit plain Rust outside `verus!`, so referencing them
    inside `verin::verus!` causes Verus to report them as
    `"declared outside the verus! macro"` / ignored; for a custom rule that
    Verus should reason about, use a single-field `#[verin::model]` with
    `#[verin::check(Variant, "msg", exec = Self::check_fn, spec = Self::spec_fn)]`.

> **Serde Size-Limit & Precision Note:** Bounded string deserializers check
> borrowed byte length before copying into a `String`; when a string domain
> uses `normalize(...)`, deserialization enforces a pre-normalization decode
> limit of at most 64 bytes or characters of slack beyond the configured length
> bound (rejecting excessively padded strings up front), whereas in-memory
> `try_new` / `try_from` has no pre-normalization slack limit. Under `schemars`,
> normalizing string domains honor `generator.contract()`:
> `Contract::Deserialize` (the default) emits a sound pre-normalization schema
> admitting padded or case-folded raw wire strings up to the 64-unit
> pre-normalization slack limit, while `Contract::Serialize` emits the canonical
> post-normalization schema (matching `DomainType::schema()`). Bounded
> collection and model deserializers materialize at most the permitted prefix
> (`<= MAX` items or keys) and reject the `MAX + 1`-th item, key, or
> unknown/duplicate field before the enclosing domain `try_new` or cross-field
> model check runs.
> Enable `serde_json/float_roundtrip` for exact round trips on singleton or
> 1-ULP-tight `f64` domains. Enable it in `serde_json::Value` relays too;
> otherwise reading and rewriting a number can move an `f32` endpoint outside
> its schema even when a typed read recovers the original `f32`. For
> `rust_decimal` or `chrono` parse errors propagated as `Box<dyn Error>`,
> enable the upstream `rust_decimal/std` or `chrono/core-error` feature as
> needed.
>
> Some values change in JSON. See
> [JSON Round-Trip Limits](#json-round-trip-limits).

## Cargo Features

| Feature | Enables |
| --- | --- |
| *(default)* | `#![no_std]` + `alloc` kernel, numeric/index/string/path/duration/collection primitives, `ClosedSet`, `TotalMap`, `ValidationReport`, `Schema`, proc-macros |
| `serde` | Size-limited streaming `Serialize`/`Deserialize` + strict `#[verin::model]` serde (automatically enables carrier serde when combined with `chrono`, `decimal`, `url`, or `uuid`) |
| `schemars` | `schemars 1.2` `JsonSchema` export derived from canonical `Schema` |
| `proptest` | Constructive `Arbitrary` impls and `verin::testing` (`assert_boundaries`, `prop_total`) |
| `chrono` (`chrono-serde`) | `NaiveDate` range predicates (`DateInRange`, `DateAtLeast`, `DateAtMost`); `chrono-serde` aliases `chrono` + `serde` |
| `decimal` (`decimal-serde`) | `rust_decimal::Decimal` range and `max_scale` predicates; `decimal-serde` aliases `decimal` + `serde` |
| `url` (`url-serde`) | `HttpUrl` pre- and post-parse size-limited HTTP/HTTPS URLs; `url-serde` aliases `url` + `serde` |
| `uuid` (`uuid-serde`) | RFC 9562 versioned `Uuid` domains (`uuid_v1`, `uuid_v3`, `uuid_v4`, `uuid_v5`, `uuid_v6`, `uuid_v7`, `uuid_v8`) validating variant + version; `uuid-serde` aliases `uuid` + `serde` |
| `regex` | `RegexPattern` / `MatchesRegex` boundary predicate |
| `unicode` | `NormalizeNfc` / `IsNfc` Unicode NFC boundary adapter |
| `verus` | Optional `vstd` bridge for `cargo verus verify` |

### Dependency Name

Macro expansions emit paths starting with `::verin`, so each target that invokes
the macros must resolve the crate under the name `verin`. A renamed dependency
such as `validated = { package = "verin", version = "..." }` does not compile on
its own; add the following alias to the crate root (and to any test, example, or
other target that invokes the macros):

```rust,ignore
extern crate validated as verin;
```

If another crate re-exports `verin`, add a direct `verin` dependency to your
crate using a Cargo-compatible version so both crates share the same types.

### Decimal Wire Formats

With `decimal` and `serde` (or the `decimal-serde` alias), `rust_decimal` owns
serialization and its Cargo features select the wire format. Because Cargo
unifies features across every dependent of one `rust_decimal` version, another
dependency can alter your domain wire format. Measured with `rust_decimal`
1.43.0 and Bincode 1.3.3:

| `rust_decimal` features | JSON output | JSON input | Bincode round trip |
| --- | --- | --- | --- |
| *(none of these)* | string | string or rounded number | fails on read |
| `serde-arbitrary-precision` | string | string or exact number | fails on read |
| `serde-str`, with or without `serde-arbitrary-precision` | string | string only | exact |
| `serde-float` | rounded number | string or rounded number | fails on read |
| `serde-float` and `serde-arbitrary-precision` | exact number | string or exact number | fails on read |
| `serde-str` and `serde-float` | rounded number | rounded number only | rounded |
| all three | exact number | rounded number only | fails on read |

Strings are exact up to `Decimal`'s 28–29 significant digits (longer input
rounds during parsing before domain validation runs; use
`Decimal::from_str_exact` before `try_new` for strict exact ingress, as
detailed in `skills/verin/SKILL.md`), whereas rounded numbers pass through
`f64` (~17 significant digits; on input this affects fractions and exponents).
`serde-bincode` aliases `serde-str`. For exact values in both JSON and Bincode,
enable `serde-str` without `serde-float` and exchange decimals as strings.

`serde_json`'s `arbitrary_precision` feature also affects decoding, and any
dependency in the graph can enable it via Cargo feature unification. When it is
active and both `serde-with-arbitrary-precision` and `serde-str` are off, JSON
numbers with a fraction or exponent are rejected (`serde-float` alone cannot
read back the `1.25` it wrote). Enable `rust_decimal/serde-arbitrary-precision`
to turn on `serde-with-arbitrary-precision` and make `serde-float` output exact.

With `serde-with-arbitrary-precision` on and `serde-str` off, `rust_decimal`
also decodes a JSON object carrying `serde_json`'s private number key (such as
`{"$serde_json::private::Number":"1.25"}`), even though the exported schema
allows only strings and numbers.

## JSON Round-Trip Limits

Serde and each type's codec decide how a value looks in JSON. These values do
not survive a round trip, even inside a Verin type:

**Floats:** JSON has no number for NaN or either infinity. `serde_json`
writes raw `f32` and `f64` non-finite values as `null` in model fields, vector
elements, and map values. A required float cannot read `null` back. An
`Option<f64>` field silently decodes it as `None`, matching a serialized
`None`, while a missing key remains a model error. For lossless round trips,
use a `#[verin::domain(finite)]` newtype or a
[bounded float](examples/05_confidence_score.rs) in each position, including
inside `Option`.

**Nullable `Option` payloads:** `Option<Option<T>>`, `Option<()>`,
`Option<PhantomData<T>>`, derived `#[derive(verin::Value)]` unit structs
(`struct Z;`), and built-in transparent wrappers (`Box`, `Cow`, `Refined`) or
single-field derived tuple structs around them collapse `Some(...)` and `None`
onto JSON `null`. `#[verin::model]` and concrete collection domains reject them
at compile time across all Cargo feature sets unless `no_serde`,
`manual_serde`, or an inactive `serde_cfg(...)` is set (generic collection
domains propagate the flag to enclosing models unless `manual_serde` is set).
Plain `()`, `PhantomData<T>`, and derived unit struct fields (not wrapped in
`Option`), as well as braced structs (`struct Br {}`, `struct W { maybe:
Option<u8> }`) and tagged enums, keep all states distinct on the wire.

**Sets:** `BTreeSet<T>` fields in models and concrete collection domains reject
duplicate decoded elements (`duplicate set element at index N`), matching their
`uniqueItems: true` JSON Schema and strictly stronger for nested sets such as
`[[3, 4], [4, 3]]`, whose wire arrays differ in order yet decode to equal sets.
Model and concrete collection domain macros compose duplicate checks through
recognized wrapper paths (`Option`, `Box`, `Box<[T]>`, `Cow`, `Vec`, `[T; N]`,
`BTreeSet`, `BTreeMap`, `TotalMap`, `Result`, tuples of width 2..=8, and
`Refined` with `LenItems`/`LenEntries`). An opaque alias wrapping an outer
container around a third-party `BTreeSet<T>` whose element does not implement
`DeserializeLabeled` (such as `type OptIds = Option<BTreeSet<Id>>`) falls back
to plain element decoding unless the outer container is written directly (such
as `Option<Ids>`) or `T` is a Verin domain or model type. Separately, an opaque
alias of `Refined<Vec<BTreeSet<T>>, LenItems<...>>` or
`Refined<BTreeMap<K, BTreeSet<T>>, LenEntries<...>>` falls back to `LenItems`/
`LenEntries` plain element decoding even when `T` is a Verin domain, collapsing
duplicate `BTreeSet` elements unless the `Refined` container is written
directly. A `BTreeSet<T>` preserves its members in JSON only when distinct
values of `T` produce distinct JSON and each reads back unchanged. Verin
enforces `WireInjective` on `distinct` vector elements and rejects lossy
`Option` payloads in models and collection domains, while custom structs with
lossy codecs in a `BTreeSet<T>` can still collide on the wire. Use a tagged
enum or injective codec to keep such states distinct.

**Map keys:** `serde`-emitting models and collection domains reject built-in
and Verin-generated non-JSON-key `BTreeMap` keys (such as `Option`, tuples,
`Vec`, arrays, sets, maps, `Result`, `()`, `Duration`, and `#[verin::model]`)
at compile time across all Cargo feature sets unless `no_serde`,
`manual_serde`, or inactive `serde_cfg(...)` is set. For a lossless round trip,
choose a key codec that gives distinct keys distinct JSON names and decodes
each name back to the original key.
Skipping a field used by `Ord` can produce repeated names. When reading text,
`len_entries` rejects duplicate decoded keys, whereas plain `BTreeMap` fields
keep the last value. Going through `serde_json::Value` merges repeated names
before Verin sees them.

**Signed zero (`-0.0` / `-0.00`):** Float (`f32`/`f64`) and `Decimal` domains
strictly reject negative zero across `try_new`, `FromStr`, `serde`, and
`proptest` generators (`IsNegZero`). Only canonical non-negative zero (`0`,
`0.0`, `0.00`, etc.) is admitted, keeping construction, formatting, parsing,
and wire round-tripping coherent.

**Required `Option` fields and TOML:** `#[verin::model]` requires every field
key to appear on the wire, including `Option<T>` fields, so an omitted key
fails with `missing field` instead of silently becoming `None`. Formats with
explicit `null` values (such as JSON and YAML) round-trip `None` fields as
`null`. TOML has no `null` and omits `None` fields during serialization, so
models with `Option` fields set to `None` cannot round-trip through TOML.

## Runnable Examples

These examples cover selected features. The `regex` and `unicode` adapters are
optional and unused here.

| Example | Demonstrates |
| --- | --- |
| `01_discount_rate` | Unsigned `..=100`, `const_new`, exact single-variant error |
| `02_flight_code` | String `normalize`, `chars`, `each_char`, zero-`unsafe` `borrowed` ref |
| `03_retry_backoff` | `Duration` literal bounds (`250ms..=30s`) |
| `04_money_invoice` | `Decimal` bounds and `max_scale = 2` |
| `05_confidence_score` | Finite `f64` ranges rejecting `NaN` and infinities |
| `06_upload_path` | `normal_relative_path` without roots or `..` segments |
| `07_webhook_url` | `http_url` with pre- and post-parse length caps |
| `08_cabin_class_fares` | `#[verin::closed_set]` and total `TotalMap` |
| `09_order_line_items` | Non-empty `Vec` (`len`, `distinct_by`, `.first()`, `try_push`) |
| `10_booking_window` | `#[verin::model]` + `chrono` dates + `#[verin::check]` + `try_new_all` |
| `11_rate_limit_widening` | Zero-cost `widens_to` along sealed `Implies` edges |
| `12_api_payload_size_limits` | Streaming `MAX + 1` serde size limits and strict model serde |
| `13_schema_and_openapi` | Self-hosted `Schema` algebra and `schemars` OpenAPI export |
| `14_proptest_boundaries` | Constructive `proptest` generators and `try_assert_boundaries` |
| `15_custom_iban_check` | Custom pure `Predicate<str>` via `predicate(IbanChecksum)` |
| `16_verus_ledger_proof` | `verin::verus!` with carried `#[verifier::type_invariant]` bounds |
| `17_entity_uuid` | Nominal RFC 9562 `uuid_v7` / `uuid_v4` entity IDs |

## Verification & Development

Every automation command runs via `cargo xtask <cmd>` (and `just <cmd>`
delegates to the same `xtask` subcommand):

```bash
cargo xtask ci         # fmt, clippy, verify, shell-lint, tests, all 17 examples, rustdoc, docs, llms-full-check
cargo xtask coverage   # 100.00% regions, functions, lines, and branches via llvm-cov JSON (0 #[coverage(off)])
cargo xtask verus      # cargo-verus verify on verin-core + tests/verus_consumer (0 errors, 0 trigger notes)
cargo xtask kani       # 16 Kani CBMC bit-precise proofs (IEEE-754 floats, Duration, Decimal, NaiveDate, RFC 9562 UUIDs)
cargo xtask consumers  # require zero vstd dependencies in plain_consumer (strict clippy::restriction) and no_std_consumer
                       # run Verus proofs, then check and test verus_consumer with Cargo
```

## License

Dual-licensed under MIT or Apache-2.0.
