---
name: verin
description: >
  Model Rust domain types, multi-field models, DoS-capped serde boundaries,
  OpenAPI schemas, constructive proptests, and optional Verus formal proofs
  using the verin crate.
---

# Using `verin` Correctly

Follow this playbook whenever defining validated domain types, API payloads, or
verified functions with `verin`.

## 1. Choose the Least-Power Primitive

1. **Integer ranges & array indices:** Use `#[verin::domain(min..=max)]`,
    `#[verin::domain(min..)]`, `#[verin::domain(..=max)]`, or
    `#[verin::domain(index_below(N))]`.
    - On a direct primitive carrier, partial ranges pinning one endpoint to
        the carrier minimum or maximum (such as unsigned `0..=MAX`)
        auto-canonicalize to `AtMost<MAX>` / `AtLeast<MIN>` (dropping the
        unreachable error arm). Full-carrier ranges and aliased/opaque carrier
        spellings keep both endpoints unless written with one-sided syntax
        (`..=MAX` / `MIN..`).
    - Use `widens_to(Target)` for zero-cost `From` / `.widen()` along sealed
        numeric and index `Implies` edges; invalid widenings fail to compile.
        (For `Duration` domains, use `try_weaken` for checked conversion.)
1. **Finite closed sets:** Use `#[verin::closed_set]` with
    `#[verin(wire = "...")]` on unit enums. Pair with `TotalMap<K, V>` for
    total, panic-free indexed tables over every variant.
1. **Strings & relative paths:** Put ingress canonicalizers inside
    `normalize(...)` (`trim`, `trim_ascii`, `ascii_uppercase`,
    `ascii_lowercase`) and pure checks after (`chars(N)` / `chars(min..=max)`,
    `bytes(N)` / `bytes(A | B)` / `bytes(min..=max)`, `non_empty`,
    `each_char(...)` including `ascii_hexdigit`, `ascii_hexdigit_lower`,
    `ascii_hexdigit_upper`, `printable_line`, `normal_relative_path`,
    `predicate(Custom)`). Add `borrowed = NameRef` for a zero-`unsafe` borrowed
    view (`as_domain_ref()`), `no_proptest` when writing a custom `Arbitrary`
    impl, and `error_copy` when a custom predicate error implements
    `Copy + Hash`.
1. **Durations:** Use literal units (`ns`, `us`, `ms`, `s`, `m`, `h`, `d`) such
    as `#[verin::domain(250ms..=30s)]`.
1. **Collections:** Use `len(min..=max)` + optional `distinct` /
    `distinct_by(Item::key)` on `Vec<T>`, or `len_entries(min..=max)` on
    `BTreeMap<K, V>`. When `min >= 1`, `.first()` and `.last()` return `&T`
    without `Option`.
1. **Multi-field models:** Use `#[verin::model]` with private fields, optional
    inline `#[verin(...)]` constraints (including `chrono` date-literal ranges
    such as `#[verin(2025-01-01..=2035-12-31)]`), and struct-level cross-field
    checks:
    - `#[verin::check(Variant, "message", exec = Self::check_fn)]` validates
        borrowed fields *before* constructing `Self` and embeds
        `CheckedModelSeal`, allowing derived `Copy`/`Clone` in plain Rust only
        when every field is `Copy` (add `spec = Self::spec_fn` for Z3-verified
        `#[verifier::type_invariant]` models under Verus, where an explicit
        `#[derive(Clone)]` without `Copy` synthesizes a verified `Clone` impl).
    - `#[verin::check(Variant, "message", Self::predicate_fn)]` validates
        `&Self` and embeds a `!Clone`/`!Copy` seal (`SelfRefModelSeal`) so a
        rejected candidate cannot escape via `Copy` or derived `Clone` (module
        code still has normal Rust private-field access). When a model mixes
        borrowed-field checks with any `&Self` check, it embeds
        `SelfRefModelSeal` and constructs the candidate before running
        cross-field checks.
    - Call `try_new(...)` for fail-fast construction.
    - Call `try_new_all(...)` (default cap 64) or
        `try_new_all_capped(max_errors, ...)` (effective minimum 1) to collect
        a non-empty, bounded `ValidationReport<ModelError>` in two phases:
        field errors first, then cross-field checks only when all fields pass.
1. **Foreign boundary carriers:** Use `finite`, `0.0..=1.0` (`f32`/`f64`),
    `0.00..=1000000.00, max_scale = 2` (`Decimal`; note validation runs on the
    parsed `Decimal` carrier — unquoted JSON numbers pass through `f64`, and
    `Decimal` uses a 96-bit signed mantissa (28–29 decimal digits depending on
    magnitude; some 29-digit integers are exact while larger integers overflow)
    with maximum scale 28 where fractional coefficients over 28 decimal places
    round including scientific notation before applying the exponent, so
    validate a canonical fixed-point lexical format before parsing when strict
    exact monetary ingress is required), `http_url` (`Url`),
    `uuid_v1` / `uuid_v3` / `uuid_v4` / `uuid_v5` / `uuid_v6` / `uuid_v7` /
    `uuid_v8` (`uuid::Uuid`), `DateInRange` / `DateAtLeast` / `DateAtMost`
    (`chrono::NaiveDate`, or ISO date literals in `#[verin::model]`),
    `RegexPattern` / `MatchesRegex` (`regex` feature), and `NormalizeNfc` /
    `IsNfc` (`unicode` feature).

## 2. Boundary & Ecosystem Integrations

- **DoS-capped `serde`:** Enable `features = ["serde"]` (plus companion
    `chrono-serde`, `decimal-serde`, `url-serde`, or `uuid-serde` when using
    those foreign carriers with `serde`; enable `rust_decimal/std` or
    `chrono/core-error` if propagating parse errors as `Box<dyn Error>`).
    Bounded string deserializers reject oversized inputs before copying;
    bounded collection and `#[verin::model]` deserializers materialize at most
    `MAX` items/keys and reject the `MAX + 1`-th item, key, or
    unknown/duplicate field before domain `try_new` runs. For maps with
    normalized or scale-sensitive (`Decimal`) keys, use a bounded map domain or
    field (`len_entries`) so duplicate aliases are rejected at ingress rather
    than silently overwritten by ordinary `BTreeMap` deserialization. Distinct
    collection `serde` codecs require `WireInjective` (`SerializeRule` +
    `DeserializeRule`), excluding lossy representations such as
    `Option<Option<T>>`, `Option<()>`, and arbitrary skipped-field structs at
    compile time (single-layer `Option<T>` works when `T: NonNullWire`);
    `distinct_by(Item::key, wire_key_preserving)` makes the caller's
    projected-key stability opt-in explicit whenever `serde` is enabled.
    Downstream crates round-tripping singleton or 1-ULP-tight `f64` domains
    through `serde_json` must enable `serde_json/float_roundtrip` so JSON float
    parsing does not shift a valid singleton by 1 ULP outside its bounds.
    Custom `DeserializeRule` impls must declare `const CAP_POLICY: CapPolicy`.
- **OpenAPI / JSON Schema:** Enable `features = ["schemars"]`. Domain types
    (numeric, string, path, float, decimal, URL, UUID, duration, collection,
    closed-set) and `#[verin::model]` structs implement `schemars::JsonSchema`
    as a sound superset of all valid canonical outputs (strict closed objects
    for models, exact `"const"` for singleton dates, `anyOf` exact-length
    branches for discrete ASCII lengths, `propertyNames` for constrained map
    keys, `format: "uuid"` for RFC 9562 UUIDs, `format: "date"` for 4-digit
    RFC 3339 dates, and `minLength: 1` / `maxLength: 2048` /
    `pattern: "^https?://"` for HTTP URLs). Note that wire equality (e.g.
    `"1.0"` vs `"1.00"` for `Decimal`) and opaque predicates (trim, NFC,
    relative path, non-singleton dates, `distinct_by`) remain enforced by
    `try_new` / `Deserialize`.
- **Constructive property testing:** Enable `features = ["proptest"]`. All
    supported domain kinds and `#[verin::model]` structs derive `Arbitrary`
    impls. Built-in scalar, ASCII/Unicode string, discrete-length,
    `normal_relative_path`, and RFC 9562 UUID strategies sample constructively
    with zero runner rejections; multi-field models with `#[verin::check]`
    filter candidate tuples until cross-field checks pass, and `distinct` /
    `distinct_by` collections perform bounded element retries (use
    `no_proptest` when supplying a custom `Arbitrary`). Use
    `verin::testing::assert_boundaries::<MyDomain>()` and
    `verin::testing::prop_total(...)` to run the supplied strategy (panicking
    on either a failing check or an aborted/empty strategy).
- **Optional Verus formal verification:** Wrap functions or `impl` blocks with
    `verin::verus! { ... }`. Under plain `cargo`, specs and `proof { ... }`
    blocks are stripped with zero `vstd` dependency. Under `cargo verus verify`
    (with `features = ["verus"]`), Verus-eligible `#[verin::domain]`,
    `#[verin::closed_set]`, and `#[verin::model]` (`exec = ..., spec = ...`)
    declarations automatically carry `#[verifier::type_invariant]` and `View` /
    `spec_<field>` accessors into caller proofs (non-eligible shapes fall back
    cleanly to plain Rust).

## 3. Hard Guardrails (What `verin` Rejects at Compile Time)

- Public inner fields on `#[verin::domain]` or `#[verin::model]` structs.
- Invariant-bypassing `#[derive(Default)]` or `#[derive(Deserialize)]` on
    `#[verin::model]` (sealed with `ModelSeal`), and `#[derive(Deserialize)]`
    on `#[verin::domain]` or `#[verin::closed_set]`. Always place
    `#[verin::domain]`, `#[verin::closed_set]`, and `#[verin::model]` as the
    outermost attribute above any `#[derive(...)]`.
- Interior mutability carriers (`Cell`, `RefCell`, `Mutex`) via `Value`, or
    mismatched carrier types on string/duration domains.
- Inverted bounds (`10..=5`, `chars(5..=2)`, `index_below(0)`, out-of-width
    literals like `..=300` on `u8`).
- Normalizers placed inside `And` / `Or` (normalizers are not `Predicate`).
- Invalid `const_new::<N>()` constants or unsound `widens_to(Target)` edges.
- Duplicate `#[verin(wire = "...")]` strings on `#[verin::closed_set]`.
