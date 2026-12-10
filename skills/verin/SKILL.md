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
    - Unsigned `0..=MAX` auto-canonicalizes to `AtMost<MAX>` (no dead
        `BelowMin` error variant).
    - Use `widens_to(Target)` for zero-cost `From` / `.widen()` along sealed
        `Implies` edges; invalid widenings fail to compile.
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
    inline `#[verin(...)]` constraints, and struct-level cross-field checks
    `#[verin::check(Variant, "message", Self::predicate_fn)]` (or
    `#[verin::check(Variant, "message", exec = Self::check_fn, spec = Self::spec_fn)]`
    for Z3-verified `#[verifier::type_invariant]` models).
    - Call `try_new(...)` for fail-fast construction.
    - Call `try_new_all(...)` or `try_new_all_capped(max_errors, ...)` to
        collect a non-empty, bounded `ValidationReport<ModelError>`.
1. **Foreign boundary carriers:** Use `finite`, `0.0..=1.0` (`f32`/`f64`),
    `0.00..=1000000.00, max_scale = 2` (`Decimal`), `http_url` (`Url`),
    `uuid_v1` / `uuid_v3` / `uuid_v4` / `uuid_v5` / `uuid_v6` / `uuid_v7` /
    `uuid_v8` (`uuid::Uuid`), and `DateInRange` / `DateAtLeast` / `DateAtMost`
    (`chrono::NaiveDate`).

## 2. Boundary & Ecosystem Integrations

- **DoS-capped `serde`:** Enable `features = ["serde"]`. Built-in string,
    collection, and `#[verin::model]` deserializers abort streaming at
    `MAX + 1` bytes or items and reject unknown or duplicate keys. Note that
    `MAX + 1` wire payloads return the ingress cap error (e.g.
    `"string byte length exceeds ingress cap"`) before domain `try_new` runs.
    Custom `DeserializeRule` impls must declare `const CAP_POLICY: CapPolicy`.
- **OpenAPI / JSON Schema:** Enable `features = ["schemars"]`. Every numeric,
    string, and closed-set domain type implements `schemars::JsonSchema`
    directly from `DomainType::schema()`.
- **Constructive property testing:** Enable `features = ["proptest"]`. Use
    `verin::testing::assert_boundaries::<MyDomain>()` and
    `verin::testing::prop_total(...)` to sample directly from `Schema` with
    zero rejection loops (`bytes(A | B)` and `normal_relative_path` use
    dedicated 0%-rejection strategies; use `no_proptest` when supplying a
    custom `Arbitrary`).
- **Optional Verus formal verification:** Wrap functions or `impl` blocks with
    `verin::verus! { ... }`. Under plain `cargo`, specs and `proof { ... }`
    blocks are stripped with zero `vstd` dependency. Under `cargo verus verify`
    (with `features = ["verus"]`), `#[verin::domain]`, `#[verin::closed_set]`,
    and `#[verin::model]` (`exec = ..., spec = ...`) types automatically carry
    `#[verifier::type_invariant]` and `View` / `spec_<field>` accessors into
    caller proofs.

## 3. Hard Guardrails (What `verin` Rejects at Compile Time)

- Public inner fields on `#[verin::domain]` or `#[verin::model]` structs.
- Interior mutability carriers (`Cell`, `RefCell`, `Mutex`) via `Value`.
- Inverted bounds (`10..=5`, `chars(5..=2)`, `index_below(0)`, out-of-width
    literals like `..=300` on `u8`).
- Normalizers placed inside `And` / `Or` (normalizers are not `Predicate`).
- Invalid `const_new::<N>()` constants or unsound `widens_to(Target)` edges.
- Duplicate `#[verin(wire = "...")]` strings on `#[verin::closed_set]`.
